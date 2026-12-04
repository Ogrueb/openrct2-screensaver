//! The crate's command line, shared by its own binary and the joined `rct` program.
use std::io::Write;

/// The command line: `<tool> <args...>`.
pub fn main_args(args: Vec<String>) -> std::process::ExitCode {
    let mut stdout = std::io::stdout().lock();
    let code = match args.first().map(String::as_str) {
        Some("mkicons") => crate::cli::mkicons(&args[1..], &mut stdout),
        Some("mkmenuicon") => crate::cli::mkmenuicon(&args[1..], &mut stdout),
        _ => {
            eprintln!("usage: icons-cli <mkicons|mkmenuicon> [args...]");
            2
        }
    };
    let _ = stdout.flush();
    std::process::ExitCode::from(u8::try_from(code).unwrap_or(1))
}
