//! The command lines of `perfreport.py` and `perfrun.py`: `<tool> <args...>`.

use std::io::Write;
use std::process::ExitCode;

/// Runs `<tool> <args...>` (perfreport or perfrun) and gives its exit status.
pub fn main_args(args: Vec<String>) -> ExitCode {
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    let mut err = std::io::stderr();
    let outcome = match args.split_first() {
        Some((tool, rest)) if tool == "perfreport" => crate::report_cli::main(rest, &mut out, &mut err),
        Some((tool, rest)) if tool == "perfrun" => crate::run_cli::main(rest, &mut out, &mut err),
        Some((tool, _)) => {
            eprintln!("perftools-cli: no such tool: {tool}");
            return ExitCode::from(2);
        }
        None => {
            eprintln!("usage: perftools-cli <perfreport|perfrun> <args...>");
            return ExitCode::from(2);
        }
    };
    let status = match outcome {
        Ok(status) => status,
        Err(e) => {
            let _ = out.flush();
            eprintln!("{e}");
            1
        }
    };
    let _ = out.flush();
    ExitCode::from(u8::try_from(status).unwrap_or(1))
}
