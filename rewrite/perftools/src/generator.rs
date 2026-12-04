//! The program that builds and installs sequences for the runs: the generator's command line.

use std::path::PathBuf;
use std::process::Command;

const DEFAULT_PROGRAM: &str = "livetasks-cli";

/// The generator program: `RCT_GENERATOR` when set, else this program when it is the joined `rct` (which runs
/// every tool), else `livetasks-cli` beside this executable.
pub fn generator_program() -> PathBuf {
    if let Some(program) = std::env::var_os("RCT_GENERATOR").filter(|v| !v.is_empty()) {
        return PathBuf::from(program);
    }
    let name = format!("{DEFAULT_PROGRAM}{}", std::env::consts::EXE_SUFFIX);
    match std::env::current_exe() {
        Ok(exe) if exe.file_stem().is_some_and(|stem| stem == "rct") => exe,
        Ok(exe) => exe.with_file_name(name),
        Err(_) => PathBuf::from(name),
    }
}

/// A command that runs the generator's `mksequence` tool; the caller adds its arguments.
pub fn mksequence() -> Command {
    let mut command = Command::new(generator_program());
    parkdata::process::no_window(&mut command);
    command.arg("mksequence");
    command
}
