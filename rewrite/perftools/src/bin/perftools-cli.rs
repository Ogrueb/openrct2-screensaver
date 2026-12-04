//! `perftools-cli <tool> <args...>`: the command lines of `perfreport.py` and `perfrun.py`.
#![forbid(unsafe_code)]

fn main() -> std::process::ExitCode {
    perftools::entry::main_args(std::env::args().skip(1).collect())
}
