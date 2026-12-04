#![forbid(unsafe_code)]
//! `parkdata-cli <tool> <args...>`: the command lines of `nedesigns.py` and `parkinfo.py`.

use std::io::Write;
use std::process::ExitCode;

use parkdata::nedesigns::Catalogue;
use parkdata::{nedesigns, parkinfo};

fn run(tool: &str, args: &[String]) -> Result<u8, parkdata::Error> {
    let stdout = std::io::stdout();
    let mut out = std::io::BufWriter::new(stdout.lock());
    let status = match tool {
        "nedesigns" => {
            if args.is_empty() {
                eprintln!("Usage: python3 tools/nedesigns.py DOWNLOAD...   prints each download's match");
                return Ok(1);
            }
            nedesigns::main(args, &Catalogue::shipped(), &mut out)?;
            0
        }
        "parkinfo" => {
            parkinfo::main(args, &mut out)?;
            0
        }
        _ => 2,
    };
    out.flush()?;
    Ok(status)
}

fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let Some((tool, args)) = argv.split_first() else {
        eprintln!("usage: parkdata-cli <tool> <args...>");
        return ExitCode::from(2);
    };
    match run(tool, args) {
        Ok(status) => ExitCode::from(status),
        Err(e) => {
            eprintln!("{e}");
            ExitCode::from(1)
        }
    }
}
