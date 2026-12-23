//! Helix Engine CLI entrypoint.

#![forbid(unsafe_code)]

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = helix_browser::run_cli(args);
    if result.exit_code == 0 {
        print!("{}", result.text);
        ExitCode::SUCCESS
    } else {
        eprint!("{}", result.text);
        ExitCode::from(u8::try_from(result.exit_code).unwrap_or(1))
    }
}
