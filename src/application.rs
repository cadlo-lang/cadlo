use crate::host_cli;
use cadlo::{Program, Value};
use std::fs;
use std::path::Path;
use std::process::{Command, ExitCode};

pub fn run(program: &Program, args: Vec<String>) -> Result<ExitCode, String> {
    let index = program.application_entrypoint()?;
    let args = Value::List(args.into_iter().map(Value::String).collect());
    host_cli::exit_code(program.evaluate(index, vec![args])?.integer())
}

pub fn build(program: Program, output: &Path, offline: bool) -> Result<(), String> {
    let emitted = program.emit_application_rust()?;
    build_runner(
        &emitted,
        include_str!("../runtime/main.rs"),
        ("host_cli.rs", include_str!("host_cli.rs")),
        output,
        offline,
    )
}

pub fn build_runner(
    emitted: &str,
    main: &str,
    helper: (&str, &str),
    output: &Path,
    offline: bool,
) -> Result<(), String> {
    let directory = tempfile::tempdir().map_err(|error| error.to_string())?;
    let root = directory.path();
    let source = root.join("src");
    fs::create_dir(&source).map_err(|error| error.to_string())?;
    for (path, contents) in [
        (
            root.join("Cargo.toml"),
            include_str!("../runtime/Cargo.toml.in"),
        ),
        (
            root.join("Cargo.lock"),
            include_str!("../runtime/Cargo.lock"),
        ),
        (source.join("main.rs"), main),
        (source.join(helper.0), helper.1),
    ] {
        fs::write(&path, contents).map_err(|error| format!("{}: {error}", path.display()))?;
    }
    fs::write(source.join("lib.rs"), emitted).map_err(|error| error.to_string())?;

    let target = root.join("target");
    let mut cargo = Command::new("cargo");
    cargo
        .current_dir(root)
        .args(["build", "--release", "--locked", "--target-dir"])
        .arg(&target);
    if offline {
        cargo.arg("--offline");
    }
    let result = cargo
        .output()
        .map_err(|error| format!("could not start Cargo: {error}"))?;
    if !result.status.success() {
        return Err(format!(
            "native build failed\n{}",
            String::from_utf8_lossy(&result.stderr).trim_end()
        ));
    }

    let built = target
        .join("release")
        .join(format!("cadlo_application{}", std::env::consts::EXE_SUFFIX));
    install(&built, output).map_err(|error| format!("{}: {error}", output.display()))
}

fn install(built: &Path, output: &Path) -> std::io::Result<()> {
    let parent = output
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(parent)?;
    let staged = tempfile::NamedTempFile::new_in(parent)?;
    fs::copy(built, staged.path())?;
    staged.persist(output).map_err(|error| error.error)?;
    Ok(())
}
