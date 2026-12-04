//! The crate's command line, shared by its own binary and the joined `rct` program.
use crate::tool::{run, Options};
use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

const USAGE: &str = "usage: mkframe.py [-h] [--out OUT] [--preview PREVIEW] [--marble MARBLE]\n";
const HELP: &str = "\nDraws the park name caption's frame (gold, silver or wood), marble mat, wood
divider and velvet band, and the Aero and Canvas styles' pieces
(plugin/src/ui/captions.ts) as PNG pieces in plugin/icons/.

options:
  -h, --help         show this help message and exit
  --out OUT
  --preview PREVIEW  also write the sample frame at scale 4 here
  --marble MARBLE    a marble photo to make the mat's texture from (needs
                     Pillow; kept otherwise)
";
const LONG: [&str; 4] = ["--help", "--out", "--preview", "--marble"];

enum Parsed {
    Help,
    Run(Options),
}

fn parse(args: &[String]) -> Result<Parsed, String> {
    let mut opts = Options::default();
    let mut out: Option<PathBuf> = None;
    let mut extra: Vec<String> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        i += 1;
        if a == "--" {
            extra.extend(args[i..].iter().cloned());
            break;
        }
        if !a.starts_with('-') || a == "-" || a.parse::<f64>().is_ok() {
            extra.push(a.clone());
            continue;
        }
        let (flag, inline) = match a.split_once('=') {
            Some((f, v)) if a.starts_with("--") => (f.to_string(), Some(v.to_string())),
            _ => (a.clone(), None),
        };
        let name = if flag == "-h" {
            "--help"
        } else if flag.starts_with("--") {
            let hits: Vec<&str> = LONG.iter().copied().filter(|l| l.starts_with(flag.as_str())).collect();
            match hits.as_slice() {
                [one] => *one,
                [] => {
                    extra.push(a.clone());
                    continue;
                }
                many => return Err(format!("ambiguous option: {flag} could match {}", many.join(", "))),
            }
        } else {
            extra.push(a.clone());
            continue;
        };
        if name == "--help" {
            return Ok(Parsed::Help);
        }
        let value = match inline {
            Some(v) => v,
            None => match args.get(i) {
                Some(v) if !v.starts_with('-') || v == "-" || v.parse::<f64>().is_ok() => {
                    i += 1;
                    v.clone()
                }
                _ => return Err(format!("argument {name}: expected one argument")),
            },
        };
        match name {
            "--out" => out = Some(PathBuf::from(value)),
            "--preview" => opts.preview = Some(PathBuf::from(value)),
            _ => opts.marble = Some(PathBuf::from(value)),
        }
    }
    if !extra.is_empty() {
        return Err(format!("unrecognized arguments: {}", extra.join(" ")));
    }
    opts.out = out.unwrap_or_else(|| match crate::project_root() {
        Some(r) => r.join("plugin").join("icons"),
        None => PathBuf::from("plugin/icons"),
    });
    Ok(Parsed::Run(opts))
}

/// The command line: `<tool> <args...>` (the tool's name, then its arguments).
pub fn main_args(args: Vec<String>) -> ExitCode {
    match args.first().map(String::as_str) {
        Some("mkframe") => {}
        _ => {
            eprintln!("usage: frames-cli mkframe [args...]");
            return ExitCode::from(2);
        }
    }
    match parse(&args[1..]) {
        Ok(Parsed::Help) => {
            print!("{USAGE}{HELP}");
            ExitCode::SUCCESS
        }
        Err(msg) => {
            eprintln!("{}mkframe.py: error: {msg}", USAGE.trim_end());
            ExitCode::from(2)
        }
        Ok(Parsed::Run(opts)) => {
            let mut stdout = std::io::stdout().lock();
            let result = run(&opts, &mut stdout);
            let _ = stdout.flush();
            match result {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) => {
                    eprintln!("mkframe.py: {e}");
                    ExitCode::from(1)
                }
            }
        }
    }
}
