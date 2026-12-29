//! The header: the logo, the buttons that open and save, the open file's name, and the menu of Open.

use crate::app::app;
use crate::theme::Pal;
use crate::ui::HEADER_H;
use crate::ui::controls::{bold, edge, icon_button, label, muted, outline_button, popup, text_w, toggle_menu, ts};
use crate::ui::file_dialogs::{open_dialog, save_dialog};
use crate::ui::icons::{
    CHEVRON, FOLDER, ICON_ALONE, ICON_BESIDE, ICON_SMALL, INFO, RELOAD, SAMPLES, SAVE, SLIDERS, icon,
};
use crate::window::{Menu, S};
use crate::{about, scene};
use rune::{Align, Cx, El, Side, Tx, el, row, text};

fn dir_label(path: &std::path::Path) -> (String, String) {
    let (dir, name) = scene::split_path(path);
    // The last two folders are enough to place a file.
    let parts: Vec<&str> = dir.trim_end_matches('/').split('/').filter(|x| !x.is_empty()).collect();
    let n = parts.len();
    let short = if n == 0 {
        String::new()
    } else if n <= 2 {
        format!("{}/", parts.join("/"))
    } else {
        format!(".../{}/", parts[n - 2..].join("/"))
    };
    (short, name)
}

pub fn header(s: &S, p: &Pal, cx: &mut Cx<S>, file: Option<&scene::Loaded>) -> El {
    // The window's own buttons are at the left end on macOS, else at the right; full screen has none.
    let ins = cx.chrome_insets();
    let (leading, trailing) = (ins.leading, if ins.trailing > 0.0 { ins.trailing + FRAME_SPACE } else { 16.0 });
    let width = cx.window_size().0;
    let names = file.map(|f| dir_label(&f.path));
    let (dir_w, name_w) =
        names.as_ref().map_or((0.0, 0.0), |(dir, name)| (text_w(dir, ts(13.0, 400.0)), text_w(name, ts(13.0, 600.0))));
    // The free space between the buttons, and the part of it that is centred in the window.
    let lo_words = leading + button_w("Open") + OPEN_MORE + button_w("Save image") + HEADER_LEFT + HEADER_SPACE;
    let lo_icons = leading + 2.0 * 32.0 + OPEN_MORE + HEADER_LEFT + HEADER_SPACE;
    let hi = width - trailing - HEADER_RIGHT - HEADER_SPACE;
    let centred = |lo: f32| width - 2.0 * lo.max(width - hi);
    // The words go when the centred path, or without a file the buttons, would not fit beside them.
    let narrow = if file.is_some() { dir_w + name_w > centred(lo_words) } else { lo_words > hi + HEADER_SPACE };
    let word = |w: El| if narrow { el() } else { w };
    let gap = if narrow { 0.0 } else { 8.0 };
    let square = |b: El| if narrow { b.w(32.0).center() } else { b.px(12.0) };
    let logo = {
        let px = if p.dark { &s.logo_white } else { &s.logo_black };
        el().key("logo").size(LOGO_W, 20.0).pixels(px).label("PrismRT")
    };
    // The left part of the split button; `open_control` gives it its border.
    let open = row()
        .key("open-btn")
        .role("button")
        .focusable(true)
        .h(32.0)
        .center_y()
        .hover(p.hover)
        .press_fill(p.surface2)
        .gap(gap)
        .label("Open")
        .help(file.map_or("Open a file".into(), |f| format!("Open a file. On screen: {}", dir_label(&f.path).1)))
        .on_press(|_: &mut S, tx: &mut Tx| open_dialog(tx))
        .child(icon(FOLDER, p.text, if narrow { ICON_ALONE } else { ICON_BESIDE }))
        .child(word(label("Open", p)));
    let open = if narrow { open.w(32.0).justify_center() } else { open.px(13.0) };
    let can_save = file.is_some() && s.snap.stage.has_picture();
    let save = {
        let b = square(outline_button(p, "save-btn"))
            .gap(gap)
            .label("Save image")
            .help(format!("Save the picture as PNG, JPEG or OpenEXR ({COMMAND}+S)"))
            .child(icon(SAVE, if can_save { p.text } else { p.muted }, if narrow { ICON_ALONE } else { ICON_BESIDE }))
            .child(word(text("Save image").font(ts(13.0, 400.0)).color(if can_save { p.text } else { p.muted })));
        if can_save { b.on_press(save_dialog) } else { b.disabled(true).opacity(0.6) }
    };
    // The path is centred in the window. A smaller one drops the folder, then moves the name off the middle
    // to stay between the buttons, then cuts it with an ellipsis, then drops it.
    let lo = if narrow { lo_icons } else { lo_words };
    let center = names.filter(|_| hi - lo >= NAME_MIN).map(|(dir, name)| {
        let with_dir = dir_w + name_w <= centred(lo);
        let fits = if with_dir { dir_w + name_w } else { name_w } <= centred(lo);
        let (x, w) = if fits { ((width - centred(lo)) / 2.0, centred(lo)) } else { (lo, hi - lo) };
        let mut r = row().key("file-label").max_w(w);
        if with_dir {
            r = r.child(muted(dir, 13.0, p));
        }
        let r = r.child(el().max_w(w).child(bold(name, 13.0, p).truncate()));
        let slot = row().absolute(x, 0.0).w(w).h(HEADER_H).center_y().inert();
        let slot = if fits {
            slot.justify_center()
        } else if lo > width - hi {
            slot.justify_start()
        } else {
            slot.justify_end()
        };
        slot.child(r)
    });
    let mut h = row()
        .key("header")
        .w_full()
        .h(HEADER_H)
        .center_y()
        .gap(HEADER_SPACE)
        .pl(leading + HEADER_SPACE)
        .pr(trailing)
        .fill(p.surface)
        .window_drag()
        .child(logo)
        .child(open_control(p, open, s.menu == Some(Menu::Open)))
        .child(save)
        // Pushes the right-hand buttons to the end; no gap of its own.
        .child(el().grow(1.0).ml(-HEADER_SPACE));
    h = h
        .child(icon_button(p, "settings-btn", "Render settings", SLIDERS, |s, _| toggle_menu(s, Menu::Settings)))
        .child(icon_button(p, "about-btn", "About", INFO, |s: &mut S, _| about::open(s)));
    match center {
        Some(c) => h.child(c),
        None => h,
    }
}

/// The extra space before the window's own buttons at the right: the round ones of a Linux frame start at the edge
/// of the room they take, Windows' have a margin of their own.
const FRAME_SPACE: f32 = if cfg!(target_os = "linux") { 8.0 } else { 0.0 };

/// The space between the header's parts.
const HEADER_SPACE: f32 = 16.0;
const LOGO_W: f32 = 20.0 * 640.0 / 141.0;
/// The header's left padding, the logo and the gaps after it and after Open.
const HEADER_LEFT: f32 = HEADER_SPACE + LOGO_W + 2.0 * HEADER_SPACE;
/// The least width for the file's name.
const NAME_MIN: f32 = 60.0;
/// The header's right-hand buttons and the gaps between them.
const HEADER_RIGHT: f32 = 2.0 * 32.0 + HEADER_SPACE;

/// What the Open button's menu arrow adds to its width: a divider and the arrow's cell.
const OPEN_MORE: f32 = 1.0 + 24.0;

/// A header button with its word: border, padding, icon, gap and the word.
fn button_w(word: &str) -> f32 {
    2.0 * (1.0 + 12.0) + ICON_BESIDE + 8.0 + text_w(word, ts(13.0, 400.0))
}

/// The Open button and the arrow of its menu: one border, a divider between the two.
fn open_control(p: &Pal, open: El, menu: bool) -> El {
    let more = el()
        .key("open-more")
        .role("button")
        .label("More ways to open")
        .help("More ways to open")
        .focusable(true)
        .w(OPEN_MORE - 1.0)
        .h(32.0)
        .center()
        .hover(p.hover)
        .press_fill(p.surface2)
        .on_press(|s: &mut S, tx: &mut Tx| {
            toggle_menu(s, Menu::Open);
            if s.menu.is_some() {
                tx.focus("open-menu-file", false);
            }
        })
        .child(icon(CHEVRON, p.text, ICON_SMALL));
    row()
        .key("open-split")
        .h(32.0)
        .gap(0.0)
        .radius(6.0)
        .border(1.0, edge(p, menu))
        .fill(p.button)
        .clip_rounded(6.0)
        .center_y()
        .child(open)
        .child(el().w(1.0).h(32.0).fill(p.button_border))
        .child(more)
}

/// The platform's name of its command key.
const COMMAND: &str = if cfg!(target_os = "macos") { "Cmd" } else { "Ctrl" };

pub fn open_menu(p: &Pal, has_file: bool, has_samples: bool) -> El {
    let item = |key: &'static str, glyph: &str, name: &'static str, keys: String, enabled: bool| {
        let r = row()
            .key(key)
            .role("menuitem")
            .label(name)
            .focusable(true)
            .h(30.0)
            .px(8.0)
            .gap(8.0)
            .center_y()
            .radius(5.0)
            .child(icon(glyph, p.text, ICON_SMALL))
            .child(el().grow(1.0).child(text(name).font(ts(12.0, 400.0)).color(p.text)))
            .child(muted(keys, 11.0, p));
        if enabled { r.hover(p.hover).press_fill(p.surface2) } else { r.disabled(true).opacity(0.5) }
    };
    let file = item("open-menu-file", FOLDER, "Open file…", format!("{COMMAND}+O"), true).on_press(
        |s: &mut S, tx: &mut Tx| {
            s.menu = None;
            open_dialog(tx);
        },
    );
    let reload = item("open-menu-reload", RELOAD, "Reload file", format!("{COMMAND}+R"), has_file);
    let reload = if has_file {
        reload.on_press(|s: &mut S, _: &mut Tx| {
            s.menu = None;
            app().reload();
        })
    } else {
        reload
    };
    let sample = item("open-menu-sample", SAMPLES, "Open sample scene…", String::new(), has_samples);
    let sample = if has_samples {
        sample.on_press(|s: &mut S, _: &mut Tx| {
            s.menu = None;
            s.samples_open = true;
        })
    } else {
        sample
    };
    popup(p, "menu", 8.0)
        .role("menu")
        .label("Open")
        .focus_group()
        .w(240.0)
        .padding(6.0)
        .anchored("open-split", Side::Bottom, Align::Start, 6.0)
        .modal(true, |s: &mut S| s.menu = None)
        .child(file)
        .child(reload)
        .child(sample)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::samples::sample_scenes;
    use crate::ui::{view, window_open};
    use rune::{Env, Key, KeyEvent, Mods, Runtime};
    use std::sync::Mutex;

    #[test]
    fn a_narrow_window_shows_every_header_button() {
        // The window's own buttons take one end of the header, but not in full screen: their width at the left
        // and at the right, then the margins that the header keeps there.
        const WINDOWS: [f32; 4] = [0.0, 138.0, 16.0, 138.0 + FRAME_SPACE];
        const MACOS: [f32; 4] = [76.0, 0.0, 92.0, 16.0];
        const FULL_SCREEN: [f32; 4] = [0.0, 0.0, 16.0, 16.0];
        const NAMES: [&str; 4] = [
            "a.usda",
            "CornellBox/CornellBox.usda",
            "Szenen/Küche/Ölgemälde über der Tür.usda",
            "scenes/a scene with a very long name that goes on and on and on.usda",
        ];
        static NAME: Mutex<&str> = Mutex::new("");
        fn closed(s: &S, cx: &mut Cx<S>) -> El {
            header(s, &Pal::new(true), cx, None)
        }
        fn open(s: &S, cx: &mut Cx<S>) -> El {
            header(s, &Pal::new(true), cx, Some(&crate::testing::file(*NAME.lock().unwrap())))
        }
        let views = std::iter::once((closed as fn(&S, &mut Cx<S>) -> El, None))
            .chain(NAMES.map(|n| (open as fn(&S, &mut Cx<S>) -> El, Some(n))));
        for ((view, file), [left, right, from, margin]) in
            views.flat_map(|v| [WINDOWS, MACOS, FULL_SCREEN].map(|c| (v, c)))
        {
            *NAME.lock().unwrap() = file.unwrap_or("");
            // Where the words leave and where the folder first shows again, as the window grows.
            let (mut words_from, mut dir_from) = (None, None);
            // One window per case, resized: a new one for every width is slow.
            let mut rt = Runtime::new(crate::window::init(), view, (640.0, 400.0), Env::new(true, 1.0));
            rt.set_chrome_insets(rune::ChromeInsets::new(left, right, HEADER_H));
            for width in (640..=1600).step_by(10).map(|w| w as f32) {
                let at = format!("{file:?}, {width} wide, buttons {left}/{right}");
                rt.set_viewport((width, 400.0), 1.0);
                rt.frame(0.1);
                let all = rt.elements();
                let find = |key: &str| all.iter().find(|e| e.key.as_deref() == Some(key)).map(|e| e.rect);
                assert!(
                    all.iter().all(|e| [&e.text, &e.label].iter().all(|t| t.as_deref() != Some("Preview"))),
                    "{at}"
                );
                let mut x = from;
                for key in ["logo", "open-split", "save-btn", "settings-btn", "about-btn"] {
                    let r = find(key).unwrap_or_else(|| panic!("no {key}: {at}"));
                    assert!(key != "logo" || r[0] == from, "the logo at {r:?}: {at}");
                    assert!(r[0] >= x && r[2] >= 32.0, "{key} at {r:?}: {at}");
                    x = r[0] + r[2];
                }
                assert_eq!(x, width - margin, "{at}");
                let [split, open_btn, more, save, settings] =
                    ["open-split", "open-btn", "open-more", "save-btn", "settings-btn"].map(|k| find(k).unwrap());
                // The arrow's cell is at the split button's right end, inside its border.
                assert_eq!((more[2], more[0] + more[2], split[3]), (24.0, split[0] + split[2], 32.0), "{at}");
                let words = open_btn[2] > 32.0;
                if words {
                    words_from.get_or_insert(width);
                    assert!(save[2] > 32.0, "{at}");
                } else {
                    assert_eq!(words_from, None, "the words leave a wider window: {at}");
                    assert_eq!([split[2], save[2], save[3]], [32.0 + OPEN_MORE, 32.0, 32.0], "{at}");
                }
                let help =
                    all.iter().find_map(|e| e.help.clone().filter(|_| e.key.as_deref() == Some("open-btn"))).unwrap();
                let Some(file) = file else {
                    assert_eq!(
                        words,
                        button_w("Open")
                            + OPEN_MORE
                            + button_w("Save image")
                            + left
                            + HEADER_LEFT
                            + HEADER_RIGHT
                            + margin
                            + 16.0
                            <= width,
                        "{at}"
                    );
                    continue;
                };
                let (dir, name) = dir_label(std::path::Path::new(file));
                assert!(help.contains(&name), "{at}");
                let (lo, hi) = (save[0] + save[2] + 16.0, settings[0] - 16.0);
                let Some(r) = find("file-label") else {
                    assert!(!words && hi - lo < NAME_MIN, "no path: {at}");
                    continue;
                };
                let (dir_w, name_w) = (text_w(&dir, ts(13.0, 400.0)), text_w(&name, ts(13.0, 600.0)));
                let room = width - 2.0 * lo.max(width - hi);
                assert!(r[0] >= lo && r[0] + r[2] <= hi + 0.5, "the path at {r:?}, free {lo}..{hi}: {at}");
                let with_dir = !dir.is_empty() && r[2] > name_w + 1.0;
                if with_dir {
                    dir_from.get_or_insert(width);
                } else {
                    assert_eq!(dir_from, None, "the folder leaves a wider window: {at}");
                }
                // The words go exactly when the whole path would not fit centred beside them.
                let words_right = lo_with_words(left) - 16.0;
                assert_eq!(words, dir_w + name_w <= width - 2.0 * (words_right + 16.0).max(width - hi), "{at}");
                assert!(!words || with_dir || dir.is_empty(), "{at}");
                if dir_w + name_w <= room || name_w <= room {
                    assert!((r[0] + r[2] / 2.0 - width / 2.0).abs() <= 1.0, "off the middle at {r:?}: {at}");
                }
            }
        }
    }

    fn lo_with_words(leading: f32) -> f32 {
        leading + button_w("Open") + OPEN_MORE + button_w("Save image") + HEADER_LEFT + HEADER_SPACE
    }

    #[test]
    fn the_open_menu_works_with_the_keyboard_and_the_pointer() {
        let _app = crate::testing::one_app();
        let mut rt = Runtime::new(crate::window::init(), view, (900.0, 600.0), Env::new(true, 1.0));
        rt.on_key = Some(crate::on_key);
        let mut t = 0.0;
        let mut frame = |rt: &mut Runtime<S>| {
            t += 0.5;
            rt.frame(t);
        };
        frame(&mut rt);
        let shown = |rt: &Runtime<S>, key: &str| rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key));
        let press = |rt: &mut Runtime<S>, key: Key| rt.key(KeyEvent { key, mods: Mods::NONE });
        rt.click("open-more");
        frame(&mut rt);
        assert_eq!(rt.state.menu, Some(Menu::Open));
        assert!(shown(&rt, "open-menu-file").unwrap().focused, "the menu takes the keys");
        // Nothing is open: there is nothing to read again.
        rt.click("open-menu-reload");
        frame(&mut rt);
        assert_eq!(rt.state.menu, Some(Menu::Open));
        press(&mut rt, Key::Escape);
        frame(&mut rt);
        assert_eq!(rt.state.menu, None);
        // A press outside closes it.
        rt.click("open-more");
        frame(&mut rt);
        rt.pointer_down(700.0, 400.0);
        rt.pointer_up(700.0, 400.0);
        frame(&mut rt);
        assert_eq!(rt.state.menu, None);
        // The sample popup: arrows to its entry, Enter; Escape closes it.
        if !sample_scenes().is_empty() {
            rt.click("open-more");
            frame(&mut rt);
            press(&mut rt, Key::Down);
            frame(&mut rt);
            assert!(shown(&rt, "open-menu-sample").unwrap().focused, "the arrows pass the entry that is off");
            press(&mut rt, Key::Enter);
            frame(&mut rt);
            assert!(rt.state.samples_open && window_open(&rt.state));
            press(&mut rt, Key::Escape);
            frame(&mut rt);
            assert!(!rt.state.samples_open);
        }
        rt.update(|s, _| s.samples_open = true);
        frame(&mut rt);
        assert_eq!(shown(&rt, "samples-popup").is_some(), !sample_scenes().is_empty());
    }
}
