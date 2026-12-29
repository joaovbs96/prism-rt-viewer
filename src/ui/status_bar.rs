//! The status bar along the bottom of the canvas.

use crate::state::Stage;
use crate::status::Snap;
use crate::theme::{self, Pal};
use crate::ui::controls::ts;
use crate::ui::log_panel::LOG_CELL;
use rune::tok::TextStyle;
use rune::{Color, El, el, row, text};

fn bar(p: &Pal, w: f32, h: f32, frac: f32) -> El {
    el().w(w)
        .h(h)
        .radius(h / 2.0)
        .fill(p.track)
        .child(el().w((w * frac.clamp(0.0, 1.0)).max(0.0)).h(h).radius(h / 2.0).fill(p.bar))
}

/// A status field: fixed width, one line, cut with an ellipsis, digits of equal width.
fn field(s: impl Into<String>, w: f32, style: TextStyle, color: Color) -> El {
    text(s.into()).font(TextStyle { features: "'tnum' 1", ..style }).color(color).w(w).truncate()
}

/// The least width of the right status box; a narrower one is left out.
pub const RIGHT_MIN: f32 = 120.0;

/// The widths of the two status boxes in a canvas `w` wide.
pub fn status_widths(w: f32) -> (f32, f32) {
    // Without the margins and the gaps on both sides of the space between the two.
    let avail = (w - 32.0 - 24.0).max(0.0);
    let left = (avail * 0.56).min(480.0);
    (left, (avail - left).min(520.0))
}

/// The status bar along the bottom of a canvas `w` wide: progress on the left, device and rate on the right, each in
/// a slot of its own, so neither runs under the other.
pub fn status_bar(p: &Pal, sn: &Snap, w: f32) -> El {
    let (left_w, right_w) = status_widths(w);
    let dot = match sn.stage {
        Stage::Loading => theme::DOT_LOADING,
        Stage::Moving => theme::DOT_MOVING,
        Stage::Refining => theme::DOT_REFINING,
        Stage::Failed => theme::DOT_FAILED,
        _ => theme::DOT_CONVERGED,
    };
    // Left: padding 28, dot 8, label, bar, detail, with 12 between. The bar goes first when space runs short.
    let converged = sn.stage == Stage::Converged;
    let label_w = if converged { 150.0 } else { 68.0 };
    let show_bar = !converged && left_w >= 380.0;
    let fixed = 28.0 + 8.0 + 12.0 + label_w + 12.0 + if show_bar { 132.0 } else { 0.0 };
    let detail_w = (left_w - fixed).max(0.0);
    let mut left = row()
        .key("status-left")
        .h(40.0)
        .w(left_w)
        .px(14.0)
        .gap(12.0)
        .center_y()
        .radius(10.0)
        .fill(p.panel)
        .border(1.0, p.button_border)
        .child(el().size(8.0, 8.0).radius(4.0).fill(Color::srgb(dot)))
        .child(field(sn.label.clone(), label_w, ts(12.0, 600.0), p.text));
    if show_bar {
        left = left.child(match sn.progress {
            Some(f) => bar(p, 120.0, 4.0, f),
            None => el().w(120.0).h(4.0),
        });
    }
    left = left.child(field(sn.detail.clone(), detail_w, ts(12.0, 400.0), p.muted));
    // Right: the rest; the device name shrinks first to 120, then the rate and the resolution go.
    let inner = right_w - 28.0 - LOG_CELL;
    let (show_res, show_rate) = (inner >= 120.0 + 12.0 + 96.0, inner >= 120.0 + 2.0 * (12.0 + 96.0));
    let device_w = (inner - if show_res { 108.0 } else { 0.0 } - if show_rate { 108.0 } else { 0.0 }).clamp(0.0, 290.0);
    let mut right = row()
        .key("status-right")
        .h(40.0)
        .w(right_w)
        .pl(14.0)
        .pr(14.0 + LOG_CELL)
        .gap(12.0)
        .center_y()
        .radius(10.0)
        .fill(p.panel)
        .border(1.0, p.button_border)
        .child(field(sn.device.clone(), device_w, ts(12.0, 400.0), p.text));
    if show_res {
        right = right.child(field(sn.resolution.clone(), 96.0, ts(12.0, 400.0), p.muted));
    }
    if show_rate {
        right = right.child(field(sn.rate.clone(), 96.0, ts(12.0, 400.0), p.muted));
    }
    let mut r = row()
        .key("status")
        .pin(Some(16.0), None, Some(16.0), Some(16.0))
        .gap(12.0)
        .center_y()
        .child(left)
        .child(el().grow(1.0));
    if right_w >= RIGHT_MIN {
        r = r.child(right);
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::window::S;
    use rune::{Cx, Env, Runtime};

    #[test]
    fn the_status_bar_keeps_its_margins() {
        fn view(_: &S, cx: &mut Cx<S>) -> El {
            let sn = Snap {
                stage: Stage::Converged,
                device: "Vulkan · A long name of a graphics card".into(),
                ..Default::default()
            };
            el().w_full().h_full().child(status_bar(&Pal::new(true), &sn, cx.window_size().0))
        }
        for width in [480.0, 700.0, 1000.0, 1400.0] {
            let mut rt = Runtime::new(crate::window::init(), view, (width, 400.0), Env::new(true, 1.0));
            rt.frame(0.0);
            let all = rt.elements();
            let edges = |key: &str| {
                all.iter().find(|e| e.key.as_deref() == Some(key)).map(|e| (e.rect[0], e.rect[0] + e.rect[2])).unwrap()
            };
            let (left, right) = (edges("status-left"), edges("status-right"));
            assert_eq!((left.0, right.1), (16.0, width - 16.0), "{width} wide");
            assert!(left.1 < right.0, "{width} wide");
        }
    }
}
