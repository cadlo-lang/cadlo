use std::ffi::OsString;
use std::process::ExitCode;

pub fn arguments(args: impl Iterator<Item = OsString>) -> Result<Vec<String>, String> {
    args.map(|arg| {
        arg.into_string()
            .map_err(|_| "command-line arguments must be valid UTF-8".into())
    })
    .collect()
}

pub fn exit_code(status: i64) -> Result<ExitCode, String> {
    u8::try_from(status)
        .map(ExitCode::from)
        .map_err(|_| format!("Cadlo exit status must be in 0:255, got {status}"))
}
