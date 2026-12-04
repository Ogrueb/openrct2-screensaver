#![forbid(unsafe_code)]
//! `livetasks-cli <tool> <args...>`: the command lines of `mksequence.py` and `bakelive.py`.

use std::io::Write;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    let mut err = std::io::stderr();
    let status = match args.split_first() {
        Some((tool, rest)) if tool == "mksequence" => livetasks::cli::run(rest, &mut out, &mut err),
        Some((tool, rest)) if tool == "bakelive" => livetasks::bakelive::run(rest, &mut out, &mut err),
        Some((tool, _)) => {
            eprintln!("livetasks-cli: no such tool: {tool}");
            2
        }
        None => {
            eprintln!("usage: livetasks-cli <tool> <args...>");
            2
        }
    };
    let _ = out.flush();
    ExitCode::from(u8::try_from(status).unwrap_or(1))
}
