//! Converting an RCT1/RCT2 save to a `.park` by running OpenRCT2.

use std::fmt;
use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use regex::Regex;

const TIMEOUT: Duration = Duration::from_secs(900);

/// Why a conversion gave no park.
#[derive(Debug)]
pub struct ConvertError(pub String);

impl fmt::Display for ConvertError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl From<std::io::Error> for ConvertError {
    fn from(e: std::io::Error) -> Self {
        let text = match e.raw_os_error() {
            Some(code) => {
                let full = e.to_string();
                let msg = full.split(" (os error").next().unwrap_or("");
                format!("[Errno {code}] {msg}")
            }
            None => e.to_string(),
        };
        ConvertError(text)
    }
}

fn pattern(text: &str) -> Regex {
    Regex::new(text).unwrap_or_else(|_| unreachable!("fixed pattern {text}"))
}

/// `str.splitlines()` for text with the C0 controls already removed.
fn split_lines(text: &str) -> Vec<&str> {
    let mut lines: Vec<&str> = text.split(['\n', '\u{85}', '\u{2028}', '\u{2029}']).collect();
    if lines.last() == Some(&"") {
        lines.pop();
    }
    lines
}

fn spawn_reader<R: Read + Send + 'static>(mut source: R) -> std::thread::JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = source.read_to_end(&mut buf);
        buf
    })
}

fn temp_folder() -> std::io::Result<std::path::PathBuf> {
    let base = std::env::temp_dir();
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    for n in 0..1000u32 {
        let dir = base.join(format!("rct-import-{}-{stamp}-{n}", std::process::id()));
        match std::fs::create_dir(&dir) {
            Ok(()) => return Ok(dir),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::new(std::io::ErrorKind::AlreadyExists, "no free temporary folder"))
}

/// The `.park` bytes `openrct2 convert` makes of a legacy save (OpenRCT2 runs with its own user folder:
/// its convert command takes no options).
pub fn convert(openrct2: &str, save: &[u8], extension: &str) -> Result<Vec<u8>, ConvertError> {
    let tmp = temp_folder()?;
    let result = run_in(openrct2, save, extension, &tmp);
    let _ = std::fs::remove_dir_all(&tmp);
    result
}

fn run_in(openrct2: &str, save: &[u8], extension: &str, tmp: &Path) -> Result<Vec<u8>, ConvertError> {
    let src = tmp.join(format!("in{}", extension.to_lowercase()));
    let out = tmp.join("out.park");
    std::fs::write(&src, save)?;
    let mut child = parkdata::process::no_window(&mut Command::new(openrct2))
        .arg("convert")
        .arg(&src)
        .arg(&out)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let stdout = child.stdout.take().map(spawn_reader);
    let stderr = child.stderr.take().map(spawn_reader);
    let started = Instant::now();
    let status = loop {
        if let Some(s) = child.try_wait()? {
            break s;
        }
        if started.elapsed() > TIMEOUT {
            let _ = child.kill();
            let _ = child.wait();
            return Err(ConvertError(format!("Command '['{openrct2}', 'convert']' timed out after 900 seconds")));
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    let mut text = String::new();
    for handle in [stdout, stderr].into_iter().flatten() {
        text.push_str(&String::from_utf8_lossy(&handle.join().unwrap_or_default()));
    }
    if status.success() && out.exists() {
        return Ok(std::fs::read(&out)?);
    }
    let code = exit_code(&status);
    let clean = pattern(r"\x1b\[[0-9;]*[A-Za-z]|[\x00-\x08\x0b-\x1f\x7f]").replace_all(&text, "").into_owned();
    let stripped = parkdata::pytext::strip(&clean);
    let log = split_lines(stripped);
    let joined = log.join("\n");
    let missing: Vec<String> = pattern(r"\[([^\]]{1,8})\]\s*Object not found")
        .captures_iter(&joined)
        .map(|c| parkdata::pytext::strip(&c[1]).to_owned())
        .collect();
    if !missing.is_empty() {
        let mut unique: Vec<&str> = Vec::new();
        for m in &missing {
            if !unique.contains(&m.as_str()) {
                unique.push(m);
            }
        }
        return Err(ConvertError(format!(
            "openrct2 convert failed: {} objects missing (install them first): {}",
            missing.len(),
            unique.join(", ")
        )));
    }
    let tail: Vec<&str> = log[log.len().saturating_sub(3)..].to_vec();
    let tail = if tail.is_empty() { "no output".to_owned() } else { tail.join(" / ") };
    Err(ConvertError(format!("openrct2 convert failed (exit {code}): {tail}")))
}

#[cfg(unix)]
fn exit_code(status: &std::process::ExitStatus) -> i32 {
    use std::os::unix::process::ExitStatusExt;
    status.code().unwrap_or_else(|| -status.signal().unwrap_or(0))
}

#[cfg(not(unix))]
fn exit_code(status: &std::process::ExitStatus) -> i32 {
    status.code().unwrap_or(-1)
}
