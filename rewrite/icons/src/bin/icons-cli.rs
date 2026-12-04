#![forbid(unsafe_code)]
use std::io::Write;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut stdout = std::io::stdout().lock();
    let code = match args.first().map(String::as_str) {
        Some("mkicons") => icons::cli::mkicons(&args[1..], &mut stdout),
        Some("mkmenuicon") => icons::cli::mkmenuicon(&args[1..], &mut stdout),
        _ => {
            eprintln!("usage: icons-cli <mkicons|mkmenuicon> [args...]");
            2
        }
    };
    let _ = stdout.flush();
    std::process::exit(code);
}
