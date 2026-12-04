//! The crate's command line, shared by its own binary and the joined `rct` program.

use std::io::Write;
use std::process::ExitCode;

/// The command line: `<tool> <args...>` (the tool's name, then its arguments).
pub fn main_args(args: Vec<String>) -> ExitCode {
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    let mut err = std::io::stderr();
    let status = match args.split_first() {
        Some((tool, rest)) if tool == "mksequence" => crate::build_cli::run(rest, &mut out, &mut err),
        Some((tool, rest)) if tool == "ridesurvey" => crate::survey::run(rest, &mut out, &mut err),
        Some((tool, rest)) if tool == "viewstability" => crate::stability::run(rest, &mut out, &mut err),
        Some((tool, _)) => {
            eprintln!("pipeline-cli: no such tool: {tool}");
            2
        }
        None => {
            eprintln!("usage: pipeline-cli <tool> <args...>");
            2
        }
    };
    let _ = out.flush();
    ExitCode::from(u8::try_from(status).unwrap_or(1))
}
