//! The game's screen size, read from OpenRCT2's `config.ini`.

use std::collections::HashMap;
use std::fs;
use std::path::Path;

use pipeline::text::percent_g;

/// The `[general]` section of an ini file, read as Python's `configparser` reads it (strict, keys in lower case,
/// continuation lines, `;` and `#` comment lines), with `[DEFAULT]` behind it. `None` where the parser fails or
/// the section is missing.
fn general_section(text: &str) -> Option<HashMap<String, String>> {
    let mut sections: Vec<(String, HashMap<String, String>)> = Vec::new();
    let mut last_key: Option<String> = None;
    for raw in text.lines() {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            last_key = None;
            continue;
        }
        if trimmed.starts_with('#') || trimmed.starts_with(';') {
            continue;
        }
        let indented = raw.starts_with(char::is_whitespace);
        if indented && last_key.is_some() {
            let (_, options) = sections.last_mut()?;
            let value = options.get_mut(last_key.as_deref()?)?;
            value.push('\n');
            value.push_str(trimmed);
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix('[') {
            let name = rest.split_once(']')?.0.to_owned();
            if sections.iter().any(|(n, _)| *n == name) {
                return None;
            }
            sections.push((name, HashMap::new()));
            last_key = None;
            continue;
        }
        let (_, options) = sections.last_mut()?;
        let at = trimmed.find(['=', ':'])?;
        let key = trimmed[..at].trim().to_lowercase();
        if key.is_empty() || options.contains_key(&key) {
            return None;
        }
        options.insert(key.clone(), trimmed[at + 1..].trim().to_owned());
        last_key = Some(key);
    }
    let mut general = sections.iter().find(|(n, _)| n == "general").map(|(_, o)| o.clone())?;
    if let Some((_, defaults)) = sections.iter().find(|(n, _)| n == "DEFAULT") {
        for (k, v) in defaults {
            general.entry(k.clone()).or_insert_with(|| v.clone());
        }
    }
    Some(general)
}

fn whole(general: &HashMap<String, String>, key: &str) -> i64 {
    general
        .get(key)
        .and_then(|v| parkdata::pyval::to_int(&serde_json::Value::String(v.clone())).ok())
        .unwrap_or(0)
}

/// The game's screen size in viewport pixels and where it came from: the fullscreen size or the window size,
/// over the UI scale; `None` with the reason when the file gives none.
pub fn default_screen(user_dir: &Path) -> (Option<(i64, i64)>, String) {
    let Some(general) = fs::read(user_dir.join("config.ini")).ok().and_then(|b| String::from_utf8(b).ok()).and_then(|t| general_section(&t))
    else {
        return (None, "no config.ini".to_owned());
    };
    let mode = whole(&general, "fullscreen_mode");
    let picked = if mode == 1 && whole(&general, "fullscreen_width") > 0 {
        Some(((whole(&general, "fullscreen_width"), whole(&general, "fullscreen_height")), "fullscreen size"))
    } else if mode == 2 && cfg!(windows) {
        desktop_size().map(|size| (size, "desktop size (borderless fullscreen)"))
    } else if mode == 0 && whole(&general, "window_width") > 0 {
        Some(((whole(&general, "window_width"), whole(&general, "window_height")), "window size"))
    } else {
        None
    };
    let Some((size, source)) = picked.filter(|(s, _)| s.0.min(s.1) > 0) else {
        return (None, "config.ini gives no usable size".to_owned());
    };
    let scale = general
        .get("window_scale")
        .map_or(Some(1.0), |v| parkdata::pyval::parse_float_text(v))
        .unwrap_or(1.0);
    let scale = if scale == 0.0 { 1.0 } else { scale };
    let round = |n: i64| (n as f64 / scale).round_ties_even() as i64;
    (Some((round(size.0), round(size.1))), format!("OpenRCT2's {source}, UI scale {}", percent_g(scale)))
}

/// The primary display's size in physical pixels (what a DPI-aware GetSystemMetrics gives), read through
/// WMI as the crate allows no FFI: the current resolution of the first video controller reporting one.
fn desktop_size() -> Option<(i64, i64)> {
    let mut command = std::process::Command::new("powershell");
    parkdata::process::no_window(&mut command);
    let out = command
        .args(["-NoProfile", "-NonInteractive", "-Command",
            "Get-CimInstance Win32_VideoController | Where-Object CurrentHorizontalResolution | Select-Object -First 1 | ForEach-Object { \"$($_.CurrentHorizontalResolution) $($_.CurrentVerticalResolution)\" }"])
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let mut numbers = text.split_whitespace().filter_map(|n| n.parse::<i64>().ok());
    Some((numbers.next()?, numbers.next()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_window_size() {
        let general = general_section("[general]\nwindow_width = 1280\nWindow_Height: 720\n").unwrap();
        assert_eq!(whole(&general, "window_height"), 720);
        assert!(general_section("window_width = 1\n").is_none());
    }
}
