//! The controls over the picture: the camera or the material, the AOV, the dome light and the device.

use crate::aov;
use crate::app::app;
use crate::state::FREE_CAMERA;
use crate::theme::{self, Pal};
use crate::ui::controls::{edge, icon_button, muted, popup, text_w, toggle_menu, ts};
use crate::ui::icons::{CHECK, CHEVRON, ICON_ALONE, ICON_SMALL, RESET_CAMERA, SUN, icon};
use crate::ui::{FS_CORNER, Shown};
use crate::window::{Menu, S};
use rune::{Align, Color, El, ScrollSpec, Side, Tx, el, row, text};

/// The CPU | GPU switch.
fn device_switch(p: &Pal, cpu: bool) -> El {
    // Both cells are as wide as the longer bold word needs.
    let cell_w = text_w("CPU", ts(13.0, 600.0)).max(text_w("GPU", ts(13.0, 600.0))) + 28.0;
    let cell = |key: &'static str, name: &'static str, active: bool, want_cpu: bool| {
        el().key(key)
            .role("button")
            .label(name)
            .focusable(true)
            .h(26.0)
            .w(cell_w)
            .center()
            .radius(4.0)
            .fill(if active { Color::srgb(theme::ACCENT) } else { Color::TRANSPARENT })
            .hover(if active { Color::TRANSPARENT } else { p.hover })
            .on_press(move |_: &mut S, _: &mut Tx| {
                app().use_device(want_cpu);
            })
            .child(text(name).font(ts(13.0, if active { 600.0 } else { 400.0 })).color(if active {
                Color::WHITE
            } else {
                p.muted
            }))
    };
    row()
        .key("device")
        .h(32.0)
        .padding(2.0)
        .gap(0.0)
        .radius(6.0)
        .border(1.0, p.button_border)
        .center_y()
        .child(cell("dev-cpu", "CPU", cpu, true))
        .child(cell("dev-gpu", "GPU", !cpu, false))
}

/// The box around a control on the canvas.
fn canvas_box(p: &Pal, control: El, open: bool) -> El {
    control.radius(8.0).fill(p.surface).border(1.0, edge(p, open))
}

/// What opens a menu on the canvas: a name, the value in force and an arrow.
fn dropdown(p: &Pal, key: &'static str, name: &str, value: &str, which: Menu) -> El {
    row()
        .key(key)
        .role("button")
        .label(format!("{name} {value}"))
        .focusable(true)
        .h(32.0)
        .pl(12.0)
        .pr(10.0)
        .gap(8.0)
        .center_y()
        .hover(p.hover)
        .on_press(move |s: &mut S, _: &mut Tx| toggle_menu(s, which))
        .child(muted(name, 12.0, p))
        .child(el().max_w(240.0).shrink().child(text(value.to_string()).font(ts(12.0, 600.0)).color(p.text).truncate()))
        .child(icon(CHEVRON, p.text, ICON_SMALL))
}

/// The camera drop-down with the reset button attached: one box, a divider between the parts.
fn camera_control(p: &Pal, value: &str, open: bool) -> El {
    let reset = el()
        .key("reset-cam")
        .role("button")
        .label("Reset camera")
        .help("Back to the camera's own view")
        .focusable(true)
        .w(34.0)
        .h(32.0)
        .center()
        .hover(p.hover)
        .on_press(|_: &mut S, _: &mut Tx| app().reset_camera())
        .child(icon(RESET_CAMERA, p.text, ICON_ALONE));
    let parts = row()
        .key("camera-control")
        .h(32.0)
        .gap(0.0)
        .clip_rounded(8.0)
        .child(dropdown(p, "first-btn", "Camera", value, Menu::First).shrink())
        .child(el().w(1.0).h(32.0).fill(p.button_border))
        .child(reset);
    canvas_box(p, parts, open)
}

struct Item {
    text: String,
    selected: bool,
    /// Shown on hover.
    hint: Option<&'static str>,
    /// A line above it.
    line: bool,
    pick: Box<dyn Fn(&mut S, &mut Tx)>,
}

pub fn aov_menu(p: &Pal, mut names: Vec<String>, want: &str) -> El {
    if !names.iter().any(|n| n == want) {
        names.insert(0, want.to_string());
    }
    let mut above = None;
    let items = names
        .into_iter()
        .map(|n| {
            let group = aov::group(&n);
            let line = above.replace(group).is_some_and(|g| g != group);
            Item {
                text: n.clone(),
                selected: n == want,
                hint: aov::hint(&n),
                line,
                pick: Box::new(move |_, _| app().set_aov(&n)),
            }
        })
        .collect();
    menu_list(p, "aov-btn", Align::Start, "AOV", items)
}

/// A list below its button, scrolling in a window that is too low for it.
fn menu_list(p: &Pal, anchor: &'static str, align: Align, title: &str, items: Vec<Item>) -> El {
    let mut c = popup(p, "menu", 8.0)
        .role("listbox")
        .focus_group()
        .w(240.0)
        .padding(6.0)
        .anchored_fit(anchor, Side::Bottom, align, 6.0)
        .scroll(ScrollSpec::default())
        .modal(true, |s: &mut S| s.menu = None)
        .child(el().px(8.0).pt(6.0).pb(4.0).child(muted(title, 12.0, p)));
    for (i, it) in items.into_iter().enumerate() {
        let pick = it.pick;
        let row_ =
            row()
                .key(format!("item-{i}"))
                .role("option")
                .label(it.text.clone())
                .focusable(true)
                .h(30.0)
                .px(8.0)
                .center_y()
                .justify_between()
                .radius(5.0)
                .fill(if it.selected { p.surface2 } else { Color::TRANSPARENT })
                .hover(p.hover)
                .on_press(move |s: &mut S, tx: &mut Tx| {
                    s.menu = None;
                    pick(s, tx);
                })
                .child(el().grow(1.0).shrink().child(
                    text(it.text).font(ts(12.0, if it.selected { 600.0 } else { 400.0 })).color(p.text).truncate(),
                ));
        let row_ = match it.hint {
            Some(hint) => row_.help(hint),
            None => row_,
        };
        if it.line {
            c = c.child(el().py(3.0).child(el().w_full().h(1.0).fill(p.border)));
        }
        c = c.child(if it.selected { row_.child(icon(CHECK, p.link, ICON_SMALL)) } else { row_ });
    }
    c
}

/// The controls at the canvas's top left. Before a scene shows, only the device can be chosen, for the first render.
pub fn canvas_controls(s: &S, p: &Pal, now: &Shown, scene: bool, width: f32) -> El {
    let device = device_switch(p, now.settings.cpu).fill(p.surface);
    let controls = row().key("top-left").pin(Some(16.0), Some(16.0), None, None);
    if !scene {
        return controls.child(device);
    }
    let open = s.menu == Some(Menu::First);
    let first = if now.is_material() {
        canvas_box(p, dropdown(p, "first-btn", "Material", &now.material, Menu::First), open)
    } else if now.camera == FREE_CAMERA {
        canvas_box(p, dropdown(p, "first-btn", "Camera", "Free camera", Menu::First), open)
    } else {
        camera_control(p, &if s.snap.moved { format!("{} (moved)", now.camera) } else { now.camera.clone() }, open)
    };
    let controls = controls
        .gap(8.0)
        // They end before the full screen button.
        .max_w(width - 16.0 - FS_CORNER)
        .child(first.shrink())
        .child(canvas_box(p, dropdown(p, "aov-btn", "AOV", &now.aov, Menu::Aov), s.menu == Some(Menu::Aov)))
        .child(
            icon_button(p, "dome-btn", "Environment (dome light)", SUN, |s, _| s.dome_open = !s.dome_open)
                .fill(p.surface),
        )
        .child(device);
    if !now.is_material() {
        return controls;
    }
    controls.child(
        el().h(32.0).px(12.0).center_y().radius(8.0).fill(p.surface).border(1.0, p.button_border).child(muted(
            "Shaderball preview",
            12.0,
            p,
        )),
    )
}

/// The list of the scene's cameras, or of the document's materials.
pub fn first_menu(p: &Pal, now: &Shown) -> El {
    let item = |text: String, selected: bool, pick: Box<dyn Fn(&mut S, &mut Tx)>| Item {
        text,
        selected,
        hint: None,
        line: false,
        pick,
    };
    let Some(file) = &now.file else { return el() };
    if now.is_material() {
        let items = file
            .materials
            .iter()
            .cloned()
            .map(|m| item(m.clone(), m == now.material, Box::new(move |_, _| app().set_material(&m))))
            .collect();
        return menu_list(p, "first-btn", Align::Start, "Materials in this document", items);
    }
    let mut items: Vec<_> = file
        .cameras
        .iter()
        .cloned()
        .map(|c| item(c.clone(), c == now.camera, Box::new(move |_, _| app().set_camera(&c))))
        .collect();
    items.push(item("Free camera".into(), now.camera == FREE_CAMERA, Box::new(|_, _| app().go_free())));
    menu_list(p, "first-btn", Align::Start, "Camera", items)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::Kind;
    use crate::state::Stage;
    use crate::ui::{HEADER_H, MIN_WINDOW, view};
    use rune::{Cx, Env, Key, KeyEvent, Mods, Runtime};

    #[test]
    fn long_names_are_cut_before_the_full_screen_button() {
        let _app = crate::testing::one_app();
        let long = "a camera with a long name ".repeat(4);
        for kind in [Kind::Scene, Kind::Mtlx] {
            {
                let mut c = app().core.lock().unwrap();
                c.file = Some(crate::scene::Loaded { kind, ..crate::testing::file("a.usda") });
                c.camera = long.clone();
                c.material = long.clone();
            }
            let mut s = crate::window::init();
            s.snap.stage = Stage::Converged;
            let mut rt = Runtime::new(s, view, MIN_WINDOW, Env::new(true, 1.0));
            rt.frame(0.0);
            let all = rt.elements();
            let row = all.iter().find(|e| e.key.as_deref() == Some("top-left")).unwrap();
            let within = |r: [f32; 4]| r[0] + r[2] <= MIN_WINDOW.0 - FS_CORNER + 0.5;
            assert!(within(row.rect), "{:?}", row.rect);
            let parts: Vec<_> = all.iter().filter(|e| e.path.starts_with(&format!("{}/", row.path))).collect();
            assert!(parts.len() > 3);
            for e in parts {
                assert!(within(e.rect), "{} at {:?}", e.path, e.rect);
            }
            // The other controls keep their size.
            for (key, least) in [("aov-btn", 80.0), ("dome-btn", 32.0), ("dev-cpu", 32.0), ("dev-gpu", 32.0)] {
                let r = all.iter().find(|e| e.key.as_deref() == Some(key)).unwrap().rect;
                assert!(r[2] >= least, "{key} at {r:?}");
            }
        }
        let mut c = app().core.lock().unwrap();
        c.file = None;
        c.camera = Default::default();
        c.material = Default::default();
    }

    #[test]
    fn the_aov_list_fits_the_smallest_window() {
        fn view(_: &S, _: &mut Cx<S>) -> El {
            let p = Pal::new(true);
            let names: Vec<String> = aov::candidates().into_iter().map(String::from).collect();
            let button = el().key("aov-btn").absolute(16.0, HEADER_H + 16.0).size(100.0, 32.0);
            el().w_full().h_full().child(button).child(aov_menu(&p, aov::ordered(names), "color"))
        }
        let mut rt = Runtime::new(crate::window::init(), view, (640.0, 480.0), Env::new(true, 1.0));
        rt.frame(0.0);
        rt.frame(1.0);
        let of = |rt: &Runtime<S>, key: &str| {
            rt.elements().iter().find(|e| e.key.as_deref() == Some(key)).unwrap_or_else(|| panic!("no {key}")).rect
        };
        let menu = of(&rt, "menu");
        assert!(menu[1] >= HEADER_H && menu[1] + menu[3] <= 480.0, "{menu:?}");
        // Rows keep their height, so the list scrolls; the last one comes into view.
        assert_eq!([of(&rt, "item-0")[3], of(&rt, "item-15")[3]], [30.0, 30.0]);
        assert!(of(&rt, "item-15")[1] > menu[1] + menu[3]);
        rt.update(|_, tx| tx.scroll_to_bottom_instant("menu"));
        rt.frame(2.0);
        rt.frame(3.0);
        let last = of(&rt, "item-15");
        assert!(last[1] + last[3] <= menu[1] + menu[3] + 0.5, "{menu:?} {last:?}");
    }

    #[test]
    fn the_last_of_many_cameras_or_materials_is_within_reach() {
        let _app = crate::testing::one_app();
        let names: Vec<String> = (0..60).map(|i| format!("/World/Camera{i}")).collect();
        // The free camera comes after the scene's.
        for (kind, last) in [(Kind::Scene, 60), (Kind::Mtlx, 59)] {
            for window in [MIN_WINDOW, (1280.0, 800.0)] {
                {
                    let (cameras, materials) = (names.clone(), names.clone());
                    let file = crate::scene::Loaded { kind, cameras, materials, ..crate::testing::file("a.usda") };
                    let mut c = app().core.lock().unwrap();
                    (c.file, c.camera, c.material) = (Some(file), names[0].clone(), names[0].clone());
                }
                let mut s = crate::window::init();
                (s.snap.stage, s.menu) = (Stage::Converged, Some(Menu::First));
                let mut rt = Runtime::new(s, view, window, Env::new(true, 1.0));
                rt.frame(0.0);
                rt.frame(0.1);
                rt.update(|_, tx| tx.focus("item-0", true));
                rt.frame(0.2);
                rt.key(KeyEvent { key: Key::End, mods: Mods::NONE });
                (3..20).for_each(|i| _ = rt.frame(i as f64 / 10.0));
                let all = rt.elements();
                let of = |key: &str| all.iter().find(|e| e.key.as_deref() == Some(key)).unwrap();
                let (menu, item) = (of("menu").rect, of(&format!("item-{last}")));
                assert!(menu[1] >= HEADER_H && menu[1] + menu[3] <= window.1, "{kind:?} {window:?}: {menu:?}");
                assert!(item.focused, "{kind:?} {window:?}");
                assert!(
                    item.rect[1] >= menu[1] && item.rect[1] + item.rect[3] <= menu[1] + menu[3],
                    "{kind:?} {window:?}: {:?} in {menu:?}",
                    item.rect
                );
            }
        }
    }

    #[test]
    fn the_keys_move_in_a_list_and_pick() {
        static PICKED: std::sync::Mutex<Option<usize>> = std::sync::Mutex::new(None);
        fn view(s: &S, _: &mut Cx<S>) -> El {
            let p = Pal::new(true);
            let item = |i: usize| Item {
                text: format!("name {i}"),
                selected: i == 1,
                hint: None,
                line: i == 2,
                pick: Box::new(move |_, _| *PICKED.lock().unwrap() = Some(i)),
            };
            let button =
                dropdown(&p, "aov-btn", "AOV", "name 1", Menu::Aov).absolute(16.0, HEADER_H + 16.0).size(100.0, 32.0);
            let root = el().w_full().h_full().child(button);
            if s.menu != Some(Menu::Aov) {
                return root;
            }
            root.child(menu_list(&p, "aov-btn", Align::Start, "AOV", (0..16).map(item).collect()))
        }
        // The last names are below the end of the list in this window.
        let mut rt = Runtime::new(crate::window::init(), view, (640.0, 480.0), Env::new(true, 1.0));
        let press = |rt: &mut Runtime<S>, key: Key| {
            rt.key(KeyEvent { key, mods: Mods::NONE });
            for _ in 0..3 {
                rt.frame(0.0);
            }
        };
        rt.frame(0.0);
        rt.click("aov-btn");
        rt.frame(0.0);
        for (key, at) in [(Key::Home, 0), (Key::Down, 1), (Key::Down, 2), (Key::Up, 1), (Key::End, 15), (Key::Up, 14)] {
            press(&mut rt, key.clone());
            let all = rt.elements();
            let now = all.iter().find(|e| e.focused).and_then(|e| e.key.as_deref());
            assert_eq!(now, Some(format!("item-{at}").as_str()), "after {key:?}");
        }
        press(&mut rt, Key::Enter);
        assert_eq!((*PICKED.lock().unwrap(), rt.state.menu), (Some(14), None));
    }
}
