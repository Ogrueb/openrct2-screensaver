#![forbid(unsafe_code)]
fn main() -> std::process::ExitCode {
    parkdata::entry::main_args(std::env::args().skip(1).collect())
}
