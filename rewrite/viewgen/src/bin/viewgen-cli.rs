#![forbid(unsafe_code)]

use std::io::Write;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    let status = match args.split_first() {
        Some((tool, rest)) if tool == "districts" => viewgen::cli::run(rest, &mut out, &mut std::io::stderr()),
        Some((tool, _)) => {
            eprintln!("viewgen-cli: no such tool: {tool}");
            2
        }
        None => {
            eprintln!("usage: viewgen-cli <tool> <args...>");
            2
        }
    };
    let _ = out.flush();
    ExitCode::from(u8::try_from(status).unwrap_or(1))
}
