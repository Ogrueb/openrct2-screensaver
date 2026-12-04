//! Child processes as the tools start them.

use std::process::Command;

/// Windows' CREATE_NO_WINDOW: a console program started without a console window of its own.
pub const NO_WINDOW: u32 = 0x0800_0000;

/// `creationflags=CREATE_NO_WINDOW` on Windows (no console window flashes up); nothing elsewhere.
pub fn no_window(command: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(NO_WINDOW);
    }
    command
}
