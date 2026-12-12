mod host_cli;

use std::process::ExitCode;

fn main() -> ExitCode {
    match host_cli::arguments(std::env::args_os().skip(1))
        .and_then(|args| host_cli::exit_code(cadlo_application::main(args)))
    {
        Ok(status) => status,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
