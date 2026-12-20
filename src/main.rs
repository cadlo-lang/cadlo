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
mod test_output;
mod thermal;

use cadlo::Program;
use std::io::{self, Write};
use std::path::Path;
use std::{env, fs, process::ExitCode};

const USAGE: &str = "\
Usage:
  cadlo check <source.cadlo> [--no-std]
  cadlo check <source.cadlo> --controller [<init-entry> <step-entry>] [--block <name>]
  cadlo run <source.cadlo> [-- <application-argument>...]
  cadlo build <source.cadlo> --output <executable> [--offline]
  cadlo test <source.cadlo> [--native [--offline]] [--calibration <name=value>]
  cadlo fmt --migrate <source.cadlo|directory>...
  cadlo run <source.cadlo> --trace <thermal-trace.csv> [--calibration <name=value>]
  cadlo run <source.cadlo> --current-vectors <current-vectors.csv>
  cadlo run <source.cadlo> --current-stdio
  cadlo run <source.cadlo> --hall-stdio
  cadlo run <source.cadlo> --drive-stdio
  cadlo emit-rust <source.cadlo> [--output <library.rs>]
  cadlo compare <source.cadlo> [--types Name=Type] [--trace <inputs.csv>]
  cadlo plot <trace.csv> [--x <column>] [--series <column>]... [--output <plot.html|plot.svg>] [--no-open]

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

fn run(args: &[String], stdout: &mut impl Write) -> Result<(), String> {
    match args {
        [command, options @ ..] if command == "compare" => compare_cli::run(options, stdout),
        [command, options @ ..] if command == "plot" => plot::run(options, stdout),
        [command, options @ ..] if command == "fmt" => fmt_cli::run(options, stdout),
        [command, source, options @ ..] if command == "test" => {
            test_cli::run(source, options, stdout)
        }
        [command, source, options @ ..] if command == "check" => {
            let (controller_entries, block) = match options {
                [] => (None, None),
                [flag] if flag == "--no-std" => (None, None),
                [flag] if flag == "--controller" => (Some(("init", "step")), None),
                [flag, block_flag, name] if flag == "--controller" && block_flag == "--block" => {
                    (Some(("init", "step")), Some(name.as_str()))
                }
                [flag, init, step, block_flag, name]
                    if flag == "--controller" && block_flag == "--block" =>
                {
                    (Some((init.as_str(), step.as_str())), Some(name.as_str()))
                }
                [flag, init, step] if flag == "--controller" => {
                    (Some((init.as_str(), step.as_str())), None)
                }
                _ => return Err(USAGE.to_string()),
            };
            let program = match controller_entries {
                Some((init, step)) => Program::load_controller_block(source, init, step, block)?,
                None => Program::load(source)?,
            };
            if options == ["--no-std"] && program.requires_host() {
                return Err(format!(
                    "{source}: source uses host-only types or operations"
                ));
            }
            for warning in program.warnings() {
                eprint!("{warning}");
            }
            writeln!(
                stdout,
                "Checked {source} ({} records, {} functions)",
                program.records().len(),
                program.functions().len()
            )
            .map_err(|error| error.to_string())
        }
        [command, source, flag, output, options @ ..]
            if command == "build"
                && flag == "--output"
                && (options.is_empty() || options == ["--offline"]) =>
        {
            let output = Path::new(output);
            if output.canonicalize().ok().is_some_and(|output| {
                [
                    Path::new(source).to_path_buf(),
                    Path::new(source).with_extension("host.toml"),
                ]
                .iter()
                .any(|input| input.canonicalize().ok().as_ref() == Some(&output))
            }) {
                return Err(
                    "build output must differ from its source and host configuration".into(),
                );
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
