//! The quick settings under their button in the header.

use crate::app::app;
use crate::picture::{self, Size};
use crate::scene::Kind;
use crate::settings::{Defaults, Desc, RenderSettings};
use crate::theme::{Choice, Pal};
use crate::ui::controls::{
    Dial, Items, bold, cell, digits, drop_button, label, muted, outline_button, popup, segmented, slider, switch,
};
use crate::ui::icons::{ICON_BESIDE, LIST, RESTORE, icon};
use crate::ui::setting::{
    HEIGHT_KEY, VIEW_KEY, WIDTH_KEY, choice_label, choice_name, commit_edit, described, listed, pick_button,
    put_setting, side_desc, value_field,
};
use crate::ui::settings_window::open_all_settings;
use crate::window::{S, set_theme};
use rune::{Align, El, Phase, Side, Tx, col, el, row};
use serde_json::{Value, json};

/// A press that applies the settings in force with one change.
fn apply(st: &RenderSettings, change: impl FnOnce(&mut RenderSettings)) -> impl Fn(&mut S, &mut Tx) + 'static {
    let mut new = st.clone();
    change(&mut new);
    move |_: &mut S, _: &mut Tx| app().apply_settings(new.clone())
}

pub fn settings_popover(s: &S, p: &Pal, st: &RenderSettings, df: &Defaults) -> El {
    // Keyed: rows such as View come once the host has listed their names.
    let setting =
        |title: &str, body: El| col().key(format!("row-{title}")).gap(6.0).child(muted(title, 12.0, p)).child(body);
    let mut counts = vec![16u32, 64, 256, 1024];
    let samples_now = st.samples_eff(df);
    if let Some(n) = samples_now.filter(|n| !counts.contains(n)) {
        counts.push(n);
        counts.sort();
    }
    let samples = counts.into_iter().map(|n| {
        cell(
            n.to_string(),
            samples_now == Some(n),
            apply(st, |new| RenderSettings::set(&mut new.samples, n, &df.samples)),
        )
    });
    let samples = segmented(p, "samples", true, samples);
    let on = st.denoise_eff(df).unwrap_or(false);
    let denoise =
        switch(p, "denoise", "Denoise", on, apply(st, |new| RenderSettings::set(&mut new.denoise, !on, &df.denoise)));
    let preview_now = st.preview_eff(df);
    let preview = ["filtered", "pathTraced"].map(|m| {
        let press = apply(st, |new| RenderSettings::set(&mut new.preview, m.to_string(), &df.preview));
        cell(choice_name("prism:preview:mode", m), preview_now.as_deref() == Some(m), press)
    });
    let preview = segmented(p, "preview", true, preview);
    let min_scale = {
        let scale_now = st.min_scale_eff(df);
        let min_default = df.min_scale;
        let base = st.clone();
        let set = move |v: f32| {
            let mut new = base.clone();
            RenderSettings::set(&mut new.min_scale, v, &min_default);
            app().apply_settings(new);
        };
        let drag = set.clone();
        let dial = Dial { value: scale_now.unwrap_or(0.1), range: (0.1, 1.0), step: 0.05 };
        row()
            .key("minscale-control")
            .gap(10.0)
            .center_y()
            .child(slider(
                p,
                "minscale-slider",
                "Preview minimum size",
                dial,
                move |_, _, v| drag((v * 20.0).round() / 20.0),
                set,
            ))
            .child(digits(scale_now.map(|v| format!("{v:.2}")).unwrap_or_else(|| "default".into()), p.muted).w(36.0))
    };
    let backdrop = backdrop_section(p, st, df);
    let themes = [Choice::System, Choice::Dark, Choice::Light]
        .map(|c| cell(c.label(), s.theme == c, move |s, tx| set_theme(s, c, tx)));
    let themes = segmented(p, "theme", true, themes);
    popup(p, "settings-menu", 10.0)
        .role("dialog")
        .label("Render settings")
        .w(320.0)
        .padding(14.0)
        .gap(14.0)
        .anchored("settings-btn", Side::Bottom, Align::End, 6.0)
        .modal(true, |s: &mut S| {
            s.menu = None;
            s.all_menu = None;
            s.all_edit = None;
        })
        .child(bold("Render settings", 13.0, p))
        .child(setting("Samples", samples))
        .child(row().justify_between().center_y().child(muted("Denoise", 12.0, p)).child(denoise))
        .child(setting("Resolution", size_control(s, p)))
        .child(match listed(VIEW_KEY) {
            Some(choices) => {
                let now = choices.iter().find(|c| c.current).map(choice_label).unwrap_or_else(|| "not set".into());
                setting("View", pick_button(s, p, QUICK_VIEW.into(), QUICK_VIEW.into(), "View".into(), now, &choices))
            }
            None => el().key("no-view").absolute(0.0, 0.0),
        })
        .child(match described(EXPOSURE_KEY) {
            Some(d) => setting("Exposure", exposure_control(s, p, st, &d)),
            None => el().key("no-exposure").absolute(0.0, 0.0),
        })
        .child(setting("Preview while moving", preview))
        .child(setting("Preview minimum size", min_scale))
        .child(backdrop)
        .child(setting("Theme", themes))
        .child(el().w_full().h(1.0).fill(p.border))
        .child(settings_end(p, st, app().reset_target()))
}

/// The picture's size, the open scene's own resolution, and the frame, which a custom size starts from.
fn sizes() -> (Size, Option<(u32, u32)>, (u32, u32)) {
    let c = app().core.lock().unwrap();
    let file = c.file.as_ref().filter(|f| f.kind == Kind::Scene).and_then(|f| f.resolution);
    (c.size(), file, c.layout_px.map_or((1280, 720), |v| (v.0, v.1)))
}

/// The picture's size: the window's, the file's, a usual one, or typed.
fn size_control(s: &S, p: &Pal) -> El {
    let (now, file, frame) = sizes();
    let open = s.all_menu.as_deref() == Some(QUICK_SIZE);
    let shown = size_name(now, file);
    let at = size_choices(file, frame).iter().position(|c| *c == now).unwrap_or(0);
    let button = drop_button(p, QUICK_SIZE.into(), format!("Resolution {shown}"), shown, open).on_press(
        move |s: &mut S, tx: &mut Tx| {
            commit_edit(s);
            let open = s.all_menu.as_deref() != Some(QUICK_SIZE);
            s.all_menu = open.then(|| QUICK_SIZE.into());
            if open {
                tx.focus(format!("choice-{at}"), false);
            }
        },
    );
    let Size::Custom(w, h) = now else { return button };
    let side = |key: &str, name: &str, n: u32| value_field(s, p, &side_desc(key, name), n.to_string(), 84.0);
    col().gap(8.0).child(button).child(
        row()
            .gap(8.0)
            .center_y()
            .child(side(WIDTH_KEY, "Width", w))
            .child(muted("×", 12.0, p))
            .child(side(HEIGHT_KEY, "Height", h)),
    )
}

/// The list's entries; `frame` is what a custom size starts from.
fn size_choices(file: Option<(u32, u32)>, frame: (u32, u32)) -> Vec<Size> {
    let mut v = vec![Size::Fill, Size::Fit];
    v.extend(file.map(|_| Size::File));
    v.extend(picture::SIZES.iter().map(|&(w, h)| Size::Fixed(w, h)));
    v.push(Size::Custom(frame.0, frame.1));
    v
}

fn size_name(size: Size, file: Option<(u32, u32)>) -> String {
    match (size, file) {
        (Size::File, Some((w, h))) if picture::fits(w, h) => format!("From file ({w} × {h})"),
        (Size::File, Some((w, h))) => format!("From file ({w} × {h}) (not available)"),
        (Size::Fill, _) => "Fill window".into(),
        (Size::Fit | Size::File, _) => "Fit window".into(),
        (Size::Fixed(w, h), _) => format!("{w} × {h}"),
        (Size::Custom(..), _) => "Custom".into(),
    }
}

pub fn size_items() -> Items {
    let (now, file, frame) = sizes();
    size_choices(file, frame)
        .into_iter()
        .map(|c| {
            // A custom size in force stays as typed.
            let current = c == now || matches!((c, now), (Size::Custom(..), Size::Custom(..)));
            let refused = c == Size::File && file.is_some_and(|(w, h)| !picture::fits(w, h));
            let pick: Box<dyn Fn()> =
                if current || refused { Box::new(|| {}) } else { Box::new(move || app().set_size(c)) };
            (size_name(c, file), current, pick, size_hint(c))
        })
        .collect()
}

fn size_hint(size: Size) -> &'static str {
    match size {
        Size::Fill => "The window's size and shape, without borders: a camera shows more than its own frame",
        Size::Fit => "The camera's shape, as large as the window allows",
        _ => "",
    }
}

/// The popover's last row: the reset, when something is set, and the way to all settings, in equal halves.
fn settings_end(p: &Pal, st: &RenderSettings, (target, tip): (RenderSettings, &str)) -> El {
    let half = |key: &'static str, name: &'static str| {
        outline_button(p, key).grow(1.0).flex_basis(0.0).px(4.0).gap(8.0).justify_center().label(name)
    };
    let mut r = row().w_full().gap(8.0);
    if st.differs(&target) || app().core.lock().unwrap().size.is_some() {
        r = r.child(
            half("settings-reset", "Reset changes")
                .help(tip)
                .on_press(|s: &mut S, _: &mut Tx| {
                    // A value that is being typed goes too.
                    s.all_edit = None;
                    app().reset_settings();
                })
                .child(icon(RESTORE, p.text, ICON_BESIDE))
                .child(label("Reset changes", p)),
        );
    }
    r.child(
        half("settings-all", "All settings")
            .on_press(|s: &mut S, _: &mut Tx| open_all_settings(s))
            .child(icon(LIST, p.text, ICON_BESIDE))
            .child(label("All settings…", p)),
    )
}

/// The studio backdrop: an on/off switch, its style and shape, and the turn about the up axis.
/// Each control stores an override only when it differs from the delegate's default.
fn backdrop_section(p: &Pal, st: &RenderSettings, df: &Defaults) -> El {
    let on = st.backdrop_on(df);
    let style = st.backdrop_eff(df);
    let shape = st.backdrop_shape_eff(df);
    let set_style =
        |v: &'static str| apply(st, move |new| RenderSettings::set(&mut new.backdrop, v.into(), &df.backdrop));
    let set_shape = |v: &'static str| {
        apply(st, move |new| RenderSettings::set(&mut new.backdrop_shape, v.into(), &df.backdrop_shape))
    };
    // Switching on picks the light style; switching off returns to `none`.
    let toggle = switch(p, "backdrop", "Backdrop", on, set_style(if on { "none" } else { "light" }));
    let mut c = col()
        .key("backdrop-section")
        .gap(10.0)
        .child(row().justify_between().center_y().child(muted("Backdrop", 12.0, p)).child(toggle));
    if on {
        let styles = segmented(
            p,
            "bd-style",
            true,
            [("Light", "light"), ("Dark", "dark")].map(|(name, v)| cell(name, style == v, set_style(v))),
        );
        let shapes = segmented(
            p,
            "bd-shape",
            true,
            [("Cyclorama", "cyclorama"), ("Wall", "wall")].map(|(name, v)| cell(name, shape == v, set_shape(v))),
        );
        let az = st.backdrop_azimuth_eff(df).clamp(-180.0, 180.0);
        let base = st.clone();
        let az_default = df.backdrop_azimuth;
        let set = move |v: f32| {
            let mut new = base.clone();
            RenderSettings::set(&mut new.backdrop_azimuth, v, &az_default);
            app().apply_settings(new);
        };
        let drag = set.clone();
        let dial = Dial { value: az, range: (-180.0, 180.0), step: 1.0 };
        let azimuth = row()
            .key("bd-azimuth-control")
            .gap(10.0)
            .center_y()
            .child(slider(p, "bd-azimuth", "Backdrop azimuth", dial, move |_, _, v| drag(v.round()), set))
            .child(digits(format!("{az:.0}\u{b0}"), p.muted).w(36.0));
        c = c
            .child(col().gap(6.0).child(muted("Style", 12.0, p)).child(styles))
            .child(col().gap(6.0).child(muted("Shape", 12.0, p)).child(shapes))
            .child(col().gap(6.0).child(muted("Turn", 12.0, p)).child(azimuth));
    }
    c
}

/// The View row of the quick settings: its key, and `all_menu` while its list is open.
pub const QUICK_VIEW: &str = "quick-view";
/// The same for the Resolution row.
pub const QUICK_SIZE: &str = "quick-size";

const EXPOSURE_KEY: &str = "prism:color:exposure";
const EXPOSURE_RANGE: (f32, f32) = (-5.0, 5.0);

/// Exposure in tenths of a stop.
fn tenths(x: f32) -> Value {
    json!((x as f64 * 10.0).round() / 10.0)
}

/// The exposure slider and the value, which can be typed. A double click goes back to how the scene opened.
fn exposure_control(s: &S, p: &Pal, st: &RenderSettings, d: &Desc) -> El {
    let value = st.get(&d.key).unwrap_or_else(|| d.default.clone());
    let dial = Dial { value: value.as_f64().unwrap_or(0.0) as f32, range: EXPOSURE_RANGE, step: 0.1 };
    let opened = app().reset_target().0.get(&d.key);
    let was = d.show(&opened.clone().unwrap_or_else(|| d.default.clone()));
    let (dragged, keyed) = (d.clone(), d.clone());
    let drag = move |s: &mut S, g: &mut rune::Drag, v: f32| {
        if g.phase == Phase::Down {
            s.all_edit = None;
            if g.clicks >= 2 {
                g.data = 1.0;
                put_setting(&dragged, opened.clone());
            }
        }
        // The rest of a double click leaves the value alone.
        if g.data == 0.0 {
            put_setting(&dragged, Some(tenths(v)));
        }
    };
    row()
        .key("exposure-control")
        .gap(10.0)
        .center_y()
        .child(
            slider(p, "exposure-slider", "Exposure", dial, drag, move |v| put_setting(&keyed, Some(tenths(v))))
                .help(format!("Stops. Double-click: back to how the scene opened ({was})")),
        )
        .child(value_field(s, p, d, d.show(&value), 62.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::view;
    use crate::window::Menu;
    use rune::{Cx, Env, Key, KeyEvent, Mods, Runtime, TextEdit};

    #[test]
    fn the_popovers_switches_fill_their_rows_with_equal_cells() {
        let _app = crate::testing::one_app();
        fn page(s: &S, _: &mut Cx<S>) -> El {
            let st = RenderSettings {
                preview: Some("filtered".into()),
                backdrop: Some("light".into()),
                samples: Some(1024),
                ..RenderSettings::new(false)
            };
            // The popover hangs under the header's button.
            col().child(el().key("settings-btn").size(32.0, 32.0).ml(400.0)).child(settings_popover(
                s,
                &Pal::new(true),
                &st,
                &Defaults::default(),
            ))
        }
        for scale in [1.0, 1.25, 1.5] {
            let mut rt = Runtime::new(crate::window::init(), page, (640.0, 900.0), Env::new(true, scale));
            rt.frame(0.0);
            rt.frame(1.0);
            let all = rt.elements();
            let of = |key: &str| all.iter().find(|e| e.key.as_deref() == Some(key));
            for id in ["samples", "preview", "theme", "bd-style", "bd-shape"] {
                let row = of(id).unwrap_or_else(|| panic!("no {id}")).rect;
                let cells: Vec<_> = (0..).map_while(|i| of(&format!("{id}-{i}"))).collect();
                let (first, last) = (cells[0].rect, cells[cells.len() - 1].rect);
                // Border and padding at both ends.
                assert!(
                    row[2] == 292.0 && first[0] - row[0] <= 3.0 && row[0] + row[2] - last[0] - last[2] <= 3.0,
                    "{id} at {scale}: {row:?} {first:?} {last:?}"
                );
                for c in &cells {
                    assert!((c.rect[2] - first[2]).abs() <= 0.5, "{id} at {scale}: {:?} and {first:?}", c.rect);
                    let t = all.iter().find(|e| e.path.starts_with(&format!("{}/", c.path))).unwrap().rect;
                    let middle = |r: [f32; 4]| r[0] + r[2] / 2.0;
                    assert!(
                        t[2] <= c.rect[2] && t[3] < 24.0 && (middle(t) - middle(c.rect)).abs() <= 1.0,
                        "{id} at {scale}: {t:?} in {:?}",
                        c.rect
                    );
                }
            }
        }
    }

    #[test]
    fn reset_and_all_settings_share_the_popovers_last_row() {
        fn page(_: &S, _: &mut Cx<S>) -> El {
            let mut st = RenderSettings::new(false);
            st.samples = Some(7);
            col().w(292.0).child(settings_end(&Pal::new(true), &st, (RenderSettings::new(false), "")))
        }
        for scale in [1.0, 1.25, 1.5] {
            let mut rt = Runtime::new(crate::window::init(), page, (292.0, 100.0), Env::new(true, scale));
            rt.frame(0.0);
            let all = rt.elements();
            let of =
                |key: &str| all.iter().find(|e| e.key.as_deref() == Some(key)).unwrap_or_else(|| panic!("no {key}"));
            let (reset, more) = (of("settings-reset"), of("settings-all"));
            assert_eq!(
                ([reset.rect[0], reset.rect[2], reset.rect[3]], [more.rect[0], more.rect[2], more.rect[3]]),
                ([0.0, 142.0, 32.0], [150.0, 142.0, 32.0]),
                "at {scale}"
            );
            for b in [reset, more] {
                // Icon and word, one line each, centred as a pair inside the button.
                let parts: Vec<_> =
                    all.iter().filter(|e| e.path.starts_with(&format!("{}/", b.path))).map(|e| e.rect).collect();
                let from = parts.iter().map(|r| r[0]).fold(f32::MAX, f32::min) - b.rect[0];
                let to = b.rect[0] + b.rect[2] - parts.iter().map(|r| r[0] + r[2]).fold(0.0, f32::max);
                assert!(from >= 4.0 && (from - to).abs() <= 1.0, "at {scale}: {from} and {to} beside {parts:?}");
                assert!(parts.iter().all(|r| r[3] < 24.0), "at {scale}: {parts:?}");
            }
        }
    }

    #[test]
    fn a_resolution_is_chosen_typed_and_reset() {
        let _app = crate::testing::one_app();
        let mut s = crate::window::init();
        s.menu = Some(Menu::Settings);
        let mut rt = Runtime::new(s, view, (1280.0, 800.0), Env::new(true, 1.0));
        rt.frame(0.0);
        let has = |rt: &Runtime<S>, key: &str| rt.elements().iter().any(|e| e.key.as_deref() == Some(key));
        let size = || app().core.lock().unwrap().size();
        rt.click("quick-size");
        rt.frame(0.0);
        // Fill, Fit, the four usual sizes and Custom; no file, so none of its own.
        assert!(has(&rt, "choice-6") && !has(&rt, "choice-7"));
        rt.click("choice-3");
        rt.frame(0.0);
        assert_eq!(size(), Size::Fixed(1920, 1080));
        rt.click("quick-size");
        rt.frame(0.0);
        rt.click("choice-6");
        rt.frame(0.0);
        assert!(matches!(size(), Size::Custom(..)));
        rt.click("ed-size-width");
        rt.frame(0.0);
        rt.update(|s, _| s.all_edit.as_mut().unwrap().1 = TextEdit::new("7".to_string()));
        rt.frame(0.0);
        rt.update(|s, _| commit_edit(s));
        assert!(matches!(size(), Size::Custom(16, _)), "kept within the limits: {:?}", size());
        rt.frame(0.0);
        for (side, typed) in [("width", "8000"), ("height", "8000")] {
            rt.click(&format!("ed-size-{side}"));
            rt.frame(0.0);
            rt.update(|s, _| s.all_edit.as_mut().unwrap().1 = TextEdit::new(typed.to_string()));
            rt.update(|s, _| commit_edit(s));
            rt.frame(0.0);
        }
        assert!(
            matches!(size(), Size::Custom(w, h) if picture::fits(w, h) && w == 8000 && h == 4147),
            "reduced to what fits: {:?}",
            size()
        );
        rt.click("settings-reset");
        rt.frame(0.0);
        assert_eq!(size(), Size::DEFAULT);
        app().core.lock().unwrap().size_before = None;
    }

    #[test]
    fn a_files_resolution_over_the_limit_is_shown_as_not_available() {
        assert_eq!(size_name(Size::File, Some((1920, 1080))), "From file (1920 × 1080)");
        assert_eq!(size_name(Size::File, Some((16384, 8640))), "From file (16384 × 8640) (not available)");
        assert!(size_choices(Some((16384, 8640)), (1280, 720)).contains(&Size::File));
    }

    #[test]
    fn view_and_exposure_are_set_from_the_quick_settings() {
        let _app = crate::testing::one_app();
        {
            let mut c = app().core.lock().unwrap();
            c.descriptors = crate::settings::parse_descriptors(
                r#"[{"key": "prism:color:view", "type": "string", "default": ""}, {"key": "prism:color:display", "type": "string", "default": ""}, {"key": "prism:color:exposure", "type": "float", "default": 0.0}]"#,
            );
            c.views = crate::views::ViewList::from_reply(
                &json!({ "defaultDisplay": "sRGB", "displays": [{ "name": "sRGB", "defaultView": "Un-tone-mapped", "views": ["Film", "Un-tone-mapped"] }] }),
            );
        }
        let mut s = crate::window::init();
        s.menu = Some(Menu::Settings);
        let mut rt = Runtime::new(s, view, (1280.0, 800.0), Env::new(true, 1.0));
        let chosen = |key: &str| app().settings().get(key);
        let press = |rt: &mut Runtime<S>, key: Key| {
            rt.key(KeyEvent { key, mods: Mods::NONE });
            rt.frame(0.0);
        };
        rt.frame(0.0);
        rt.update(|_, tx| tx.focus("exposure-slider", true));
        rt.frame(0.0);
        press(&mut rt, Key::Right);
        press(&mut rt, Key::Right);
        press(&mut rt, Key::Right);
        assert_eq!(chosen(EXPOSURE_KEY), Some(json!(0.3)));

        // A double click goes back to what the scene opened with.
        let [x, y, w, h] = rt.elements().iter().find(|e| e.key.as_deref() == Some("exposure-slider")).unwrap().rect;
        for _ in 0..2 {
            rt.pointer_down(x + w * 0.9, y + h / 2.0);
            rt.pointer_up(x + w * 0.9, y + h / 2.0);
            rt.frame(0.0);
        }
        assert_eq!(chosen(EXPOSURE_KEY), None);

        // The list opens on the view in force, and picks from the keyboard.
        rt.update(|_, tx| tx.focus("quick-view", true));
        rt.frame(0.0);
        press(&mut rt, Key::Enter);
        let listed = |rt: &Runtime<S>| rt.elements().iter().any(|e| e.key.as_deref() == Some("choice-menu"));
        assert!(listed(&rt));
        // Focus is on the one in force: a second press takes it and closes the list.
        press(&mut rt, Key::Enter);
        assert!(!listed(&rt) && chosen(VIEW_KEY).is_none());
        rt.update(|_, tx| tx.focus("quick-view", true));
        rt.frame(0.0);
        press(&mut rt, Key::Enter);
        rt.update(|_, tx| tx.focus("choice-0", true));
        rt.frame(0.0);
        press(&mut rt, Key::Enter);
        assert_eq!(chosen(VIEW_KEY), Some(json!("Film")));
        assert!(!listed(&rt));
        // The arrows move in it, and End goes to its last name.
        rt.click("quick-view");
        rt.frame(0.0);
        let at = |rt: &Runtime<S>| rt.elements().into_iter().find(|e| e.focused).and_then(|e| e.key);
        for (key, want) in
            [(Key::Home, "choice-0"), (Key::Down, "choice-1"), (Key::Up, "choice-0"), (Key::End, "choice-1")]
        {
            press(&mut rt, key.clone());
            assert_eq!(at(&rt).as_deref(), Some(want), "after {key:?}");
        }
        press(&mut rt, Key::Escape);
        assert_eq!((rt.state.menu, &rt.state.all_menu), (Some(Menu::Settings), &None));
        // The plain view is what a scene without a view shows: nothing stays changed.
        rt.click("quick-view");
        rt.frame(0.0);
        rt.click("choice-1");
        assert_eq!(chosen(VIEW_KEY), None);

        let mut c = app().core.lock().unwrap();
        c.descriptors.clear();
        c.views = Default::default();
    }
}
