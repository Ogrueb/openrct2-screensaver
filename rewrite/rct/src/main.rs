#![forbid(unsafe_code)]
//! `rct <tool> <args...>`: every tool of the screensaver's generator in one program. A tool takes the
//! arguments and prints what tools/<tool>.py does.
use std::process::ExitCode;

const TOOLS: &[&str] = &[
    "bakelive", "bundle", "cameralog", "districts", "drawviews", "importparks", "mkframe", "mkicons", "mkmenuicon",
    "mksequence", "nedesigns", "parkinfo", "perfreport", "perfrun", "renderviews", "ridesurvey", "tomlwrite", "unzstd", "viewstability",
];

fn unzstd(args: &[String]) -> ExitCode {
    let [src, dst] = args else {
        eprintln!("usage: rct unzstd <in.zst> <out>");
        return ExitCode::from(2);
    };
    let result = std::fs::read(src)
        .map_err(|e| e.to_string())
        .and_then(|raw| parkread::zstd::decompress(&raw).map_err(|e| format!("{e:?}")))
        .and_then(|data| std::fs::write(dst, data).map_err(|e| e.to_string()));
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("unzstd: {e}");
            ExitCode::from(1)
        }
    }
}

fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let tool = argv.first().map(String::as_str).unwrap_or("");
    match tool {
        "tomlwrite" | "cameralog" => textkit::entry::main_args(argv),
        "nedesigns" | "parkinfo" => parkdata::entry::main_args(argv),
        "mkicons" | "mkmenuicon" => icons::entry::main_args(argv),
        "mkframe" => frames::entry::main_args(argv),
        "districts" => viewgen::entry::main_args(argv),
        "ridesurvey" | "viewstability" => pipeline::entry::main_args(argv),
        "mksequence" | "bakelive" => livetasks::entry::main_args(argv),
        "importparks" | "bundle" => imports::entry::main_args(argv),
        "renderviews" | "drawviews" => renders::entry::main_args(argv),
        "perfreport" | "perfrun" => perftools::entry::main_args(argv),
        "unzstd" => unzstd(&argv[1..]),
        _ => {
            eprintln!("usage: rct <tool> <args...>\ntools: {}", TOOLS.join(", "));
            ExitCode::from(2)
        }
    }
}
