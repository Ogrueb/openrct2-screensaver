//! Renders each park from each angle once, cached by the park's contents and the render plan.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use sha1::{Digest, Sha1};

use crate::contact::hex;
use crate::plan::{render_plan, Plan};
use crate::state::DrawPark;

pub struct Renders {
    openrct2: String,
    parks: Vec<DrawPark>,
    seq_dir: PathBuf,
    dir: PathBuf,
    locks: Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>,
    stopping: AtomicBool,
    running: Mutex<usize>,
    idle: Condvar,
}

/// The last `n` characters of a text.
fn tail(text: &str, n: usize) -> String {
    let count = text.chars().count();
    text.chars().skip(count.saturating_sub(n)).collect()
}

impl Renders {
    pub fn new(openrct2: &str, parks: Vec<DrawPark>, seq_dir: &Path, dir: &Path) -> std::io::Result<Renders> {
        fs::create_dir_all(dir)?;
        Ok(Renders { openrct2: openrct2.to_owned(), parks, seq_dir: seq_dir.to_path_buf(), dir: dir.to_path_buf(), locks: Mutex::new(HashMap::new()),
            stopping: AtomicBool::new(false),
            running: Mutex::new(0),
            idle: Condvar::new(),
        })
    }

    pub fn count(&self) -> usize {
        self.parks.len()
    }

    fn plan(&self, i: usize, rotation: i64) -> Option<(Plan, PathBuf)> {
        let park = self.parks.get(i)?;
        let plan = render_plan(park.content_box.as_ref()?, rotation);
        let mut hasher = Sha1::new();
        hasher.update(&park.data);
        hasher.update(plan.sorted_text().as_bytes());
        let ident = hex(&hasher.finalize());
        Some((plan, self.dir.join(format!("{}-r{}.png", &ident[..16], rotation))))
    }

    /// The render's plan and file, rendering it first if needed; the plan's `error` is set when the game failed.
    pub fn get(&self, i: usize, rotation: i64) -> Option<(Plan, Option<PathBuf>)> {
        let (plan, path) = self.plan(i, rotation)?;
        let lock = {
            let mut locks = self.locks.lock().unwrap_or_else(|e| e.into_inner());
            Arc::clone(locks.entry(path.clone()).or_default())
        };
        let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        if !path.exists() {
            let park = self.seq_dir.join(&self.parks[i].file_name);
            let temporary = PathBuf::from(format!("{}.tmp.png", path.display()));
            if self.stopping.load(Ordering::SeqCst) {
                return Some((Plan { error: Some("screenshot failed".to_owned()), ..plan }, None));
            }
            *self.running.lock().unwrap_or_else(|e| e.into_inner()) += 1;
            let result = parkdata::process::no_window(&mut Command::new(&self.openrct2))
                .arg("screenshot")
                .arg(&park)
                .arg(&temporary)
                .args([plan.width, plan.height, plan.x, plan.y, plan.z, plan.zoom, rotation].map(|n| n.to_string()))
                .output();
            {
                let mut running = self.running.lock().unwrap_or_else(|e| e.into_inner());
                *running -= 1;
                self.idle.notify_all();
            }
            // a render finished after the stop is left as its temporary file, as an interrupted run leaves it
            if self.stopping.load(Ordering::SeqCst) {
                return Some((Plan { error: Some("screenshot failed".to_owned()), ..plan }, None));
            }
            let failure = match result {
                Ok(done) if done.status.success() && temporary.exists() => None,
                Ok(done) => {
                    let said = format!("{}{}", String::from_utf8_lossy(&done.stdout), String::from_utf8_lossy(&done.stderr));
                    let said = tail(said.trim(), 500);
                    Some(if said.is_empty() { "screenshot failed".to_owned() } else { said })
                }
                Err(e) => Some(e.to_string()),
            };
            if let Some(error) = failure {
                return Some((Plan { error: Some(error), ..plan }, None));
            }
            if fs::rename(&temporary, &path).is_err() {
                return Some((Plan { error: Some("screenshot failed".to_owned()), ..plan }, None));
            }
        }
        Some((plan, Some(path)))
    }

    /// Stops starting renders and waits (a few seconds at most) for the one under way to finish writing.
    pub fn stop(&self) {
        self.stopping.store(true, Ordering::SeqCst);
        let mut running = self.running.lock().unwrap_or_else(|e| e.into_inner());
        let mut waited = 0;
        while *running > 0 && waited < 50 {
            running = self.idle.wait_timeout(running, Duration::from_millis(100)).unwrap_or_else(|e| e.into_inner()).0;
            waited += 1;
        }
    }

    /// Renders every park in the background, from the first.
    pub fn warm(self: &Arc<Self>) {
        let renders = Arc::clone(self);
        std::thread::spawn(move || {
            for i in 0..renders.count() {
                for rotation in 0..4 {
                    renders.get(i, rotation);
                }
            }
        });
    }
}
