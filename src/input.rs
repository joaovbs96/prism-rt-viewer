//! The keys, the pointer and the wheel, from the user or from a script.

use crate::app::app;
use crate::state::FREE_CAMERA;
use crate::status::frame_size;
use crate::ui::file_dialogs::{open_dialog, save_dialog};
use crate::window::S;
use crate::{about, logbuf, picture, ui};
use hydra_viewport_ipc_rune::{Input, InputKind};
use rune::{Drag, KeyEvent, Phase, PointerButton, Tx, WheelEvent};
use serde_json::{Value, json};
use std::sync::Mutex;

/// Element points to frame pixels, and whether they are on the picture that `SurfaceFit::Fit` shows.
fn to_frame(s: &S, x: f32, y: f32) -> (f32, f32, bool) {
    let frame = frame_size(s, &app().core.lock().unwrap());
    let (x, y) = picture::to_frame(frame, (s.elem[2], s.elem[3]), x, y);
    (x, y, picture::on_picture(frame, x, y))
}

pub fn on_key(s: &mut S, k: &KeyEvent, tx: &mut Tx) -> bool {
    let a = app();
    let camera = has_view() && !ui::window_open(s);
    match &k.key {
        // A held Escape closes one thing.
        rune::Key::Escape if tx.key_repeat() || a.close_error() || a.cancel_open() => true,
        rune::Key::Escape => {
            a.set_selection(None);
            tx.set_full_screen(false);
            true
        }
        rune::Key::Function(1) => {
            about::open(s);
            true
        }
        rune::Key::Function(11) => {
            tx.toggle_full_screen();
            true
        }
        rune::Key::Text(t) if t.eq_ignore_ascii_case("f") && camera => {
            a.go_free();
            true
        }
        rune::Key::Home if camera => {
            a.home();
            true
        }
        // Cmd+O on macOS.
        _ if k.is_command('o') => {
            open_dialog(tx);
            true
        }
        // As the button does, which is off until there is a picture. A held key asks once.
        _ if k.is_command('s') => {
            if has_view() && s.snap.stage.has_picture() && !tx.key_repeat() {
                save_dialog(s, tx);
            }
            true
        }
        _ if k.is_command('r') => {
            a.reload();
            true
        }
        _ => false,
    }
}

/// A host shows a file: the camera keys have something to move.
fn has_view() -> bool {
    let c = app().core.lock().unwrap();
    c.host.is_some() && c.file.is_some() && c.loading.is_none()
}

/// A press on the picture: where, the button that moves the camera, and whether a click there picks.
#[derive(Clone, Copy)]
pub struct Press {
    x: f32,
    y: f32,
    button: u8,
    picks: bool,
}

/// The button that moves the camera, as the host's events number it. With Shift the main button is the middle one,
/// which pans: a touch pad has no other way.
fn camera_button(b: PointerButton, shift: bool) -> u8 {
    match b {
        PointerButton::Primary if shift => 1,
        PointerButton::Middle => 1,
        PointerButton::Secondary => 2,
        _ => 0,
    }
}

/// The bit that says in an event that the button of this number is down.
fn button_bit(button: u8) -> u32 {
    match button {
        1 => 4,
        2 => 2,
        _ => 1,
    }
}

fn on_drag(s: &mut S, d: &mut Drag, tx: &mut Tx) {
    tx.live_only();
    pointer(s, d.phase, d.x, d.y, tx.button(), d.press_mods().shift);
}

static LAST_PT: Mutex<(f32, f32)> = Mutex::new((0.0, 0.0));

/// The step of a drag between two element points: a pan follows the picture and counts frame pixels, a turn and
/// a zoom follow the hand and count points.
fn drag_step(s: &S, button: u8, from: (f32, f32), to: (f32, f32)) -> (f64, f64) {
    let at = |p: (f32, f32)| {
        let (x, y, _) = to_frame(s, p.0, p.1);
        (x, y)
    };
    let (a, b) = if button == 1 { (at(from), at(to)) } else { (from, to) };
    ((b.0 - a.0) as f64, (b.1 - a.1) as f64)
}

/// Whether a scene camera is showing, and whether the viewer holds its pose and lens.
fn stage_camera_state() -> (bool, bool) {
    let c = app().core.lock().unwrap();
    let on = c.camera != FREE_CAMERA;
    let copyable =
        on && (c.orbit.is_some() || c.file.as_ref().is_some_and(|f| f.cam_info.iter().any(|i| i.path == c.camera)));
    (on, copyable)
}

/// One pointer step in element points, shared by real input and the screenshot script. The press alone decides on
/// the button, and on Shift.
fn pointer(s: &mut S, phase: Phase, ex: f32, ey: f32, button: PointerButton, shift: bool) {
    let a = app();
    let Some(h) = a.host() else { return };
    let (x, y, on_picture) = to_frame(s, ex, ey);
    match phase {
        Phase::Down => {
            // The borders are not the scene's.
            if !on_picture {
                return;
            }
            // The host's manipulator drives the free camera: orbiting leaves a stage camera.
            let (on_stage_camera, copyable) = stage_camera_state();
            if on_stage_camera && !copyable {
                a.go_free();
            }
            let b = camera_button(button, shift);
            s.press = Some(Press { x: ex, y: ey, button: b, picks: button == PointerButton::Primary });
            s.moved = 0.0;
            if on_stage_camera && copyable {
                // A scene camera is moved by the viewer itself, from its own pose: no jump.
                *LAST_PT.lock().unwrap() = (ex, ey);
                return;
            }
            a.core.lock().unwrap().last_input_us = logbuf::wall_us();
            a.changed();
            h.input(&Input::pointer(InputKind::PointerDown, b, button_bit(b), x, y));
        }
        Phase::Move => {
            let Some(Press { x: px, y: py, button: b, .. }) = s.press else { return };
            s.moved = s.moved.max((ex - px).hypot(ey - py));
            if a.core.lock().unwrap().camera != FREE_CAMERA {
                let last = std::mem::replace(&mut *LAST_PT.lock().unwrap(), (ex, ey));
                let (dx, dy) = drag_step(s, b, last, (ex, ey));
                if s.moved >= 4.0 && a.move_camera(b.min(2), dx, dy) {
                    a.core.lock().unwrap().last_input_us = logbuf::wall_us();
                    a.changed();
                }
                return;
            }
            a.core.lock().unwrap().last_input_us = logbuf::wall_us();
            a.changed();
            h.input(&Input::pointer(InputKind::PointerMove, 0, button_bit(b), x, y));
        }
        Phase::Up => {
            let Some(Press { button: b, picks, .. }) = s.press.take() else { return };
            if a.core.lock().unwrap().camera == FREE_CAMERA {
                h.input(&Input::pointer(InputKind::PointerUp, b, 0, x, y));
                a.ask_pose();
            }
            // A press and release without travel is a click: pick through Hydra and select.
            if picks && s.moved < 4.0 {
                a.call("pick", json!({ "x": x.round(), "y": y.round() }), |me, p| {
                    me.set_selection(picked(&p));
                });
            }
        }
    }
}

/// The prim a `pick` reply selects: none for the background, and none for geometry that is no prim.
fn picked(p: &Value) -> Option<String> {
    let path = p["path"].as_str().filter(|path| !path.is_empty())?;
    p["hit"].as_bool().unwrap_or(false).then(|| path.to_string())
}

fn on_wheel(s: &mut S, e: WheelEvent, tx: &mut Tx) -> bool {
    tx.live_only();
    // The host follows DOM deltaY: positive moves away (wheel towards the user).
    let dy = e.ticks.map(|t| -t * 100.0).unwrap_or(-e.dy);
    wheel(s, e.x, e.y, dy);
    true
}

pub fn wheel(s: &mut S, ex: f32, ey: f32, dy: f32) {
    let a = app();
    let Some(h) = a.host() else { return };
    if !to_frame(s, ex, ey).2 {
        return;
    }
    let (on_stage_camera, copyable) = stage_camera_state();
    if on_stage_camera {
        if copyable && a.move_camera(2, 0.0, dy as f64 * 0.15) {
            a.core.lock().unwrap().last_input_us = logbuf::wall_us();
            a.changed();
            return;
        }
        a.go_free();
    }
    let (x, y, _) = to_frame(s, ex, ey);
    a.core.lock().unwrap().last_input_us = logbuf::wall_us();
    a.changed();
    let mut i = Input::pointer(InputKind::Wheel, 0, 0, x, y);
    i.dy = dy;
    h.input(&i);
    a.ask_pose();
}

/// Scripted input for the screenshot runs, posted to the UI thread in element points.
pub enum Scripted {
    Pointer(Phase, f32, f32),
    Wheel(f32, f32, f32),
    Quit,
}

static SCRIPT: Mutex<Vec<Scripted>> = Mutex::new(Vec::new());

pub fn script(ev: Scripted) {
    SCRIPT.lock().unwrap().push(ev);
    app().wake();
}

/// The viewport element's rectangle in points, for scripted input and image crops.
pub static ELEM: Mutex<([f32; 4], f32)> = Mutex::new(([0.0; 4], 1.0));

pub fn run_script(s: &mut S, tx: &mut Tx) {
    let evs = std::mem::take(&mut *SCRIPT.lock().unwrap());
    for ev in evs {
        match ev {
            Scripted::Pointer(ph, x, y) => pointer(s, ph, x, y, PointerButton::Primary, false),
            Scripted::Wheel(x, y, dy) => wheel(s, x, y, dy),
            Scripted::Quit => tx.quit(),
        }
    }
}

fn on_layout(s: &mut S, r: [f32; 4], tx: &mut Tx) {
    s.elem = r;
    s.scale = tx.scale();
    *ELEM.lock().unwrap() = (r, s.scale);
    tx.live_only();
    app().core.lock().unwrap().elem = Some((s.elem[2], s.elem[3], s.scale));
    app().sync_size();
}

type DragFn = fn(&mut S, &mut Drag, &mut Tx);
type WheelFn = fn(&mut S, WheelEvent, &mut Tx) -> bool;
type LayoutFn = fn(&mut S, [f32; 4], &mut Tx);

pub fn handlers() -> (DragFn, WheelFn, LayoutFn) {
    (on_drag, on_wheel, on_layout)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::one_app;
    use crate::ui::view;
    use crate::window::{Menu, init};
    use rune::Cx;

    #[test]
    fn a_click_on_geometry_without_a_prim_selects_nothing() {
        let picked = |reply| super::picked(&reply);
        assert_eq!(picked(json!({ "hit": true, "path": "/World/Ball" })).as_deref(), Some("/World/Ball"));
        assert_eq!(picked(json!({ "hit": true, "path": "" })), None);
        assert_eq!(picked(json!({ "hit": false })), None);
    }

    #[test]
    fn a_drag_turns_the_same_on_every_display() {
        let _app = one_app();
        for scale in [1.0, 1.25, 1.5, 2.0] {
            let s = S { elem: [0.0, 0.0, 640.0, 480.0], scale, ..init() };
            let step = |button| drag_step(&s, button, (100.0, 100.0), (110.0, 104.0));
            assert_eq!((step(0), step(2)), ((10.0, 4.0), (10.0, 4.0)));
            assert_eq!(step(1), (10.0 * scale as f64, 4.0 * scale as f64));
        }
    }

    #[test]
    fn shift_and_the_main_button_pan_and_a_click_still_picks() {
        use PointerButton::{Middle, Primary, Secondary};
        use rune::{Mods, PhysicalInput};
        let one = one_app();
        one.show("a.usda");
        let mut rt = rune::Runtime::new(init(), view, (1000.0, 700.0), rune::Env::new(true, 1.0));
        rt.frame(0.0);
        for (button, mods, camera, picks) in [
            (Primary, Mods::NONE, 0, true),
            (Primary, Mods::SHIFT, 1, true),
            (Middle, Mods::NONE, 1, false),
            (Middle, Mods::SHIFT, 1, false),
            (Secondary, Mods::SHIFT, 2, false),
        ] {
            app().client.forget_all();
            rt.physical_input(PhysicalInput::Modifiers(mods));
            rt.button_down(500.0, 350.0, button);
            // Released before the button: the drag stays what it was at the press.
            rt.physical_input(PhysicalInput::Modifiers(Mods::NONE));
            rt.frame(0.0);
            assert_eq!(rt.state.press.map(|p| p.button), Some(camera), "{button:?} {mods:?}");
            rt.button_up(500.0, 350.0, button);
            rt.frame(0.0);
            assert_eq!(app().client.waiting().is_some(), picks, "{button:?} {mods:?}");
        }
        app().client.forget_all();
    }

    fn empty(_: &S, _: &mut Cx<S>) -> rune::El {
        rune::el()
    }

    #[test]
    fn escape_closes_the_message_first() {
        let _app = one_app();
        let mut rt = rune::Runtime::new(init(), empty, (200.0, 40.0), rune::Env::new(true, 1.0));
        rt.on_key = Some(on_key);
        rt.frame(0.0);
        {
            let mut c = app().core.lock().unwrap();
            c.error = Some("broken.usda cannot be opened".into());
            c.selected = Some("/World".into());
        }
        for left in [Some("/World"), None] {
            rt.key(KeyEvent::from(rune::Key::Escape));
            rt.frame(0.0);
            let c = app().core.lock().unwrap();
            assert_eq!((c.error.as_deref(), c.selected.as_deref()), (None, left));
        }
    }

    #[test]
    fn a_held_escape_closes_one_thing() {
        use rune::{Key, Mods, PhysicalInput, PhysicalKeyCode};
        let _app = one_app();
        let mut rt = rune::Runtime::new(init(), empty, (200.0, 40.0), rune::Env::new(true, 1.0));
        rt.on_key = Some(on_key);
        rt.frame(0.0);
        app().core.lock().unwrap().selected = Some("/World".into());
        for (repeat, left) in [(true, Some("/World")), (false, None)] {
            let mods = Mods::default();
            let key = PhysicalInput::Key {
                key: PhysicalKeyCode::Escape,
                mods,
                pressed: true,
                repeat,
                text: None,
                consumed_mods: Default::default(),
            };
            rt.physical_key_input(key, KeyEvent { key: Key::Escape, mods }, None);
            rt.frame(0.0);
            assert_eq!(app().core.lock().unwrap().selected.as_deref(), left);
        }
    }

    #[test]
    fn the_save_key_asks_for_a_name_once_there_is_a_picture() {
        use crate::state::Stage;
        let one = one_app();
        let mut rt = rune::Runtime::new(init(), empty, (200.0, 40.0), rune::Env::new(true, 1.0));
        rt.on_key = Some(on_key);
        rt.frame(0.0);
        let press = |rt: &mut rune::Runtime<S>| {
            rt.key(KeyEvent::from(rune::Key::Command('s')));
            rt.frame(0.0);
            rt.file_dialog().is_some()
        };
        rt.update(|s, _| s.snap.stage = Stage::Converged);
        assert!(!press(&mut rt), "no file is open");
        one.show("a.usda");
        for stage in [Stage::Loading, Stage::Failed] {
            rt.update(move |s, _| s.snap.stage = stage);
            assert!(!press(&mut rt), "{stage:?}");
        }
        rt.update(|s, _| s.snap.stage = Stage::Refining);
        assert!(press(&mut rt));
    }

    #[test]
    fn the_camera_keys_wait_behind_an_open_window() {
        let one = one_app();
        one.show("a.usda");
        let mut rt = rune::Runtime::new(init(), empty, (200.0, 40.0), rune::Env::new(true, 1.0));
        rt.on_key = Some(on_key);
        rt.frame(0.0);
        let windows: [(&str, fn(&mut S, bool)); 6] = [
            ("nothing", |_, _| ()),
            ("About", |s, on| s.about.open = on),
            ("all settings", |s, on| s.all_open = on),
            ("the log", |s, on| s.log_open = on),
            ("the dome light", |s, on| s.dome_open = on),
            ("a menu", |s, on| s.menu = on.then_some(Menu::Settings)),
        ];
        for (name, set) in windows {
            rt.update(move |s, _| set(s, true));
            for key in [rune::Key::Home, rune::Key::Text("f".into()), rune::Key::Text("F".into())] {
                app().core.lock().unwrap().camera = "/World/Camera".into();
                rt.key(KeyEvent::from(key.clone()));
                rt.frame(0.0);
                let moved = app().core.lock().unwrap().camera == FREE_CAMERA;
                assert_eq!(moved, name == "nothing", "{key:?} with {name} open");
            }
            rt.update(move |s, _| set(s, false));
        }
    }
}
