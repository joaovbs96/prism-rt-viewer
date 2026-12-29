//! The window: what it keeps, how it starts and when it draws again.

use crate::app::{app, surface};
#[cfg(windows)]
use crate::capture;
use crate::input::{Press, run_script};
use crate::options::opts;
use crate::status::{Snap, cpu_name, derive, tick};
use crate::{KNOWN_SAMPLES, about, app_menu, logbuf, shots, theme};
use rune::{ColorScheme, Tx, Waker};
use std::path::PathBuf;
use std::time::Duration;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Menu {
    First,
    Aov,
    Settings,
    Open,
}

pub struct S {
    pub elem: [f32; 4],
    pub scale: f32,
    pub press: Option<Press>,
    pub moved: f32,
    pub visible: bool,
    pub snap: Snap,
    pub menu: Option<Menu>,
    pub theme: theme::Choice,
    pub drop_hover: bool,
    /// The popup with the sample scenes.
    pub samples_open: bool,
    pub logo_white: rune::Pixels,
    pub logo_black: rune::Pixels,
    /// The log window: shown, where it sits (None until first shown), and the log version it drew.
    pub log_open: bool,
    pub log_pos: Option<[f32; 2]>,
    pub log_ver: u64,
    /// The dome light dialog: shown, and where it sits (None until first shown).
    pub dome_open: bool,
    pub dome_pos: Option<[f32; 2]>,
    /// The settings window: shown, its group tab, its search, the value being typed and the open choice list.
    pub all_open: bool,
    pub all_tab: String,
    pub all_search: rune::TextEdit,
    pub all_edit: Option<(String, rune::TextEdit)>,
    pub all_menu: Option<String>,
    pub about: about::About,
    pub app_menu: app_menu::AppMenu,
    /// The pictures of the known sample scenes, in the order of `KNOWN_SAMPLES`.
    pub thumbs: Vec<rune::Pixels>,
}

pub fn init() -> S {
    let png = |b: &[u8]| {
        let d = png::Decoder::new(std::io::Cursor::new(b));
        let mut r = d.read_info().expect("logo");
        let mut buf = vec![0; r.output_buffer_size()];
        let info = r.next_frame(&mut buf).expect("logo frame");
        buf.truncate(info.buffer_size());
        let rgba = match info.color_type {
            png::ColorType::Rgba => buf,
            png::ColorType::Rgb => buf.chunks_exact(3).flat_map(|c| [c[0], c[1], c[2], 255]).collect(),
            png::ColorType::GrayscaleAlpha => buf.chunks_exact(2).flat_map(|c| [c[0], c[0], c[0], c[1]]).collect(),
            _ => buf.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        };
        rune::Pixels::from_rgba(info.width, info.height, rgba)
    };
    S {
        elem: [0.0; 4],
        scale: 1.0,
        press: None,
        moved: 0.0,
        visible: true,
        snap: Snap::default(),
        menu: None,
        theme: opts().theme,
        drop_hover: false,
        samples_open: false,
        logo_white: png(include_bytes!("../assets/prism-logo-white.png")),
        logo_black: png(include_bytes!("../assets/prism-logo-black.png")),
        log_open: false,
        log_pos: None,
        log_ver: 0,
        dome_open: false,
        dome_pos: None,
        all_open: false,
        all_tab: String::new(),
        all_search: rune::TextEdit::default(),
        all_edit: None,
        all_menu: None,
        about: about::About::default(),
        app_menu: app_menu::AppMenu::new(),
        thumbs: KNOWN_SAMPLES.iter().map(|(_, _, picture)| png(picture)).collect(),
    }
}

pub fn scheme_of(c: theme::Choice) -> ColorScheme {
    match c {
        theme::Choice::System => ColorScheme::System,
        theme::Choice::Dark => ColorScheme::Dark,
        theme::Choice::Light => ColorScheme::Light,
    }
}

pub fn set_theme(s: &mut S, c: theme::Choice, tx: &mut Tx) {
    s.theme = c;
    tx.set_color_scheme(scheme_of(c));
}

pub fn setup(_: &mut S, waker: Waker) {
    *app().waker.lock().unwrap() = Some(waker.clone());
    surface().set_waker(waker.clone());
    std::thread::spawn(|| {
        let n = cpu_name();
        app().core.lock().unwrap().cpu_name = n;
        app().wake();
    });
    let w2 = waker.clone();
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(Duration::from_millis(120));
            if tick(&mut app().core.lock().unwrap(), logbuf::wall_us()) {
                w2();
            }
        }
    });
    if let Some(p) = opts().open.clone() {
        app().open(p);
    } else if let Err(e) = opts().prism() {
        // The start page says at once that no file will open.
        logbuf::mark_error();
        logbuf::log(&e);
        let mut c = app().core.lock().unwrap();
        (c.error, c.dirty) = (Some(e), true);
    }
    shots::start();
}

/// Files that Finder or the Dock gives to the app, as macOS sends them at its start and while it runs. The first one
/// opens, as with a drop on the window.
pub fn open_files(_: &mut S, paths: &[PathBuf], tx: &mut Tx) {
    let Some(file) = paths.first() else { return };
    app().open(file.clone());
    // The window may be minimised.
    if let Some(key) = tx.window_key().map(String::from) {
        tx.focus_window(key);
    }
}

pub fn poll(s: &mut S, _: f64, tx: &mut Tx) -> bool {
    let a = app();
    run_script(s, tx);
    // Rune also reports a covered window as not visible, and finds it uncovered only when it draws. The host's
    // frames make it draw, so only a minimised or hidden window pauses the host.
    #[cfg(windows)]
    let vis = tx.window_visible() || capture::own_window().is_some_and(|h| !capture::is_minimized(h));
    // macOS reports occlusion as it changes; Wayland has no minimised state, only hiding.
    #[cfg(not(windows))]
    let vis = tx.window_visible();
    if vis != s.visible {
        s.visible = vis;
        a.core.lock().unwrap().hidden = !vis;
        if let Some(h) = a.host() {
            h.set_visible(vis);
        }
    }
    let changed = app_menu::poll(s) | about::poll(s) || (s.log_open && logbuf::version() != s.log_ver);
    if changed {
        s.log_ver = logbuf::version();
    }
    let mut c = a.core.lock().unwrap();
    if !std::mem::take(&mut c.dirty) {
        return changed;
    }
    let sn = derive(s, &c);
    drop(c);
    shots::observe(&sn);
    if sn != s.snap {
        s.snap = sn;
        return true;
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hydra::Meta;
    use crate::state::Core;
    use crate::testing::one_app;
    use hydra_viewport_ipc_rune::testing::wait;

    /// There are no such files: the open ends with a message.
    #[test]
    fn the_first_of_the_files_from_the_system_opens() {
        let _one = one_app();
        let mut rt = rune::Runtime::new(init(), crate::ui::view, (1000.0, 700.0), rune::Env::new(true, 1.0));
        let requests = || app().core.lock().unwrap().request;
        let before = requests();
        rt.update(|s, tx| open_files(s, &[], tx));
        assert_eq!(requests(), before);
        rt.update(|s, tx| open_files(s, &["a scene é & b.usda".into(), "other.usda".into()], tx));
        assert_eq!(requests(), before + 1);
        assert!(wait(|| app().core.lock().unwrap().error.is_some()));
    }

    #[test]
    fn a_message_shows_though_nothing_else_changes() {
        let one = one_app();
        one.show("a.usda");
        app().core.lock().unwrap().last = Some((Meta::parse(r#"{"conv": 1}"#), 64, 48));
        app().core.lock().unwrap().dirty = true;
        let mut rt = rune::Runtime::new(init(), crate::ui::view, (1000.0, 700.0), rune::Env::new(true, 1.0));
        rt.poll = Some(poll);
        let mut shows = |text: &str| {
            rt.frame(0.0);
            rt.elements().iter().any(|e| e.text.as_deref().is_some_and(|t| t.contains(text)))
        };
        assert!(shows("Converged") && !shows("the disk is full"));
        let messages: [(&str, fn(&mut Core) -> &mut Option<String>); 3] = [
            ("the disk is full", |c| &mut c.error),
            ("2 files were skipped", |c| &mut c.notice),
            ("cannot be shown", |c| &mut c.view_error),
        ];
        for (text, slot) in messages {
            {
                let mut c = app().core.lock().unwrap();
                *slot(&mut c) = Some(text.into());
                c.dirty = true;
            }
            assert!(shows(text), "{text}");
            assert!(app().close_error() && !shows(text), "{text}");
        }
    }
}
