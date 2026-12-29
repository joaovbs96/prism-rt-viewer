//! Opening a file: it is read first, then a host for it takes the place of the running one.

use crate::app::{App, surface};
use crate::events::on_host_event;
use crate::host_process;
use crate::hydra;
use crate::options::{absolute, opts};
use crate::quit::OPEN_WAIT;
use crate::scene::{self, Loaded, Pkg};
use crate::state::{FREE_CAMERA, LoadState, default_settings};
use crate::status::STOPPING;
use crate::{dome, folders, logbuf, package, shots};
use hydra_viewport_ipc_rune::{Config, Event, NEXT_WAIT, SurfaceHost, View};
use std::path::{Path, PathBuf};
use std::sync::Arc;
#[cfg(any(windows, target_os = "linux", test))]
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

impl App {
    /// Reads the open file again: its own settings and its start camera are back.
    pub fn reload(self: &Arc<Self>) {
        let path = self.core.lock().unwrap().file.as_ref().map(|f| f.path.clone());
        if let Some(p) = path {
            self.open(p);
        }
    }

    /// The file on its way in, else the open one.
    pub fn file_path(&self) -> Option<PathBuf> {
        let c = self.core.lock().unwrap();
        c.loading.as_ref().map(|l| l.path.clone()).or_else(|| c.file.as_ref().map(|f| f.path.clone()))
    }

    /// Opens a file: prepares it, replaces the host. Loading shows until the new host's first frame.
    pub fn open(self: &Arc<Self>, path: PathBuf) {
        self.open_on(path, false);
    }

    /// `reopen`: the same file on a new host (a device switch), keeping the view and the dome light edits.
    pub fn open_on(self: &Arc<Self>, path: PathBuf, reopen: bool) {
        // The host that goes may be busy or hung: the last pose it reported stands then.
        if reopen {
            self.ask_pose();
        }
        let path = absolute(&path);
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let request = {
            let mut c = self.core.lock().unwrap();
            c.request += 1;
            c.reopen = reopen;
            c.loading =
                Some(LoadState { path: path.clone(), name, note: "Reading the file".into(), started: Instant::now() });
            (c.error, c.notice, c.view_error, c.saved) = (None, None, None, None);
            c.dirty = true;
            c.request
        };
        self.wake();
        let me = self.clone();
        std::thread::spawn(move || me.open_blocking(path, request));
    }

    /// Gives up the file that is being read; the scene on screen stays. False once its host is being replaced.
    pub fn cancel_open(&self) -> bool {
        let mut c = self.core.lock().unwrap();
        if c.loading.is_none() || c.generation == c.request {
            return false;
        }
        logbuf::log("open cancelled");
        c.request += 1;
        c.stay();
        true
    }

    fn open_blocking(self: &Arc<Self>, path: PathBuf, request: u64) {
        logbuf::log("open requested");
        let fail = |me: &Arc<App>, msg: String| {
            logbuf::mark_error();
            logbuf::log(&format!("open failed: {msg}"));
            let mut c = me.core.lock().unwrap();
            if c.request != request {
                return;
            }
            c.stay();
            c.error = Some(msg);
            drop(c);
            me.wake();
        };
        let pkg = match prism(self.settings().cpu) {
            Ok(pkg) => pkg,
            Err(e) => return fail(self, e),
        };
        logbuf::log("package env ready");
        let ocio = pkg.env.iter().flatten().find(|(k, _)| k.eq_ignore_ascii_case("OCIO")).map(|(_, v)| v.clone());
        self.core.lock().unwrap().env_config = ocio.unwrap_or_default();
        // Listing the renderers and the stage's cameras are independent: run them side by side.
        let listing = {
            let (host, env) = (opts().host.clone(), pkg.env.clone());
            std::thread::spawn(move || hydra::list_renderers_cached(&host, &env))
        };
        let prepared = scene::prepare(&pkg, &path);
        let listed = listing.join().unwrap_or_else(|_| Ok(Vec::new()));
        let loaded = match listed.and(prepared) {
            Ok(l) => l,
            Err(e) => return fail(self, e),
        };
        logbuf::log("file prepared (cameras listed)");
        // The old host goes only once the new file is known to be good.
        self.replace_host(request, || self.launch(loaded, pkg, request));
    }

    /// Stops the host and puts the one that `start` gives in its place, unless a newer open is on its way.
    pub fn replace_host(self: &Arc<Self>, request: u64, start: impl FnOnce() -> SurfaceHost) {
        let _turn = self.turn.lock().unwrap();
        let old = {
            let mut c = self.core.lock().unwrap();
            if c.request != request || c.closing {
                logbuf::log("open given up for a newer one, or for the end");
                return;
            }
            c.generation = request;
            c.host.take()
        };
        let note = |text: &str| {
            let mut c = self.core.lock().unwrap();
            let newest = c.request == request;
            if let (true, Some(l)) = (newest, c.loading.as_mut()) {
                l.note = text.into();
            }
            drop(c);
            self.wake();
        };
        if let Some(h) = old {
            // Its answers do not count from here on: nothing waits for them.
            self.client.forget_all();
            note(STOPPING);
            h.stop();
            // One that takes longer goes on ending beside the next, which waits when there is a second one.
            let ended = h.ended(NEXT_WAIT);
            let mut c = self.core.lock().unwrap();
            c.leaving.retain(|h| !h.ended(Duration::ZERO));
            if !ended {
                c.leaving.push(h);
            }
            if c.closing {
                return;
            }
        }
        note("Starting PrismRT");
        let host = start();
        {
            let mut c = self.core.lock().unwrap();
            // The viewer's end may have begun while it started.
            if c.closing {
                host.stop();
            }
            c.host = Some(host);
            c.runs = 0;
            c.was_running = false;
        }
        // The host may have begun to run before it was in place.
        on_host_event(self, request, Event::Status);
        // A resize while it started reached no host.
        let now = self.core.lock().unwrap().layout_px;
        if let (Some(h), Some((w, height, ratio))) = (self.host(), now) {
            h.set_view_size(w, height, ratio);
        }
        note("Rendering the first frame");
    }

    /// For the viewer's own end: every host is asked to shut down, that of an open still on its way included, and
    /// no other one starts.
    pub fn close(&self) -> Vec<SurfaceHost> {
        let take = || {
            let mut c = self.core.lock().unwrap_or_else(|e| e.into_inner());
            c.closing = true;
            let hosts: Vec<_> = c.host.take().into_iter().chain(std::mem::take(&mut c.leaving)).collect();
            hosts.iter().for_each(SurfaceHost::stop);
            hosts
        };
        let mut hosts = take();
        let t0 = Instant::now();
        while matches!(self.turn.try_lock(), Err(std::sync::TryLockError::WouldBlock)) && t0.elapsed() < OPEN_WAIT {
            std::thread::sleep(Duration::from_millis(20));
        }
        hosts.extend(take());
        hosts
    }

    fn launch(self: &Arc<Self>, loaded: Loaded, pkg: Pkg, request: u64) -> SurfaceHost {
        let o = opts();
        let force_cpu = o.cpu_frames || o.shot.as_ref().is_some_and(shots::Plan::needs_pixels);
        // On Windows the host is told the card for frames through memory too.
        #[cfg(any(windows, target_os = "linux"))]
        if cfg!(windows) || !force_cpu {
            wait_for_card();
        }
        let (settings, view) = {
            let mut c = self.core.lock().unwrap();
            let same_file = c.enter_view(&loaded);
            if !same_file {
                c.take_file_settings(&loaded.settings);
                (c.size, c.size_before) = (None, None);
            }
            c.settings.get_or_insert_with(default_settings).up_z = loaded.geom.up_z;
            let s = c.settings.clone().unwrap_or_else(default_settings);
            c.host_cpu = s.cpu;
            c.host_settings = c.sent();
            c.last = None;
            c.samples.clear();
            c.conv_secs = None;
            c.change_us = logbuf::wall_us();
            let edit = match c.dome.take() {
                Some(d) if same_file => d.carry_over(loaded.dome.clone(), loaded.sky.clone(), loaded.geom.up_z),
                _ => dome::initial(loaded.dome.clone(), loaded.sky.clone(), loaded.geom.up_z),
            };
            c.dome_replay = edit.edited;
            // The new host starts with its plain view, and the file's pictures may be in another space.
            (c.view_sent, c.view_error, c.out_space) = (None, None, None);
            c.notice = load_notice(loaded.unread, loaded.skipped);
            if c.notice.is_some() {
                // The notice points at the log: keep its file.
                logbuf::mark_error();
            }
            c.dome = Some(edit);
            c.dome_inflight = None;
            c.dome_dirty = false;
            c.file = Some(loaded.clone());
            // The first scene camera's shape from the start: the picture does not change size once it shows.
            if let Some(elem) = c.elem {
                let first = if c.view_kept { Some(&c.camera) } else { loaded.cameras.first() };
                c.layout_px = Some(c.frame_through(first.map_or(FREE_CAMERA, |s| s.as_str()), elem));
            }
            let v = match c.layout_px {
                Some((w, h, dpr)) => View { w, h, dpr, visible: true },
                None => View { w: 1280, h: 720, dpr: 1.0, visible: true },
            };
            (c.host_settings.clone(), v)
        };
        if self.core.lock().unwrap().renderers.is_empty() {
            let list = hydra::list_renderers_cached(&o.host, &pkg.env).unwrap_or_default();
            logbuf::log("renderers listed");
            self.core.lock().unwrap().renderers = list;
        }
        let rid = {
            let c = self.core.lock().unwrap();
            hydra::pick(&c.renderers, "prism").unwrap_or_else(|| "HdPrismRendererPlugin".into())
        };
        std::fs::create_dir_all(&o.log_dir).ok();
        // The first frame already shows the document's material.
        let mut extra = Vec::new();
        let material = self.core.lock().unwrap().material.clone();
        if let Some(mtlx) = loaded.mtlx.as_ref().filter(|_| !material.is_empty()) {
            let layer = folders::work_dir().join("material.usda");
            match std::fs::write(&layer, hydra::material_usda(mtlx, &material)) {
                Ok(()) => extra = vec!["--usda".into(), format!("material={}", layer.display())],
                Err(e) => logbuf::log(&format!("cannot write {}: {e}", layer.display())),
            }
        }
        // The hosts of one run share the log, so that the end of each stays in it.
        let log = o.log_dir.join("host.log");
        static NEW_LOG: std::sync::Once = std::sync::Once::new();
        NEW_LOG.call_once(|| {
            let _ = std::fs::remove_file(&log);
        });
        let launch = hydra::Launch { renderer: rid, scene: loaded.stage.clone(), settings, extra };
        let (me, awake) = (self.clone(), self.clone());
        let cfg = Config {
            args: launch.args(),
            env: pkg.env.clone(),
            force_cpu,
            producers: self.producers.clone(),
            log: Some(host_process::log_to(&log, move || awake.wake())),
            ..host_process::config(&o.host)
        };
        logbuf::log("host spawn");
        SurfaceHost::new(cfg, surface().clone(), view, move |e| on_host_event(&me, request, e))
    }
}

/// Waits until Rune knows the graphics card that it draws the window with. The host is told at its start, and can share
/// its frames only on that card. When Rune does not know it in time, the frames may have to come through memory; Rune
/// never knows it when it draws with OpenGL, so only one host waits for the whole time.
#[cfg(any(windows, target_os = "linux"))]
fn wait_for_card() {
    #[cfg(windows)]
    let known = || rune::native_surface::windows::adapter_luid().is_some();
    #[cfg(target_os = "linux")]
    let known = || rune::native_surface::linux::render_gpu_info().is_some();
    static WAITED: AtomicBool = AtomicBool::new(false);
    wait_once(known, Duration::from_secs(10), &WAITED);
}

/// Waits until `known`, up to `limit`. `waited`: an earlier wait took that long for nothing, and this one ends at once.
#[cfg(any(windows, target_os = "linux", test))]
fn wait_once(known: impl Fn() -> bool, limit: Duration, waited: &AtomicBool) {
    let t0 = Instant::now();
    while !known() && !waited.load(Ordering::Relaxed) {
        if t0.elapsed() >= limit {
            waited.store(true, Ordering::Relaxed);
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// PrismRT with the environment for its programs.
fn prism(cpu: bool) -> Result<Pkg, String> {
    let dir = opts().prism()?;
    Ok(Pkg { env: Some(package::prism_env_cached(dir, cpu)?), dir: dir.into() })
}

/// Opens a file as the window does, up to the start of a host: a package that lacks a part of that fails here.
pub fn check(file: &Path) -> Result<(), String> {
    let pkg = prism(opts().cpu)?;
    let renderers = hydra::list_renderers_cached(&opts().host, &pkg.env)?;
    hydra::pick(&renderers, "prism").ok_or("The Hydra host does not find PrismRT's renderer")?;
    let read = scene::prepare(&pkg, &absolute(file))?;
    load_notice(read.unread, read.skipped).map_or(Ok(()), Err)
}

/// What the window says about a file that opened with something missing.
fn load_notice(unread: bool, skipped: usize) -> Option<String> {
    let unread = unread.then(|| "The file's cameras and settings could not be read, see the log".to_string());
    unread.or_else(|| skipped_notice(skipped))
}

fn skipped_notice(n: usize) -> Option<String> {
    let files = if n == 1 { "file was" } else { "files were" };
    (n > 0).then(|| format!("{n} {files} skipped, see the log"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::RenderSettings;
    use crate::state::Stage;
    use crate::status::derive;
    use crate::testing::{STAND_IN, new_app, pid, request};
    use crate::window::init;
    use hydra_viewport_ipc_rune::State;
    use hydra_viewport_ipc_rune::testing::{Files, wait};

    #[test]
    fn an_open_that_ends_after_a_newer_one_changes_nothing() {
        let a = new_app();
        let (large, small) = (request(&a, "large"), request(&a, "small"));
        a.replace_host(small, || STAND_IN.host("silent"));
        assert!(wait(|| pid(&a) != 0));
        let kept = pid(&a);
        a.replace_host(large, || panic!("the older open starts no host"));
        assert_eq!((pid(&a), a.core.lock().unwrap().generation), (kept, small));
        a.host().unwrap().stop();
    }

    #[test]
    fn two_opens_leave_one_host() {
        let a = new_app();
        let first = request(&a, "first");
        let (started, newer) = (std::sync::mpsc::channel(), std::sync::mpsc::channel::<()>());
        let b = a.clone();
        let opening = std::thread::spawn(move || {
            b.replace_host(first, || {
                let h = STAND_IN.host("silent");
                started.0.send(h.clone()).unwrap();
                // The second file is ready before this host is in place.
                newer.1.recv().unwrap();
                std::thread::sleep(Duration::from_millis(200));
                h
            })
        });
        let old = started.1.recv().unwrap();
        assert!(wait(|| old.child_pid() != 0));
        let second = request(&a, "second");
        newer.0.send(()).unwrap();
        a.replace_host(second, || STAND_IN.host("silent"));
        opening.join().unwrap();
        assert!(wait(|| pid(&a) != 0) && pid(&a) != old.child_pid());
        assert!(old.ended(Duration::from_secs(60)), "the first host still runs");
        assert_eq!(a.core.lock().unwrap().generation, second);
        a.host().unwrap().stop();
    }

    #[test]
    fn a_new_host_starts_beside_one_old_one_at_most() {
        let a = new_app();
        let files: Vec<_> = (0..4).map(|n| Files::new(&format!("quick{n}"))).collect();
        let open = |n: usize| {
            let request = request(&a, "scene");
            a.replace_host(request, || STAND_IN.waiting(&files[n].0, a.producers.clone()));
            a.host().unwrap()
        };
        let waits = |h: &SurfaceHost| h.status().state == State::Waiting;
        for n in 0..2 {
            let h = open(n);
            assert!(wait(|| h.running()), "state {}", h.status().state);
        }
        // Two old ones are still at it: the third file waits, and its window says why.
        let third = open(2);
        assert!(wait(|| waits(&third)), "state {}", third.status().state);
        let shown = derive(&init(), &a.core.lock().unwrap());
        assert_eq!((shown.loading_note.as_str(), shown.stage), (STOPPING, Stage::Loading));
        // A newer file takes its place at once.
        let fourth = open(3);
        assert!(
            wait(|| third.status().state == State::Stopped && waits(&fourth)),
            "states {}, {}",
            third.status().state,
            fourth.status().state
        );
        assert_eq!(third.child_pid(), 0);
        files[0].go();
        assert!(wait(|| fourth.running()), "state {}", fourth.status().state);
        assert_eq!((files[0].closed().as_deref(), files[1].closed()), (Some("0"), None));
        files.iter().for_each(Files::go);
        assert!(a.close().iter().all(|h| h.ended(Duration::from_secs(100))));
        assert_eq!(a.producers.running(), 0);
    }

    #[test]
    fn nothing_waits_for_a_host_that_was_replaced() {
        let a = new_app();
        let first = request(&a, "first");
        a.replace_host(first, || STAND_IN.host("silent"));
        assert!(wait(|| a.host().unwrap().running()));
        let saved = std::thread::scope(|s| {
            let save = s.spawn(|| a.save_picture(Path::new("never.png"), Duration::from_secs(600)));
            assert!(wait(|| a.client.waiting().is_some()));
            let second = request(&a, "second");
            a.replace_host(second, || STAND_IN.host("silent"));
            assert_eq!(a.client.waiting(), None);
            save.join().unwrap()
        });
        assert!(saved.unwrap_err().starts_with("PrismRT is not running"));
        a.host().unwrap().stop();
    }

    #[test]
    fn the_end_waits_for_every_host_and_starts_no_other() {
        let a = new_app();
        let files = Files::new("every");
        let first = request(&a, "first");
        a.replace_host(first, || STAND_IN.waiting(&files.0, a.producers.clone()));
        assert!(wait(|| a.host().unwrap().running()));
        let second = request(&a, "second");
        a.replace_host(second, || STAND_IN.host("silent"));
        assert!(wait(|| pid(&a) != 0));
        let hosts = a.close();
        assert_eq!(hosts.len(), 2, "the slow first host is still known");
        files.go();
        assert!(hosts.iter().all(|h| h.ended(Duration::from_secs(100))));
        assert_eq!(files.closed().as_deref(), Some("0"));
        let third = request(&a, "third");
        a.replace_host(third, || panic!("no host starts at the end"));
        assert!(a.host().is_none());
        // One that was already starting is asked to quit.
        a.core.lock().unwrap().closing = false;
        a.replace_host(third, || {
            a.core.lock().unwrap().closing = true;
            STAND_IN.host("silent")
        });
        assert!(a.host().unwrap().ended(Duration::from_secs(100)));
    }

    #[test]
    fn a_host_replaced_before_its_process_exists_ends() {
        let a = new_app();
        let replaced = Arc::new(AtomicBool::new(false));
        let r = replaced.clone();
        let first = request(&a, "first");
        // The host reports "starting" just before it creates its process: here that waits for the second open.
        a.replace_host(first, || {
            STAND_IN.host_with("silent", move |_| {
                wait(|| r.load(Ordering::Relaxed));
            })
        });
        let old = a.host().unwrap();
        assert!(wait(|| old.status().state == State::Starting));
        let second = request(&a, "second");
        a.replace_host(second, || STAND_IN.host("silent"));
        replaced.store(true, Ordering::Relaxed);
        assert!(wait(|| old.status().state == State::Stopped), "the first host still runs");
        assert!(wait(|| pid(&a) != 0));
        a.host().unwrap().stop();
    }

    #[test]
    fn skipped_files_are_counted_in_words() {
        assert_eq!(super::skipped_notice(0), None);
        assert_eq!(super::skipped_notice(1).as_deref(), Some("1 file was skipped, see the log"));
        assert_eq!(super::skipped_notice(3).as_deref(), Some("3 files were skipped, see the log"));
        assert_eq!(
            super::load_notice(true, 0).as_deref(),
            Some("The file's cameras and settings could not be read, see the log")
        );
        assert_eq!(super::load_notice(false, 1), super::skipped_notice(1));
    }

    /// Reads a sample scene of the package in `PRISM_PKG_DIR`. Without one, the check says what is missing.
    #[test]
    fn a_file_can_be_checked_without_a_window() {
        let Some(pkg) = opts().pkg.as_deref() else {
            assert_eq!(check(Path::new("a.usda")), Err(opts().prism().unwrap_err()));
            return;
        };
        let scenes = package::sample_scenes_dir(pkg).unwrap();
        let sample = crate::samples::sample_scenes().iter().find(|s| s.name == "Cornell Box").unwrap();
        assert_eq!(check(&sample.path), Ok(()));
        assert!(check(&scenes.join("missing.usda")).unwrap_err().ends_with("does not exist"));
    }

    #[test]
    fn a_card_that_stays_unknown_is_waited_for_once() {
        let (waited, asked) = (AtomicBool::new(false), std::cell::Cell::new(0));
        let known = |after: u32| {
            asked.set(asked.get() + 1);
            asked.get() > after
        };
        wait_once(|| known(3), Duration::from_secs(60), &waited);
        assert_eq!((asked.take(), waited.load(Ordering::Relaxed)), (4, false));
        wait_once(|| known(u32::MAX), Duration::from_millis(50), &waited);
        assert!(asked.take() > 1 && waited.load(Ordering::Relaxed));
        wait_once(|| known(u32::MAX), Duration::from_secs(60), &waited);
        assert_eq!(asked.take(), 1);
    }

    #[test]
    fn a_file_that_is_being_read_can_be_cancelled() {
        let a = new_app();
        assert!(!a.cancel_open());
        let n = request(&a, "large");
        assert_eq!(a.file_path(), Some("large".into()));
        assert!(a.cancel_open());
        assert!(a.core.lock().unwrap().loading.is_none());
        a.replace_host(n, || panic!("a cancelled open starts no host"));
        // A device switch that is cancelled leaves the device of the scene on screen.
        a.core.lock().unwrap().settings = Some(RenderSettings::new(false));
        a.core.lock().unwrap().generation = 1;
        request(&a, "large");
        a.core.lock().unwrap().settings.as_mut().unwrap().cpu = true;
        assert!(a.cancel_open() && !a.settings().cpu);
        // Once the host is being replaced, there is no scene to go back to.
        let n = request(&a, "small");
        a.core.lock().unwrap().generation = n;
        assert!(!a.cancel_open());
    }
}
