use crate::{application, test_output};
use cadlo::Program;
use std::io::Write;
use std::process::Command;

pub fn run(source: &str, options: &[String], stdout: &mut impl Write) -> Result<(), String> {
    let offline = match options {
        [] => {
            let (tick, failure) = Program::load(source)?
                .evaluate_test()
                .map_err(|error| format!("{source}: {error}"))?;
            let message = test_output::verdict(source, tick, failure)?;
            return writeln!(stdout, "{message}").map_err(|error| error.to_string());
        }
        [native] if native == "--native" => false,
        [native, offline] if native == "--native" && offline == "--offline" => true,
        _ => return Err("expected cadlo test <source.cadlo> [--native [--offline]]".into()),
    };
    let emitted = Program::load(source)?
        .emit_test_rust()
        .map_err(|error| format!("{source}: {error}"))?;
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
    let result = Command::new(executable)
        .arg(source)
        .output()
        .map_err(|error| format!("could not start the native test: {error}"))?;
    stdout
        .write_all(&result.stdout)
        .map_err(|error| error.to_string())?;
    if !result.status.success() {
        return Err(String::from_utf8_lossy(&result.stderr)
            .trim_end_matches(['\r', '\n'])
            .to_owned());
    }
    Ok(())
}
