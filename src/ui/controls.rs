//! The controls that the window is made of: texts, buttons, switches, sliders and lists.

use crate::theme::{self, Pal};
use crate::ui::icons::{CHECK, CHEVRON, ICON_ALONE, ICON_SMALL, icon};
use crate::window::{Menu, S};
use rune::tok::TextStyle;
use rune::{Align, Color, El, ScrollSpec, Side, Tx, col, el, row, text};

pub fn ts(size: f32, weight: f32) -> TextStyle {
    TextStyle::new(size, weight)
}

pub fn label(s: impl Into<String>, p: &Pal) -> El {
    text(s.into()).font(ts(13.0, 400.0)).color(p.text)
}

pub fn muted(s: impl Into<String>, size: f32, p: &Pal) -> El {
    text(s.into()).font(ts(size, 400.0)).color(p.muted)
}

pub fn bold(s: impl Into<String>, size: f32, p: &Pal) -> El {
    text(s.into()).font(ts(size, 600.0)).color(p.text)
}

/// A box over the window: a menu, a popover or a dialog.
pub fn popup(p: &Pal, key: &'static str, radius: f32) -> El {
    col().key(key).fill(p.menu).border(1.0, p.border).radius(radius).shadow(6.0, 24.0, p.shadow)
}

/// A dialog in the middle of the window, `top` below its upper edge; the rest of the window is dimmed.
pub fn over_window(p: &Pal, key: &'static str, top: f32, dialog: El) -> El {
    el().key(key).absolute(0.0, 0.0).w_full().h_full().pt(top).center().fill(p.dim).child(dialog)
}

pub fn outline_button(p: &Pal, key: &'static str) -> El {
    el().key(key)
        .h(32.0)
        .radius(6.0)
        .border(1.0, p.button_border)
        .fill(p.button)
        .hover(p.hover)
        .role("button")
        .focusable(true)
        .center_y()
}

pub fn icon_button(
    p: &Pal,
    key: &'static str,
    name: &'static str,
    d: &str,
    f: impl Fn(&mut S, &mut Tx) + 'static,
) -> El {
    outline_button(p, key).label(name).help(name).w(32.0).center().on_press(f).child(icon(d, p.text, ICON_ALONE))
}

/// An icon button of less than the usual size, with a smaller icon.
pub fn small_icon_button(
    p: &Pal,
    key: &'static str,
    name: &'static str,
    d: &str,
    size: f32,
    f: impl Fn(&mut S, &mut Tx) + 'static,
) -> El {
    outline_button(p, key)
        .label(name)
        .help(name)
        .size(size, size)
        .center()
        .on_press(f)
        .child(icon(d, p.text, ICON_SMALL))
}

/// The width of one line of text as it is drawn.
pub fn text_w(t: &str, style: TextStyle) -> f32 {
    rune::text::measure_byte_x_with(t, t.len(), style, Default::default()).ceil()
}

pub fn toggle_menu(s: &mut S, which: Menu) {
    s.menu = if s.menu == Some(which) { None } else { Some(which) };
}

/// The edge of a control, lit while its menu is open.
pub fn edge(p: &Pal, open: bool) -> Color {
    if open { Color::srgb(theme::DOT_REFINING) } else { p.button_border }
}

/// One choice of a `segmented` switch: its name, whether it is in force, and what a press does.
pub struct Cell(String, bool, Box<dyn Fn(&mut S, &mut Tx)>);

pub fn cell(name: impl Into<String>, active: bool, press: impl Fn(&mut S, &mut Tx) + 'static) -> Cell {
    Cell(name.into(), active, Box::new(press))
}

/// A switch with several choices. With `fill` it takes its row's width and its cells share it equally.
pub fn segmented(p: &Pal, id: &'static str, fill: bool, cells: impl IntoIterator<Item = Cell>) -> El {
    let mut r =
        row().key(id).padding(2.0).gap(2.0).radius(6.0).border(1.0, p.button_border).fill(p.button).h(30.0).center_y();
    if fill {
        r = r.w_full();
    }
    for (i, Cell(name, active, press)) in cells.into_iter().enumerate() {
        let cell = el()
            .key(format!("{id}-{i}"))
            .role("button")
            .label(name.clone())
            .focusable(true)
            .h(24.0)
            .center()
            .radius(4.0)
            .fill(if active { Color::srgb(theme::ACCENT) } else { Color::TRANSPARENT })
            .hover(if active { Color::TRANSPARENT } else { p.hover })
            .on_press(press)
            .child(text(name).font(ts(12.0, if active { 600.0 } else { 400.0 })).color(if active {
                Color::WHITE
            } else {
                p.muted
            }));
        r = r.child(if fill { cell.grow(1.0).flex_basis(0.0).px(4.0) } else { cell.px(10.0) });
    }
    r
}

/// An on/off switch.
pub fn switch(
    p: &Pal,
    key: impl Into<String>,
    name: impl Into<String>,
    on: bool,
    press: impl Fn(&mut S, &mut Tx) + 'static,
) -> El {
    el().key(key.into())
        .role("switch")
        .label(name.into())
        .checked(on)
        .focusable(true)
        .size(36.0, 20.0)
        .radius(10.0)
        .fill(if on { Color::srgb(theme::ACCENT) } else { p.track })
        .on_press(press)
        .child(
            el().key("knob").size(16.0, 16.0).radius(8.0).fill(Color::WHITE).absolute(if on { 18.0 } else { 2.0 }, 2.0),
        )
}

/// The text of a number, with digits of equal width.
pub fn digits(s: String, color: Color) -> El {
    text(s).font(TextStyle { features: "'tnum' 1", ..ts(12.0, 400.0) }).color(color)
}

/// A slider's value, the ends of its range and the step of its keys.
#[derive(Clone, Copy)]
pub struct Dial {
    pub value: f32,
    pub range: (f32, f32),
    pub step: f32,
}

/// A horizontal slider. `drag` gets the value under the pointer, `set` the one from the keyboard: an arrow key moves
/// by a step, Page Up and Page Down by ten, Home and End to the ends.
pub fn slider(
    p: &Pal,
    key: &'static str,
    name: &str,
    dial: Dial,
    drag: impl Fn(&mut S, &mut rune::Drag, f32) + 'static,
    set: impl Fn(f32) + Clone + 'static,
) -> El {
    let Dial { value, range, step } = dial;
    let (w, h, knob, bar) = (190.0f32, 20.0f32, 16.0f32, 4.0f32);
    let travel = w - knob;
    let at = ((value - range.0) / (range.1 - range.0)).clamp(0.0, 1.0) * travel;
    let to_end = set.clone();
    el().key(key)
        .role("slider")
        .label(name.to_string())
        .size(w, h)
        .on_drag(move |s: &mut S, d: &mut rune::Drag, tx: &mut Tx| {
            tx.live_only();
            let to = range.0 + ((d.x - knob / 2.0) / travel).clamp(0.0, 1.0) * (range.1 - range.0);
            drag(s, d, to);
        })
        .range_value(value as f64, range.0 as f64, range.1 as f64)
        .on_step(move |_: &mut S, n: i32, _: &mut Tx| {
            set((((value / step).round() + n as f32) * step).clamp(range.0, range.1))
        })
        .on_step_limit(move |_: &mut S, last: bool, _: &mut Tx| to_end(if last { range.1 } else { range.0 }))
        .child(el().key("track").size(w, bar).absolute(0.0, (h - bar) / 2.0).radius(bar / 2.0).fill(p.track))
        .child(
            el().key("fill")
                .size(knob / 2.0 + at, bar)
                .absolute(0.0, (h - bar) / 2.0)
                .radius(bar / 2.0)
                .fill(Color::srgb(theme::ACCENT)),
        )
        .child(
            el().key("knob")
                .size(knob, knob)
                .absolute(at, (h - knob) / 2.0)
                .radius(knob / 2.0)
                .fill(Color::WHITE)
                .border(0.5, p.border),
        )
}

/// A button that shows the value in force, cut to its width, and opens its list.
pub fn drop_button(p: &Pal, key: String, label: String, shown: String, open: bool) -> El {
    row()
        .key(key)
        .role("button")
        .label(label)
        .focusable(true)
        .h(28.0)
        .pl(10.0)
        .pr(8.0)
        .gap(8.0)
        .center_y()
        .radius(6.0)
        .border(1.0, edge(p, open))
        .hover(p.hover)
        .child(el().grow(1.0).shrink().child(text(shown).font(ts(12.0, 400.0)).color(p.text).truncate()))
        .child(icon(CHEVRON, p.text, ICON_SMALL))
}

/// A list's names, which of them is in force, and what picking one does.
pub type Items = Vec<(String, bool, Box<dyn Fn()>, &'static str)>;

/// A list under the control `anchor`: a name, whether it is in force, what picking it does, and a hint or "".
pub fn choice_list(p: &Pal, anchor: String, width: f32, items: Items) -> El {
    let mut m = popup(p, "choice-menu", 8.0)
        .role("listbox")
        .focus_group()
        .w(width)
        .padding(6.0)
        .anchored_fit(anchor, Side::Bottom, Align::Start, 4.0)
        .scroll(ScrollSpec::default())
        .modal(true, |s: &mut S| s.all_menu = None);
    for (i, (name, sel, pick, hint)) in items.into_iter().enumerate() {
        let r = row()
            .key(format!("choice-{i}"))
            .role("option")
            .label(name.clone())
            .focusable(true)
            .min_h(28.0)
            .py(4.0)
            .px(8.0)
            .gap(8.0)
            .center_y()
            .justify_between()
            .radius(5.0)
            .fill(if sel { p.surface2 } else { Color::TRANSPARENT })
            .hover(p.hover)
            .on_press(move |s: &mut S, _: &mut Tx| {
                s.all_menu = None;
                pick();
            })
            .child(
                el().grow(1.0)
                    .shrink()
                    .child(text(name).font(ts(12.0, if sel { 600.0 } else { 400.0 })).color(p.text).wrap()),
            );
        let r = if hint.is_empty() { r } else { r.help(hint) };
        m = m.child(if sel { r.child(icon(CHECK, p.link, ICON_SMALL)) } else { r });
    }
    m
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Cx, Env, Key, KeyEvent, Mods, Runtime};
    use std::sync::Mutex;

    #[test]
    fn a_long_list_of_choices_stays_in_the_window() {
        fn view(_: &S, _: &mut Cx<S>) -> El {
            let items = (0..60).map(|i| (format!("View {i}"), i == 0, Box::new(|| {}) as Box<dyn Fn()>, "")).collect();
            let button = el().key("button").absolute(16.0, 200.0).size(190.0, 28.0);
            el().w_full().h_full().child(button).child(choice_list(&Pal::new(true), "button".into(), 190.0, items))
        }
        let mut rt = Runtime::new(crate::window::init(), view, (640.0, 480.0), Env::new(true, 1.0));
        rt.frame(0.0);
        rt.frame(0.1);
        rt.update(|_, tx| tx.focus("choice-0", true));
        rt.frame(0.2);
        rt.key(KeyEvent { key: Key::End, mods: Mods::NONE });
        (3..20).for_each(|i| _ = rt.frame(i as f64 / 10.0));
        let all = rt.elements();
        let of = |key: &str| all.iter().find(|e| e.key.as_deref() == Some(key)).unwrap();
        let (list, last) = (of("choice-menu").rect, of("choice-59"));
        assert!(list[1] >= 228.0 && list[1] + list[3] <= 480.0, "{list:?}");
        assert!(last.focused && last.rect[1] >= list[1], "{:?}", last.rect);
        assert!(last.rect[1] + last.rect[3] <= list[1] + list[3], "{:?} in {list:?}", last.rect);
    }

    #[test]
    fn a_slider_moves_with_the_keys() {
        static VAL: Mutex<f32> = Mutex::new(1.0);
        fn view(_: &S, _: &mut Cx<S>) -> El {
            let dial = Dial { value: *VAL.lock().unwrap(), range: (0.0, 10.0), step: 0.5 };
            el().child(slider(&Pal::new(true), "slider", "A value", dial, |_, _, _| {}, |v| *VAL.lock().unwrap() = v))
        }
        let mut rt = Runtime::new(crate::window::init(), view, (200.0, 40.0), Env::new(true, 1.0));
        rt.frame(0.0);
        rt.update(|_, tx| tx.focus("slider", true));
        rt.frame(0.0);
        for (key, want) in [
            (Key::Right, 1.5),
            (Key::Up, 2.0),
            (Key::Left, 1.5),
            (Key::PageUp, 6.5),
            (Key::PageUp, 10.0),
            (Key::Home, 0.0),
            (Key::Down, 0.0),
            (Key::End, 10.0),
        ] {
            rt.key(KeyEvent { key: key.clone(), mods: Mods::NONE });
            rt.frame(0.0);
            assert_eq!(*VAL.lock().unwrap(), want, "after {key:?}");
        }
    }
}
