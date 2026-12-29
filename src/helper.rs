//! Runs a short helper program and collects its output, but never waits for it without end.

use std::io::{self, Read};
use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

/// The package's environment script.
pub const ENV_LIMIT: Duration = Duration::from_secs(60);
/// The host's renderer list, which loads OpenUSD and its plugins.
pub const LIST_LIMIT: Duration = Duration::from_secs(300);
/// The Python helper, which opens the whole stage.
pub const STAGE_LIMIT: Duration = Duration::from_secs(300);
/// PrismRT's command line, until it has written a converted material.
pub const CONVERT_LIMIT: Duration = Duration::from_secs(120);
/// The package's script for the application menu, which has the desktop read its folders again.
pub const MENU_LIMIT: Duration = Duration::from_secs(60);
/// A small program of the system that names it or its processor.
#[cfg(any(windows, target_os = "macos"))]
pub const SYSTEM_LIMIT: Duration = Duration::from_secs(20);
/// How long the output may stay open after the program itself has ended.
const DRAIN: Duration = Duration::from_secs(5);
/// How much of an output is kept: a file from anywhere can make a program print without end.
const KEPT: u64 = 64 << 20;

/// A command that runs in the program's own folder. The viewer's working folder may be a scene's, and Windows
/// and Python load libraries and modules from the working folder.
pub fn command(exe: &Path) -> Command {
    let mut c = Command::new(exe);
    if let Some(dir) = exe.parent().filter(|d| !d.as_os_str().is_empty()) {
        c.current_dir(dir);
    }
    // Windows would open a console window for a console program of a windowed one.
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(
        &mut c,
        windows_sys::Win32::System::Threading::CREATE_NO_WINDOW,
    );
    c
}

/// Reads to the end, so that the program never waits, and keeps the first `kept` bytes.
fn drain(pipe: Option<impl Read + Send + 'static>, kept: u64) -> Receiver<Vec<u8>> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let mut b = Vec::new();
        if let Some(mut p) = pipe {
            let _ = p.by_ref().take(kept).read_to_end(&mut b);
            let _ = io::copy(&mut p, &mut io::sink());
        }
        let _ = tx.send(b);
    });
    rx
}

/// `Command::output` with a limit. Past it the program and its children are ended and the error, of kind
/// `TimedOut`, says so in words for the window; `what` starts that sentence.
pub fn output(cmd: &mut Command, what: &str, limit: Duration) -> io::Result<Output> {
    output_until(cmd, what, limit, || false)
}

/// As `output`, for a program that goes on after the work it is needed for: it is ended once `done` says so.
pub fn output_until(cmd: &mut Command, what: &str, limit: Duration, done: impl Fn() -> bool) -> io::Result<Output> {
    #[cfg(unix)]
    crate::winutil::spawn_setup(cmd);
    let mut child = cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
    #[cfg(windows)]
    let job = crate::winutil::kill_on_close_job();
    #[cfg(windows)]
    if let Some(job) = &job {
        crate::winutil::assign_job(job, std::os::windows::io::AsRawHandle::as_raw_handle(&child) as _);
    }
    let (out, err) = (drain(child.stdout.take(), KEPT), drain(child.stderr.take(), KEPT));
    let t0 = Instant::now();
    let status = loop {
        if let Some(s) = child.try_wait()? {
            break Some(s);
        }
        if done() {
            let _ = child.kill();
            break Some(child.wait()?);
        }
        if t0.elapsed() >= limit {
            break None;
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    let ended = status.is_some();
    let output = status.and_then(|status| {
        let stdout = out.recv_timeout(DRAIN).ok()?;
        let stderr = err.recv_timeout(DRAIN).ok()?;
        Some(Output { status, stdout, stderr })
    });
    output.ok_or_else(|| {
        #[cfg(unix)]
        crate::winutil::end_group(child.id());
        #[cfg(windows)]
        drop(job);
        let _ = child.kill();
        let _ = child.wait();
        let why = if ended {
            "left a program running that did not end".into()
        } else {
            format!("did not finish within {} s", limit.as_secs())
        };
        io::Error::new(io::ErrorKind::TimedOut, format!("{what} {why} and was stopped. Open the file again to retry."))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const MODE: &str = "PV_TEST_HELPER";

    /// The stand-in helper's body; without `PV_TEST_HELPER` (a normal test run) it does nothing.
    #[test]
    fn stand_in_helper() {
        match std::env::var(MODE).as_deref() {
            Ok("sleep") => std::thread::sleep(Duration::from_secs(300)),
            Ok("child") => {
                // Ends at once, but its child keeps the output open.
                stand_in("sleep").spawn().unwrap();
                std::process::exit(0);
            }
            Ok("print") => println!("{}", "x".repeat(300_000)),
            Ok("folder") => println!("folder={}", std::env::current_dir().unwrap().display()),
            _ => {}
        }
    }

    fn stand_in(mode: &str) -> Command {
        let mut c = command(&std::env::current_exe().unwrap());
        c.args(["--exact", "helper::tests::stand_in_helper", "--nocapture"]).env(MODE, mode);
        c
    }

    #[test]
    fn a_helper_that_sleeps_is_stopped_with_a_message() {
        for (mode, limit, why) in
            [("sleep", 1, "did not finish within 1 s"), ("child", 10, "left a program running that did not end")]
        {
            let t0 = Instant::now();
            let e = output(&mut stand_in(mode), "Listing the renderers", Duration::from_secs(limit)).unwrap_err();
            assert!(t0.elapsed() < Duration::from_secs(120), "{mode}: {:?}", t0.elapsed());
            assert_eq!(e.kind(), io::ErrorKind::TimedOut);
            assert_eq!(
                e.to_string(),
                format!("Listing the renderers {why} and was stopped. Open the file again to retry.")
            );
        }
    }

    #[test]
    fn a_long_output_is_collected() {
        let o = output(&mut stand_in("print"), "Printing", Duration::from_secs(120)).unwrap();
        assert!(o.status.success() && o.stdout.len() > 300_000);
    }

    #[test]
    fn an_endless_output_is_read_and_only_its_start_kept() {
        let read = drain(Some(io::repeat(b'x').take(1 << 20)), 100).recv_timeout(Duration::from_secs(60)).unwrap();
        assert_eq!(read.len(), 100);
    }

    #[test]
    fn a_program_runs_in_its_own_folder() {
        let o = output(&mut stand_in("folder"), "Printing", Duration::from_secs(120)).unwrap();
        let text = String::from_utf8_lossy(&o.stdout).into_owned();
        // With a single test thread the test's name comes before it on the line.
        let folder = Path::new(text.lines().find_map(|l| l.split_once("folder=")).unwrap().1).canonicalize().unwrap();
        assert_eq!(folder, std::env::current_exe().unwrap().parent().unwrap().canonicalize().unwrap());
        assert_ne!(folder, std::env::current_dir().unwrap().canonicalize().unwrap());
    }
}
