//! The two command lines: `mkicons` and `mkmenuicon`.
use crate::{menu, png, render, root, Error};
use std::io::Write;
use std::path::{Path, PathBuf};

struct Opt {
    name: &'static str,
    required: bool,
}

enum Parsed {
    Values(Vec<Option<String>>),
    Exit(i32),
}

fn parse(prog_usage: &str, help: &str, opts: &[Opt], args: &[String], out: &mut dyn Write) -> Parsed {
    let fail = |m: &str| {
        eprintln!("{prog_usage}");
        eprintln!("mk: error: {m}");
        Parsed::Exit(2)
    };
    let mut vals: Vec<Option<String>> = vec![None; opts.len()];
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        i += 1;
        let Some(long) = a.strip_prefix("--").filter(|s| !s.is_empty()) else {
            if a == "-h" {
                let _ = write!(out, "{help}");
                return Parsed::Exit(0);
            }
            return fail(&format!("unrecognized arguments: {a}"));
        };
        let (key, inline) = match long.split_once('=') {
            Some((k, v)) => (k, Some(v.to_string())),
            None => (long, None),
        };
        let mut cands: Vec<Option<usize>> = Vec::new();
        if "help".starts_with(key) {
            cands.push(None);
        }
        cands.extend(opts.iter().enumerate().filter(|(_, o)| o.name.starts_with(key)).map(|(n, _)| Some(n)));
        if key == "help" {
            cands = vec![None];
        } else if let Some(n) = opts.iter().position(|o| o.name == key) {
            cands = vec![Some(n)];
        }
        let idx = match cands.as_slice() {
            [None] => {
                let _ = write!(out, "{help}");
                return Parsed::Exit(0);
            }
            [Some(n)] => *n,
            [] => return fail(&format!("unrecognized arguments: {a}")),
            _ => return fail(&format!("ambiguous option: {a}")),
        };
        let value = match inline {
            Some(v) => v,
            None => match args.get(i) {
                Some(v) if !v.starts_with('-') || v == "-" => {
                    i += 1;
                    v.clone()
                }
                _ => return fail(&format!("argument --{}: expected one argument", opts[idx].name)),
            },
        };
        vals[idx] = Some(value);
    }
    for (o, v) in opts.iter().zip(&vals) {
        if o.required && v.is_none() {
            return fail(&format!("the following arguments are required: --{}", o.name));
        }
    }
    Parsed::Values(vals)
}

/// `os.path.normpath` for relative or absolute paths.
fn normpath(p: &str) -> String {
    if p.is_empty() {
        return ".".into();
    }
    let rooted = p.starts_with('/');
    let mut parts: Vec<&str> = Vec::new();
    for c in p.split('/') {
        match c {
            "" | "." => {}
            ".." if parts.last().is_some_and(|l| *l != "..") => {
                parts.pop();
            }
            ".." if rooted => {}
            c => parts.push(c),
        }
    }
    let lead = if p.starts_with("//") && !p.starts_with("///") { "//" } else if rooted { "/" } else { "" };
    let s = format!("{lead}{}", parts.join("/"));
    if s.is_empty() { ".".into() } else { s }
}

fn report(r: Result<(), Error>) -> i32 {
    match r {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("Traceback (most recent call last):\nError: {e}");
            1
        }
    }
}

/// `mkicons [--out DIR]`; returns the exit status.
pub fn mkicons(args: &[String], out: &mut dyn Write) -> i32 {
    let usage = "usage: mkicons.py [-h] [--out OUT]";
    let help = format!(
        "{usage}\n\nDraws the screensaver mode's icons (controls bar) as PNGs in plugin/icons/.\n\noptions:\n  -h, --help  show this help message and exit\n  --out OUT\n"
    );
    let opts = [Opt { name: "out", required: false }];
    let v = match parse(usage, &help, &opts, args, out) {
        Parsed::Values(v) => v,
        Parsed::Exit(c) => return c,
    };
    let dir = v[0].clone().unwrap_or_else(|| {
        let base = root::project_root().unwrap_or_default();
        base.join("plugin").join("icons").to_string_lossy().into_owned()
    });
    report(run_mkicons(&dir, out))
}

fn run_mkicons(dir: &str, out: &mut dyn Write) -> Result<(), Error> {
    std::fs::create_dir_all(dir)?;
    let sizes = render::sizes();
    let table = crate::shapes::icons();
    for (name, shapes) in &table {
        for &size in &sizes {
            let bytes = png::encode(&render::render(shapes, size), size, 4);
            std::fs::write(Path::new(dir).join(format!("{name}-{size}.png")), bytes)?;
        }
    }
    let list: Vec<String> = sizes.iter().map(u32::to_string).collect();
    writeln!(out, "{} icons at sizes [{}] -> {}", table.len(), list.join(", "), normpath(dir))?;
    Ok(())
}

/// `mkmenuicon --engine DIR [--preview PNG]`; returns the exit status.
pub fn mkmenuicon(args: &[String], out: &mut dyn Write) -> i32 {
    let usage = "usage: mkmenuicon.py [-h] --engine ENGINE [--preview PREVIEW]";
    let help = format!(
        "{usage}\n\nDraws the main menu's Screensaver button icon (engine patch 0015) in\nOpenRCT2's palette.\n\noptions:\n  -h, --help         show this help message and exit\n  --engine ENGINE    the OpenRCT2 source tree to write into\n  --preview PREVIEW  also write a 4x PNG preview here\n"
    );
    let opts = [
        Opt { name: "engine", required: true },
        Opt { name: "preview", required: false },
    ];
    let v = match parse(usage, &help, &opts, args, out) {
        Parsed::Values(v) => v,
        Parsed::Exit(c) => return c,
    };
    let engine = v[0].clone().unwrap_or_default();
    report(run_mkmenuicon(&engine, v[1].as_deref(), out))
}

fn run_mkmenuicon(engine: &str, preview: Option<&str>, out: &mut dyn Write) -> Result<(), Error> {
    let pal = menu::palette(Path::new(engine))?;
    let spans = menu::trim(&menu::runs(&menu::draw(&menu::layers()), &pal)?)?;
    let target: PathBuf = Path::new(engine).join("src").join("openrct2-ui").join("screensaver").join("MenuIcon.h");
    std::fs::write(&target, menu::header(&spans)?)?;
    writeln!(out, "{} runs -> {}", spans.len(), target.display())?;
    if let Some(p) = preview {
        std::fs::write(p, menu::preview(&spans, &pal, 4)?)?;
        writeln!(out, "preview -> {p}")?;
    }
    Ok(())
}

