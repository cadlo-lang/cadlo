#![forbid(unsafe_code)]

mod application;
mod bldc;
mod calibration_cli;
mod compare_cli;
mod current_io;
mod current_vectors;
mod drive_io;
mod fmt_cli;
mod hall_io;
mod host_cli;
mod plot;
mod test_cli;
mod thermal;

use cadlo::Program;
use std::io::{self, Write};
use std::path::Path;
use std::{env, fs, process::ExitCode};

const USAGE: &str = "\
Usage:
  cadlo check <source.cadlo> [--no-std]
  cadlo check <source.cadlo> --controller [<init-entry> <step-entry>] [--block <name>] [--trace <csv>] [--word I16|I32|I64]
  cadlo run <source.cadlo> [-- <application-argument>...]
  cadlo build <source.cadlo> --output <executable> [--offline]
  cadlo test <source.cadlo> [--native [--offline]] [--calibration <name=value>]
  cadlo fmt --migrate <source.cadlo|directory>...
  cadlo run <source.cadlo> --trace <thermal-trace.csv> [--calibration <name=value>]
  cadlo run <source.cadlo> --current-vectors <current-vectors.csv>
  cadlo host <source.cadlo> [--block <name>] [<init-entry> <step-entry>]
  cadlo run <source.cadlo> --current-stdio
  cadlo run <source.cadlo> --hall-stdio
  cadlo run <source.cadlo> --drive-stdio
  cadlo emit-rust <source.cadlo> [--output <library.rs>]
  cadlo compare <source.cadlo> [--types Name=Type] [--trace <inputs.csv>]
  cadlo plot <trace.csv> [--x <column>] [--series <column>]... [--output <plot.html|plot.svg>] [--no-open]
  cadlo diagram <source.cadlo> [--block <name> | --test <name>] [--json] [--stdin] [--output <diagram.svg>]

Supports typed controllers, local imports, thermal replay, and BLDC current-vector checks.";

fn main() -> ExitCode {
    match host_cli::arguments(env::args_os().skip(1)).and_then(dispatch) {
        Ok(status) => status,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn dispatch(mut args: Vec<String>) -> Result<ExitCode, String> {
    if matches!(args.as_slice(), [flag] if flag == "--version" || flag == "-V") {
        println!("cadlo {}", env!("CARGO_PKG_VERSION"));
        return Ok(ExitCode::SUCCESS);
    }
    if matches!(args.as_slice(), [flag] if flag == "--help" || flag == "-h") {
        println!("{USAGE}");
        return Ok(ExitCode::SUCCESS);
    }
    if args.first().is_some_and(|arg| arg == "run") {
        if args.len() == 2 {
            return application::run(&Program::load(&args[1])?, Vec::new());
        }
        if args.get(2).is_some_and(|arg| arg == "--") {
            let arguments = args.split_off(3);
            return application::run(&Program::load(&args[1])?, arguments);
        }
    }
    let mut stdout = io::stdout().lock();
    run(&args, &mut stdout).map(|()| ExitCode::SUCCESS)
}

/// Serve the controller protocol (`docs/controller-protocol.md`) on stdin and stdout.
fn host(source: &str, options: &[String], stdout: &mut impl Write) -> Result<(), String> {
    let (mut init, mut step, mut block) = ("init", "step", None);
    let mut names = Vec::new();
    let mut index = 0;
    while index < options.len() {
        match options[index].as_str() {
            "--block" => {
                block = Some(
                    options
                        .get(index + 1)
                        .ok_or("--block needs a name")?
                        .as_str(),
                );
                index += 2;
            }
            other if other.starts_with('-') => {
                return Err(format!("unknown host option '{other}'"))
            }
            other => {
                names.push(other);
                index += 1;
            }
        }
    }
    match names.as_slice() {
        [] => {}
        [first, second] => (init, step) = (first, second),
        _ => return Err(USAGE.to_string()),
    }
    let program = Program::load_controller_block(source, init, step, block)?;
    cadlo::controller_host::ControllerHost::new(program, init, step)?
        .serve(io::stdin().lock(), stdout)
}

fn run(args: &[String], stdout: &mut impl Write) -> Result<(), String> {
    match args {
        [command, options @ ..] if command == "compare" => compare_cli::run(options, stdout),
        [command, options @ ..] if command == "plot" => plot::run(options, stdout),
        [command, source, options @ ..] if command == "diagram" => {
            diagram_cli(source, options, stdout)
        }
        [command, options @ ..] if command == "fmt" => fmt_cli::run(options, stdout),
        [command, source, options @ ..] if command == "test" => {
            test_cli::run(source, options, stdout)
        }
        [command, source, options @ ..] if command == "check" => check_cli(source, options, stdout),
        [command, source, flag, output, options @ ..]
            if command == "build"
                && flag == "--output"
                && (options.is_empty() || options == ["--offline"]) =>
        {
            let output = Path::new(output);
            if output.canonicalize().ok().as_ref() == Path::new(source).canonicalize().ok().as_ref()
            {
                return Err("build output must differ from its source".into());
            }
            application::build(Program::load(source)?, output, !options.is_empty())?;
            writeln!(stdout, "Built {}", output.display()).map_err(|error| error.to_string())
        }
        [command, source, flag, trace, options @ ..] if command == "run" && flag == "--trace" => {
            let parsed = calibration_cli::take(options)?;
            if !parsed.rest.is_empty() {
                return Err(USAGE.to_string());
            }
            let mut program = Program::load(source)?;
            calibration_cli::apply(&mut program, &parsed.values)?;
            let samples = read(trace)?;
            let rows =
                thermal::replay(&program, &samples).map_err(|error| format!("{trace}: {error}"))?;
            stdout
                .write_all(rows.as_bytes())
                .map_err(|error| error.to_string())
        }
        [command, source, flag, trace] if command == "run" && flag == "--current-vectors" => {
            let program = Program::load(source)?;
            let samples = read(trace)?;
            let count =
                bldc::replay(&program, &samples).map_err(|error| format!("{trace}: {error}"))?;
            writeln!(stdout, "Verified {count} current vectors").map_err(|error| error.to_string())
        }
        [command, source, options @ ..] if command == "host" => host(source, options, stdout),
        [command, source, flag] if command == "run" && flag == "--current-stdio" => {
            bldc::serve(&Program::load(source)?, io::stdin().lock(), stdout)
        }
        [command, source, flag] if command == "run" && flag == "--hall-stdio" => {
            bldc::serve_hall(&Program::load(source)?, io::stdin().lock(), stdout)
        }
        [command, source, flag] if command == "run" && flag == "--drive-stdio" => {
            bldc::serve_drive(&Program::load(source)?, io::stdin().lock(), stdout)
        }
        [command, source] if command == "emit-rust" => {
            let emitted = Program::load(source)?.emit_rust();
            stdout
                .write_all(emitted.as_bytes())
                .map_err(|error| error.to_string())
        }
        [command, source, flag, output] if command == "emit-rust" && flag == "--output" => {
            let emitted = Program::load(source)?.emit_rust();
            let destination = Path::new(output);
            if let Some(parent) = destination
                .parent()
                .filter(|parent| !parent.as_os_str().is_empty())
            {
                fs::create_dir_all(parent)
                    .map_err(|error| format!("{}: {error}", parent.display()))?;
            }
            fs::write(destination, emitted).map_err(|error| format!("{output}: {error}"))
        }
        _ => Err(USAGE.to_string()),
    }
}

fn read(path: &str) -> Result<String, String> {
    fs::read_to_string(path).map_err(|error| format!("{path}: {error}"))
}

fn diagram_cli(source: &str, options: &[String], stdout: &mut impl Write) -> Result<(), String> {
    let mut block = None;
    let mut test = None;
    let mut json = false;
    let mut stdin = false;
    let mut output = None;
    let mut index = 0;
    while index < options.len() {
        match options[index].as_str() {
            "--block" => {
                block = Some(
                    options
                        .get(index + 1)
                        .ok_or("--block needs a name")?
                        .as_str(),
                );
                index += 2;
            }
            "--test" => {
                test = Some(
                    options
                        .get(index + 1)
                        .ok_or("--test needs a name")?
                        .as_str(),
                );
                index += 2;
            }
            "--json" => {
                json = true;
                index += 1;
            }
            "--stdin" => {
                stdin = true;
                index += 1;
            }
            "--output" => {
                output = Some(
                    options
                        .get(index + 1)
                        .ok_or("--output needs a path")?
                        .as_str(),
                );
                index += 2;
            }
            other => return Err(format!("unknown diagram option '{other}'")),
        }
    }
    let text = if stdin {
        let mut buffer = String::new();
        io::Read::read_to_string(&mut io::stdin(), &mut buffer)
            .map_err(|error| format!("stdin: {error}"))?;
        Some(buffer)
    } else {
        None
    };
    if test.is_some() && block.is_some() {
        return Err("choose --test or --block, not both".into());
    }
    let document = if let Some(test) = test {
        cadlo::testing::diagram_test(Path::new(source), text.as_deref(), test)?
    } else {
        cadlo::diagram_source(Path::new(source), text.as_deref(), block)?
    };
    let body = if json {
        document.json()
    } else {
        document
            .svg()
            .ok_or("the checked source produced no diagram")?
            .to_owned()
    };
    if let Some(path) = output {
        fs::write(path, body.as_bytes()).map_err(|error| format!("{path}: {error}"))?;
        writeln!(stdout, "{path}").map_err(|error| error.to_string())
    } else {
        write!(stdout, "{body}").map_err(|error| error.to_string())?;
        if !body.ends_with('\n') {
            writeln!(stdout).map_err(|error| error.to_string())?;
        }
        Ok(())
    }
}

fn check_cli(source: &str, options: &[String], stdout: &mut impl Write) -> Result<(), String> {
    let mut no_std = false;
    let mut controller = false;
    let mut init = "init";
    let mut step = "step";
    let mut block = None;
    let mut trace = None;
    let mut word = None;
    let mut index = 0;
    while index < options.len() {
        match options[index].as_str() {
            "--no-std" => {
                no_std = true;
                index += 1;
            }
            "--controller" => {
                controller = true;
                index += 1;
                if index + 1 < options.len()
                    && !options[index].starts_with('-')
                    && !options[index + 1].starts_with('-')
                {
                    init = options[index].as_str();
                    step = options[index + 1].as_str();
                    index += 2;
                }
            }
            "--block" => {
                block = Some(
                    options
                        .get(index + 1)
                        .ok_or("--block needs a name")?
                        .as_str(),
                );
                index += 2;
            }
            "--trace" => {
                trace = Some(
                    options
                        .get(index + 1)
                        .ok_or("--trace needs a CSV path")?
                        .as_str(),
                );
                index += 2;
            }
            "--word" => {
                word = Some(
                    options
                        .get(index + 1)
                        .ok_or("--word needs I16, I32, or I64")?
                        .as_str(),
                );
                index += 2;
            }
            other => return Err(format!("unknown check option '{other}'")),
        }
    }
    let mut program = if controller {
        Program::load_controller_block(source, init, step, block)?
    } else {
        Program::load(source)?
    };
    if no_std && program.requires_host() {
        return Err(format!(
            "{source}: source uses host-only types or operations"
        ));
    }
    if let Some(path) = trace {
        let observed = program.observe_trace(&read(path)?)?;
        program.analyze_ranges(&observed, word);
    } else if word.is_some() {
        program.analyze_ranges(&Default::default(), word);
    }
    for warning in program.warnings() {
        eprint!("{warning}");
    }
    if let Some(report) = program.range_report() {
        for overflow in &report.overflows {
            writeln!(stdout, "{overflow}").map_err(|error| error.to_string())?;
        }
        if report.proved_no_overflow {
            writeln!(stdout, "No fixed-point overflow for the analyzed ranges")
                .map_err(|error| error.to_string())?;
        }
        for suggestion in &report.suggestions {
            writeln!(stdout, "{suggestion}").map_err(|error| error.to_string())?;
        }
    }
    writeln!(
        stdout,
        "Checked {source} ({} records, {} functions)",
        program.records().len(),
        program.functions().len()
    )
    .map_err(|error| error.to_string())
}
