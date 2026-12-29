//! What the window says over the picture: a file that loads, a host that stopped, and short messages.

use crate::app::app;
use crate::host_process;
use crate::state::Stage;
use crate::status::Snap;
use crate::theme::Pal;
use crate::ui::BOX_TOP;
use crate::ui::controls::{bold, label, muted, outline_button, small_icon_button, text_w, ts};
use crate::ui::icons::CLOSE;
use crate::window::S;
use hydra_viewport_ipc_rune::Problem;
use rune::{Color, El, Tx, col, el, row, text};

/// `reading`: the file is still being read, so the open can be cancelled.
pub fn loading_panel(p: &Pal, name: &str, reading: bool, sn: &Snap) -> El {
    // The host reports no load progress: a sliding segment says it is working.
    let track_w = 332.0;
    let seg = 110.0;
    let span = track_w - seg;
    let t = (sn.loading_tick % 40) as f32 / 20.0;
    let x = (if t > 1.0 { 2.0 - t } else { t }) * span;
    let track = el()
        .w(track_w)
        .h(6.0)
        .radius(3.0)
        .fill(p.track)
        .child(el().w(seg).h(6.0).radius(3.0).fill(p.bar).absolute(x, 0.0));
    el().key("loading-wrap").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).center().inert().child(
        col()
            .key("loading")
            .w(380.0)
            .padding(24.0)
            .gap(12.0)
            .fill(p.panel)
            .border(1.0, p.border)
            .radius(10.0)
            .child(bold(format!("Loading {name}"), 15.0, p))
            .child(track)
            .child(muted(
                if reading { format!("{} · Esc cancels", sn.loading_note) } else { sn.loading_note.clone() },
                12.0,
                p,
            )),
    )
}

/// The host is silent or was stopped, or its frames cannot be shown: what happened, its last output, and a
/// new start on request.
pub fn problem_panel(p: &Pal, problem: &Problem) -> El {
    let (title, body, lines, action) = match problem {
        Problem::Unresponsive => (
            "PrismRT is not answering",
            "It may still be busy, for example with a large scene or with compiling shaders. Wait, or restart it: the file opens again.".to_string(),
            &[][..],
            "Restart",
        ),
        Problem::Stopped { why, lines } => ("PrismRT stopped", host_process::stopped(why), &lines[..], "Try again"),
        Problem::NotShown(why) => ("The render cannot be shown", host_process::not_shown(why), &[][..], "Restart"),
    };
    let wrapped = |s: String, size: f32, color: Color| text(s).font(ts(size, 400.0)).color(color).w(420.0).wrap();
    let mut c = col()
        .key("problem")
        .w(452.0)
        .padding(16.0)
        .gap(10.0)
        .radius(10.0)
        .fill(p.panel)
        .border(1.0, Color::srgb(0xc8401c))
        .pin(None, Some(BOX_TOP), Some(16.0), None)
        .child(bold(title, 14.0, p))
        .child(wrapped(body, 12.0, p.text));
    for l in lines {
        c = c.child(wrapped(l.clone(), 11.0, p.muted));
    }
    let restart = outline_button(p, "problem-restart").px(14.0).label(action).on_press(|_: &mut S, _: &mut Tx| {
        app().restart_host();
    });
    let log =
        outline_button(p, "problem-log").px(14.0).label("Show log").on_press(|s: &mut S, _: &mut Tx| s.log_open = true);
    c.child(row().gap(8.0).child(restart.child(label(action, p))).child(log.child(label("Show log", p))))
}

/// The message box at the canvas's top right: an error, or else what the last open wants to say.
pub fn toast(p: &Pal, sn: &Snap) -> Option<El> {
    if sn.stage == Stage::Empty {
        return None;
    }
    let Some(e) = sn.error.as_ref().or(sn.failure.as_ref()) else {
        return sn.notice.as_ref().map(|n| notice_toast(p, n));
    };
    let message = text(e.clone()).font(ts(12.0, 500.0)).color(p.text).max_w(420.0).wrap();
    Some(
        row()
            .key("toast")
            .max_w(450.0)
            .px(14.0)
            .py(8.0)
            .radius(8.0)
            .fill(p.panel)
            .border(1.0, Color::srgb(0xc8401c))
            .pin(None, Some(BOX_TOP), Some(16.0), None)
            .child(message),
    )
}

/// Something the open wants to say that is no error, with the way to the log.
fn notice_toast(p: &Pal, message: &str) -> El {
    let log = outline_button(p, "notice-log").px(10.0).label("Show log").on_press(|s: &mut S, _: &mut Tx| {
        s.log_open = true;
        app().close_error();
    });
    row()
        .key("notice")
        .max_w(480.0)
        .px(14.0)
        .py(8.0)
        .gap(12.0)
        .center_y()
        .radius(8.0)
        .fill(p.panel)
        .border(1.0, p.border)
        .pin(None, Some(BOX_TOP), Some(16.0), None)
        // A width of its own: the box is otherwise measured for the message on one line.
        .child(
            text(message.to_string())
                .font(ts(12.0, 500.0))
                .color(p.text)
                .w(text_w(message, ts(12.0, 500.0)).min(300.0))
                .wrap(),
        )
        .child(log.child(label("Show log", p)))
        .child(small_icon_button(p, "notice-close", "Close", CLOSE, 24.0, |_: &mut S, _: &mut Tx| {
            app().close_error();
        }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::view;
    use rune::{Cx, Env, Runtime};

    #[test]
    fn a_long_message_wraps_in_its_box() {
        let _app = crate::testing::one_app();
        let mut s = crate::window::init();
        s.snap.stage = Stage::Converged;
        s.snap.failure = Some("a long reason ".repeat(40));
        let mut rt = Runtime::new(s, view, (1000.0, 700.0), Env::new(true, 1.0));
        rt.frame(0.0);
        let all = rt.elements();
        let r = all.iter().find(|e| e.key.as_deref() == Some("toast")).unwrap().rect;
        assert!(r[2] <= 450.0 && r[3] > 60.0, "{r:?}");
        assert_eq!(r[0] + r[2], 984.0);
    }

    #[test]
    fn a_notice_ends_at_its_close_button() {
        fn view(_: &S, _: &mut Cx<S>) -> El {
            let p = Pal::new(true);
            let long = "The file's cameras and settings could not be read, see the log";
            el().w_full().h_full().child(notice_toast(&p, long))
        }
        let mut rt = Runtime::new(crate::window::init(), view, (640.0, 480.0), Env::new(true, 1.0));
        rt.frame(0.0);
        rt.frame(1.0);
        let of = |key: &str| {
            rt.elements().iter().find(|e| e.key.as_deref() == Some(key)).unwrap_or_else(|| panic!("no {key}")).rect
        };
        let (toast, log, close) = (of("notice"), of("notice-log"), of("notice-close"));
        assert!(log[0] + log[2] < close[0], "{log:?} {close:?}");
        let rest = toast[0] + toast[2] - (close[0] + close[2]);
        assert!((13.0..=16.0).contains(&rest), "{toast:?} {close:?}");
    }
}
