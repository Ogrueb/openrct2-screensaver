use std::path::PathBuf;

/// The project root: `RCT_SCREENSAVER_ROOT`, else the first folder above the running executable that holds
/// `tools/data/nedesigns.json`.
pub fn project_root() -> Option<PathBuf> {
    if let Some(v) = std::env::var_os("RCT_SCREENSAVER_ROOT") {
        return Some(PathBuf::from(v));
    }
    let exe = std::env::current_exe().ok()?;
    let mut dir = exe.parent();
    while let Some(d) = dir {
        if d.join("tools/data/nedesigns.json").is_file() {
            return Some(d.to_path_buf());
        }
        dir = d.parent();
    }
    None
}
