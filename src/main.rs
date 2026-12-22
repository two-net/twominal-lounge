use std::process::ExitCode;

use twominal_lounge::config::Config;

fn main() -> ExitCode {
    match Config::load() {
        Ok(_config) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
