//! What the viewer decides about the process of the Hydra host: where its log goes, which of its ends no new start can
//! help, and the window's words for a problem. The crate `hydra-viewport-ipc-rune` runs it, and calls it the producer.

use crate::{hydra, logbuf};
use hydra_viewport_ipc_rune::{Config, Exit, Level, Log, MIN_PROTOCOL, NotShown, PROTOCOL, Stop};
use std::io::Write;
use std::path::Path;
use std::sync::Arc;

/// How the viewer runs this host program, apart from what the open file and the settings add.
pub fn config(exe: &Path) -> Config {
    Config { ping: Some(hydra::PING.to_vec()), explain: Some(Arc::new(no_opengl)), ..Config::new(exe) }
}

/// Writes the lines to the Log window and to the file; `wake` lets the window see them. An error keeps this run's log
/// files.
pub fn log_to(path: &Path, wake: impl Fn() + Send + Sync + 'static) -> Log {
    // The host before this one may still write its last lines to it.
    let file = std::fs::OpenOptions::new().create(true).append(true).open(path).ok();
    Arc::new(move |level, text| {
        if level == Level::Error {
            logbuf::mark_error();
        }
        logbuf::push(text);
        if let Some(mut f) = file.as_ref() {
            // In one write: another host may append to the file at the same time.
            let _ = f.write_all(format!("{:.3} {text}\n", logbuf::wall_us() as f64 / 1e6).as_bytes());
        }
        wake();
    })
}

/// Why a host without a usable OpenGL driver ended, if that is what happened (it says so, and exits with 6).
/// Restarting it would fail the same way.
fn no_opengl(end: &Exit) -> Option<String> {
    const NO_GL: &str = if cfg!(windows) {
        "PrismRT's viewport needs an OpenGL 4.5 driver, also for CPU rendering. Install the graphics driver."
    } else {
        "PrismRT's viewport needs an OpenGL 4.5 driver, also for CPU rendering. Install the graphics driver, or Mesa."
    };
    (end.code == Some(6) && end.lines.iter().any(|l| l.starts_with("OpenGL: "))).then(|| NO_GL.into())
}

/// Why the host is not started again, for the window.
pub fn stopped(why: &Stop) -> String {
    match why {
        Stop::Failures { count, last } => format!("PrismRT stopped {count} times in a row: {last}."),
        Stop::Protocol { oldest, newest } => {
            let theirs = if oldest == newest { oldest.to_string() } else { format!("{oldest} to {newest}") };
            format!("The Hydra host speaks protocol {theirs}, this viewer {MIN_PROTOCOL} to {PROTOCOL}. Use the host that came with this viewer.")
        }
        Stop::Frames => "The Hydra host sends no kind of frame this viewer can show. Use the host that came with this viewer.".into(),
        Stop::LibraryMismatch => "The Hydra host and PrismRT don't match: the host was built for another PrismRT. Use the host that came with this PrismRT.".into(),
        Stop::LibraryMissing => "The Hydra host does not find a library it needs. Install PrismRT again, with the Visual C++ runtime on Windows.".into(),
        Stop::App(text) => text.clone(),
    }
}

/// What Rune presents the window with.
const GRAPHICS: &str = if cfg!(target_os = "macos") { "Metal device" } else { "Vulkan driver" };

/// Why the render is not on screen, for the window.
pub fn not_shown(why: &NotShown) -> String {
    match why {
        NotShown::Rejected(e) => format!("PrismRT's frame was rejected: {e}"),
        NotShown::Failed(e) => format!("PrismRT's frame cannot be drawn: {e}"),
        NotShown::NotDrawn(wait) => format!(
            "No frame could be drawn in {} s. The viewer needs a working {GRAPHICS} to show the render; a locked screen or a covered window can also cause this.",
            wait.as_secs()
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::STAND_IN;
    use hydra_viewport_ipc_rune::Problem;
    use hydra_viewport_ipc_rune::testing::{Files, LONGEST, start, wait};
    use std::path::PathBuf;
    use std::time::Duration;

    /// Set, this test program is a stand-in viewer, whose host waits for this file.
    const VIEWER: &str = "PV_TEST_VIEWER";

    /// The stand-in viewer's body: it shows a host, then closes (`close`), or writes whether the stopped host left an
    /// error.
    #[test]
    fn stand_in_viewer() {
        let Some(go) = std::env::var_os(VIEWER).map(PathBuf::from) else { return };
        let h = start(
            Config { log: Some(log_to(&go.with_extension("log"), || {})), ..STAND_IN.waiting_config(&go) },
            |_| {},
        );
        assert!(wait(|| h.running()), "state {}", h.status().state);
        if go.with_extension("close").exists() {
            crate::quit::end_with(h.clone(), 5);
        }
        h.stop();
        assert!(h.ended(LONGEST));
        std::fs::write(go.with_extension("error"), logbuf::had_error().to_string()).unwrap();
    }

    fn viewer(files: &Files) -> std::process::Child {
        std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "host_process::tests::stand_in_viewer", "--nocapture"])
            .env(VIEWER, &files.0)
            .spawn()
            .unwrap()
    }

    #[test]
    fn a_stopped_host_that_fails_keeps_the_logs() {
        for (code, error) in [("", "false"), ("5", "true"), ("7", "true")] {
            let files = Files::new(&format!("viewer-fails{code}"));
            std::fs::write(&files.0, code).unwrap();
            assert!(viewer(&files).wait().unwrap().success(), "{}", files.log());
            assert_eq!(std::fs::read_to_string(files.0.with_extension("error")).unwrap(), error, "{}", files.log());
        }
    }

    #[test]
    fn a_closed_viewer_ends_after_its_host() {
        let files = Files::new("viewer-closed");
        std::fs::write(files.0.with_extension("close"), "").unwrap();
        let mut v = viewer(&files);
        assert!(wait(|| files.log().contains("still shuts down after")), "{}", files.log());
        assert!(v.try_wait().unwrap().is_none(), "the viewer ended before its host");
        files.go();
        assert_eq!(v.wait().unwrap().code(), Some(5));
        let log = files.log();
        assert!(
            files.closed().as_deref() == Some("0")
                && log.contains("producer exited code=0")
                && !log.contains("by force"),
            "{log}"
        );
    }

    #[test]
    fn a_missing_opengl_driver_needs_its_line_and_its_code() {
        let end = |code: i32, line: &str| no_opengl(&Exit { code: Some(code), lines: &[line.to_string()] });
        assert!(end(6, "OpenGL: no EGL display").unwrap().contains("OpenGL 4.5"));
        assert_eq!(end(6, ""), None);
        assert_eq!(end(2, "OpenGL: no EGL display"), None);
    }

    #[test]
    fn a_host_without_opengl_is_not_restarted() {
        let explain = config(Path::new("unused")).explain;
        let h = start(Config { explain, ..STAND_IN.config("exit 6 OpenGL: no usable driver") }, |_| {});
        assert!(wait(|| h.problem().is_some()), "state {}", h.status().state);
        let Some(Problem::Stopped { why, .. }) = h.problem() else { panic!("{:?}", h.problem()) };
        assert!(stopped(&why).starts_with("PrismRT's viewport needs an OpenGL 4.5 driver"), "{why}");
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(h.counters().restarts, 0);
        h.stop();
    }

    #[test]
    fn a_problem_has_the_viewers_words() {
        let old = Stop::Protocol { oldest: 0, newest: 0 };
        assert_eq!(
            stopped(&old),
            "The Hydra host speaks protocol 0, this viewer 1 to 2. Use the host that came with this viewer."
        );
        assert!(
            stopped(&Stop::Protocol { oldest: 3, newest: 4 })
                .starts_with("The Hydra host speaks protocol 3 to 4, this viewer")
        );
        assert_eq!(
            stopped(&Stop::Failures { count: 3, last: "exit code 2".into() }),
            "PrismRT stopped 3 times in a row: exit code 2."
        );
        assert!(
            stopped(&Stop::LibraryMismatch).contains("don't match")
                && stopped(&Stop::LibraryMissing).contains("does not find a library")
        );
        assert_eq!(not_shown(&NotShown::Rejected("too large".into())), "PrismRT's frame was rejected: too large");
        assert_eq!(not_shown(&NotShown::Failed("too large".into())), "PrismRT's frame cannot be drawn: too large");
        assert!(
            not_shown(&NotShown::NotDrawn(Duration::from_secs(15)))
                .starts_with(&format!("No frame could be drawn in 15 s. The viewer needs a working {GRAPHICS} to"))
        );
    }
}
