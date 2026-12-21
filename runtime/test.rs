mod test_output;

use std::process::ExitCode;

fn main() -> ExitCode {
    let label = std::env::args().nth(1).expect("Cadlo test label");
    if cadlo_application::__cadlo_block_test() {
        for line in cadlo_application::__cadlo_block_snapshots() {
            println!("{line}");
        }
        return ExitCode::SUCCESS;
    }
    let (tick, failure) = cadlo_application::__cadlo_test_verdict();
    match test_output::verdict(&label, tick, failure) {
        Ok(message) => {
            println!("{message}");
            ExitCode::SUCCESS
        }
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}
