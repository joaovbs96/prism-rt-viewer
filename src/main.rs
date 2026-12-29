//! PrismRT viewer: a Rune window showing a PrismRT (hdPrism) Hydra render from an out-of-process host.
// A release build opens no console window; `attach_console` brings the output to a terminal it was started from.
#![cfg_attr(all(windows, not(any(debug_assertions, test))), windows_subsystem = "windows")]

mod about;
mod aov;
mod app;
mod app_menu;
#[cfg(windows)]
mod capture;
mod dome;
mod events;
mod folders;
#[cfg(all(target_os = "linux", target_env = "gnu"))]
mod glibc;
mod helper;
mod host_process;
mod hydra;
mod input;
mod logbuf;
mod open;
mod options;
mod orbit;
mod package;
mod picture;
mod plain_text;
mod quit;
mod samples;
mod scene;
mod settings;
mod shots;
mod state;
mod status;
#[cfg(test)]
mod testing;
mod theme;
mod ui;
#[cfg(unix)]
mod unixutil;
mod views;
mod window;
#[cfg(windows)]
mod winutil;
// The POSIX helpers stand in for the Win32 ones under the same name.
#[cfg(unix)]
use unixutil as winutil;

use input::on_key;
use options::{HELP, opts};
use quit::{ENDING, WINDOW_LIMIT, end_run, give_up, on_quit, window_failure};
use rune::{AppSpec, Tx};
use std::sync::atomic::Ordering;
use window::{S, init, open_files, poll, scheme_of, setup};

/// PrismRT's version in its packages (`PRISM_VERSION` at build time), else the crate's.
pub(crate) const VERSION: &str = match option_env!("PRISM_VERSION") {
    Some(v) => v,
    None => env!("CARGO_PKG_VERSION"),
};

/// The samples that have a name and a picture here: file (scene or material), name on the card, picture; in the order
/// of the cards.
const KNOWN_SAMPLES: [(&str, &str, &[u8]); 8] = [
    ("InOneWeekend.usda", "In One Weekend", include_bytes!("../assets/samples/InOneWeekend.png")),
    ("CornellBox.usda", "Cornell Box", include_bytes!("../assets/samples/CornellBox.png")),
    ("BackdropWalls.usda", "Backdrop Walls", include_bytes!("../assets/samples/BackdropWalls.png")),
    ("BackdropToys.usda", "Backdrop Toys", include_bytes!("../assets/samples/BackdropToys.png")),
    ("open_pbr_car_paint.mtlx", "Car Paint", include_bytes!("../assets/samples/open_pbr_car_paint.png")),
    ("GlassMugOfBeads.usda", "Glass Mug of Beads", include_bytes!("../assets/samples/GlassMugOfBeads.png")),
    ("YarnSpiral.usda", "Yarn Spiral", include_bytes!("../assets/samples/YarnSpiral.png")),
    ("Cloud.usda", "Cloud", include_bytes!("../assets/samples/Cloud.png")),
];

/// Scenes of the folder that have no card: made for tests.
const SAMPLES_WITHOUT_CARD: [&str; 1] = ["QuadTest.usda"];

/// A windowed build has no terminal: the reason of a crash also goes to `viewer.log`.
fn log_crashes() {
    let print = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        // The window may go on after a crash of another thread: the log stays all the same.
        logbuf::mark_error();
        logbuf::log(&format!("crash in thread {}: {info}", std::thread::current().name().unwrap_or("without a name")));
        print(info);
    }));
}

/// The program's icon. The Linux desktop entry has the same file.
const ICON: &[u8] = include_bytes!("../packaging/linux/prismrt-viewer.png");

fn main() {
    #[cfg(windows)]
    winutil::attach_console();
    let asks = |names: [&str; 2]| std::env::args_os().skip(1).any(|a| names.iter().any(|n| a == *n));
    if asks(["-h", "--help"]) {
        println!("{HELP}");
        return;
    }
    if asks(["-V", "--version"]) {
        println!("PrismRT Viewer {VERSION} (preview)");
        return;
    }
    let o = opts();
    log_crashes();
    logbuf::log(&format!("viewer start, version {VERSION} (preview)"));
    for problem in &o.problems {
        eprintln!("prismrt-viewer: {problem}");
        logbuf::log(&format!("command line: {problem}"));
    }
    if let Some(file) = &o.check {
        let checked = open::check(file);
        println!("{}", logbuf::all());
        folders::remove_at_exit();
        if let Err(e) = checked {
            eprintln!("prismrt-viewer: {e}");
            std::process::exit(1);
        }
        return;
    }
    // The package environment and the renderer list are the same for every file: prepare them while the window comes up.
    // The About window's facts come after them, because no file waits for those.
    let (pkg, host, cpu) = (o.pkg.clone(), o.host.clone(), o.cpu);
    std::thread::spawn(move || {
        if let Some(pkg) = &pkg {
            let env = package::prism_env_cached(pkg, cpu);
            logbuf::log("prefetch: package env ready");
            if host.exists() && env.is_ok() {
                let _ = hydra::list_renderers_cached(&host, &env.ok());
                logbuf::log("prefetch: renderers listed");
            }
        }
        about::ask(pkg, cpu);
    });
    let spec = AppSpec {
        setup: Some(setup),
        poll: Some(poll),
        on_key: Some(on_key),
        min_size: Some(ui::MIN_WINDOW),
        ..AppSpec::new("PrismRT Viewer (preview)", o.window, init, ui::view)
    };
    // The window's Wayland app id and X11 class: the desktop matches them to `prismrt-viewer.desktop`.
    rune::set_app_id("prismrt-viewer");
    if let Err(e) = rune::set_app_icon(ICON) {
        logbuf::log(&e);
    }
    let mut builder = rune::App::new(spec)
        .titlebar(rune::Titlebar::new(ui::HEADER_H).own_frame(true))
        .color_scheme(scheme_of(o.theme));
    if let Some(p) = o.window_pos {
        builder = builder.logical_position(p);
    }
    if o.no_activate {
        builder = builder.windows_window(rune::WindowsWindowOptions::default().no_activate(true));
    }
    // Elsewhere an opened file is an argument, which the command line's options read.
    if cfg!(target_os = "macos") {
        builder = builder.on_open_files(open_files);
    }
    // On Windows the window, its graphics device and the textures it shares with the host go before the host is
    // asked to quit, so that neither side still uses them. Elsewhere a shared picture stays valid until
    // both sides have let go of it.
    if cfg!(windows) {
        rune::orderly_exit();
    }
    rune::fast_exit(end_run);
    let window = builder.handle();
    std::thread::spawn(move || {
        if let Some(reason) = window_failure(|| window.window_error(), || ENDING.load(Ordering::Acquire)) {
            give_up(&reason);
            window.quit();
            std::thread::sleep(WINDOW_LIMIT);
            end_run();
        }
    });
    // A window that cannot even be created ends the program at once.
    let open_failed = |_: &mut S, reason: &str, _: &mut Tx| {
        give_up(reason);
        end_run();
    };
    builder.on_open_failed(open_failed).on_quit(on_quit).run();
    end_run();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_icon_is_a_picture_that_the_system_reads() {
        assert_eq!(rune::set_app_icon(ICON), Ok(()));
    }

    #[test]
    fn a_crash_leaves_its_reason_in_the_log() {
        log_crashes();
        let crash = std::thread::Builder::new().name("reader".into()).spawn(|| panic!("a crash for the test")).unwrap();
        assert!(crash.join().is_err());
        let log = logbuf::all();
        assert!(log.contains("crash in thread reader: panicked at ") && log.contains("a crash for the test"), "{log}");
    }
}
