//! The window's view: header, spectrum strip, viewport with floating overlays, menus and states.

mod canvas;
pub mod controls;
mod dome_panel;
pub mod file_dialogs;
mod header;
pub mod icons;
mod log_panel;
mod messages;
mod setting;
mod settings_popover;
mod settings_window;
mod start_page;
mod status_bar;

use crate::about;
use crate::app::{app, surface};
use crate::dome::DomeEdit;
use crate::input::handlers;
use crate::samples::sample_scenes;
use crate::scene::{self, Kind};
use crate::settings::{Defaults, RenderSettings};
use crate::state::{Stage, default_settings};
use crate::theme::{self, Pal};
use crate::ui::canvas::{aov_menu, canvas_controls, first_menu};
use crate::ui::controls::{choice_list, icon_button};
use crate::ui::dome_panel::dome_panel;
use crate::ui::header::{header, open_menu};
use crate::ui::icons::{FULLSCREEN, MINIMIZE};
use crate::ui::log_panel::{log_button, log_panel};
use crate::ui::messages::{loading_panel, problem_panel, toast};
use crate::ui::setting::{VIEW_KEY, listed, name_items};
use crate::ui::settings_popover::{QUICK_SIZE, QUICK_VIEW, settings_popover, size_items};
use crate::ui::settings_window::all_settings;
use crate::ui::start_page::{empty_state, samples_popup};
use crate::ui::status_bar::{RIGHT_MIN, status_bar, status_widths};
use crate::window::{Menu, S};
use hydra_viewport_ipc_rune::Problem;
use rune::{Cx, El, PointerButton, ScrollSpec, SurfaceFit, Tx, col, el};
use std::path::PathBuf;

pub const HEADER_H: f32 = 52.0;
/// The width the full screen button takes at the canvas's top right, with the gap before it.
const FS_CORNER: f32 = 16.0 + 32.0 + 8.0;
/// Message boxes start below that button.
const BOX_TOP: f32 = 16.0 + 32.0 + 8.0;
/// The smallest window: every header button fits beside the window's own buttons.
pub const MIN_WINDOW: (f32, f32) = (640.0, 480.0);

fn spectrum_strip() -> El {
    el().key("strip").w_full().h(3.0).linear_gradient(std::f32::consts::FRAC_PI_2, theme::spectrum())
}

/// What the view reads of the app, taken at once.
struct Shown {
    file: Option<scene::Loaded>,
    camera: String,
    material: String,
    aovs: Vec<String>,
    aov: String,
    settings: RenderSettings,
    defaults: Defaults,
    dome: Option<DomeEdit>,
    /// The name of the file that opens, and whether it is still being read.
    loading: Option<(String, bool)>,
    /// A frame is on screen.
    pictured: bool,
}

impl Shown {
    fn now() -> Self {
        let c = app().core.lock().unwrap();
        Self {
            file: c.file.clone(),
            camera: c.camera.clone(),
            material: c.material.clone(),
            aovs: c.aovs.clone(),
            aov: if c.want_aov.is_empty() { "color".into() } else { c.want_aov.clone() },
            settings: c.settings.clone().unwrap_or_else(default_settings),
            defaults: c.defaults.clone(),
            dome: c.dome.clone(),
            loading: c.loading.as_ref().map(|l| (l.name.clone(), c.generation != c.request)),
            pictured: c.last.is_some(),
        }
    }

    /// The materials of a document are chosen in place of a scene's cameras.
    fn is_material(&self) -> bool {
        self.file.as_ref().is_some_and(|f| f.kind != Kind::Scene)
    }
}

pub fn view(s: &S, cx: &mut Cx<S>) -> El {
    let p = Pal::new(s.theme.resolve(cx.system_dark()));
    cx.caption_color(p.text);
    // Return presses the focused control, as Space does.
    cx.press_on_return();
    let now = Shown::now();
    let sn = &s.snap;
    // The canvas is as wide as the window; `s.elem` is still the last layout's after a resize.
    let window = cx.window_size();
    let have_view = now.file.is_some() && sn.stage != Stage::Loading && sn.stage != Stage::Empty;

    let (drag, wheel, layout) = handlers();
    // Around a picture the canvas is dark in both themes: a bright surround makes it look darker than it is.
    let canvas = if now.pictured { Pal::new(true).viewport } else { p.viewport };
    let surface = el()
        .key("viewport")
        .w_full()
        .h_full()
        .fill(canvas)
        .native_surface(surface(), SurfaceFit::Fit)
        .pointer_buttons([PointerButton::Secondary, PointerButton::Middle])
        .on_drag(drag)
        .on_wheel(wheel)
        .on_layout_tx(layout);

    let mut main = el()
        .key("main")
        .grow(1.0)
        .w_full()
        .fill(p.viewport)
        .on_drop_files(|_: &mut S, paths: &[PathBuf], _: &mut Tx| {
            if let Some(f) = paths.first() {
                app().open(f.clone());
            }
        })
        .on_drop_hover(|s: &mut S, on: bool, _: &mut Tx| s.drop_hover = on)
        .child(surface)
        .child(canvas_controls(s, &p, &now, have_view, window.0));
    match sn.stage {
        Stage::Empty => {
            main = main.child(empty_state(s, &p, sn.error.as_deref(), s.drop_hover, sample_scenes(), window));
        }
        Stage::Loading if !matches!(sn.problem, Some(Problem::Stopped { .. })) => {
            let (name, reading) = now.loading.clone().unwrap_or_else(|| ("scene".into(), false));
            main = main.child(loading_panel(&p, &name, reading, sn));
        }
        _ => {}
    }
    let (name, d) = if cx.is_full_screen() { ("Leave full screen", MINIMIZE) } else { ("Full screen", FULLSCREEN) };
    main = main.child(icon_button(&p, "fs-btn", name, d, |_, tx| tx.toggle_full_screen()).fill(p.surface).pin(
        None,
        Some(16.0),
        Some(16.0),
        None,
    ));
    if sn.stage != Stage::Empty {
        main = main.child(status_bar(&p, sn, window.0));
    }
    let joined = sn.stage != Stage::Empty && status_widths(window.0).1 >= RIGHT_MIN;
    main = main.child(log_button(&p, s.log_open, joined));
    if s.dome_open && have_view {
        main = main.child(dome_panel(s, &p, now.dome.as_ref()));
    }
    if s.log_open {
        main = main.child(log_panel(s, &p));
    }
    let message = match &sn.problem {
        Some(problem) => Some(problem_panel(&p, problem)),
        None => toast(&p, sn),
    };
    if let Some(m) = message {
        main = main.child(m);
    }

    let mut root = col()
        .key("root")
        .w_full()
        .h_full()
        .fill(p.bg)
        .child(header(s, &p, cx, now.file.as_ref()))
        .child(spectrum_strip())
        .child(main);

    match s.menu {
        Some(Menu::First) if have_view => root = root.child(first_menu(&p, &now)),
        Some(Menu::Aov) if have_view => root = root.child(aov_menu(&p, now.aovs.clone(), &now.aov)),
        Some(Menu::Settings) => {
            let room = window.1 - HEADER_H - 16.0;
            root = root
                .child(settings_popover(s, &p, &now.settings, &now.defaults).max_h(room).scroll(ScrollSpec::default()));
            match s.all_menu.as_deref() {
                Some(QUICK_VIEW) => {
                    if let Some(choices) = listed(VIEW_KEY) {
                        root = root.child(choice_list(&p, QUICK_VIEW.into(), 292.0, name_items(VIEW_KEY, choices)));
                    }
                }
                Some(QUICK_SIZE) => root = root.child(choice_list(&p, QUICK_SIZE.into(), 292.0, size_items())),
                _ => {}
            }
        }
        Some(Menu::Open) => root = root.child(open_menu(&p, now.file.is_some(), !sample_scenes().is_empty())),
        _ => {}
    }
    if s.samples_open && !sample_scenes().is_empty() {
        root = root.child(samples_popup(s, &p, sample_scenes(), window));
    }
    if s.all_open {
        let descs = app().core.lock().unwrap().descriptors.clone();
        root = root.child(all_settings(s, &p, &now.settings, app().reset_target(), &descs, window));
    }
    if s.about.open {
        root = root.child(about::view(s, &p, window));
    }
    root
}

/// Where a floating window of width `w` goes: its title bar stays within reach when the canvas gets smaller.
fn within_reach(s: &S, [x, y]: [f32; 2], w: f32) -> [f32; 2] {
    let [_, _, cw, ch] = s.elem;
    [x.clamp(80.0 - w, (cw - 80.0).max(0.0)), y.clamp(0.0, (ch - 40.0).max(0.0))]
}

/// A window or menu is open over the scene: the camera keys are not for the scene.
pub fn window_open(s: &S) -> bool {
    s.about.open || s.all_open || s.log_open || s.dome_open || s.samples_open || s.menu.is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Env, Runtime, TextEdit};

    #[test]
    fn the_status_boxes_follow_a_resize_in_the_same_frame() {
        let _app = crate::testing::one_app();
        let mut s = crate::window::init();
        s.snap.stage = Stage::Loading;
        let mut rt = Runtime::new(s, view, (1280.0, 800.0), Env::new(true, 1.0));
        rt.frame(0.0);
        for (i, w) in [860.0, 640.0, 1280.0].into_iter().enumerate() {
            rt.set_viewport((w, 640.0), 1.0);
            rt.frame(0.1 * (i + 1) as f64);
            let all = rt.elements();
            let r = all.iter().find(|e| e.key.as_deref() == Some("status-right")).unwrap().rect;
            assert_eq!(r[0] + r[2], w - 16.0, "{r:?} in {w}");
        }
    }

    #[test]
    fn the_full_screen_button_is_at_the_top_right_of_the_canvas() {
        let _app = crate::testing::one_app();
        for (size, left, right, full) in
            [(MIN_WINDOW, 0.0, 138.0, false), ((900.0, 620.0), 76.0, 0.0, false), ((1280.0, 800.0), 0.0, 0.0, true)]
        {
            for stage in [Stage::Empty, Stage::Loading, Stage::Converged] {
                let mut s = crate::window::init();
                s.snap.stage = stage;
                s.snap.failure = Some("a long reason ".repeat(20));
                let mut rt = Runtime::new(s, view, size, Env::new(true, 1.0));
                rt.set_chrome_insets(rune::ChromeInsets::new(left, right, HEADER_H));
                rt.set_full_screen(full);
                rt.frame(0.0);
                let all = rt.elements();
                let of = |key: &str| all.iter().find(|e| e.key.as_deref() == Some(key));
                let fs = of("fs-btn").unwrap();
                let main = of("main").unwrap().rect;
                let r = fs.rect;
                assert_eq!(r, [size.0 - 48.0, main[1] + 16.0, 32.0, 32.0], "{size:?}");
                assert_eq!(fs.help.as_deref(), Some(if full { "Leave full screen" } else { "Full screen" }));
                if let Some(t) = of("top-left") {
                    assert!(t.rect[0] + t.rect[2] <= r[0] - 8.0, "{size:?}: {:?}", t.rect);
                }
                if let Some(t) = of("toast") {
                    assert!(t.rect[1] >= r[1] + r[3] + 8.0, "{size:?}: {:?}", t.rect);
                }
                // The press goes to the button, not to the viewport under it.
                let (x, y) = (r[0] + 16.0, r[1] + 16.0);
                let top = &rt.elements_at(x, y)[0];
                assert!(format!("{top:?}").contains("fs-btn"), "{top:?}");
                rt.click("fs-btn");
                assert_eq!(format!("{:?}", rt.take_full_screen_request()), "Some(Toggle)", "{size:?}");
            }
        }
    }

    /// A screen reader says the name of the control that has the focus.
    #[test]
    fn every_control_has_a_name() {
        let _app = crate::testing::one_app();
        {
            let mut c = app().core.lock().unwrap();
            c.file = Some(crate::testing::file("a.usda"));
            c.descriptors = crate::settings::parse_descriptors(
                r#"[{"key": "prism:color:exposure", "type": "float", "default": 0.0}, {"key": "prism:sampling:samples", "type": "int", "default": 64}, {"key": "prism:denoise:enabled", "type": "bool", "default": true}, {"key": "prism:color:view", "type": "string", "default": ""}]"#,
            );
        }
        let opens: [fn(&mut S); 7] = [
            |_| {},
            |s| (s.snap.stage, s.menu) = (Stage::Converged, Some(Menu::Open)),
            |s| s.menu = Some(Menu::Settings),
            |s| s.menu = Some(Menu::Aov),
            |s| (s.menu, s.dome_open, s.log_open) = (None, true, true),
            |s| {
                (s.all_open, s.all_edit) =
                    (true, Some(("prism:sampling:samples".into(), TextEdit::new("64".to_string()))))
            },
            about::open,
        ];
        let mut rt = Runtime::new(crate::window::init(), view, (1280.0, 800.0), Env::new(true, 1.0));
        for (i, open) in opens.into_iter().enumerate() {
            rt.update(|s, _| open(s));
            rt.frame(i as f64);
            rt.frame(i as f64 + 0.5);
            for e in rt.elements().iter().filter(|e| e.focusable) {
                assert!(e.accessible_name.as_deref().is_some_and(|n| !n.trim().is_empty()), "{} has no name", e.path);
            }
        }
    }

    #[test]
    fn a_moved_window_stays_within_reach_when_the_main_one_gets_smaller() {
        let one = crate::testing::one_app();
        one.show("a.usda");
        let mut s = crate::window::init();
        s.snap.stage = Stage::Converged;
        (s.dome_open, s.log_open) = (true, true);
        (s.dome_pos, s.log_pos) = (Some([1500.0, 900.0]), Some([1500.0, 900.0]));
        let mut rt = Runtime::new(s, view, MIN_WINDOW, Env::new(true, 1.0));
        rt.frame(0.0);
        rt.frame(0.1);
        let all = rt.elements();
        for key in ["dome-title", "log-title"] {
            let [x, y, _, h] = all.iter().find(|e| e.key.as_deref() == Some(key)).unwrap().rect;
            assert!(x <= MIN_WINDOW.0 - 80.0 && y + h <= MIN_WINDOW.1, "{key} at {x}, {y}");
        }
    }
}
