//! The live log: viewer messages and the host's and renderer's output lines, kept in memory. The viewer's own also go
//! to `viewer.log`; the host's lines are in its own file.

use std::collections::VecDeque;
use std::io::Write;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

/// Lines kept; the oldest go first.
const KEEP: usize = 5000;

struct Buf {
    t0: Instant,
    lines: VecDeque<String>,
}

static BUF: OnceLock<Mutex<Buf>> = OnceLock::new();
static VERSION: AtomicU64 = AtomicU64::new(0);

fn buf() -> &'static Mutex<Buf> {
    BUF.get_or_init(|| Mutex::new(Buf { t0: Instant::now(), lines: VecDeque::new() }))
}

static ERROR: AtomicBool = AtomicBool::new(false);

/// Something went wrong in this run: its log files are kept.
pub fn mark_error() {
    ERROR.store(true, Ordering::Release);
}

pub fn had_error() -> bool {
    ERROR.load(Ordering::Acquire)
}

/// Wall clock in microseconds since 1970, the clock of `Drawn::draw_wall_us`.
pub fn wall_us() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_micros() as u64).unwrap_or(0)
}

/// A message of the viewer: a line in the log and in `viewer.log`, there with the clock of the host's file.
pub fn log(text: &str) {
    push(text);
    // The unit tests keep out of the user's folder.
    if cfg!(test) {
        return;
    }
    let dir = &crate::opts().log_dir;
    let _ = std::fs::create_dir_all(dir);
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("viewer.log")) {
        let _ = writeln!(f, "{:.3} {text}", wall_us() as f64 / 1e6);
    }
}

/// Appends one line, stamped with seconds since the viewer started.
pub fn push(text: &str) {
    let mut b = buf().lock().unwrap_or_else(|e| e.into_inner());
    let t = b.t0.elapsed().as_secs_f64();
    for l in text.lines() {
        b.lines.push_back(format!("{t:9.3}  {l}"));
    }
    while b.lines.len() > KEEP {
        b.lines.pop_front();
    }
    VERSION.fetch_add(1, Ordering::Release);
}

/// Changes whenever a line is added.
pub fn version() -> u64 {
    VERSION.load(Ordering::Acquire)
}

/// The newest `n` lines, joined.
pub fn tail(n: usize) -> String {
    let b = buf().lock().unwrap_or_else(|e| e.into_inner());
    let skip = b.lines.len().saturating_sub(n);
    b.lines.iter().skip(skip).map(String::as_str).collect::<Vec<_>>().join("\n")
}

/// Every kept line, joined.
pub fn all() -> String {
    tail(KEEP)
}
