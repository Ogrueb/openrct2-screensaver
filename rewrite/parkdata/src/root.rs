use std::path::PathBuf;

const MARKER: &str = "tools/data/nedesigns.json";

/// The project's root folder: `RCT_SCREENSAVER_ROOT` when set, else the first folder from the running
/// executable's up that holds `tools/data/nedesigns.json`.
pub fn project_root() -> Option<PathBuf> {
    if let Some(root) = std::env::var_os("RCT_SCREENSAVER_ROOT").filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(root));
    }
    let exe = std::env::current_exe().ok()?;
    exe.ancestors().skip(1).find(|dir| dir.join(MARKER).is_file()).map(PathBuf::from)
}
