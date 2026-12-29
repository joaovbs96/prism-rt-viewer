//! What the viewer knows: the open file, the hosts, the user's choices and the frame on screen.

use crate::hydra::Meta;
use crate::options::{opts, spp};
use crate::scene::{Kind, Loaded};
use crate::settings::{self, Defaults, Desc, RenderSettings};
use crate::{dome, logbuf, orbit, picture, views};
use hydra_viewport_ipc_rune::SurfaceHost;
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::time::Instant;

/// The free camera's name, where the others are paths in the stage.
pub const FREE_CAMERA: &str = "free";

/// What the status overlays show.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum Stage {
    #[default]
    Empty,
    Loading,
    Moving,
    Refining,
    Converged,
    Failed,
}

impl Stage {
    /// There is a picture to save.
    pub fn has_picture(self) -> bool {
        !matches!(self, Stage::Empty | Stage::Loading | Stage::Failed)
    }
}

pub struct LoadState {
    pub path: PathBuf,
    pub name: String,
    pub note: String,
    pub started: Instant,
}

#[derive(Default)]
pub struct Core {
    pub host: Option<SurfaceHost>,
    /// Hosts that still shut down, and whether the viewer itself ends: no other host starts then.
    pub leaving: Vec<SurfaceHost>,
    pub closing: bool,
    /// The number of the newest open; an older one gives up. Cancelling takes a number too.
    pub request: u64,
    /// The open whose host is on screen, or is being started, and whether that host renders on the CPU.
    pub generation: u64,
    pub host_cpu: bool,
    /// The render settings on that host's command line: each of its starts begins with them.
    pub host_settings: Vec<(String, Value)>,
    pub renderers: Vec<(String, String)>,
    pub aovs: Vec<String>,
    pub want_aov: String,
    pub selected: Option<String>,
    pub file: Option<Loaded>,
    pub loading: Option<LoadState>,
    pub error: Option<String>,
    /// What the last open wants to say without being an error.
    pub notice: Option<String>,
    /// The name of the picture just saved, and when: the status line shows it for a moment.
    pub saved: Option<(String, u64)>,
    /// The OpenColorIO view the running host was last asked for (none: its own plain one), why it could not show
    /// it, and the colour space of its pictures as far as it is known.
    pub view_sent: Option<ColorView>,
    pub view_error: Option<String>,
    /// The displays and views of the config in force, and the config they were asked for.
    pub views: views::ViewList,
    pub views_for: Option<String>,
    pub out_space: Option<String>,
    /// `OCIO` as the host gets it: the colour config where no setting names one.
    pub env_config: String,
    pub camera: String,
    /// The scene camera's view once the user has moved it (a copy of the camera that the host shows).
    pub orbit: Option<orbit::Orbit>,
    pub material: String,
    pub settings: Option<RenderSettings>,
    /// The delegate's defaults for the settings the panel shows, once a host has reported them, with the open
    /// file's own values over them; `base_defaults` without those.
    pub defaults: Defaults,
    pub base_defaults: Defaults,
    /// Every render setting the delegate describes, for the settings window (empty until discovered), likewise.
    pub descriptors: Vec<Desc>,
    pub base_descriptors: Vec<Desc>,
    /// The settings the open file stores.
    pub file_set: Vec<(String, Value)>,
    /// The user's own choices, which outlast a file; a file's values are never among them.
    pub usual: Option<RenderSettings>,
    /// The settings as the open file started with them: what "Reset changes" restores.
    pub snapshot: Option<RenderSettings>,
    /// The version of the host's commands and its OpenUSD (2611 for 26.11).
    pub versions: Option<(u64, u64)>,
    /// The camera the file opened with (Home returns to it): a scene camera path, or the framed free camera.
    pub initial_camera: String,
    pub recent: VecDeque<u64>,
    /// The frame on screen: its metadata and size.
    pub last: Option<(Meta, u32, u32)>,
    /// The AOV and the `rev` of the newest frame that is sure to show samples (none since the host started).
    pub pictured: Option<(String, u64)>,
    /// The window is hidden or minimised, and the host renders nothing.
    pub hidden: bool,
    pub last_draw_us: u64,
    pub runs: u32,
    pub was_running: bool,
    pub discovered: bool,
    /// The running host replaced one on the same file and takes over its view.
    pub view_kept: bool,
    /// The free camera's pose as the host last reported it (none from a host that does not report it).
    pub pose: Option<Value>,
    pub dirty: bool,
    /// Wall time of the last change that restarts refinement, and how long the last convergence took.
    pub change_us: u64,
    pub conv_secs: Option<f32>,
    pub last_input_us: u64,
    pub samples: VecDeque<(u64, f64)>,
    pub layout_px: Option<(u32, u32, f32)>,
    /// The viewport's size in points and the display's scale, from the last layout.
    pub elem: Option<(f32, f32, f32)>,
    /// The picture's size where it is not as the scene opened.
    pub size: Option<picture::Size>,
    /// The size to go back to, until the one just chosen has rendered.
    pub size_before: Option<Option<picture::Size>>,
    pub cpu_name: String,
    /// The dome light dialog's values, and the state of the update sent to the host (one in flight, latest wins).
    pub dome: Option<dome::DomeEdit>,
    pub dome_inflight: Option<Instant>,
    pub dome_dirty: bool,
    /// Counts the edits of values that panels show: a new count builds them again.
    pub edits: u64,
    /// The next host runs the same file on another device: the dialog's dome edits carry over.
    pub reopen: bool,
    /// The dome edits go to the new host once it runs (it starts from its command line).
    pub dome_replay: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ColorView {
    pub display: String,
    pub view: String,
    pub config: String,
    pub colorspace: String,
}

impl ColorView {
    /// The `display` command that shows it.
    pub fn command(view: Option<&Self>) -> Value {
        match view {
            Some(v) => {
                json!({ "mode": "openColorIO", "display": v.display, "view": v.view, "config": v.config, "colorspace": v.colorspace })
            }
            None => json!({ "mode": "sRGB" }),
        }
    }

    pub fn refused(&self, why: &str) -> String {
        let what = match (self.view.as_str(), self.display.as_str()) {
            ("", "") => "The colour config's default view".to_string(),
            ("", display) => format!("The display \"{display}\""),
            (view, _) => format!("The view \"{view}\""),
        };
        format!("{what} cannot be shown, so the picture is Un-tone-mapped: {why}")
    }
}

impl Core {
    /// A text setting's value: the user's choice, else the file's, else empty.
    pub fn in_force(&self, key: &str) -> String {
        let chosen = self.settings.as_ref().and_then(|s| s.get(key));
        let value = chosen.or_else(|| self.file_set.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone()));
        value.and_then(|v| v.as_str().map(String::from)).unwrap_or_default()
    }

    /// The view a new host starts with: the old one's when the same file is opened again for a new host, else the
    /// file's own. Says whether it is the same file again.
    pub fn enter_view(&mut self, loaded: &Loaded) -> bool {
        let same_file = std::mem::take(&mut self.reopen) && self.file.as_ref().is_some_and(|f| f.path == loaded.path);
        // Before a first frame there is no view to keep, unless the host that goes had taken one over.
        self.view_kept = same_file && (self.discovered || self.view_kept);
        self.discovered = false;
        let material = loaded.materials.first().cloned().unwrap_or_default();
        if !self.view_kept {
            (self.camera, self.initial_camera) = (FREE_CAMERA.into(), FREE_CAMERA.into());
            (self.orbit, self.pose, self.selected) = (None, None, None);
            (self.material, self.want_aov) = (material, "color".into());
            return same_file;
        }
        // What the file no longer has goes back to its default.
        if self.camera != FREE_CAMERA && !loaded.cameras.contains(&self.camera) {
            (self.camera, self.orbit) = (FREE_CAMERA.into(), None);
        }
        if !loaded.materials.contains(&self.material) {
            self.material = material;
        }
        same_file
    }

    /// Whether the chosen AOV is one the host does not list.
    pub fn aov_gone(&self) -> bool {
        self.want_aov != "color" && !self.aovs.is_empty() && !self.aovs.contains(&self.want_aov)
    }

    pub fn size(&self) -> picture::Size {
        self.size.unwrap_or_else(|| picture::Size::given(opts().render_size))
    }

    /// The frame to render for a viewport of `elem`, seen through `camera`, and its pixels per point.
    pub fn frame_through(&self, camera: &str, elem: (f32, f32, f32)) -> (u32, u32, f32) {
        let (w, h, scale) = elem;
        let window = (((w * scale).round() as u32).max(1), ((h * scale).round() as u32).max(1));
        // A material preview has the window's shape, as a free camera has.
        let file = self.file.as_ref().filter(|f| f.kind == Kind::Scene);
        let shape = file.and_then(|f| f.cam_info.iter().find(|i| i.path == camera)).map(|i| i.h_ap / i.v_ap);
        let (fw, fh) = picture::frame(self.size(), window, file.and_then(|f| f.resolution), shape);
        let ratio = if w > 0.0 && h > 0.0 { picture::pixel_ratio((fw, fh), (w, h)) } else { scale };
        (fw, fh, ratio)
    }

    /// The view in force: the user's choice, else the file's. With neither a display nor a view named, a config
    /// of one's own shows its default view, as PrismRT writes it; None for the built-in one.
    pub fn color_view(&self) -> Option<ColorView> {
        let get = |key: &str| self.in_force(key);
        let (display, view) = (get("prism:color:display"), get("prism:color:view"));
        let config = get("prism:color:ocioConfig");
        let used = if config.is_empty() { &self.env_config } else { &config };
        if display.is_empty() && view.is_empty() && (used.is_empty() || used.starts_with("ocio://studio-config")) {
            return None;
        }
        // Until a frame says it, the space PrismRT would render into.
        let named = [get("prism:color:outputSpace"), get("prism:color:workingSpace")]
            .into_iter()
            .find(|s| !s.is_empty() && s != "working");
        let colorspace = self.out_space.clone().or(named).unwrap_or_else(|| "lin_rec709".into());
        Some(ColorView { display, view, config, colorspace })
    }

    /// What the host gets for the settings in effect.
    pub fn sent(&self) -> Vec<(String, Value)> {
        self.settings.clone().unwrap_or_else(default_settings).sent(&self.file_set)
    }

    /// The settings of a file that opens come into force: its values over the user's own choices, which are what
    /// stays for every other setting. The result is what "Reset changes" goes back to.
    pub fn take_file_settings(&mut self, set: &[(String, Value)]) {
        self.file_set = set.to_vec();
        // A command line option wins over the file, as with PrismRT itself.
        if spp().is_some() {
            self.file_set.retain(|(k, _)| k != "prism:sampling:samples");
        }
        if self.base_descriptors.is_empty() {
            self.rebase();
        } else {
            self.check_file_set();
        }
        let mut s = self.usual.clone().unwrap_or_else(default_settings);
        s.cpu = self.settings.as_ref().map_or(s.cpu, |now| now.cpu);
        self.file_set.iter().for_each(|(k, _)| s.forget(k));
        self.settings = Some(s.clone());
        self.snapshot = Some(s);
    }

    fn rebase(&mut self) {
        self.defaults = self.base_defaults.with_file(&self.file_set);
        self.descriptors = settings::with_file_defaults(&self.base_descriptors, &self.file_set);
    }

    /// Drops what PrismRT's descriptors do not accept of the file's settings. True when something went.
    pub fn check_file_set(&mut self) -> bool {
        let (taken, notes) = settings::check_file_settings(&self.file_set, &self.base_descriptors);
        notes.iter().for_each(|n| logbuf::log(n));
        let changed = taken != self.file_set;
        self.file_set = taken;
        self.rebase();
        changed
    }

    /// The newest open ends without a host of its own: the scene on screen stays, and so does its device.
    pub fn stay(&mut self) {
        self.loading = None;
        if let (Some(s), true) = (self.settings.as_mut(), self.generation != 0) {
            s.cpu = self.host_cpu;
        }
        self.dirty = true;
    }
}

/// Choices that belong to one picture: each file starts without them.
pub const PER_FILE: [&str; 3] = ["prism:color:display", "prism:color:view", "prism:color:exposure"];

pub fn default_settings() -> RenderSettings {
    let mut s = RenderSettings::new(opts().cpu);
    s.samples = spp();
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{file, new_app, view_of, viewed};

    #[test]
    fn a_filled_window_has_no_borders_to_miss() {
        let a = new_app();
        let (w, h, scale) = (801.0f32, 601.0f32, 1.25f32);
        for shape in [4.0 / 3.0, 0.75, 2.39] {
            let mut c = a.core.lock().unwrap();
            c.size = Some(picture::Size::Fill);
            let mut f = file("a.usda");
            f.cam_info = vec![orbit::CamInfo {
                path: "/cam".into(),
                xf: [0.0; 16],
                focal: 1.0,
                h_ap: shape,
                v_ap: 1.0,
                clip: [0.1, 10.0],
                focus: 0.0,
                projection: String::new(),
                lens: vec![],
            }];
            c.file = Some(f);
            let (fw, fh, ratio) = c.frame_through("/cam", (w, h, scale));
            assert_eq!((fw, fh), (1001, 751));
            assert!((ratio - scale).abs() < 0.01);
            for (x, y) in [(0.5, 0.5), (w - 0.5, 0.5), (0.5, h - 0.5), (w - 0.5, h - 0.5)] {
                let (px, py) = picture::to_frame((fw, fh), (w, h), x, y);
                assert!(picture::on_picture((fw, fh), px, py), "{x} {y}");
            }
        }
    }

    #[test]
    fn the_picture_and_its_borders_map_at_every_display_scale() {
        let a = new_app();
        let (w, h) = (801.0f32, 601.0f32);
        for scale in [1.25f32, 1.5, 2.0] {
            // A window-sized frame through a 2:1 camera (bars above and below), and a fixed 1:1 one (left and right).
            for (size, shape) in [(picture::Size::Fit, 2.0f64), (picture::Size::Fixed(1000, 1000), 1.0)] {
                let mut c = a.core.lock().unwrap();
                c.size = Some(size);
                let mut f = file("a.usda");
                f.cam_info = vec![orbit::CamInfo {
                    path: "/cam".into(),
                    xf: [0.0; 16],
                    focal: 1.0,
                    h_ap: shape,
                    v_ap: 1.0,
                    clip: [0.1, 10.0],
                    focus: 0.0,
                    projection: String::new(),
                    lens: vec![],
                }];
                c.file = Some(f);
                let (fw, fh, ratio) = c.frame_through("/cam", (w, h, scale));
                let frame = (fw, fh);
                // The picture's rectangle in points, centred and as large as it fits.
                let k = (w / fw as f32).min(h / fh as f32);
                let (pw, ph) = (fw as f32 * k, fh as f32 * k);
                let (left, top) = ((w - pw) / 2.0, (h - ph) / 2.0);
                assert!(
                    (ratio - 1.0 / k).abs() < 1e-3 && (fw as f32 / fh as f32 - shape as f32).abs() < 0.01,
                    "{scale} {frame:?}"
                );
                if size == picture::Size::Fit {
                    assert!((ratio - scale).abs() < 0.01, "{scale} {ratio}");
                }
                let on = |x: f32, y: f32| {
                    let (x, y) = picture::to_frame(frame, (w, h), x, y);
                    picture::on_picture(frame, x, y)
                };
                let (x, y) = picture::to_frame(frame, (w, h), left + pw / 2.0, top + ph / 2.0);
                assert!((x - fw as f32 / 2.0).abs() < 0.01 && (y - fh as f32 / 2.0).abs() < 0.01);
                assert!(on(left + 0.1, top + 0.1) && on(left + pw - 0.1, top + ph - 0.1), "{scale} {frame:?}");
                let border = if top > 0.5 {
                    [(w / 2.0, top - 0.1), (w / 2.0, top + ph + 0.1)]
                } else {
                    [(left - 0.1, h / 2.0), (left + pw + 0.1, h / 2.0)]
                };
                assert!(border.iter().all(|&(x, y)| !on(x, y)) && left.max(top) > 0.5, "{scale} {frame:?}");
            }
        }
    }

    #[test]
    fn a_config_of_ones_own_shows_its_default_view_with_nothing_named() {
        let a = new_app();
        let view = |env: &str, setting: &str| {
            let mut c = a.core.lock().unwrap();
            c.env_config = env.into();
            c.take_file_settings(&[("prism:color:ocioConfig".to_string(), json!(setting))]);
            c.color_view()
        };
        let built_in = "ocio://studio-config-latest";
        assert_eq!(view(built_in, ""), None);
        assert_eq!(view("own.ocio", built_in), None);
        for (env, setting) in [("own.ocio", ""), (built_in, "own.ocio"), ("ocio://cg-config-latest", "")] {
            let v = view(env, setting).unwrap();
            assert_eq!((v.display.as_str(), v.view.as_str(), v.config.as_str()), ("", "", setting));
            assert!(v.refused("why").starts_with("The colour config's default view cannot be shown"));
        }
    }

    #[test]
    fn the_same_file_on_a_new_host_keeps_its_view_and_another_file_starts_fresh() {
        let a = viewed("a.usda");
        let mut c = a.core.lock().unwrap();
        let loaded = c.file.clone().unwrap();
        let before = view_of(&c);
        // Twice: the second switch may come before the new host's first frame.
        for _ in 0..2 {
            c.reopen = true;
            assert!(c.enter_view(&loaded) && c.view_kept);
            assert_eq!(view_of(&c), before);
        }
        // The same file opened by the user starts fresh, as does another one.
        for next in [loaded.clone(), file("b.usda")] {
            assert!(!c.enter_view(&next) && !c.view_kept);
            assert_eq!(view_of(&c).1, None);
            assert_eq!((c.camera.as_str(), c.want_aov.as_str(), c.pose.is_some()), (FREE_CAMERA, "color", false));
        }
    }

    #[test]
    fn a_kept_view_drops_what_the_file_no_longer_has() {
        let a = viewed("a.usda");
        let mut c = a.core.lock().unwrap();
        (c.camera, c.reopen) = ("/Cam".into(), true);
        let changed = Loaded { materials: vec!["a".into()], ..file("a.usda") };
        c.enter_view(&changed);
        assert_eq!((c.camera.as_str(), c.material.as_str()), (FREE_CAMERA, "a"));
        c.aovs = vec!["color".into(), "depth".into()];
        assert!(c.aov_gone());
        c.want_aov = "depth".into();
        assert!(!c.aov_gone());
    }
}
