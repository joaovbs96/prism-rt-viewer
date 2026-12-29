//! The log: its button and its window.

use crate::theme::{self, Pal};
use crate::ui::controls::{bold, outline_button, small_icon_button, ts};
use crate::ui::icons::{CLOSE, COPY, ICON_ALONE, ICON_SMALL, TERMINAL, icon};
use crate::ui::{BOX_TOP, within_reach};
use crate::window::S;
use rune::{Color, El, Phase, ScrollSpec, Tx, col, el, row, text};

/// Lines drawn in the log window; the buffer keeps more (and Copy all copies all of them).
const LOG_SHOWN: usize = 400;
const LOG_W: f32 = 620.0;
const LOG_H: f32 = 340.0;

/// The log button's side, the height of the status boxes.
pub const LOG_CELL: f32 = 40.0;

/// The log button at the canvas's bottom right. `joined`: it is the last part of the right status box, and
/// its left border is the divider.
pub fn log_button(p: &Pal, open: bool, joined: bool) -> El {
    // Open shows as the active part of the CPU | GPU switch does.
    let fill = if open {
        Color::srgb(theme::ACCENT)
    } else if joined {
        Color::TRANSPARENT
    } else {
        p.panel
    };
    outline_button(p, "log-btn")
        .label("Log")
        .help("Log")
        .size(LOG_CELL, LOG_CELL)
        .corners(if joined { [0.0, 10.0, 10.0, 0.0] } else { [10.0; 4] })
        .center()
        .fill(fill)
        .hover(if open { Color::TRANSPARENT } else { p.hover })
        .pin(None, None, Some(16.0), Some(16.0))
        .on_press(|s: &mut S, _: &mut Tx| {
            s.log_open = !s.log_open;
            s.log_ver = 0;
        })
        .child(icon(TERMINAL, if open { Color::WHITE } else { p.text }, ICON_ALONE))
}

/// The log window's place: above its button until it is moved, and no larger than the canvas has room for.
fn log_rect(s: &S) -> [f32; 4] {
    let [_, _, cw, ch] = s.elem;
    let below = 16.0 + 40.0 + 12.0;
    let w = LOG_W.min(cw - 32.0).max(200.0);
    let h = LOG_H.min(ch - BOX_TOP - below).max(120.0);
    let [x, y] = match s.log_pos {
        Some(moved) => within_reach(s, moved, w),
        None => [(cw - w - 16.0).max(16.0), (ch - below - h).max(0.0)],
    };
    [x, y, w, h]
}

/// A small floating window: not modal, moved by its title bar, closed by its button or the log button.
pub fn log_panel(s: &S, p: &Pal) -> El {
    let [x, y, w, h] = log_rect(s);
    let title = row()
        .key("log-title")
        .h(36.0)
        .w_full()
        .px(12.0)
        .gap(8.0)
        .center_y()
        .on_drag(|s: &mut S, d: &mut rune::Drag, _: &mut Tx| {
            let [x, y, w, _] = log_rect(s);
            if d.phase == Phase::Down {
                d.data_xy = [x, y];
            }
            s.log_pos = Some(within_reach(s, [d.data_xy[0] + d.dx, d.data_xy[1] + d.dy], w));
        })
        .child(bold("Log", 12.0, p))
        .child(el().grow(1.0))
        .child(
            outline_button(p, "log-copy")
                .h(24.0)
                .px(8.0)
                .gap(6.0)
                .label("Copy all")
                .on_press(|_: &mut S, tx: &mut Tx| tx.copy(crate::logbuf::all()))
                .child(icon(COPY, p.text, ICON_SMALL))
                .child(text("Copy all").font(ts(12.0, 400.0)).color(p.text)),
        )
        .child(small_icon_button(p, "log-close", "Close", CLOSE, 24.0, |s: &mut S, _| s.log_open = false));
    let body = col().key("log-scroll").w_full().h(h - 38.0).scroll(ScrollSpec::stick_bottom()).child(
        text(crate::logbuf::tail(LOG_SHOWN))
            .font(ts(11.0, 400.0).mono())
            .color(p.text)
            .wrap()
            .w_full()
            .selectable(true),
    );
    col()
        .key("log-panel")
        .w(w)
        .h(h)
        .fill(p.panel)
        .border(1.0, p.border)
        .radius(10.0)
        .pin(Some(x), Some(y), None, None)
        .child(title)
        .child(el().w_full().h(1.0).fill(p.border))
        .child(body.px(12.0).py(8.0))
}

#[cfg(test)]
mod tests {
    use crate::state::Stage;
    use crate::ui::{MIN_WINDOW, view};
    use rune::{Env, Runtime};

    #[test]
    fn the_log_button_and_its_window_stay_at_the_bottom_right() {
        let _app = crate::testing::one_app();
        let apart = |a: [f32; 4], b: [f32; 4]| {
            a[0] + a[2] <= b[0] || b[0] + b[2] <= a[0] || a[1] + a[3] <= b[1] || b[1] + b[3] <= a[1]
        };
        for size in [MIN_WINDOW, (900.0, 620.0), (1600.0, 1000.0)] {
            for stage in [Stage::Empty, Stage::Loading, Stage::Converged] {
                let mut s = crate::window::init();
                s.snap.stage = stage;
                let mut rt = Runtime::new(s, view, size, Env::new(true, 1.0));
                rt.frame(0.0);
                rt.click("log-btn");
                rt.frame(0.1);
                rt.frame(0.2);
                let all = rt.elements();
                let of = |key: &str| all.iter().find(|e| e.key.as_deref() == Some(key)).map(|e| e.rect);
                let [button, panel, main] =
                    ["log-btn", "log-panel", "main"].map(|k| of(k).unwrap_or_else(|| panic!("no {k} at {size:?}")));
                assert_eq!(button, [size.0 - 56.0, size.1 - 56.0, 40.0, 40.0], "{size:?}");
                assert_eq!(panel[0] + panel[2], size.0 - 16.0, "{size:?}: {panel:?}");
                assert!(
                    panel[0] >= 0.0 && panel[1] >= main[1] && panel[1] + panel[3] <= button[1] - 12.0,
                    "{size:?}: {panel:?}"
                );
                // The button ends the right status box, clear of what the box says.
                if let Some(r) = of("status-right") {
                    assert_eq!([r[0] + r[2], r[1], r[3]], [button[0] + button[2], button[1], button[3]], "{size:?}");
                    let right = all.iter().find(|e| e.key.as_deref() == Some("status-right")).unwrap();
                    for e in all.iter().filter(|e| e.path.starts_with(&format!("{}/", right.path))) {
                        assert!(e.rect[0] + e.rect[2] <= button[0], "{size:?}: {} at {:?}", e.path, e.rect);
                    }
                    assert!(apart(r, panel), "{size:?}: {r:?}, log at {panel:?}");
                }
                let others: Vec<_> =
                    ["status-left", "top-left", "fs-btn"].into_iter().filter_map(|k| of(k).map(|r| (k, r))).collect();
                for (key, r) in others {
                    assert!(apart(r, panel) && apart(r, button), "{size:?}: {key} at {r:?}, log at {panel:?}");
                }
            }
        }
    }
}
