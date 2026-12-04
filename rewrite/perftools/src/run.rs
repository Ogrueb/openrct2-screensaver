//! `perfrun run`: builds the playlists once, then runs every cell of the suite in its own sandbox and reports.

use std::collections::{BTreeSet, HashMap};
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use indexmap::IndexMap;
use livetasks::clock;
use parkdata::pyjson;
use parkdata::pytext;
use pipeline::text::quoted;
use serde::Serialize;
use serde_json::{json, Map, Value};
use sha1::{Digest, Sha1};

use crate::error::{Error, Result};
use crate::generator;
use crate::report_cli;
use crate::sandbox::{make_sandbox, remove_tree};
use crate::stats::rnd;
use crate::suite::{load_suite, cell_order, Cell, Num};

/// Loading the first park, before the run's clock matters.
const STARTUP_GRACE: Duration = Duration::from_secs(120);
/// After a normal close, before the process is ended.
const CLOSE_GRACE: Duration = Duration::from_secs(30);
/// After a new crash dump, before the crash dialog is closed.
const CRASH_DIALOG: Duration = Duration::from_secs(10);

#[derive(Debug, Default, Clone)]
pub struct RunOptions {
    pub suite: String,
    pub exe: Option<String>,
    pub engines: Vec<String>,
    pub out: String,
    pub user_dir: Option<String>,
    pub only: Vec<String>,
    pub seconds: Option<i64>,
    pub repeats: Option<i64>,
    pub baseline: Option<String>,
    pub keep_sandboxes: bool,
    pub dry_run: bool,
}

/// How one game process ended.
#[derive(Debug, Clone, Serialize)]
pub struct RunInfo {
    pub command: Vec<String>,
    pub started: String,
    pub exit: i64,
    pub seconds: f64,
    pub closed: Option<String>,
    pub crash: Vec<String>,
    pub crashed: bool,
}

fn iso_now() -> String {
    let (y, mo, d, h, mi, s) = clock::civil(clock::now_secs());
    format!("{y:04}-{mo:02}-{d:02}T{h:02}:{mi:02}:{s:02}")
}

/// A value with its object keys in order, as `json.dumps(sort_keys=True)` writes them.
fn sorted_keys(v: &Value) -> Value {
    match v {
        Value::Object(m) => {
            let mut keys: Vec<&String> = m.keys().collect();
            keys.sort();
            Value::Object(keys.into_iter().map(|k| (k.clone(), sorted_keys(&m[k]))).collect())
        }
        Value::Array(a) => Value::Array(a.iter().map(sorted_keys).collect()),
        other => other.clone(),
    }
}

/// The playlist of a cell and the key naming its build folder: a hash of the playlist and build options.
pub fn build_key(cell: &Cell, suite_dir: &str) -> (Option<String>, String) {
    let playlist = cell.playlist.as_deref().filter(|p| !p.is_empty()).map(|p| pytext::normpath(&pytext::join(suite_dir, p)));
    let blob = pyjson::dumps(&sorted_keys(&json!({"playlist": playlist, "build": cell.build})));
    let digest = Sha1::digest(blob.as_bytes());
    let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    (playlist, hex[..8].to_owned())
}

/// Builds the playlist once with these options; returns the build's result file.
pub fn build_playlist(playlist: &str, build: &Map<String, Value>, out_dir: &Path) -> Result<PathBuf> {
    fs::create_dir_all(out_dir)?;
    let mut command = generator::mksequence();
    command.arg(playlist).arg("-o").arg(out_dir).arg("--ignore-edits");
    if let Some(layout) = build.get("layout").filter(|l| parkdata::pyval::truthy(l)) {
        command.arg("--layout").arg(pipeline::text::python_str(layout)); // "stock": the title player alone, no plugin playback
    }
    if let Some(Value::Object(set)) = build.get("set") {
        let mut keys: Vec<&String> = set.keys().collect();
        keys.sort();
        for key in keys {
            command.arg("--set").arg(format!("{key}={}", pyjson::dumps(&set[key])));
        }
    }
    let log = File::create(out_dir.join("mksequence.log"))?;
    command.stdout(Stdio::from(log.try_clone()?)).stderr(Stdio::from(log));
    let status = command.status()?;
    if !status.success() {
        return Err(Error::value(format!("the build of {playlist} failed ({status})")));
    }
    let mut results: Vec<PathBuf> = fs::read_dir(out_dir)?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().ends_with(".result.json")))
        .collect();
    results.sort();
    match results.as_slice() {
        [one] => Ok(one.clone()),
        other => Err(Error::value(format!("expected one build result in {}, found {}", out_dir.display(), other.len()))),
    }
}

fn crash_files(sandbox: &Path) -> BTreeSet<String> {
    match fs::read_dir(sandbox.join("crash")) {
        Ok(read) => read.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect(),
        Err(_) => BTreeSet::new(),
    }
}

fn close_process(child: &mut Child, force: bool) {
    if matches!(child.try_wait(), Ok(Some(_))) {
        return;
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let mut command = Command::new("taskkill");
        command.arg("/PID").arg(child.id().to_string());
        if force {
            command.args(["/F", "/T"]);
        }
        let _ = command.creation_flags(crate::NO_WINDOW).output();
    }
    #[cfg(not(windows))]
    if force {
        let _ = child.kill();
    } else {
        let _ = Command::new("kill").arg("-TERM").arg(child.id().to_string()).output();
    }
}

fn exit_code(status: std::process::ExitStatus) -> i64 {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(signal) = status.signal() {
            return -i64::from(signal); // Python's returncode for a process ended by a signal
        }
    }
    i64::from(status.code().unwrap_or(-1))
}

/// Runs the game for one cell and watches it: a stuck run is closed, a crash is recorded.
pub fn run_cell(exe: &str, cell: &Cell, sandbox: &Path, cell_dir: &Path, seconds: Num) -> Result<RunInfo> {
    let perf_log = cell_dir.join("perf.log");
    let mut command: Vec<String> = vec![
        exe.to_owned(),
        "--user-data-path".into(),
        pytext::path_text(sandbox),
        "--screensaver".into(),
        "--perf-log".into(),
        pytext::path_text(&perf_log),
        "--perf-quit-after".into(),
        seconds.trunc().to_string(),
    ];
    command.extend(cell.flags.iter().cloned());
    let started = iso_now();
    let before = crash_files(sandbox);
    let out = File::create(cell_dir.join("stdout.log"))?;
    let err = File::create(cell_dir.join("stderr.log"))?;
    let begin = Instant::now();
    let mut process = Command::new(exe);
    process.args(&command[1..]).stdout(out).stderr(err);
    if let Some(dir) = Path::new(exe).parent().filter(|d| !d.as_os_str().is_empty()) {
        process.current_dir(dir);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        process.creation_flags(crate::NO_WINDOW);
    }
    let mut child = process.spawn()?;
    let deadline = begin + seconds_duration(seconds.as_f64()) + STARTUP_GRACE;
    let mut closed: Option<&str> = None;
    let mut crash_seen: Option<Instant> = None;
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        std::thread::sleep(Duration::from_secs(1));
        let now = Instant::now();
        if crash_seen.is_none() && !crash_files(sandbox).difference(&before).next().is_none() {
            crash_seen = Some(now);
        }
        if crash_seen.is_some_and(|seen| now - seen > CRASH_DIALOG) {
            close_process(&mut child, true);
            closed = Some("crash dialog");
        } else if now > deadline && closed.is_none() {
            close_process(&mut child, false);
            closed = Some("timeout");
        } else if closed == Some("timeout") && now > deadline + CLOSE_GRACE {
            close_process(&mut child, true);
            closed = Some("forced");
        }
    };
    let exit = exit_code(status);
    let elapsed = rnd(begin.elapsed().as_secs_f64(), 1);
    let crash: Vec<String> = crash_files(sandbox).difference(&before).cloned().collect();
    let crashed = !crash.is_empty() || closed == Some("crash dialog") || (exit != 0 && closed.is_none());
    Ok(RunInfo { command, started, exit, seconds: elapsed, closed: closed.map(str::to_owned), crash, crashed })
}

/// A length of time from a number of seconds from the suite; a negative or absurd one is no time or a year.
fn seconds_duration(seconds: f64) -> Duration {
    Duration::try_from_secs_f64(seconds.max(0.0)).unwrap_or(Duration::from_secs(365 * 86_400))
}

fn hostname() -> String {
    fs::read_to_string("/proc/sys/kernel/hostname")
        .map(|h| h.trim().to_owned())
        .ok()
        .or_else(|| std::env::var("HOSTNAME").ok())
        .or_else(|| std::env::var("COMPUTERNAME").ok())
        .unwrap_or_default()
}

fn command_text(program: &str, args: &[&str]) -> Option<String> {
    let output = Command::new(program).args(args).output().ok()?;
    Some(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

fn platform_text() -> String {
    let arch = std::env::consts::ARCH;
    if cfg!(target_os = "linux") {
        let release = fs::read_to_string("/proc/sys/kernel/osrelease").map(|r| r.trim().to_owned()).unwrap_or_default();
        let libc = command_text("getconf", &["GNU_LIBC_VERSION"])
            .and_then(|t| t.strip_prefix("glibc ").map(str::to_owned))
            .map_or(String::new(), |v| format!("-with-glibc{v}"));
        format!("Linux-{release}-{arch}{libc}")
    } else {
        format!("{}-{arch}", std::env::consts::OS)
    }
}

/// The interpreter's version, for the run's record: the run is made by a Rust tool, but the generator the
/// facts are compared with ran under it.
fn python_version() -> String {
    command_text("python3", &["--version"]).and_then(|t| t.strip_prefix("Python ").map(str::to_owned)).unwrap_or_else(|| "none".to_owned())
}

/// Facts about the machine and the builds, kept with the run.
pub fn machine_info(exes: &IndexMap<String, String>) -> Map<String, Value> {
    let mut info = Map::new();
    info.insert("platform".into(), Value::String(platform_text()));
    info.insert("processor".into(), Value::String(std::env::consts::ARCH.to_owned()));
    info.insert("python".into(), Value::String(python_version()));
    info.insert("machine".into(), Value::String(hostname()));
    let repo = repo_root();
    if let Ok(output) = Command::new("git").args(["rev-parse", "--short", "HEAD"]).current_dir(&repo).output() {
        info.insert("commit".into(), Value::String(String::from_utf8_lossy(&output.stdout).trim().to_owned()));
    }
    for (name, exe) in exes {
        if Path::new(exe).exists() {
            if let Ok(bytes) = fs::read(exe) {
                let digest = Sha1::digest(&bytes);
                let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
                info.insert(format!("engine {name}"), Value::String(format!("{exe} (sha1 {})", &hex[..12])));
            }
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let ps = |script: &str| -> String {
            Command::new("powershell")
                .args(["-NoProfile", "-Command", script])
                .creation_flags(crate::NO_WINDOW)
                .output()
                .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
                .unwrap_or_default()
        };
        info.insert(
            "gpu".into(),
            Value::String(ps("(Get-CimInstance Win32_VideoController | ForEach-Object { $_.Name + ' ' + $_.DriverVersion }) -join '; '")),
        );
        info.insert("power plan".into(), Value::String(ps("powercfg /getactivescheme")));
        info.insert(
            "busy processes".into(),
            Value::String(ps(
                "Get-Process | Where-Object { $_.CPU -gt 600 } | Sort-Object CPU -Descending | Select-Object -First 8 | ForEach-Object { $_.ProcessName } | Out-String",
            )),
        );
    }
    info
}

/// The project's root folder, where `perf/` and `build/` live.
pub fn repo_root() -> PathBuf {
    parkdata::root::project_root().unwrap_or_else(|| PathBuf::from("."))
}

fn say(out: &mut dyn Write, text: &str) {
    let _ = writeln!(out, "{text}");
    let _ = out.flush();
}

fn path_arg(path: &Path) -> String {
    pytext::path_text(path)
}

/// Runs every cell of the suite (repeats interleaved), then writes `report.md` and `report.json` in the run
/// folder. The status is the report's.
pub fn run(opts: &RunOptions, out: &mut dyn Write, err: &mut dyn Write) -> Result<i32> {
    let suite = load_suite(Path::new(&opts.suite))?;
    let suite_dir = suite
        .path
        .rsplit_once('/')
        .map_or(String::new(), |(dir, _)| if dir.is_empty() { "/".to_owned() } else { dir.to_owned() });
    let mut exes: IndexMap<String, String> = IndexMap::new();
    if let Some(exe) = &opts.exe {
        exes.insert("default".into(), pytext::abspath(exe));
    }
    for item in &opts.engines {
        let (name, path) = item.split_once('=').unwrap_or((item, ""));
        exes.insert(name.to_owned(), pytext::abspath(path));
    }
    let mut cells: Vec<Cell> = Vec::new();
    for cell in &suite.cells {
        let name = cell.name()?;
        if opts.only.is_empty() || opts.only.iter().any(|o| o == name) {
            cells.push(cell.clone());
        }
    }
    for cell in &mut cells {
        if cell.playlist.as_deref().is_none_or(str::is_empty) {
            cell.playlist = suite.playlist().map(str::to_owned);
        }
        if !exes.contains_key(&cell.engine) && !opts.dry_run {
            let name = cell.name()?;
            return Err(Error::value(format!(
                "cell {name} needs engine {}: pass --exe or --engine {}=PATH",
                quoted(&cell.engine),
                cell.engine
            )));
        }
    }
    let seconds = match opts.seconds.filter(|s| *s != 0) {
        Some(s) => Num::Int(s),
        None => suite.seconds()?,
    };
    let repeats = match opts.repeats.filter(|r| *r != 0) {
        Some(r) => r,
        None => suite.repeats()?,
    };
    let stamp = clock::file_stamp(clock::now_secs());
    let suite_name = pipeline::text::python_str(suite.name());
    let out_root = pytext::abspath(&opts.out);
    let run_dir = PathBuf::from(pytext::abspath(&pytext::join(&out_root, &format!("{suite_name}-{stamp}"))));
    if run_dir.exists() {
        return Err(Error::value(format!("[Errno 17] File exists: '{}'", run_dir.display())));
    }
    fs::create_dir_all(&run_dir)?;
    livetasks::fsutil::copy2(Path::new(&suite.path), &run_dir.join("suite.toml"))?;
    let user_dir = match &opts.user_dir {
        Some(d) if !d.is_empty() => PathBuf::from(d),
        _ => parkdata::userdata::openrct2_dir(),
    };
    let mut meta = Map::new();
    meta.insert("suite".into(), suite.name().clone());
    meta.insert("seconds".into(), num_value(seconds));
    meta.insert("repeats".into(), Value::from(repeats));
    meta.extend(machine_info(&exes));
    fs::write(run_dir.join("run.json"), pyjson::dumps_indent(&Value::Object(meta), 1))?;

    // One build per playlist and build options.
    let mut builds: HashMap<String, Option<PathBuf>> = HashMap::new();
    let mut results: Vec<Option<PathBuf>> = Vec::new();
    for cell in &cells {
        let (playlist, key) = build_key(cell, &suite_dir);
        if let Some(playlist) = &playlist {
            if !builds.contains_key(&key) {
                say(out, &format!("building {} ({key})", pytext::basename(playlist)));
                let built = if opts.dry_run { None } else { Some(build_playlist(playlist, &cell.build, &run_dir.join("build").join(&key))?) };
                builds.insert(key.clone(), built);
            }
        }
        results.push(builds.get(&key).cloned().flatten());
    }

    let indexed: Vec<usize> = (0..cells.len()).collect();
    let order = cell_order(&indexed, repeats);
    let cooldown = suite.cooldown()?;
    let total = order.len() as f64 * (seconds.as_f64() + 30.0 + cooldown.as_f64());
    say(out, &format!("{} runs of {} s: about {} min", order.len(), seconds.trunc(), (total / 60.0).round_ties_even() as i64));
    for (i, (index, repeat)) in order.iter().enumerate() {
        let cell = &cells[*index];
        let name = cell.name()?;
        let cell_dir = run_dir.join("cells").join(format!("{name}-r{repeat}"));
        fs::create_dir_all(&cell_dir)?;
        let sandbox = make_sandbox(cell, &cell_dir, &user_dir, results[*index].as_deref(), opts.dry_run)?;
        let exe = exes.get(&cell.engine).cloned().unwrap_or_else(|| "openrct2".to_owned());
        let mut record = Map::new();
        record.insert("cell".into(), Value::String(name.to_owned()));
        record.insert("repeat".into(), Value::from(*repeat));
        record.insert("suite".into(), suite.name().clone());
        record.insert("engine".into(), Value::String(cell.engine.clone()));
        record.insert("config".into(), cell.config_value());
        record.insert("settings".into(), Value::Object(cell.settings.clone()));
        record.insert("build".into(), Value::Object(cell.build.clone()));
        record.insert("flags".into(), json!(cell.flags));
        say(out, &format!("[{}/{}] {name} r{repeat}", i + 1, order.len()));
        let mut crashed = false;
        if opts.dry_run {
            let mut command = vec![
                exe.clone(),
                "--user-data-path".into(),
                path_arg(&sandbox),
                "--screensaver".into(),
                "--perf-log".into(),
                path_arg(&cell_dir.join("perf.log")),
                "--perf-quit-after".into(),
                seconds.text(),
            ];
            command.extend(cell.flags.iter().cloned());
            say(out, &format!("  {}", command.join(" ")));
            record.insert("command".into(), json!(command));
        } else {
            let info = run_cell(&exe, cell, &sandbox, &cell_dir, seconds)?;
            if let Value::Object(fields) = serde_json::to_value(&info)? {
                record.extend(fields);
            }
            crashed = info.crashed;
            say(
                out,
                &format!("  exit {} after {} s{}", info.exit, parkdata::pyjson::float_repr(info.seconds), if info.crashed { "  CRASHED" } else { "" }),
            );
        }
        fs::write(cell_dir.join("cell.json"), pyjson::dumps_indent(&Value::Object(record), 1))?;
        if !opts.keep_sandboxes && !opts.dry_run && !crashed {
            remove_tree(&sandbox)?;
        }
        if !opts.dry_run && i + 1 < order.len() {
            std::thread::sleep(seconds_duration(cooldown.as_f64()));
        }
    }

    if opts.dry_run {
        say(out, &format!("dry run: sandboxes in {}", run_dir.display()));
        return Ok(0);
    }
    let mut report_args = vec![path_arg(&run_dir), "--warmup".into(), suite.warmup()?.text(), "--quiet".into()];
    if let Some(pairs) = suite.pairs() {
        report_args.extend(["--pairs".into(), pyjson::dumps(pairs)]);
    }
    let baseline = match &opts.baseline {
        Some(b) if !b.is_empty() => PathBuf::from(b),
        _ => repo_root().join("perf").join("baselines").join(format!("{suite_name}.json")),
    };
    if baseline.exists() {
        report_args.extend(["--compare".into(), path_arg(&baseline)]);
    }
    let code = report_cli::main(&report_args, out, err)?;
    say(out, &format!("report: {}", run_dir.join("report.md").display()));
    Ok(code)
}

fn num_value(n: Num) -> Value {
    match n {
        Num::Int(i) => Value::from(i),
        Num::Float(f) => parkdata::pyval::float_value(f),
    }
}
