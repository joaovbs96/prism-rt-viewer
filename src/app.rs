//! The commands of the viewer: what the window, a key or a script asks for, done here and sent to the host.

use crate::hydra::{self, Client};
use crate::settings::RenderSettings;
use crate::state::{ColorView, Core, FREE_CAMERA, PER_FILE, default_settings};
use crate::{dome, logbuf, orbit, picture, views};
use hydra_viewport_ipc_rune::{Producers, SurfaceHost};
use rune::{NativeSurface, Waker};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::mpsc::RecvTimeoutError;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

pub struct App {
    pub core: Mutex<Core>,
    pub client: Client,
    pub waker: Mutex<Option<Waker>>,
    /// Held while an open replaces the host: the next one finds the new host in place and stops it.
    pub turn: Mutex<()>,
    /// PrismRT's processes, those that still shut down included: a new one starts beside at most one of them.
    pub producers: Producers,
}

/// Why a save wrote nothing.
const BUSY: &str = "PrismRT is still busy, so nothing was saved. Try again in a while.";
const NOT_RUNNING: &str = "PrismRT is not running, so nothing was saved. Try again when the picture is back.";

impl App {
    pub fn wake(&self) {
        if let Some(w) = self.waker.lock().unwrap().clone() {
            w();
        }
    }

    pub fn host(&self) -> Option<SurfaceHost> {
        self.core.lock().unwrap().host.clone()
    }

    pub fn settings(&self) -> RenderSettings {
        self.core.lock().unwrap().settings.clone().unwrap_or_else(default_settings)
    }

    /// A host call whose reply lands in `then` on a helper thread.
    pub fn call(self: &Arc<Self>, op: &str, payload: Value, then: impl FnOnce(&Arc<App>, Value) + Send + 'static) {
        let Some(h) = self.host() else { return };
        let rx = self.client.call(&h, op, payload);
        let me = self.clone();
        std::thread::spawn(move || {
            if let Ok(v) = rx.recv_timeout(Duration::from_secs(60)) {
                then(&me, v);
                me.core.lock().unwrap().dirty = true;
                me.wake();
            }
        });
    }

    /// Tells the host something whose reply changes nothing here. A drag does so with every move.
    pub fn tell(&self, op: &str, payload: Value) {
        if let Some(h) = self.host() {
            self.client.tell(&h, op, payload);
        }
    }

    /// Shows an edited value at once. A drag builds no view of its own, and the host may answer much later.
    fn redraw(&self) {
        {
            let mut c = self.core.lock().unwrap();
            c.edits += 1;
            c.dirty = true;
        }
        self.wake();
    }

    /// A change that restarts refinement: the status goes back to refining.
    pub fn changed(&self) {
        let mut c = self.core.lock().unwrap();
        c.change_us = logbuf::wall_us();
        c.conv_secs = None;
        c.dirty = true;
    }

    pub fn set_selection(self: &Arc<Self>, path: Option<String>) {
        self.core.lock().unwrap().selected = path.clone();
        let sel: Vec<String> = path.into_iter().collect();
        self.tell("viewport", json!({ "select": sel }));
    }

    /// Gives the host the size to render, when the window, the camera or the choice changes.
    pub fn sync_size(&self) {
        let (host, (w, h, ratio)) = {
            let mut c = self.core.lock().unwrap();
            let Some(elem) = c.elem else { return };
            let v = c.frame_through(&c.camera, elem);
            c.layout_px = Some(v);
            (c.host.clone(), v)
        };
        if let Some(h_) = host {
            h_.set_view_size(w, h, ratio);
        }
    }

    pub fn set_size(self: &Arc<Self>, size: picture::Size) {
        {
            let mut c = self.core.lock().unwrap();
            if c.size() == size {
                return;
            }
            let (before, shown, pending) = (c.size, c.layout_px, c.size_before.is_some());
            c.size_before.get_or_insert(before);
            c.size = Some(size);
            c.dirty = true;
            drop(c);
            self.changed();
            self.sync_size();
            // The same pixels draw no new frame and cannot fail: nothing to go back from.
            let mut c = self.core.lock().unwrap();
            if !pending && c.layout_px == shown {
                c.size_before = None;
            }
        }
    }

    /// Starts the host again because the user asks: a size just chosen stays.
    pub fn restart_host(&self) {
        self.core.lock().unwrap().size_before = None;
        if let Some(h) = self.host() {
            h.restart();
        }
    }

    /// Goes back to the last size after one that PrismRT could not render.
    /// `failed` is the size that failed, where the host says it: an older one does not drop the newer choice.
    pub fn refuse_size(&self, failed: Option<(u32, u32)>) {
        {
            let mut c = self.core.lock().unwrap();
            if failed.is_some_and(|f| c.layout_px.is_some_and(|v| (v.0, v.1) != f)) {
                return;
            }
            let Some(before) = c.size_before.take() else { return };
            let (w, h) = c.layout_px.map_or((0, 0), |v| (v.0, v.1));
            c.size = before;
            logbuf::mark_error();
            let message = format!("PrismRT cannot render {w} × {h}: the picture stays at its last size.");
            logbuf::log(&message);
            c.notice = Some(message);
            c.dirty = true;
        }
        self.sync_size();
    }

    /// Asks the host for the free camera's pose, for a host that replaces it. Nothing waits for the answer.
    pub fn ask_pose(&self) {
        if self.core.lock().unwrap().camera != FREE_CAMERA {
            return;
        }
        self.tell("viewport", json!({ "freeCamera": true }));
    }

    /// Waits for a frame of `aov` that shows samples and every change sent so far: until then the host would write
    /// an empty picture.
    fn wait_for_picture(&self, host: Option<&SurfaceHost>, aov: &str, wait: Duration) -> Result<(), String> {
        let t0 = Instant::now();
        let run = |c: &Core| (c.generation, c.runs);
        let started = run(&self.core.lock().unwrap());
        // The host answers in the order of the requests, so its answer counts the changes before this one.
        let rev = match host.map(|h| self.client.call(h, "ping", json!({})).recv_timeout(wait)) {
            Some(Ok(r)) => r["rev"].as_u64().unwrap_or(0),
            Some(Err(RecvTimeoutError::Timeout)) => return Err(BUSY.into()),
            _ => return Err(NOT_RUNNING.into()),
        };
        loop {
            {
                let c = self.core.lock().unwrap();
                if run(&c) != started || !host.is_some_and(SurfaceHost::running) {
                    return Err(NOT_RUNNING.into());
                }
                if c.want_aov != aov {
                    return Err("The AOV was changed, so nothing was saved. Save again for the new one.".into());
                }
                let last = c.last.as_ref().map(|l| &l.0).filter(|m| m.aov == aov && m.rev >= rev);
                if let Some(e) = last.and_then(|m| m.error.as_ref()) {
                    return Err(format!("The picture is not complete, so nothing was saved: {e}"));
                }
                if c.pictured.as_ref().is_some_and(|(a, r)| a == aov && *r >= rev) {
                    return Ok(());
                }
            }
            if self.core.lock().unwrap().hidden {
                return Err(format!(
                    "PrismRT renders only while the window is visible and has not rendered {aov} yet, so nothing was saved. Show the window, then save again."
                ));
            }
            if t0.elapsed() >= wait {
                return Err(format!("PrismRT has not rendered {aov} yet, so nothing was saved. Try again in a while."));
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Has the host write the picture to `path`, and waits for it: the host's own has no selection outline and keeps
    /// the alpha of a hidden background. The name's ending picks EXR or JPEG; any other is a PNG. `wait` is the limit
    /// for a frame to save, and then for the file.
    pub fn save_picture(&self, path: &Path, wait: Duration) -> Result<(), String> {
        let (host, aov) = {
            let c = self.core.lock().unwrap();
            (c.host.clone(), c.want_aov.clone())
        };
        // The host gets the name in a message, which is Unicode.
        let Some(name) = path.to_str() else {
            return Err(format!("{} is not valid Unicode. Choose another name or folder.", path.display()));
        };
        let format = match path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).as_deref() {
            Some("exr") => "exr",
            Some("jpg" | "jpeg") => "jpg",
            _ => "png",
        };
        self.wait_for_picture(host.as_ref(), &aov, wait)?;
        // Beside the file: the host picks the writer by the name, and a failed save leaves the old file.
        // A file of that name from before the save stays as it is.
        let part = (1..).map(|n| if n == 1 { String::new() } else { n.to_string() });
        let part = part.map(|n| PathBuf::from(format!("{name}.part{n}.{format}"))).find(|p| !p.exists()).unwrap();
        let rx =
            host.map(|h| self.client.call(&h, "save", json!({ "path": part.clone(), "aov": aov, "format": format })));
        let error = match rx.as_ref().map(|rx| rx.recv_timeout(wait)) {
            Some(Ok(r)) if r["ok"].as_bool() == Some(true) => match std::fs::rename(&part, path) {
                Ok(()) => {
                    self.show_saved(path);
                    return Ok(());
                }
                Err(e) => format!("{}: {e}", path.display()),
            },
            Some(Ok(r)) => {
                r["error"].as_str().unwrap_or("PrismRT could not write the picture. The log may say why.").to_string()
            }
            Some(Err(RecvTimeoutError::Timeout)) => {
                // The host may still write the file: it goes once the answer comes, or the host is gone.
                if let Some(rx) = rx {
                    let late = part.clone();
                    std::thread::spawn(move || {
                        let _ = rx.recv();
                        let _ = std::fs::remove_file(late);
                    });
                }
                BUSY.to_string()
            }
            _ => NOT_RUNNING.to_string(),
        };
        let _ = std::fs::remove_file(&part);
        Err(error)
    }

    pub fn set_camera(self: &Arc<Self>, cam: &str) {
        {
            let mut c = self.core.lock().unwrap();
            c.camera = cam.to_string();
            c.orbit = None;
        }
        self.sync_size();
        self.changed();
        self.tell("viewport", json!({ "camera": cam }));
    }

    /// Back to the free camera. The host's manipulator keeps its own view, so it frames the stage first.
    pub fn go_free(self: &Arc<Self>) {
        {
            let mut c = self.core.lock().unwrap();
            c.camera = FREE_CAMERA.into();
            c.orbit = None;
        }
        self.sync_size();
        self.changed();
        self.tell("viewport", json!({ "camera": "free", "frameAll": true, "freeCamera": true }));
    }

    /// Back to the selected scene camera's own view.
    pub fn reset_camera(self: &Arc<Self>) {
        let cam = {
            let mut c = self.core.lock().unwrap();
            c.orbit = None;
            c.camera.clone()
        };
        if cam != FREE_CAMERA && !cam.is_empty() {
            self.changed();
            self.tell("viewport", json!({ "camera": cam }));
        } else {
            self.go_free();
        }
    }

    /// Home: the view the file opened with, its first scene camera or the free camera at its start pose.
    pub fn home(self: &Arc<Self>) {
        let cam = {
            let mut c = self.core.lock().unwrap();
            c.orbit = None;
            c.camera = if c.initial_camera.is_empty() { FREE_CAMERA.into() } else { c.initial_camera.clone() };
            c.camera.clone()
        };
        self.sync_size();
        self.changed();
        if cam != FREE_CAMERA {
            self.tell("viewport", json!({ "camera": cam }));
        } else {
            self.tell("viewport", json!({ "home": true, "freeCamera": true }));
        }
    }

    /// Moves the scene camera's view: the first move starts a copy of the camera at its exact pose and lens.
    /// `mode` is 0 orbit, 1 pan, 2 dolly. False when the camera cannot be copied (the free camera takes over).
    pub fn move_camera(self: &Arc<Self>, mode: u8, dx: f64, dy: f64) -> bool {
        let (usda, first) = {
            let mut c = self.core.lock().unwrap();
            let first = c.orbit.is_none();
            if first {
                let Some(f) = c.file.as_ref() else { return false };
                let Some(info) = f.cam_info.iter().find(|i| i.path == c.camera) else { return false };
                let o = orbit::Orbit::new(info, &f.geom);
                c.orbit = Some(o);
            }
            // Before a first frame the camera's own shape is assumed.
            let shown = c.last.as_ref().map_or((1e9, 1000.0), |l| (l.1 as f64, l.2 as f64));
            let o = c.orbit.as_mut().unwrap();
            match mode {
                0 => o.orbit(dx, dy),
                1 => o.pan(dx, dy, shown),
                _ => o.dolly(dy * 0.01),
            }
            (o.usda(), first)
        };
        self.tell("usda", json!({ "slot": "orbit-camera", "text": usda }));
        if first {
            self.tell("viewport", json!({ "camera": orbit::PRIM }));
        }
        true
    }

    pub fn set_aov(self: &Arc<Self>, aov: &str) {
        self.core.lock().unwrap().want_aov = aov.to_string();
        self.changed();
        self.tell("viewport", json!({ "aov": aov }));
    }

    pub fn set_material(self: &Arc<Self>, name: &str) {
        let mtlx = {
            let mut c = self.core.lock().unwrap();
            let Some(mtlx) = c.file.as_ref().and_then(|f| f.mtlx.clone()) else { return };
            c.material = name.to_string();
            mtlx
        };
        self.changed();
        self.tell("usda", json!({ "slot": "material", "text": hydra::material_usda(&mtlx, name) }));
    }

    /// Changes the dome light's values from the dialog and sends them to the host.
    pub fn dome_edit(self: &Arc<Self>, f: impl FnOnce(&mut dome::DomeEdit)) {
        {
            let mut c = self.core.lock().unwrap();
            let Some(d) = c.dome.as_mut() else { return };
            f(d);
            d.edited = true;
        }
        self.redraw();
        self.dome_send();
    }

    /// The dome light as the stage authors it again.
    pub fn dome_reset(self: &Arc<Self>) {
        {
            let mut c = self.core.lock().unwrap();
            let Some(d) = c.dome.as_mut() else { return };
            d.reset();
        }
        self.redraw();
        self.dome_send();
    }

    /// One update at a time: while one is in flight the newest values wait and go out when its reply arrives.
    pub fn dome_send(self: &Arc<Self>) {
        let (op, text) = {
            let mut c = self.core.lock().unwrap();
            // A host that is not running yet drops what it is sent: the values go out when it starts.
            if !c.host.as_ref().is_some_and(SurfaceHost::running) {
                c.dome_inflight = None;
                c.dome_replay = true;
                drop(c);
                self.changed();
                return;
            }
            if c.dome_inflight.is_some_and(|t| t.elapsed() < Duration::from_secs(3)) {
                c.dome_dirty = true;
                return;
            }
            let Some(d) = c.dome.as_ref() else { return };
            let sent = if d.edited { ("usda", d.usda()) } else { ("usda-clear", String::new()) };
            c.dome_inflight = Some(Instant::now());
            c.dome_dirty = false;
            sent
        };
        self.changed();
        self.call(op, json!({ "slot": dome::SLOT, "text": text }), |me, _| me.dome_replied());
    }

    fn dome_replied(self: &Arc<Self>) {
        let again = {
            let mut c = self.core.lock().unwrap();
            c.dome_inflight = None;
            std::mem::take(&mut c.dome_dirty)
        };
        if again {
            self.dome_send();
        }
    }

    /// Applies new render settings: the device needs a new host, the rest goes to the running one.
    pub fn apply_settings(self: &Arc<Self>, new: RenderSettings) {
        let old = self.settings();
        if old == new {
            return;
        }
        {
            let mut c = self.core.lock().unwrap();
            // A change to what the file sets holds while the file is open; any other is the user's from now on.
            let before = c.usual.clone().unwrap_or_else(default_settings);
            let mut usual = new.clone();
            c.file_set.iter().for_each(|(k, _)| usual.take_from(&before, k));
            PER_FILE.iter().for_each(|k| usual.take_from(&before, k));
            c.usual = Some(usual);
            c.settings = Some(new.clone());
        }
        self.redraw();
        if old.cpu != new.cpu {
            if let Some(p) = self.file_path() {
                self.open_on(p, true);
            }
            return;
        }
        self.changed();
        self.send_settings();
    }

    /// Sends the render settings to the host, again if they change meanwhile. Only those that differ from the
    /// defaults go out; with none left the layer is cleared.
    pub fn send_settings(self: &Arc<Self>) {
        loop {
            let attrs = self.core.lock().unwrap().sent();
            if attrs.is_empty() {
                self.tell("usda-clear", json!({ "slot": "settings" }));
            } else {
                self.tell("usda", json!({ "slot": "settings", "text": RenderSettings::usda(&attrs) }));
            }
            if self.core.lock().unwrap().sent() == attrs {
                break;
            }
        }
        self.sync_view();
    }

    /// Asks the running host for the displays and views of the config in force, once for each.
    fn sync_views(self: &Arc<Self>) {
        let config = {
            let mut c = self.core.lock().unwrap();
            if !c.host.as_ref().is_some_and(SurfaceHost::running) {
                return;
            }
            let config = c.in_force("prism:color:ocioConfig");
            if c.views_for.as_ref() == Some(&config) {
                return;
            }
            c.views_for = Some(config.clone());
            c.views = Default::default();
            config
        };
        self.call("views", json!({ "config": config.clone() }), move |me, reply| {
            let mut c = me.core.lock().unwrap();
            if c.views_for.as_ref() == Some(&config) {
                c.views = views::ViewList::from_reply(&reply);
                c.edits += 1;
            }
        });
    }

    /// Asks the running host for the view in force, when it has another one.
    pub fn sync_view(self: &Arc<Self>) {
        self.sync_views();
        let want = {
            let mut c = self.core.lock().unwrap();
            if !c.host.as_ref().is_some_and(SurfaceHost::running) {
                return;
            }
            let want = c.color_view();
            if want == c.view_sent {
                return;
            }
            // A frame that names the colour space otherwise asks again for the same view: its message stands.
            let names =
                |v: &Option<ColorView>| v.as_ref().map(|v| (v.display.clone(), v.view.clone(), v.config.clone()));
            if names(&want) != names(&c.view_sent) {
                c.view_error = None;
            }
            c.view_sent = want.clone();
            c.dirty = true;
            want
        };
        self.call("viewport", json!({ "display": ColorView::command(want.as_ref()) }), move |me, reply| {
            if let Some(view) = want {
                me.view_answered(&view, &reply);
            }
        });
    }

    /// The host's answer for a view: its message, or none once the view is shown (a first guess of the colour
    /// space may have been refused).
    fn view_answered(&self, view: &ColorView, reply: &Value) {
        let message = reply["displayError"].as_str().map(|why| view.refused(why));
        let mut c = self.core.lock().unwrap();
        if c.view_sent.as_ref() != Some(view) || c.view_error == message {
            return;
        }
        if let Some(m) = &message {
            logbuf::mark_error();
            logbuf::log(m);
        }
        c.view_error = message;
        c.dirty = true;
    }

    /// The settings "Reset changes" goes to, and what its tooltip says.
    pub fn reset_target(&self) -> (RenderSettings, &'static str) {
        let now = self.settings();
        let c = self.core.lock().unwrap();
        match (&c.file, &c.snapshot) {
            (Some(_), Some(s)) => (
                RenderSettings { cpu: now.cpu, up_z: now.up_z, ..s.clone() },
                "Back to the settings this scene opened with",
            ),
            _ => {
                let mut d = now;
                d.clear_all();
                (d, "Back to PrismRT's default settings")
            }
        }
    }

    pub fn reset_settings(self: &Arc<Self>) {
        let (target, _) = self.reset_target();
        {
            let mut c = self.core.lock().unwrap();
            (c.size, c.size_before) = (None, None);
            c.dirty = true;
        }
        self.sync_size();
        self.apply_settings(target);
    }

    /// The CPU | GPU buttons. GPU also starts a new host when the CPU has replaced a lost or unusable GPU.
    pub fn use_device(self: &Arc<Self>, cpu: bool) {
        let mut st = self.settings();
        let retry = !cpu && !st.cpu && self.core.lock().unwrap().last.as_ref().is_some_and(|l| l.0.gpu_replaced());
        if let (true, Some(p)) = (retry, self.file_path()) {
            logbuf::log("trying the GPU again");
            self.open_on(p, true);
            return;
        }
        st.cpu = cpu;
        self.apply_settings(st);
    }

    /// Shows a message in the window and writes it to the log.
    pub fn show_error(&self, message: String) {
        logbuf::mark_error();
        logbuf::log(&message);
        {
            let mut c = self.core.lock().unwrap();
            c.error = Some(message);
            c.dirty = true;
        }
        self.wake();
    }

    /// Names a picture just saved in the status line. The message of a save that failed before it goes.
    fn show_saved(&self, path: &Path) {
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        {
            let mut c = self.core.lock().unwrap();
            c.saved = Some((name, logbuf::wall_us()));
            c.error.take_if(|e| e.starts_with("Save failed"));
            c.dirty = true;
        }
        self.wake();
    }

    /// Takes the message off the window. False when there is none.
    pub fn close_error(&self) -> bool {
        let mut c = self.core.lock().unwrap();
        let shown = c.error.take().is_some() | c.notice.take().is_some() | c.view_error.take().is_some();
        c.dirty |= shown;
        shown
    }
}

pub fn app() -> &'static Arc<App> {
    static A: OnceLock<Arc<App>> = OnceLock::new();
    A.get_or_init(|| {
        Arc::new(App {
            core: Mutex::new(Core { want_aov: "color".into(), camera: FREE_CAMERA.into(), ..Default::default() }),
            client: Client::default(),
            waker: Mutex::new(None),
            turn: Mutex::new(()),
            producers: Producers::default(),
        })
    })
}

pub fn surface() -> &'static NativeSurface {
    static S: OnceLock<NativeSurface> = OnceLock::new();
    S.get_or_init(NativeSurface::new)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::events::on_host_event;
    use crate::settings::setting_text;
    use crate::testing::{STAND_IN, file, new_app, request, viewed};
    use hydra_viewport_ipc_rune::testing::wait;
    use hydra_viewport_ipc_rune::{Drawn, Event};
    use std::sync::atomic::{AtomicU64, Ordering};

    #[test]
    fn a_files_settings_hold_until_it_is_read_again_and_reset_goes_back_to_them() {
        let a = new_app();
        let set = [
            ("prism:sampling:samples".to_string(), json!(16)),
            ("prism:geometry:backdrop".to_string(), json!("light")),
        ];
        let open = |name: &str, set: &[(String, Value)]| {
            let mut c = a.core.lock().unwrap();
            c.take_file_settings(set);
            c.file = Some(file(name));
        };
        let sent =
            |key: &str| a.core.lock().unwrap().sent().iter().find(|(k, _)| k == key).map(|(_, v)| setting_text(v));
        let samples = || sent("prism:sampling:samples");
        let backdrop = || sent("prism:geometry:backdrop");
        let change = |f: &dyn Fn(&mut RenderSettings)| {
            let mut s = a.settings();
            f(&mut s);
            a.apply_settings(s);
        };
        let differs = || a.settings().differs(&a.reset_target().0);
        // With no scene the reset goes to PrismRT's defaults.
        change(&|s| s.samples = Some(256));
        assert!(differs() && a.reset_target().1.contains("default"));

        open("a.usda", &set);
        assert_eq!(
            (samples().as_deref(), backdrop().as_deref(), sent("prism:geometry:backdropUpAxis").as_deref()),
            (Some("16"), Some("light"), Some("y"))
        );
        assert_eq!(a.core.lock().unwrap().defaults.samples, Some(16), "the controls show the file's value");
        assert!(!differs() && a.reset_target().1.contains("opened"));
        // The user's change wins, the file's other values stay.
        change(&|s| (s.samples, s.denoise) = (Some(64), Some(false)));
        assert_eq!((samples().as_deref(), backdrop().as_deref(), differs()), (Some("64"), Some("light"), true));
        change(&|s| s.backdrop = Some("none".into()));
        assert_eq!(backdrop().as_deref(), Some("none"));
        a.reset_settings();
        assert_eq!(
            (samples().as_deref(), backdrop().as_deref(), sent("prism:denoise:enabled"), differs()),
            (Some("16"), Some("light"), None, false)
        );

        // Read again: the file's values are back.
        change(&|s| (s.samples, s.backdrop) = (Some(64), Some("dark".into())));
        open("a.usda", &set);
        assert_eq!((samples().as_deref(), backdrop().as_deref(), differs()), (Some("16"), Some("light"), false));

        // Another file: the file's values are not the user's, whose own choice is back.
        open("b.usda", &[]);
        assert_eq!((samples().as_deref(), backdrop(), differs()), (Some("256"), None, false));
        change(&|s| (s.samples, s.denoise) = (Some(1024), Some(false)));
        a.reset_settings();
        assert_eq!((samples().as_deref(), sent("prism:denoise:enabled"), differs()), (Some("256"), None, false));
    }

    #[test]
    fn an_edit_shows_at_once_while_an_update_is_in_flight() {
        let a = new_app();
        let first = a.core.lock().unwrap().generation;
        a.replace_host(first, || STAND_IN.host("silent"));
        assert!(wait(|| a.host().unwrap().running()));
        a.core.lock().unwrap().dome = Some(crate::dome::initial(None, Some("sky.hdr".into()), false));
        let wakes = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let count = wakes.clone();
        *a.waker.lock().unwrap() = Some(Arc::new(move || {
            count.fetch_add(1, Ordering::Relaxed);
        }));
        a.dome_edit(|d| d.intensity = 2.0);
        let sent = a.core.lock().unwrap().dome_inflight;
        assert!(sent.is_some());
        for (n, value) in [(2, 3.0), (3, 4.0)] {
            a.core.lock().unwrap().dirty = false;
            a.dome_edit(move |d| d.intensity = value);
            let c = a.core.lock().unwrap();
            assert!(c.dirty && c.dome_dirty && c.dome_inflight == sent);
            assert_eq!((wakes.load(Ordering::Relaxed), c.edits), (n, n as u64));
        }
        // The reply sends the newest values once; the next one has nothing left to send.
        a.dome_replied();
        {
            let c = a.core.lock().unwrap();
            assert!(c.dome_inflight.is_some() && !c.dome_dirty);
            assert_eq!(c.dome.as_ref().map(|d| d.intensity), Some(4.0));
        }
        a.dome_replied();
        assert!(a.core.lock().unwrap().dome_inflight.is_none());
    }

    #[test]
    fn a_dome_change_before_the_host_runs_is_kept_for_its_start() {
        let a = new_app();
        a.core.lock().unwrap().dome = Some(crate::dome::initial(None, Some("sky.hdr".into()), false));
        type Change = fn(&Arc<App>);
        let changes: [Change; 2] = [|a| a.dome_edit(|d| d.intensity = 4.0), |a| a.dome_reset()];
        for change in changes {
            a.core.lock().unwrap().dome_replay = false;
            change(&a);
            let c = a.core.lock().unwrap();
            assert!(c.dome_replay && c.dome_inflight.is_none());
        }
    }

    #[test]
    fn a_files_view_is_asked_for_and_a_choice_wins_over_it() {
        let a = new_app();
        let view = |set: &[(&str, &str)]| {
            let set: Vec<_> = set.iter().map(|(k, v)| (k.to_string(), json!(v))).collect();
            let mut c = a.core.lock().unwrap();
            c.take_file_settings(&set);
            c.color_view()
        };
        assert_eq!(view(&[("prism:color:workingSpace", "acescg")]), None);
        let v = view(&[("prism:color:view", "Raw"), ("prism:color:workingSpace", "acescg")]).unwrap();
        assert_eq!((v.view.as_str(), v.display.as_str(), v.colorspace.as_str()), ("Raw", "", "acescg"));
        assert_eq!(super::ColorView::command(Some(&v))["mode"], "openColorIO");
        assert_eq!(super::ColorView::command(None)["mode"], "sRGB");
        assert!(v.refused("no such thing").starts_with("The view \"Raw\" cannot be shown"));
        // A frame's own colour space wins over the guess; a choice over the file, and Reset drops it.
        a.core.lock().unwrap().out_space = Some("lin_rec709".into());
        assert_eq!(a.core.lock().unwrap().color_view().unwrap().colorspace, "lin_rec709");
        a.core.lock().unwrap().file = Some(file("a.usda"));
        let mut s = a.settings();
        s.extra.insert("prism:color:view".into(), json!("Un-tone-mapped"));
        a.apply_settings(s);
        assert_eq!(a.core.lock().unwrap().color_view().unwrap().view, "Un-tone-mapped");
        a.reset_settings();
        assert_eq!(a.core.lock().unwrap().color_view().unwrap().view, "Raw");
    }

    #[test]
    fn a_view_that_is_shown_after_a_refused_guess_has_no_message() {
        let a = new_app();
        let guess = super::ColorView {
            display: String::new(),
            view: "Raw".into(),
            config: String::new(),
            colorspace: "lin_rec709".into(),
        };
        let real = super::ColorView { colorspace: "Utility - Linear - sRGB".into(), ..guess.clone() };
        a.core.lock().unwrap().view_sent = Some(guess.clone());
        a.view_answered(&guess, &json!({ "displayError": "no colour space" }));
        assert!(a.core.lock().unwrap().view_error.is_some());
        a.core.lock().unwrap().view_sent = Some(real.clone());
        // A late answer for the guess says nothing about the view asked for now.
        a.view_answered(&guess, &json!({}));
        assert!(a.core.lock().unwrap().view_error.is_some());
        a.view_answered(&real, &json!({ "ok": true }));
        assert_eq!(a.core.lock().unwrap().view_error, None);
    }

    #[test]
    fn view_display_and_exposure_start_fresh_with_each_file() {
        let a = new_app();
        let open = |set: &[(&str, Value)], name: &str| {
            let set: Vec<_> = set.iter().map(|(k, v)| (k.to_string(), v.clone())).collect();
            let mut c = a.core.lock().unwrap();
            c.take_file_settings(&set);
            c.file = Some(file(name));
        };
        let value = |key: &str| a.core.lock().unwrap().in_force(key);
        open(&[], "a.usda");
        let mut s = a.settings();
        for (key, v) in [
            ("prism:color:exposure", json!(2.0)),
            ("prism:color:view", json!("Raw")),
            ("prism:color:display", json!("P3")),
        ] {
            s.extra.insert(key.into(), v);
        }
        s.denoise = Some(false);
        a.apply_settings(s);
        assert_eq!(value("prism:color:view"), "Raw");
        open(&[], "b.usda");
        assert_eq!(
            [value("prism:color:exposure"), value("prism:color:view"), value("prism:color:display")],
            ["", "", ""]
        );
        // Other choices stay for the next file, and Reset goes to what the file says.
        assert_eq!(a.settings().denoise, Some(false));
        open(&[("prism:color:view", json!("Film"))], "c.usda");
        let mut s = a.settings();
        s.extra.insert("prism:color:exposure".into(), json!(1.0));
        a.apply_settings(s);
        a.reset_settings();
        assert_eq!([value("prism:color:exposure"), value("prism:color:view")], ["", "Film"]);
    }

    #[test]
    fn reset_keeps_the_command_line_samples_and_an_earlier_choice() {
        crate::options::TEST_SPP.set(Some(8));
        let a = new_app();
        let change = |f: &dyn Fn(&mut RenderSettings)| {
            let mut s = a.settings();
            f(&mut s);
            a.apply_settings(s);
        };
        change(&|s| s.denoise = Some(false));
        {
            let mut c = a.core.lock().unwrap();
            c.take_file_settings(&[("prism:sampling:samples".to_string(), json!(16))]);
            c.file = Some(file("a.usda"));
        }
        change(&|s| (s.samples, s.denoise, s.preview) = (Some(64), Some(true), Some("pathTraced".into())));
        a.reset_settings();
        let s = a.settings();
        assert_eq!((s.samples, s.denoise, s.preview), (Some(8), Some(false), None));
        crate::options::TEST_SPP.set(None);
    }

    #[test]
    fn a_size_that_cannot_be_rendered_goes_back_to_the_last_one() {
        let a = new_app();
        a.core.lock().unwrap().elem = Some((800.0, 600.0, 1.5));
        a.set_size(picture::Size::Fixed(1920, 1080));
        assert_eq!(a.core.lock().unwrap().layout_px.map(|v| (v.0, v.1)), Some((1920, 1080)));
        a.refuse_size(None);
        let c = a.core.lock().unwrap();
        assert_eq!((c.size(), c.layout_px.map(|v| (v.0, v.1))), (picture::Size::DEFAULT, Some((1200, 900))));
        assert!(c.notice.as_ref().is_some_and(|n| n.contains("1920 × 1080")));
    }

    #[test]
    fn a_failure_of_an_older_size_keeps_the_newer_choice() {
        let a = new_app();
        a.core.lock().unwrap().elem = Some((800.0, 600.0, 1.0));
        a.set_size(picture::Size::Fixed(3840, 2160));
        a.set_size(picture::Size::Fixed(1280, 720));
        a.refuse_size(Some((3840, 2160)));
        let kept = {
            let c = a.core.lock().unwrap();
            (c.size(), c.notice.clone())
        };
        assert_eq!(kept, (picture::Size::Fixed(1280, 720), None));
        // Its own failure goes back past the one that was not shown either.
        a.refuse_size(Some((1280, 720)));
        assert_eq!(a.core.lock().unwrap().size(), picture::Size::DEFAULT);
    }

    #[test]
    fn a_choice_with_the_pixels_on_screen_leaves_nothing_to_go_back_to() {
        let a = new_app();
        a.core.lock().unwrap().elem = Some((800.0, 600.0, 1.0));
        a.sync_size();
        a.set_size(picture::Size::Custom(800, 600));
        a.refuse_size(None);
        assert_eq!(a.core.lock().unwrap().size(), picture::Size::Custom(800, 600));
    }

    #[test]
    fn every_save_is_the_hosts_picture() {
        let dir = std::env::temp_dir().join(format!("prismrt-viewer-save-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let a = viewed("a.usda");
        let n = request(&a, "host");
        let b = a.clone();
        a.replace_host(n, || STAND_IN.host_with("silent", move |e| on_host_event(&b, n, e)));
        // Past the requests that a start sends, so that the save's is the only one waiting.
        assert!(wait(|| a.core.lock().unwrap().runs == 1));
        a.client.forget_all();
        // A picture is on screen, and the host has no change to show.
        let frame = Drawn { meta: r#"{"aov":"normal","conv":1}"#.into(), w: 64, h: 48, draw_wall_us: 0 };
        on_host_event(&a, n, Event::Drawn(frame));
        let answer_ping = || {
            assert!(wait(|| a.client.waiting().is_some()));
            let id = a.client.waiting().unwrap();
            on_host_event(&a, n, Event::App(format!(r#"{{"re":{id},"ok":true,"rev":0}}"#).into_bytes()));
            id
        };
        // The host's file or an error, with a selection and without; the name's ending picks the format.
        let answers = [(Some(r#""ok":true"#), true), (Some(r#""ok":false,"error":"no""#), false), (None, false)];
        for (selected, name, format) in
            [(Some("/Box"), "a.png", "png"), (None, "b", "png"), (None, "c.JPG", "jpg"), (None, "d.exr", "exr")]
        {
            a.core.lock().unwrap().selected = selected.map(String::from);
            let (path, part) = (dir.join(name), dir.join(format!("{name}.part.{format}")));
            for (answer, saved) in answers {
                let _ = std::fs::remove_file(&path);
                a.core.lock().unwrap().error = Some("Save failed: an earlier one".into());
                let got = std::thread::scope(|s| {
                    let save =
                        s.spawn(|| a.save_picture(&path, Duration::from_secs(if answer.is_some() { 30 } else { 2 })));
                    let asked = answer_ping();
                    // The host begins its file once it has the request.
                    assert!(wait(|| a.client.waiting().is_some_and(|id| id != asked)));
                    std::fs::write(&part, "host's picture").unwrap();
                    if let Some(answer) = answer {
                        let id = a.client.waiting().unwrap();
                        on_host_event(&a, n, Event::App(format!(r#"{{"re":{id},{answer}}}"#).into_bytes()));
                    }
                    save.join().unwrap()
                });
                assert_eq!(
                    (got.is_ok(), std::fs::read_to_string(&path).ok()),
                    (saved, saved.then(|| "host's picture".to_string())),
                    "{name} {answer:?}"
                );
                let (named, error) = {
                    let mut c = a.core.lock().unwrap();
                    (c.saved.take().map(|s| s.0), c.error.take())
                };
                assert_eq!((named, error.is_some()), (saved.then(|| name.to_string()), !saved), "{name} {answer:?}");
                assert!(!part.exists(), "{name} {answer:?}");
                // Past the time limit the host may still write: its late answer takes the file away.
                if answer.is_none() {
                    std::fs::write(&part, "written late").unwrap();
                    let id = a.client.waiting().unwrap();
                    on_host_event(&a, n, Event::App(format!(r#"{{"re":{id},"ok":true}}"#).into_bytes()));
                    assert!(wait(|| !part.exists()), "{name}");
                }
                a.client.forget_all();
            }
        }
        // A file of that name from before stays.
        let (path, part) = (dir.join("e.png"), dir.join("e.png.part.png"));
        std::fs::write(&part, "the user's").unwrap();
        let got = std::thread::scope(|s| {
            let save = s.spawn(|| a.save_picture(&path, Duration::from_secs(30)));
            let asked = answer_ping();
            assert!(wait(|| a.client.waiting().is_some_and(|id| id != asked)));
            std::fs::write(dir.join("e.png.part2.png"), "host's picture").unwrap();
            let id = a.client.waiting().unwrap();
            on_host_event(&a, n, Event::App(format!(r#"{{"re":{id},"ok":true}}"#).into_bytes()));
            save.join().unwrap()
        });
        let text = |p: &Path| std::fs::read_to_string(p).unwrap();
        assert_eq!((got, text(&part), text(&path)), (Ok(()), "the user's".into(), "host's picture".into()));
        // The host is not asked for a name that its messages cannot hold.
        #[cfg(unix)]
        {
            let name: std::ffi::OsString = std::os::unix::ffi::OsStringExt::from_vec(b"/a/\xff.png".to_vec());
            let error = a.save_picture(Path::new(&name), Duration::ZERO).unwrap_err();
            assert!(error.contains("not valid Unicode"), "{error}");
        }
        a.client.forget_all();
        a.host().unwrap().stop();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A stand-in that answers as the host does. Its replies and its frames count the changes it has handled.
    struct Shown {
        a: Arc<App>,
        n: u64,
        rev: Arc<AtomicU64>,
        pings: Arc<AtomicU64>,
        saves: Arc<Mutex<Vec<String>>>,
    }

    impl Shown {
        fn new() -> Self {
            let a = viewed("a.usda");
            a.core.lock().unwrap().want_aov = "color".into();
            let n = request(&a, "host");
            let (rev, saves) = (Arc::new(AtomicU64::new(1)), Arc::new(Mutex::new(Vec::new())));
            let pings = Arc::new(AtomicU64::new(0));
            let (b, count, pinged, asked) = (a.clone(), rev.clone(), pings.clone(), saves.clone());
            a.replace_host(n, || {
                STAND_IN.host_with("echo", move |e| {
                    let Event::App(bytes) = &e else { return on_host_event(&b, n, e) };
                    let Ok(m) = serde_json::from_slice::<Value>(bytes) else { return };
                    if m["aov"].is_string() && m["op"] == "viewport" {
                        count.fetch_add(1, Ordering::SeqCst);
                    }
                    if m["op"] == "ping" {
                        pinged.fetch_add(1, Ordering::SeqCst);
                    }
                    if m["op"] == "save" {
                        asked.lock().unwrap().push(m["aov"].as_str().unwrap().into());
                        std::fs::write(m["path"].as_str().unwrap(), "a picture").unwrap();
                    }
                    let reply = json!({ "re": m["id"], "ok": true, "rev": count.load(Ordering::SeqCst) });
                    on_host_event(&b, n, Event::App(reply.to_string().into_bytes()));
                })
            });
            assert!(wait(|| a.core.lock().unwrap().runs == 1));
            Self { a, n, rev, pings, saves }
        }

        /// A frame of `aov` is on the screen, `behind` changes ago.
        fn frame(&self, aov: &str, behind: u64, pd: f64) {
            let rev = self.rev.load(Ordering::SeqCst) - behind;
            let meta = json!({ "aov": aov, "rv": rev, "pd": pd, "conv": u8::from(pd == 100.0) }).to_string();
            on_host_event(&self.a, self.n, Event::Drawn(Drawn { meta, w: 64, h: 48, draw_wall_us: 0 }));
        }

        fn set_aov(&self, aov: &str) {
            let before = self.rev.load(Ordering::SeqCst);
            self.a.set_aov(aov);
            assert!(wait(|| self.rev.load(Ordering::SeqCst) > before));
        }

        fn saves(&self) -> Vec<String> {
            self.saves.lock().unwrap().clone()
        }
    }

    #[test]
    fn a_save_after_a_change_of_the_aov_waits_for_its_frame() {
        let dir = std::env::temp_dir().join(format!("prismrt-viewer-aov-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (h, path) = (Shown::new(), dir.join("a.png"));
        h.frame("color", 0, 100.0);
        h.set_aov("depth");
        std::thread::scope(|s| {
            let save = s.spawn(|| h.a.save_picture(&path, Duration::from_secs(30)));
            // The last frame of the old AOV, one without samples, and one that may be drawn just before its samples.
            for (aov, behind, pd) in [("color", 1, 100.0), ("depth", 0, 0.0), ("depth", 0, 5.0)] {
                h.frame(aov, behind, pd);
                std::thread::sleep(Duration::from_millis(200));
                assert!(h.saves().is_empty() && !path.exists(), "saved at {aov} {pd}");
            }
            h.frame("depth", 0, 10.0);
            assert_eq!(save.join().unwrap(), Ok(()));
        });
        assert_eq!((h.saves(), path.exists()), (vec!["depth".to_string()], true));
        // The picture on screen is saved at once.
        assert_eq!(h.a.save_picture(&path, Duration::from_secs(30)), Ok(()));
        h.a.host().unwrap().stop();
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_save_without_a_frame_of_the_aov_says_so_and_writes_nothing() {
        let (h, path) = (Shown::new(), std::env::temp_dir().join(format!("never-{}.png", std::process::id())));
        let save = |wait| h.a.save_picture(&path, wait).unwrap_err();
        // The limit holds for the host's first answer too, which can take longer on a busy computer.
        let soon = || (0..100).map(|_| save(Duration::from_millis(500))).find(|said| said != BUSY).unwrap();
        h.frame("depth", 0, 100.0);
        h.set_aov("normal");
        assert!(soon().starts_with("PrismRT has not rendered normal yet"));
        // Nothing comes while the window is hidden.
        h.a.core.lock().unwrap().hidden = true;
        let hidden = save(Duration::from_secs(30));
        assert!(hidden.contains("only while the window is visible") && hidden.contains("normal"), "{hidden}");
        h.a.core.lock().unwrap().hidden = false;
        // Back to an AOV whose last frame is older than the changes.
        h.set_aov("depth");
        h.frame("depth", 2, 100.0);
        assert!(soon().starts_with("PrismRT has not rendered depth yet"));
        // Another AOV is chosen while the save waits.
        let changed = std::thread::scope(|s| {
            let before = h.pings.load(Ordering::SeqCst);
            let save = s.spawn(|| save(Duration::from_secs(30)));
            assert!(wait(|| h.pings.load(Ordering::SeqCst) > before));
            h.set_aov("color");
            save.join().unwrap()
        });
        assert!(changed.starts_with("The AOV was changed"), "{changed}");
        // A frame of a render that failed is empty or an older one.
        let rev = h.rev.load(Ordering::SeqCst);
        let meta = json!({ "aov": "color", "rv": rev, "conv": 1, "stats": { "prismError": "no memory" } });
        on_host_event(&h.a, h.n, Event::Drawn(Drawn { meta: meta.to_string(), w: 64, h: 48, draw_wall_us: 0 }));
        assert!(save(Duration::from_secs(30)).ends_with("no memory"));
        // The frame on screen is of the host's last run, which had counted further.
        h.frame("color", 0, 100.0);
        h.rev.store(1, Ordering::SeqCst);
        h.a.host().unwrap().restart();
        assert!(wait(|| h.a.core.lock().unwrap().runs == 2));
        assert!(soon().starts_with("PrismRT has not rendered color yet"));
        assert!(h.saves().is_empty() && !path.exists());
        h.a.host().unwrap().stop();
    }

    #[test]
    fn only_a_reply_with_a_use_is_waited_for() {
        let a = viewed("a.usda");
        a.core.lock().unwrap().host = Some(STAND_IN.host("silent"));
        assert!(wait(|| a.host().unwrap().running()));
        a.set_selection(None);
        a.set_aov("depth");
        a.ask_pose();
        assert_eq!(a.client.waiting(), None);
        a.call("pick", json!({}), |_, _| {});
        on_host_event(&a, 0, Event::App(b"not JSON".to_vec()));
        assert!(a.client.waiting().is_some());
        a.client.forget_all();
        a.host().unwrap().stop();
    }
}
