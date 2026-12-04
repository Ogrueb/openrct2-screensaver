//! The crate's command line, shared by its own binary and the joined `rct` program.

use std::io::Write;
use std::process::ExitCode;
use crate::cameralog::{self, Options, Settings};
use crate::pytext::parse_float;
use crate::tomlwrite;

const TOMLWRITE_USAGE: &str =
    "Usage: python3 tools/tomlwrite.py --check FILE...   round-trips each file and reports any change";

fn tomlwrite_main(args: &[String]) -> ExitCode {
    if args.len() < 2 || args[0] != "--check" {
        eprintln!("{TOMLWRITE_USAGE}");
        return ExitCode::from(1);
    }
    let mut bad = false;
    let mut out = std::io::stdout().lock();
    for path in &args[1..] {
        let checked = std::fs::read(path)
            .map_err(|e| e.to_string())
            .and_then(|b| String::from_utf8(b).map_err(|e| e.to_string()))
            .and_then(|t| tomlwrite::parse(&t, true).map_err(|e| e.to_string()))
            .and_then(|data| tomlwrite::round_trips(&data).map_err(|e| e.to_string()));
        match checked {
            Ok(same) => {
                let _ = writeln!(out, "{} {path}", if same { "ok  " } else { "DIFF" });
                bad |= !same;
            }
            Err(e) => {
                eprintln!("{path}: {e}");
                return ExitCode::from(1);
            }
        }
    }
    ExitCode::from(u8::from(bad))
}

const CAMERALOG_USAGE: &str = "usage: cameralog.py [-h] [--change-hold CHANGE_HOLD] [--arrive-hold ARRIVE_HOLD]
                    [--tolerance TOLERANCE] [--tolerance-step TOLERANCE_STEP]
                    [--all] [--triggers]
                    log";

const CAMERALOG_HELP: &str = "
Per-view camera timings from an OpenRCT2 log written with the plugin's camera log on.

positional arguments:
  log

options:
  -h, --help            show this help message and exit
  --change-hold CHANGE_HOLD
                        the plugin's changeHold, s (default 2)
  --arrive-hold ARRIVE_HOLD
                        the plugin's arriveHold, s (default 1)
  --tolerance TOLERANCE
                        fastest legible pan at zoom -2, px/s (mksequence.py
                        pan_tolerance, default 500)
  --tolerance-step TOLERANCE_STEP
                        tolerance lost per zoom level out
                        (pan_tolerance_step, default 100)
  --all                 print every view, not only one loop of the playlist
  --triggers            list when each event view's trigger fired, with
                        profile entries for timeline cut-ins";

enum Parsed {
    Run(Options),
    Help,
    Bad(String),
}

fn negative_number(s: &str) -> bool {
    let Some(rest) = s.strip_prefix('-') else { return false };
    let (int, frac) = rest.split_once('.').unwrap_or((rest, ""));
    !(int.is_empty() && frac.is_empty())
        && int.bytes().all(|b| b.is_ascii_digit())
        && frac.bytes().all(|b| b.is_ascii_digit())
        && (rest.contains('.') || !int.is_empty())
}

fn parse_cameralog(args: &[String]) -> Parsed {
    const LONG: [&str; 7] =
        ["--help", "--change-hold", "--arrive-hold", "--tolerance", "--tolerance-step", "--all", "--triggers"];
    let mut opts = Options { log: String::new(), settings: Settings::default(), all: false, triggers: false };
    let mut positional: Vec<&str> = Vec::new();
    let mut i = 0;
    let mut only_positional = false;
    while i < args.len() {
        let arg = args[i].as_str();
        i += 1;
        if only_positional || !arg.starts_with('-') || arg == "-" || negative_number(arg) {
            positional.push(arg);
            continue;
        }
        if arg == "--" {
            only_positional = true;
            continue;
        }
        if arg == "-h" {
            return Parsed::Help;
        }
        if !arg.starts_with("--") {
            return Parsed::Bad(format!("unrecognized arguments: {arg}"));
        }
        let (name, inline) = match arg.split_once('=') {
            Some((n, v)) => (n, Some(v.to_string())),
            None => (arg, None),
        };
        let matches: Vec<&str> = LONG.iter().copied().filter(|o| *o == name).collect();
        let matches = if matches.is_empty() { LONG.iter().copied().filter(|o| o.starts_with(name)).collect() } else { matches };
        let option = match matches.as_slice() {
            [one] => *one,
            [] => return Parsed::Bad(format!("unrecognized arguments: {arg}")),
            _ => return Parsed::Bad(format!("ambiguous option: {name}")),
        };
        match option {
            "--help" => return Parsed::Help,
            "--all" | "--triggers" => {
                if inline.is_some() {
                    return Parsed::Bad(format!("argument {option}: ignored explicit argument"));
                }
                if option == "--all" {
                    opts.all = true;
                } else {
                    opts.triggers = true;
                }
            }
            _ => {
                let raw = match inline {
                    Some(v) => v,
                    None => match args.get(i) {
                        Some(v) if !v.starts_with('-') || v == "-" || negative_number(v) => {
                            i += 1;
                            v.clone()
                        }
                        _ => return Parsed::Bad(format!("argument {option}: expected one argument")),
                    },
                };
                let Some(x) = parse_float(&raw) else {
                    return Parsed::Bad(format!("argument {option}: invalid float value: '{raw}'"));
                };
                match option {
                    "--change-hold" => opts.settings.change_hold = x,
                    "--arrive-hold" => opts.settings.arrive_hold = x,
                    "--tolerance" => opts.settings.tolerance = x,
                    _ => opts.settings.tolerance_step = x,
                }
            }
        }
    }
    match positional.as_slice() {
        [log] => {
            opts.log = log.to_string();
            Parsed::Run(opts)
        }
        [] => Parsed::Bad("the following arguments are required: log".into()),
        [_, rest @ ..] => Parsed::Bad(format!("unrecognized arguments: {}", rest.join(" "))),
    }
}

fn cameralog_main(args: &[String]) -> ExitCode {
    match parse_cameralog(args) {
        Parsed::Help => {
            println!("{CAMERALOG_USAGE}\n{CAMERALOG_HELP}");
            ExitCode::SUCCESS
        }
        Parsed::Bad(msg) => {
            eprintln!("{CAMERALOG_USAGE}\ncameralog.py: error: {msg}");
            ExitCode::from(2)
        }
        Parsed::Run(opts) => {
            let mut buf: Vec<u8> = Vec::new();
            let result = cameralog::run(&opts, &mut buf);
            let mut out = std::io::stdout().lock();
            let _ = out.write_all(&buf);
            let _ = out.flush();
            match result {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) => {
                    eprintln!("{e}");
                    ExitCode::from(1)
                }
            }
        }
    }
}

/// The command line: `<tool> <args...>` (the tool's name, then its arguments).
pub fn main_args(args: Vec<String>) -> ExitCode {
    match args.first().map(String::as_str) {
        Some("tomlwrite") => tomlwrite_main(&args[1..]),
        Some("cameralog") => cameralog_main(&args[1..]),
        _ => {
            eprintln!("usage: textkit-cli tomlwrite|cameralog <args...>");
            ExitCode::from(2)
        }
    }
}
