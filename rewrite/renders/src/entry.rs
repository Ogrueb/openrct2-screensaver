//! The crate's command line, shared by its own binary and the joined `rct` program.

use std::io::Write;
use std::process::ExitCode;

/// The command line: `<tool> <args...>` (the tool's name, then its arguments).
pub fn main_args(args: Vec<String>) -> ExitCode {
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    let mut err = std::io::stderr();
    let status = match args.split_first() {
        Some((tool, rest)) if tool == "renderviews" => crate::render_cli::run(rest, &mut out, &mut err),
        Some((tool, rest)) if tool == "drawviews" => crate::draw::run(rest, &mut out, &mut err),
        Some((tool, _)) => {
            eprintln!("renders-cli: no such tool: {tool}");
            2
        }
        None => {
            eprintln!("usage: renders-cli <tool> <args...>");
            2
        }
    };
    let _ = out.flush();
    ExitCode::from(u8::try_from(status).unwrap_or(1))
}
