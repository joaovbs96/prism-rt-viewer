//! The end of the program: the window goes, then the hosts, then the process.

use crate::app::{app, surface};
use crate::input::{Scripted, script};
use crate::options::opts;
use crate::window::S;
use crate::{folders, logbuf, winutil};
#[cfg(test)]
use hydra_viewport_ipc_rune::SurfaceHost;
use rune::Tx;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::time::{Duration, Instant};

/// How long the viewer waits, once its window is closed, for an open that is just starting a host.
pub const OPEN_WAIT: Duration = Duration::from_secs(5);
/// How long the window's own graphics may take to go before the rest of the shutdown goes on without them.
pub const WINDOW_LIMIT: Duration = Duration::from_secs(15);

static QUITTING: AtomicBool = AtomicBool::new(false);
pub static ENDING: AtomicBool = AtomicBool::new(false);
static EXIT_CODE: AtomicI32 = AtomicI32::new(0);
/// Why the window cannot be drawn, once that is final.
static NO_WINDOW: OnceLock<String> = OnceLock::new();

/// The window is hidden and its graphics go next, or the system asks whether it may end the session.
pub fn on_quit(_: &mut S, _: &mut Tx) {
    if QUITTING.swap(true, Ordering::AcqRel) {
        return;
    }
    logbuf::log("quit started");
    std::thread::spawn(|| match watch_quit(WINDOW_LIMIT, || ENDING.load(Ordering::Acquire), rune::quit_reason) {
        Quit::Ended => {}
        Quit::Cancelled => {
            QUITTING.store(false, Ordering::Release);
            logbuf::log("quit cancelled by the system");
        }
        Quit::Stuck => {
            logbuf::mark_error();
            logbuf::log(&format!(
                "the window's graphics are still in use {} s after it closed",
                WINDOW_LIMIT.as_secs()
            ));
            end_run();
        }
    });
}

#[derive(Debug, PartialEq)]
enum Quit {
    /// The window's graphics are gone, the rest of the shutdown runs.
    Ended,
    /// The viewer goes on, its window is still open.
    Cancelled,
    /// The window's graphics did not go within the limit.
    Stuck,
}

/// Follows a quit until the window is gone. There is no limit while the user's session ends: Windows runs the
/// quit hooks when it only asks whether the session may end, and it stops a program that does not follow.
/// The reason goes when the system cancels. A round asks for it once, as it can go between two questions.
fn watch_quit(limit: Duration, ended: impl Fn() -> bool, reason: impl Fn() -> Option<rune::QuitReason>) -> Quit {
    let t0 = Instant::now();
    loop {
        if ended() {
            return Quit::Ended;
        }
        match reason() {
            None => return Quit::Cancelled,
            Some(r) if !r.is_session_end() && t0.elapsed() >= limit => return Quit::Stuck,
            _ => {}
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Waits for the reason why the window cannot be drawn. Without working graphics, or after they are lost for good, the
/// toolkit hides the window and goes on: nobody could see or close the viewer.
pub fn window_failure(error: impl Fn() -> Option<String>, ended: impl Fn() -> bool) -> Option<String> {
    while !ended() {
        if let Some(reason) = error() {
            return Some(reason);
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    None
}

fn cannot_draw(reason: &str) -> String {
    format!("PrismRT Viewer cannot draw its window: {}.", reason.trim_end_matches('.'))
}

/// Keeps the reason for the end of the run. The terminal and the log have it before a message box can fail or block.
pub fn give_up(reason: &str) {
    if NO_WINDOW.set(reason.into()).is_ok() {
        logbuf::mark_error();
        eprintln!("{} {UPDATE_DRIVER}", cannot_draw(reason));
        logbuf::log(&cannot_draw(reason));
    }
}

const UPDATE_DRIVER: &str = "Update the graphics driver, then start PrismRT Viewer again.";

/// The exit code, and the message box for a user who has no window. A scripted run has nobody to close one.
fn last_words(no_window: Option<&str>, code: i32, scripted: bool) -> (i32, Option<rune::MessageDialog>) {
    let Some(reason) = no_window else { return (code, None) };
    let message = || rune::MessageDialog::error(cannot_draw(reason)).title("PrismRT Viewer").detail(UPDATE_DRIVER);
    (1, (!scripted).then(message))
}

/// Ends the viewer from another thread, as closing the window does.
pub fn quit(code: i32) {
    EXIT_CODE.store(code, Ordering::Release);
    script(Scripted::Quit);
    std::thread::sleep(WINDOW_LIMIT);
    if !QUITTING.load(Ordering::Acquire) {
        logbuf::mark_error();
        logbuf::log(&format!("the window did not close within {} s", WINDOW_LIMIT.as_secs()));
        end_run();
    }
}

/// Ends the viewer as `end_run` does, with this host on screen.
#[cfg(test)]
pub fn end_with(h: SurfaceHost, code: i32) {
    app().core.lock().unwrap().host = Some(h);
    EXIT_CODE.store(code, Ordering::Release);
    end_run();
}

/// The window is gone: the hosts shut down, this run's folders go, and the process ends.
pub fn end_run() {
    if ENDING.swap(true, Ordering::AcqRel) {
        // Another thread is at it and ends the process.
        loop {
            std::thread::park();
        }
    }
    logbuf::log("the window is gone, PrismRT shuts down");
    surface().clear();
    let hosts = app().close();
    let t0 = Instant::now();
    for h in &hosts {
        if !h.ended(h.end_limit().saturating_sub(t0.elapsed())) {
            logbuf::mark_error();
            logbuf::log("PrismRT's process is still there: the viewer ends without it");
        }
    }
    logbuf::log(&format!("viewer end, {} ms after PrismRT was asked to quit", t0.elapsed().as_millis()));
    folders::remove_at_exit();
    let (code, message) =
        last_words(NO_WINDOW.get().map(String::as_str), EXIT_CODE.load(Ordering::Acquire), opts().shot.is_some());
    if let Some(message) = message {
        message.show();
    }
    winutil::end_process(code)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_viewer_without_a_window_says_why_and_ends() {
        let asked = std::cell::Cell::new(0);
        let late = || {
            asked.set(asked.get() + 1);
            (asked.get() > 2).then(|| "no GPU".to_string())
        };
        assert_eq!(window_failure(late, || false).as_deref(), Some("no GPU"));
        assert_eq!(window_failure(|| None, || true), None);

        assert_eq!(last_words(None, 0, false), (0, None));
        assert_eq!(last_words(None, 3, true), (3, None));
        let (code, message) = last_words(Some("no GPU"), 0, false);
        let message = message.unwrap();
        assert_eq!((code, message.message_text()), (1, "PrismRT Viewer cannot draw its window: no GPU."));
        assert_eq!(message.detail_text(), Some(UPDATE_DRIVER));
        assert_eq!(last_words(Some("no GPU"), 0, true), (1, None), "nobody closes the message of a scripted run");
    }

    #[test]
    fn a_quit_that_the_system_cancels_ends_nothing() {
        use rune::QuitReason;
        let limit = Duration::from_millis(200);
        let t0 = Instant::now();
        let after = |ms: u64| t0.elapsed() >= Duration::from_millis(ms);
        // The question whether the session may end stands for longer than the limit, then the user cancels.
        assert_eq!(watch_quit(limit, || false, || (!after(600)).then_some(QuitReason::SessionEnd)), Quit::Cancelled);
        assert!(after(600));
        // It cancels right after a round's question, past the limit.
        let asked = std::cell::Cell::new(false);
        assert_eq!(
            watch_quit(Duration::ZERO, || false, || (!asked.replace(true)).then_some(QuitReason::SessionEnd)),
            Quit::Cancelled
        );
        assert_eq!(watch_quit(limit, || true, || Some(QuitReason::User)), Quit::Ended);
        // The window of a real close is still there at the limit.
        let t1 = Instant::now();
        assert_eq!(watch_quit(limit, || false, || Some(QuitReason::User)), Quit::Stuck);
        assert!(t1.elapsed() >= limit);
    }
}
