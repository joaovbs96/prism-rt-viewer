//! The page of a window without a file, and the cards of the sample scenes.

use crate::app::app;
use crate::app_menu;
use crate::samples::Sample;
use crate::scene;
use crate::theme::{self, Pal};
use crate::ui::HEADER_H;
use crate::ui::controls::{bold, icon_button, label, muted, outline_button, over_window, popup, ts};
use crate::ui::file_dialogs::open_dialog;
use crate::ui::icons::{CLOSE, FOLDER, ICON_BESIDE, SAMPLES, UPLOAD, icon};
use crate::window::S;
use rune::{Color, El, ScrollSpec, Tx, col, el, row, text};

const CARD: (f32, f32) = (144.0, 154.0);
const CARD_GAP: f32 = 8.0;

/// Cards to a row: two rows when the window has the width for them, at most five across.
fn card_columns(count: usize, width: f32) -> usize {
    let fit = (((width - 32.0 + CARD_GAP) / (CARD.0 + CARD_GAP)) as usize).max(2);
    let wanted = if count <= 3 { count } else { count.div_ceil(2).min(5) };
    wanted.min(fit).max(1)
}

/// The size of the cards' grid.
fn card_grid_size(count: usize, width: f32) -> (f32, f32) {
    let columns = card_columns(count, width);
    let rows = count.div_ceil(columns);
    let span = |n: usize, side: f32| n as f32 * side + n.saturating_sub(1) as f32 * CARD_GAP;
    (span(columns, CARD.0), span(rows, CARD.1))
}

/// The sample scenes with their pictures, on the start page and in their popup.
fn sample_cards(s: &S, p: &Pal, samples: &[Sample], width: f32) -> El {
    let mut grid = col().key("samples").gap(CARD_GAP).items_center();
    let columns = card_columns(samples.len(), width);
    for (r, chunk) in samples.chunks(columns).enumerate() {
        let mut line = row().gap(CARD_GAP);
        for (i, sample) in chunk.iter().enumerate() {
            let path = sample.path.clone();
            let picture = match sample.picture {
                Some(at) => el().size(120.0, 120.0).pixels(&s.thumbs[at]),
                None => el().size(120.0, 120.0).center().fill(p.surface2).child(icon(SAMPLES, p.muted, 32.0)),
            };
            line = line.child(
                col()
                    .key(format!("sample-{}", r * columns + i))
                    .role("button")
                    .label(format!("Open the sample scene {}", sample.name))
                    .focusable(true)
                    .size(CARD.0, CARD.1)
                    .items_center()
                    .gap(6.0)
                    .padding(6.0)
                    .radius(10.0)
                    .hover(p.hover)
                    .on_press(move |s: &mut S, _: &mut Tx| {
                        s.samples_open = false;
                        app().open(path.clone());
                    })
                    .child(el().size(120.0, 120.0).radius(6.0).border(1.0, p.border).clip_rounded(6.0).child(picture))
                    .child(row().w(132.0).h(16.0).center().child(label(&sample.name, p))),
            );
        }
        grid = grid.child(line);
    }
    grid
}

pub fn samples_popup(s: &S, p: &Pal, samples: &[Sample], window: (f32, f32)) -> El {
    let (width, height) = card_grid_size(samples.len(), window.0);
    // The cards scroll in a window too low for them.
    let room = (window.1 - HEADER_H - 92.0).max(CARD.1);
    let cards = col()
        .key("samples-scroll")
        .w(width)
        .h(height.min(room))
        .scroll(ScrollSpec::default())
        .child(sample_cards(s, p, samples, window.0));
    let dialog = popup(p, "samples-popup", 10.0)
        .role("dialog")
        .label("Open a sample scene")
        .modal(true, |s: &mut S| s.samples_open = false)
        .padding(16.0)
        .gap(12.0)
        .child(
            row()
                .gap(24.0)
                .center_y()
                .justify_between()
                .child(bold("Open a sample scene", 13.0, p))
                .child(icon_button(p, "samples-close", "Close", CLOSE, |s: &mut S, _| s.samples_open = false)),
        )
        .child(cards);
    over_window(p, "samples-backdrop", HEADER_H, dialog)
}

pub fn empty_state(s: &S, p: &Pal, error: Option<&str>, hover: bool, samples: &[Sample], window: (f32, f32)) -> El {
    let open = outline_button(p, "empty-open")
        .px(14.0)
        .gap(8.0)
        .label("Open")
        .on_press(|_: &mut S, tx: &mut Tx| open_dialog(tx))
        .child(icon(FOLDER, p.text, ICON_BESIDE))
        .child(label("Open…", p));
    let mut c = col()
        .key("drop-zone")
        .w(520.0)
        .h(260.0)
        .center()
        .gap(10.0)
        .radius(14.0)
        .border(1.5, if hover { p.link } else { p.border })
        .border_dash(8.0, 6.0)
        .fill(if hover { p.hover } else { Color::TRANSPARENT })
        .child(icon(UPLOAD, if hover { p.link } else { p.muted }, 40.0))
        .child(
            text(format!("Drop a {} or Mitsuba file", scene::format_names(scene::offered())))
                .font(ts(18.0, 600.0))
                .color(p.text),
        )
        .child(muted("A .mtlx or .mtl file opens on the shaderball.", 13.0, p))
        .child(el().h(4.0))
        .child(open);
    if let Some(e) = error {
        c = c.child(text(e.to_string()).font(ts(12.0, 500.0)).color(theme::error_text()).w(460.0).wrap());
    }
    let mut page = col().key("empty").center_y().gap(20.0).child(c);
    let mut height = 260.0;
    if let Some(menu) = app_menu::control(s, p, "empty-menu") {
        page = page.child(menu);
        height += 20.0 + app_menu::height(s);
    }
    if !samples.is_empty() {
        let line = || el().grow(1.0).h(1.0).fill(p.border);
        page = page.child(
            row()
                .key("samples-divider")
                .w(520.0)
                .gap(12.0)
                .center_y()
                .child(line())
                .child(muted("or try one of the sample scenes", 12.0, p))
                .child(line()),
        );
        page = page.child(sample_cards(s, p, samples, window.0));
        height += 56.0 + card_grid_size(samples.len(), window.0).1;
    }
    let wrap = el().key("empty-wrap").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0));
    if height <= window.1 - HEADER_H {
        return wrap.center().child(page);
    }
    // A low window: the whole page scrolls, clear of the buttons in its corners.
    wrap.scroll(ScrollSpec::default()).child(col().w_full().items_center().py(60.0).child(page))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Cx, Env, Runtime};
    use std::path::PathBuf;

    #[test]
    fn sample_cards_wrap_for_any_number_and_window() {
        assert_eq!([2, 3, 7, 9].map(|n| card_columns(n, 1280.0)), [2, 3, 4, 5]);
        assert_eq!([7, 9].map(|n| card_columns(n, 640.0)), [4, 4]);
        assert_eq!(card_columns(7, 320.0), 2);
        fn page(s: &S, cx: &mut Cx<S>) -> El {
            let samples: Vec<_> = (0..9)
                .map(|i| Sample { name: format!("Scene {i}"), path: PathBuf::new(), picture: (i < 7).then_some(i) })
                .collect();
            samples_popup(s, &Pal::new(true), &samples, cx.window_size())
        }
        for (w, h) in [(1280.0, 720.0), (640.0, 480.0), (640.0, 400.0)] {
            let mut rt = Runtime::new(crate::window::init(), page, (w, h), Env::new(true, 1.0));
            rt.frame(0.0);
            rt.frame(1.0);
            let all = rt.elements();
            let of = |key: &str| {
                all.iter().find(|e| e.key.as_deref() == Some(key)).unwrap_or_else(|| panic!("no {key}")).rect
            };
            let dialog = of("samples-popup");
            assert!(
                dialog[0] >= 0.0 && dialog[0] + dialog[2] <= w && dialog[1] >= HEADER_H && dialog[1] + dialog[3] <= h,
                "{w}x{h}: {dialog:?}"
            );
            let columns = card_columns(9, w);
            // Full rows share their columns; a shorter last one sits in their middle.
            for first in (0..9).step_by(columns) {
                let last = (first + columns).min(9) - 1;
                let (a, b) = (of(&format!("sample-{first}")), of(&format!("sample-{last}")));
                let middle = (a[0] + b[0] + b[2]) / 2.0;
                assert!(
                    (middle - (dialog[0] + dialog[2] / 2.0)).abs() <= 1.0,
                    "{w}x{h}: row of card {first}: {a:?} {b:?}"
                );
                assert_eq!(a[1], b[1], "{w}x{h}: row of card {first}");
            }
        }
    }
}
