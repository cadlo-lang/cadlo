use crate::{application, calibration_cli, plot};
use cadlo::testing::{self, LocatedTest, Snapshot, TestFailure, TestOutcome};
use cadlo::Program;
use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

pub fn run(source: &str, options: &[String], stdout: &mut impl Write) -> Result<(), String> {
    let parsed = calibration_cli::take(options)?;
    let options = parsed.rest;
    let native = match options.as_slice() {
        [] => false,
        [native] if native == "--native" => true,
        [native, offline] if native == "--native" && offline == "--offline" => true,
        _ => {
            return Err(
                "expected cadlo test <source.cadlo> [--native [--offline]] [--calibration <name=value>]"
                    .into(),
            )
        }
    };
    let offline = options.iter().any(|option| option == "--offline");
    let path = Path::new(source);
    testing::check_file(path)?;
    let outcomes = if native {
        run_native(path, source, offline, &parsed.values)?
    } else {
        testing::run_file(path, &parsed.values)?
    };
    report(source, &outcomes, stdout)
}

fn run_native(
    path: &Path,
    source: &str,
    offline: bool,
    calibration: &[(String, String)],
) -> Result<Vec<TestOutcome>, String> {
    let tests = testing::collect_tests(path)?;
    if tests.is_empty() {
        return Err(format!("{source}: no `test` declarations found"));
    }
    let mut outcomes = Vec::new();
    for located in tests {
        outcomes.push(run_native_one(path, &located, offline, calibration)?);
    }
    Ok(outcomes)
}

fn run_native_one(
    path: &Path,
    located: &LocatedTest,
    offline: bool,
    calibration: &[(String, String)],
) -> Result<TestOutcome, String> {
    let emitted = testing::emit_native(path, located, calibration)?;
    let directory = tempfile::tempdir().map_err(|error| error.to_string())?;
    let executable = directory
        .path()
        .join(format!("test{}", std::env::consts::EXE_SUFFIX));
    application::build_runner(
        &emitted,
        include_str!("../runtime/test.rs"),
        ("test_output.rs", include_str!("test_output.rs")),
        &executable,
        offline,
    )?;
    let result = Command::new(&executable)
        .arg(path)
        .output()
        .map_err(|error| format!("could not start the native test: {error}"))?;
    let stdout = String::from_utf8_lossy(&result.stdout);
    if stdout
        .lines()
        .any(|line| line.starts_with("INVARIANT ") || line.contains('='))
    {
        return judge_native_block(path, located, calibration, &stdout);
    }
    if !result.status.success() {
        let message = String::from_utf8_lossy(&result.stderr)
            .trim_end_matches(['\r', '\n'])
            .to_owned();
        let assertion_failed = message.is_empty() || message.contains("assertion failed");
        return Ok(TestOutcome {
            name: located.test.name.clone(),
            failure: Some(TestFailure {
                assertion: testing::first_assert_text(&located.test),
                tick: None,
                time_ns: None,
                signals: Vec::new(),
                closest: None,
                message: if assertion_failed {
                    "cadlo assertion failed".into()
                } else {
                    message
                },
            }),
            trace: Vec::new(),
        });
    }
    Ok(TestOutcome {
        name: located.test.name.clone(),
        failure: None,
        trace: Vec::new(),
    })
}

fn judge_native_block(
    path: &Path,
    located: &LocatedTest,
    calibration: &[(String, String)],
    stdout: &str,
) -> Result<TestOutcome, String> {
    let period = testing::block_period(&located.test)?;
    let duration = testing::block_duration(&located.test)?;
    let mut program = Program::load(path)?;
    program.set_calibration(calibration)?;
    let _ = program;
    let mut snapshots = Vec::new();
    for line in stdout.lines().filter(|line| !line.is_empty()) {
        if let Some(tick) = line.strip_prefix("INVARIANT ") {
            let tick: i64 = tick.parse().unwrap_or(0);
            return Ok(TestOutcome {
                name: located.test.name.clone(),
                failure: Some(TestFailure {
                    assertion: "block invariant".into(),
                    tick: Some(tick),
                    time_ns: Some(tick * period),
                    signals: Vec::new(),
                    closest: None,
                    message: "cadlo assertion failed".into(),
                }),
                trace: snapshots,
            });
        }
        snapshots.push(parse_native_snapshot(line)?);
    }
    let expected = duration / period;
    if snapshots.len() as i64 != expected {
        return Err(format!(
            "native test \"{}\" recorded {} ticks, expected {expected}",
            located.test.name,
            snapshots.len()
        ));
    }
    let failure = testing::judge_snapshots(&located.test, &snapshots, period)?;
    Ok(TestOutcome {
        name: located.test.name.clone(),
        failure,
        trace: snapshots,
    })
}

fn parse_native_snapshot(line: &str) -> Result<Snapshot, String> {
    let mut parts = line.split_whitespace();
    let tick = parts
        .next()
        .ok_or("native snapshot missing tick")?
        .parse()
        .map_err(|_| "native snapshot tick is not an integer")?;
    let time_ns = parts
        .next()
        .ok_or("native snapshot missing time")?
        .parse()
        .map_err(|_| "native snapshot time is not an integer")?;
    let mut signals = std::collections::BTreeMap::new();
    for part in parts {
        let (name, value) = part
            .split_once('=')
            .ok_or_else(|| format!("native snapshot field '{part}'"))?;
        signals.insert(name.to_owned(), testing::parse_recorded(value));
    }
    Ok(Snapshot {
        tick,
        time_ns,
        signals,
    })
}

fn report(source: &str, outcomes: &[TestOutcome], stdout: &mut impl Write) -> Result<(), String> {
    let mut failed = false;
    for outcome in outcomes {
        let message = testing::format_failure(source, outcome);
        if outcome.failure.is_some() {
            failed = true;
            writeln!(stdout, "{message}").map_err(|error| error.to_string())?;
            if !outcome.trace.is_empty() {
                let trace = trace_path(source, &outcome.name);
                testing::write_trace(&trace, &outcome.trace)?;
                writeln!(stdout, "  trace: {}", trace.display())
                    .map_err(|error| error.to_string())?;
                if std::io::stdout().is_terminal() {
                    let args = vec![trace.display().to_string(), "--x".into(), "time_ns".into()];
                    let _ = plot::run(&args, stdout);
                }
            }
        } else {
            writeln!(stdout, "{message}").map_err(|error| error.to_string())?;
        }
    }
    if failed {
        Err("one or more tests failed".into())
    } else {
        Ok(())
    }
}

fn trace_path(source: &str, name: &str) -> PathBuf {
    let stem = Path::new(source)
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("cadlo");
    let safe: String = name
        .chars()
        .map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '_' })
        .collect();
    std::env::temp_dir().join(format!("cadlo-{stem}-{safe}.csv"))
}
