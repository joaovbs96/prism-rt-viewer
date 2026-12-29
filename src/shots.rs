//! Scripted runs, for tests: `--steps` does what a user would do, `--shot` saves a picture at the end.
//! On Windows a picture shows the viewer's own window, never the desktop, and the steps may press keys in it.
//! Elsewhere it is the newest frame, and the steps act through the app only.

use crate::app::app;
#[cfg(windows)]
use crate::capture;
use crate::input::{ELEM, Scripted, script};
use crate::state::Stage;
use crate::status::Snap;
use crate::ui::file_dialogs::save_target;
use hydra_viewport_ipc_rune::Rgba8;
use rune::Phase;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[derive(Clone, Debug)]
pub struct Plan {
    pub path: Option<PathBuf>,
    pub at: String,
    pub steps: Vec<String>,
}

impl Plan {
    pub fn parse(shot: Option<OsString>, at: Option<String>, steps: Option<String>) -> Option<Plan> {
        let steps: Vec<String> = steps
            .map(|s| s.split(';').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect())
            .unwrap_or_default();
        if shot.is_none() && steps.is_empty() {
            return None;
        }
        Some(Plan { path: shot.map(PathBuf::from), at: at.unwrap_or_else(|| "converged".into()), steps })
    }

    /// Whether the host has to send its frames as pixels. Off Windows a picture of the run is the newest of them, and
    /// there is nothing to read from a frame that stays on the graphics card.
    pub fn needs_pixels(&self) -> bool {
        let saves = |s: &String| s.starts_with("shot:") || s.starts_with("orbit:");
        !cfg!(windows) && (self.path.is_some() || self.steps.iter().any(saves))
    }
}

/// Writes a PNG tagged sRGB.
fn save_png(path: &Path, img: &Rgba8) -> Result<(), String> {
    let f = std::fs::File::create(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut enc = png::Encoder::new(std::io::BufWriter::new(f), img.w, img.h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.set_source_srgb(png::SrgbRenderingIntent::Perceptual);
    let mut w = enc.write_header().map_err(|e| e.to_string())?;
    w.write_image_data(&img.px).map_err(|e| e.to_string())
}

static LAST: Mutex<Option<Snap>> = Mutex::new(None);

/// The UI thread reports each new status here.
pub fn observe(s: &Snap) {
    *LAST.lock().unwrap() = Some(s.clone());
}

fn snap() -> Snap {
    LAST.lock().unwrap().clone().unwrap_or_default()
}

/// Whether the render has begun to refine.
fn refining(s: &Snap) -> bool {
    s.stage == Stage::Refining && s.progress.unwrap_or(0.0) > 0.04
}

/// Waits for a status. A failed render ends the wait: no other status follows it.
fn wait_for(limit: Duration, ok: impl Fn(&Snap) -> bool) -> bool {
    let t0 = Instant::now();
    while t0.elapsed() < limit {
        let s = snap();
        if ok(&s) {
            return true;
        }
        if s.stage == Stage::Failed {
            return false;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    false
}

#[cfg(windows)]
type Win = capture::Hwnd;

/// Off Windows there is no window to drive: shots and steps go through the app.
#[cfg(not(windows))]
#[derive(Clone, Copy)]
struct Win;

#[cfg(not(windows))]
fn window() -> Option<Win> {
    Some(Win)
}

#[cfg(windows)]
fn window() -> Option<capture::Hwnd> {
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_secs(20) {
        if let Some(h) = capture::own_window() {
            return Some(h);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    None
}

pub fn start() {
    let Some(plan) = crate::opts().shot.clone() else { return };
    std::thread::spawn(move || {
        let ok = run(&plan);
        eprintln!(
            "[shot] {} {}",
            plan.path.as_ref().map(|p| p.display().to_string()).unwrap_or_default(),
            if ok { "saved" } else { "FAILED" }
        );
        if !ok {
            crate::logbuf::mark_error();
        }
        crate::quit::quit(if ok { 0 } else { 1 });
    });
}

fn run(plan: &Plan) -> bool {
    let Some(hwnd) = window() else { return false };
    // A window that has not painted yet reads back white.
    #[cfg(windows)]
    let t0 = Instant::now();
    #[cfg(windows)]
    while t0.elapsed() < Duration::from_secs(15) {
        if let Some(img) = capture::grab(hwnd) {
            let i = ((10 * img.w + 10) * 4) as usize;
            if img.px.get(i).is_some_and(|v| *v < 250) {
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    std::thread::sleep(Duration::from_millis(400));
    let long = Duration::from_secs(900);
    for step in &plan.steps {
        if do_step(hwnd, step, long).is_none() {
            eprintln!("[step] failed: {step}");
            return false;
        }
    }
    let Some(out) = plan.path.clone() else { return true };
    match plan.at.as_str() {
        "empty" => std::thread::sleep(Duration::from_millis(1200)),
        "loading" => {
            if !wait_for(long, |s| s.stage == Stage::Loading) {
                return false;
            }
            std::thread::sleep(Duration::from_millis(900));
        }
        "refining" => {
            if !wait_for(long, refining) {
                return false;
            }
        }
        "converged" => {
            if !wait_for(long, |s| s.stage == Stage::Converged) {
                return false;
            }
            std::thread::sleep(Duration::from_millis(1500));
        }
        "moving" => {
            if !wait_for(long, |s| matches!(s.stage, Stage::Refining | Stage::Converged)) {
                return false;
            }
            std::thread::sleep(Duration::from_millis(800));
            return orbit_shot(hwnd, &out);
        }
        other => {
            let Some(ms) = other.strip_prefix("ms:").and_then(|v| v.parse().ok()) else {
                eprintln!("[shot] unknown state: {other}");
                return false;
            };
            std::thread::sleep(Duration::from_millis(ms));
        }
    }
    shot(hwnd, &out)
}

#[cfg(windows)]
fn picture(hwnd: Win) -> Result<Rgba8, String> {
    capture::grab(hwnd).ok_or_else(|| "the window cannot be read".into())
}

#[cfg(not(windows))]
fn picture(_: Win) -> Result<Rgba8, String> {
    app().host().ok_or("no host")?.snapshot()
}

fn shot(hwnd: Win, out: &Path) -> bool {
    picture(hwnd).and_then(|img| save_png(out, &img)).inspect_err(|e| eprintln!("[shot] {e}")).is_ok()
}

/// A short orbit drag with a screenshot while the camera moves.
fn orbit_shot(hwnd: Win, out: &Path) -> bool {
    let ([_, _, w, h], _) = *ELEM.lock().unwrap();
    let (cx, cy) = (w / 2.0, h / 2.0);
    script(Scripted::Pointer(Phase::Down, cx, cy));
    for i in 0..=25 {
        let a = i as f32 * 0.16;
        script(Scripted::Pointer(Phase::Move, cx + 60.0 * a.sin(), cy + 20.0 * a.cos() - 20.0));
        std::thread::sleep(Duration::from_millis(30));
    }
    let ok = shot(hwnd, out);
    script(Scripted::Pointer(Phase::Up, cx, cy));
    ok
}

#[cfg(windows)]
fn post_key(hwnd: capture::Hwnd, vk: u32) {
    post_key_scan(hwnd, vk, 0);
}

/// A key press with its scan code in the message (bits 16-24), which letter keys need to map.
#[cfg(windows)]
fn post_key_scan(hwnd: capture::Hwnd, vk: u32, scan: u32) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_KEYDOWN, WM_KEYUP};
    let lp = 1 | (scan << 16);
    // SAFETY: the messages hold only numbers.
    unsafe {
        PostMessageW(hwnd.0, WM_KEYDOWN, vk as usize, lp as isize);
        PostMessageW(hwnd.0, WM_KEYUP, vk as usize, (lp | 0xC000_0000) as isize);
    }
}

/// The numbers of a step, with commas between them.
fn numbers(arg: &str) -> Option<Vec<f32>> {
    arg.split(',').map(|n| n.trim().parse().ok()).collect()
}

/// Whether a step says `yes`; None when it says neither.
fn choice(arg: &str, yes: &str, no: &str) -> Option<bool> {
    (arg == yes || arg == no).then_some(arg == yes)
}

/// One step of a `--steps` run, with the calls that the UI makes. None when it cannot be done.
fn do_step(hwnd: Win, step: &str, long: Duration) -> Option<()> {
    let (name, arg) = step.split_once(':').unwrap_or((step, ""));
    crate::logbuf::log(&format!("STEP {step}"));
    let a = app();
    let wait = |ok: &dyn Fn(&Snap) -> bool| wait_for(long, ok).then_some(());
    match name {
        "wait" => match arg {
            "converged" => wait(&|s| s.stage == Stage::Converged)?,
            "refining" => wait(&refining)?,
            "frame" => wait(&|s| matches!(s.stage, Stage::Refining | Stage::Converged | Stage::Moving))?,
            ms => std::thread::sleep(Duration::from_millis(ms.parse().ok()?)),
        },
        "aov" => a.set_aov(arg),
        "camera" if arg == "free" => a.go_free(),
        "camera" => a.set_camera(arg),
        "material" => a.set_material(arg),
        "samples" | "denoise" | "preview" | "minscale" => {
            let mut st = a.settings();
            match name {
                "samples" => st.samples = Some(arg.parse().ok()?),
                "denoise" => st.denoise = Some(choice(arg, "on", "off")?),
                "minscale" => st.min_scale = Some(arg.parse().ok()?),
                _ => st.preview = Some(arg.into()),
            }
            a.apply_settings(st);
        }
        "device" => {
            // As the CPU | GPU buttons: the file opens again on a new host.
            a.use_device(choice(arg, "cpu", "gpu")?);
            std::thread::sleep(Duration::from_millis(500));
            wait(&|s| s.stage != Stage::Loading)?;
        }
        "set" => {
            // Any render setting, `set:<key>=<value>`; a float is written with a decimal point.
            let (key, v) = arg.split_once('=')?;
            let mut st = a.settings();
            st.extra.insert(key.into(), serde_json::from_str(v).unwrap_or_else(|_| v.into()));
            a.apply_settings(st);
        }
        "size" => {
            // The picture's size: `size:fill`, `size:fit`, `size:file` or `size:1920x1080`.
            use crate::picture::Size;
            a.set_size(match arg {
                "fill" => Size::Fill,
                "fit" => Size::Fit,
                "file" => Size::File,
                _ => Size::given(Some(crate::options::pair(arg, 'x')?)),
            });
        }
        "reset-settings" => a.reset_settings(),
        "open" => {
            a.open(PathBuf::from(arg));
            // Loading shows at once, then the new first frame ends it.
            std::thread::sleep(Duration::from_millis(500));
            wait(&|s| s.stage != Stage::Loading)?;
        }
        // Off Windows the keys' actions are called directly; F11 needs the window.
        #[cfg(not(windows))]
        "key" => match arg {
            "F" => a.go_free(),
            "Home" => a.home(),
            _ => return None,
        },
        #[cfg(windows)]
        "key" => match arg {
            "F11" => post_key(hwnd, 0x7A),
            "F" => post_key_scan(hwnd, 0x46, 0x21),
            "Home" => post_key_scan(hwnd, 0x24, 0x147),
            _ => return None,
        },
        #[cfg(windows)]
        "click" => {
            // A left click at client pixels "x,y", posted as window messages.
            use windows_sys::Win32::UI::WindowsAndMessaging::{
                PostMessageW, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
            };
            let (x, y) = crate::options::pair::<isize>(arg, ',')?;
            let lp = (y << 16) | (x & 0xFFFF);
            // SAFETY: the messages hold only numbers.
            unsafe {
                PostMessageW(hwnd.0, WM_MOUSEMOVE, 0, lp);
                std::thread::sleep(Duration::from_millis(150));
                PostMessageW(hwnd.0, WM_LBUTTONDOWN, 1, lp);
                std::thread::sleep(Duration::from_millis(80));
                PostMessageW(hwnd.0, WM_LBUTTONUP, 0, lp);
            }
        }
        #[cfg(windows)]
        "sys" => {
            use windows_sys::Win32::UI::WindowsAndMessaging::{SW_MAXIMIZE, SW_RESTORE, ShowWindow};
            let how = if choice(arg, "max", "restore")? { SW_MAXIMIZE } else { SW_RESTORE };
            // SAFETY: the call takes no pointers.
            unsafe {
                ShowWindow(hwnd.0, how);
            }
        }
        "shot" => shot(hwnd, Path::new(arg)).then_some(())?,
        "orbit" => orbit_shot(hwnd, Path::new(arg)).then_some(())?,
        "zoom" => {
            // Wheel steps at the viewport's centre, or at `x,y`: `zoom:-300` moves in.
            let v = numbers(arg)?;
            let ([_, _, w, h], _) = *ELEM.lock().unwrap();
            let (x, y) = (v.get(1).copied().unwrap_or(w / 2.0), v.get(2).copied().unwrap_or(h / 2.0));
            script(Scripted::Wheel(x, y, v[0]));
        }
        "drag" => {
            // A drag of `dx,dy` points from the viewport's centre, or from `x,y`, in steps.
            let v = numbers(arg)?;
            let [dx, dy, ..] = v[..] else { return None };
            let ([_, _, w, h], _) = *ELEM.lock().unwrap();
            let (cx, cy) = (v.get(2).copied().unwrap_or(w / 2.0), v.get(3).copied().unwrap_or(h / 2.0));
            script(Scripted::Pointer(Phase::Down, cx, cy));
            for i in 1..=10 {
                let t = i as f32 / 10.0;
                script(Scripted::Pointer(Phase::Move, cx + dx * t, cy + dy * t));
                std::thread::sleep(Duration::from_millis(40));
            }
            script(Scripted::Pointer(Phase::Up, cx + dx, cy + dy));
        }
        "dome" => {
            // `dome:intensity=2`, `exposure=`, `rotation=`, `file=<path>`, `add` or `reset`.
            let (key, v) = arg.split_once('=').unwrap_or((arg, ""));
            let number = v.parse::<f32>().ok();
            match (key, number) {
                ("add", _) => a.dome_edit(|e| e.created = true),
                ("reset", _) => a.dome_reset(),
                ("file", _) => {
                    let file = v.to_string();
                    a.dome_edit(move |e| e.file = file);
                }
                ("intensity", Some(n)) => a.dome_edit(move |e| e.intensity = n),
                ("exposure", Some(n)) => a.dome_edit(move |e| e.exposure = n),
                ("rotation", Some(n)) => a.dome_edit(move |e| e.rotation = n),
                _ => return None,
            }
        }
        // `about:open`, `licences`, `file=<part of a licence file's name>`.
        "about" => crate::about::step(arg),
        "reset" => a.reset_camera(),
        "save" => {
            // As Save image does. The host takes only absolute paths.
            let path = std::path::absolute(arg).map_err(|e| e.to_string());
            let saved =
                path.and_then(|p| save_target(p, None)).and_then(|p| a.save_picture(&p, Duration::from_secs(60)));
            crate::logbuf::log(&saved.as_ref().map_or_else(|e| format!("save: {e}"), |_| "saved the image".into()));
            saved.ok()?;
        }
        "info" => {
            let c = a.core.lock().unwrap();
            let h = c.host.as_ref().map(|h| h.status()).map(|s| (s.state.to_string(), s.cpu, s.reason, s.adapter));
            eprintln!(
                "[info] selected={:?} device={:?} camera={} aov={} material={} aovs={:?} host={:?} samples={:?}",
                c.selected,
                c.last.as_ref().and_then(|l| l.0.device.clone()),
                c.camera,
                c.want_aov,
                c.material,
                c.aovs,
                h,
                c.settings.as_ref().map(|s| (s.samples, s.denoise, s.preview.clone(), s.min_scale, s.extra.clone()))
            );
        }
        _ => return None,
    }
    Some(())
}

#[cfg(all(test, not(windows)))]
mod tests {
    use super::*;

    #[test]
    fn a_run_that_saves_a_picture_gets_pixels() {
        let needs = |shot: Option<&str>, steps: &str| {
            Plan::parse(shot.map(Into::into), None, Some(steps.into())).unwrap().needs_pixels()
        };
        assert!(needs(Some("a.png"), "") && needs(None, "wait:1;shot:a.png") && needs(None, "orbit:a.png"));
        // The host itself writes the picture of `save`.
        assert!(!needs(None, "wait:1;save:a.png;info"));
    }

    #[test]
    fn a_step_that_cannot_be_done_ends_the_run() {
        let _one = crate::testing::one_app();
        let plan = |steps: &str| Plan::parse(None, None, Some(steps.into())).unwrap();
        assert!(run(&plan("wait:1; camera:/Cam ;aov:normal;samples:8;denoise:off;size:64x32")));
        let wrong = [
            "wait:soon",
            "wait:1;walk",
            "size:large",
            "key:G",
            "set:prism:paths:maxDepth",
            "samples:many",
            "denoise:maybe",
            "device:tpu",
            "zoom:in",
            "drag:5",
            "dome:intensity=bright",
        ];
        // Without a host there is no picture to save.
        for steps in wrong.into_iter().chain(["save:never.png", "shot:never.png"]) {
            assert!(!run(&plan(steps)), "{steps}");
        }
        let shot = Plan { path: Some("never.png".into()), at: "later".into(), steps: Vec::new() };
        assert!(!run(&shot) && !Path::new("never.png").exists());
    }
}
