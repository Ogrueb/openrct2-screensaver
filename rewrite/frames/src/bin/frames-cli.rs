#![forbid(unsafe_code)]
fn main() -> std::process::ExitCode {
    frames::entry::main_args(std::env::args().skip(1).collect())
}
