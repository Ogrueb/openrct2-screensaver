//! The crate's command line, shared by its own binary and the joined `rct` program.
//! `imports-cli <tool> <args...>`: the command lines of `importparks.py` and `bundle.py`.

use std::collections::HashMap;
use std::io::Write;
use std::path::Path;
use std::process::ExitCode;

use crate::bundle::{self, Destinations};
use crate::importer::{self, RunOptions};
use parkdata::nedesigns::Catalogue;

/// An option of a command line.
struct Opt {
    long: &'static str,
    short: Option<&'static str>,
    value: bool,
    many: bool,
}

const fn flag(long: &'static str) -> Opt {
    Opt { long, short: None, value: false, many: false }
}

const fn valued(long: &'static str) -> Opt {
    Opt { long, short: None, value: true, many: false }
}

#[derive(Default)]
struct Parsed {
    positionals: Vec<String>,
    values: HashMap<&'static str, Vec<String>>,
    help: bool,
}

impl Parsed {
    fn one(&self, long: &str) -> Option<String> {
        self.values.get(long).and_then(|v| v.last()).cloned()
    }
    fn has(&self, long: &str) -> bool {
        self.values.contains_key(long)
    }
    fn all(&self, long: &str) -> Vec<String> {
        self.values.get(long).cloned().unwrap_or_default()
    }
}

fn looks_negative(s: &str) -> bool {
    s.strip_prefix('-').is_some_and(|r| !r.is_empty() && r.parse::<f64>().is_ok())
}

fn is_option(s: &str) -> bool {
    s.starts_with('-') && s.len() > 1 && !looks_negative(s)
}

/// A small argparse: long options may be abbreviated, `--opt=value`, positionals in one run.
fn parse(args: &[String], opts: &[Opt]) -> Result<Parsed, String> {
    let mut out = Parsed::default();
    let mut i = 0;
    let mut in_run = false;
    let mut run_done = false;
    while i < args.len() {
        let arg = &args[i];
        i += 1;
        if arg == "--" {
            out.positionals.extend(args[i..].iter().cloned());
            break;
        }
        if !is_option(arg) {
            if run_done {
                return Err(format!("unrecognized arguments: {arg}"));
            }
            in_run = true;
            out.positionals.push(arg.clone());
            continue;
        }
        if in_run {
            run_done = true;
            in_run = false;
        }
        if arg == "-h" || arg == "--help" {
            out.help = true;
            continue;
        }
        let (name, attached) = match arg.split_once('=') {
            Some((n, v)) if arg.starts_with("--") => (n.to_owned(), Some(v.to_owned())),
            _ => (arg.clone(), None),
        };
        let found = if let Some(long) = name.strip_prefix("--") {
            let exact: Vec<&Opt> = opts.iter().filter(|o| o.long == long).collect();
            let hits: Vec<&Opt> = if exact.is_empty() {
                opts.iter().filter(|o| o.long.starts_with(long) && !long.is_empty()).collect()
            } else {
                exact
            };
            match hits.as_slice() {
                [one] => Some((*one, attached)),
                [] => return Err(format!("unrecognized arguments: {arg}")),
                _ => return Err(format!("ambiguous option: {name}")),
            }
        } else {
            let hit = opts.iter().find(|o| o.short.is_some_and(|s| arg.starts_with(s)));
            match hit {
                Some(o) => {
                    let rest = &arg[o.short.map_or(0, str::len)..];
                    let attached = (!rest.is_empty()).then(|| rest.strip_prefix('=').unwrap_or(rest).to_owned());
                    Some((o, attached))
                }
                None => return Err(format!("unrecognized arguments: {arg}")),
            }
        };
        let Some((opt, attached)) = found else { continue };
        let entry = out.values.entry(opt.long).or_default();
        if !opt.value {
            if attached.is_some() {
                return Err(format!("argument --{}: ignored explicit argument", opt.long));
            }
            entry.push(String::new());
            continue;
        }
        let value = match attached {
            Some(v) => v,
            None => match args.get(i) {
                Some(v) if !is_option(v) => {
                    i += 1;
                    v.clone()
                }
                _ => return Err(format!("argument --{}: expected one argument", opt.long)),
            },
        };
        if !opt.many {
            entry.clear();
        }
        entry.push(value);
    }
    Ok(out)
}

fn usage_error(usage: &str, message: &str) -> ExitCode {
    eprintln!("{usage}\nerror: {message}");
    ExitCode::from(2)
}

const IMPORT_USAGE: &str = "usage: importparks.py [-h] -o OUT [--openrct2 OPENRCT2] [--user-dir USER_DIR] [--each]\n                      [--skip-known DIR] [--name NAME] [--force]\n                      downloads [downloads ...]";

fn importparks(args: &[String]) -> ExitCode {
    let opts = [
        Opt { long: "out", short: Some("-o"), value: true, many: false },
        valued("openrct2"),
        valued("user-dir"),
        flag("each"),
        Opt { long: "skip-known", short: None, value: true, many: true },
        valued("name"),
        flag("force"),
    ];
    let parsed = match parse(args, &opts) {
        Ok(p) => p,
        Err(e) => return usage_error(IMPORT_USAGE, &e),
    };
    if parsed.help {
        let default = parkdata::pytext::path_text(&crate::paths::default_user_dir());
        println!("{IMPORT_USAGE}\n\nImport park downloads (zips or unpacked folders) into a park library with a playlist.\n\npositional arguments:\n  downloads             park downloads: .zip files, folders, or folders of them\n\noptions:\n  -h, --help            show this help message and exit\n  -o OUT, --out OUT     library folder for the parks and the playlist\n  --openrct2 OPENRCT2   OpenRCT2 executable for converting RCT2 saves (on Windows openrct2.com)\n  --user-dir USER_DIR   OpenRCT2 user directory for loose objects (default: {default}); save conversion always uses OpenRCT2's own\n  --each                each entry of a given folder is one download\n  --skip-known DIR      skip parks identical to one in the downloads in DIR (e.g. ExampleParks)\n  --name NAME           playlist (title sequence) name\n  --force               convert and copy parks again even if unchanged");
        return ExitCode::SUCCESS;
    }
    if parsed.positionals.is_empty() {
        return usage_error(IMPORT_USAGE, "the following arguments are required: downloads");
    }
    let Some(out) = parsed.one("out") else {
        return usage_error(IMPORT_USAGE, "the following arguments are required: -o/--out");
    };
    let mut options = RunOptions::new(parsed.positionals.clone(), out);
    options.openrct2 = parsed.one("openrct2");
    options.user_dir = parsed.one("user-dir");
    options.each = parsed.has("each");
    options.skip_known = parsed.all("skip-known");
    if let Some(name) = parsed.one("name") {
        options.name = name;
    }
    options.force = parsed.has("force");
    let stdout = std::io::stdout();
    let mut lock = stdout.lock();
    let result = importer::run(&options, &Catalogue::shipped(), &mut lock);
    let _ = lock.flush();
    match result {
        Ok(_) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::from(1)
        }
    }
}

const BUNDLE_USAGE: &str = "usage: bundle.py [-h] {export,import} ...";

fn bundle_main(args: &[String]) -> ExitCode {
    let Some((cmd, rest)) = args.split_first() else {
        return usage_error(BUNDLE_USAGE, "the following arguments are required: cmd");
    };
    if cmd == "-h" || cmd == "--help" {
        println!("{BUNDLE_USAGE}\n\nPlaylist bundles: one zip that carries a playlist to another machine (owner, 2026-10-31).\n\npositional arguments:\n  {{export,import}}\n\noptions:\n  -h, --help       show this help message and exit");
        return ExitCode::SUCCESS;
    }
    let stdout = std::io::stdout();
    let mut lock = stdout.lock();
    let outcome: Result<(), String> = match cmd.as_str() {
        "export" => {
            let opts = [flag("parks"), valued("build"), Opt { long: "profile", short: None, value: true, many: true }];
            let usage = "usage: bundle.py export [-h] [--parks] [--build BUILD] [--profile PROFILE] playlist out";
            let parsed = match parse(rest, &opts) {
                Ok(p) => p,
                Err(e) => return usage_error(usage, &e),
            };
            if parsed.help {
                println!("{usage}");
                return ExitCode::SUCCESS;
            }
            if parsed.positionals.len() != 2 {
                return usage_error(usage, "the following arguments are required: playlist, out");
            }
            bundle::export(
                &parsed.positionals[0],
                &parsed.positionals[1],
                parsed.has("parks"),
                parsed.one("build").as_deref(),
                &parsed.all("profile"),
                &mut lock,
            )
            .map(|_| ())
            .map_err(|e| e.to_string())
        }
        "import" => {
            let opts = [valued("park-dir"), valued("playlists"), valued("profiles"), valued("parks-to"), valued("build-to"), valued("json")];
            let usage = "usage: bundle.py import [-h] [--park-dir PARK_DIR] --playlists PLAYLISTS --profiles PROFILES\n                        --parks-to PARKS_TO [--build-to BUILD_TO] [--json JSON]\n                        bundle";
            let parsed = match parse(rest, &opts) {
                Ok(p) => p,
                Err(e) => return usage_error(usage, &e),
            };
            if parsed.help {
                println!("{usage}");
                return ExitCode::SUCCESS;
            }
            let required = ["playlists", "profiles", "parks-to"];
            if parsed.positionals.len() != 1 || required.iter().any(|r| parsed.one(r).is_none()) {
                return usage_error(usage, "the following arguments are required");
            }
            let (playlists, profiles, parks_to) = (parsed.one("playlists"), parsed.one("profiles"), parsed.one("parks-to"));
            let (park_dir, build_to) = (parsed.one("park-dir"), parsed.one("build-to"));
            let to = Destinations {
                park_dir: park_dir.as_deref(),
                playlists: playlists.as_deref().unwrap_or(""),
                profiles: profiles.as_deref().unwrap_or(""),
                parks_to: parks_to.as_deref().unwrap_or(""),
                build_to: build_to.as_deref(),
            };
            let result = bundle::import_bundle(&parsed.positionals[0], &to, &mut |_: &Path| {}, &mut lock);
            result.map_err(|e| e.to_string()).and_then(|r| match parsed.one("json") {
                Some(path) => {
                    let value = serde_json::to_value(&r).map_err(|e| e.to_string())?;
                    std::fs::write(path, parkdata::pyjson::dumps(&value)).map_err(|e| e.to_string())
                }
                None => Ok(()),
            })
        }
        _ => return usage_error(BUNDLE_USAGE, &format!("argument cmd: invalid choice: '{cmd}' (choose from 'export', 'import')")),
    };
    let _ = lock.flush();
    match outcome {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(1)
        }
    }
}

/// The command line: `<tool> <args...>` (the tool's name, then its arguments).
pub fn main_args(argv: Vec<String>) -> ExitCode {
    let Some((tool, args)) = argv.split_first() else {
        eprintln!("usage: imports-cli <tool> <args...>");
        return ExitCode::from(2);
    };
    match tool.as_str() {
        "importparks" => importparks(args),
        "bundle" => bundle_main(args),
        _ => ExitCode::from(2),
    }
}
