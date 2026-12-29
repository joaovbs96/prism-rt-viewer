//! What the viewer sends to its Hydra host and reads from it: commands, their answers, the arguments it starts with
//! and the metadata of its frames.

use crate::helper;
use crate::settings::setting_text;
use hydra_viewport_ipc_rune::SurfaceHost;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

/// Request/reply over the opaque app channel: `{id, op, ...}` out, `{re, ...}` back.
#[derive(Default)]
pub struct Client {
    next: AtomicU64,
    pending: Mutex<HashMap<u64, Sender<Value>>>,
}

impl Client {
    /// Sends a request; its reply comes on the channel.
    pub fn call(&self, host: &SurfaceHost, op: &str, payload: Value) -> Receiver<Value> {
        let (tx, rx) = channel();
        let id = self.next_id();
        self.pending.lock().unwrap().insert(id, tx);
        if !send(host, id, op, payload) {
            self.pending.lock().unwrap().remove(&id);
        }
        rx
    }

    /// Sends a request whose reply nobody waits for.
    pub fn tell(&self, host: &SurfaceHost, op: &str, payload: Value) {
        send(host, self.next_id(), op, payload);
    }

    fn next_id(&self) -> u64 {
        self.next.fetch_add(1, Ordering::Relaxed) + 1
    }

    /// Passes a reply on to its request. The host's other messages have no `re`.
    pub fn on_message(&self, message: Value) {
        let request = message["re"].as_u64().and_then(|id| self.pending.lock().unwrap().remove(&id));
        if let Some(tx) = request {
            let _ = tx.send(message);
        }
    }

    /// The id of a request that has no reply yet.
    #[cfg(test)]
    pub fn waiting(&self) -> Option<u64> {
        self.pending.lock().unwrap().keys().next().copied()
    }

    pub fn forget_all(&self) {
        self.pending.lock().unwrap().clear();
    }
}

fn send(host: &SurfaceHost, id: u64, op: &str, mut payload: Value) -> bool {
    if let Some(o) = payload.as_object_mut() {
        o.insert("id".into(), json!(id));
        o.insert("op".into(), json!(op));
    }
    host.send_app(payload.to_string().as_bytes())
}

/// What the host's main loop answers, to show that it runs. Id 0 belongs to no `Client` call.
pub const PING: &[u8] = br#"{"id":0,"op":"ping"}"#;

/// The oldest app channel version with the messages this viewer sends (`protocol` in the discover reply).
const APP_PROTOCOL: u64 = 1;

/// Why the host's app channel cannot be used, from its discover reply.
pub fn app_protocol_error(d: &Value) -> Option<String> {
    let v = d["protocol"].as_u64().unwrap_or(0);
    (v < APP_PROTOCOL).then(|| format!("The Hydra host's commands are version {v}, this viewer needs {APP_PROTOCOL}. Use the host that came with this viewer."))
}

/// `list_renderers`, run once per process (the plugin list does not change).
pub fn list_renderers_cached(exe: &Path, env: &Option<Vec<(String, String)>>) -> Result<Vec<(String, String)>, String> {
    static CACHE: Mutex<Option<Vec<(String, String)>>> = Mutex::new(None);
    if let Some(l) = CACHE.lock().unwrap().as_ref() {
        return Ok(l.clone());
    }
    let l = list_renderers(exe, env, helper::LIST_LIMIT)?;
    if !l.is_empty() {
        *CACHE.lock().unwrap() = Some(l.clone());
    }
    Ok(l)
}

pub fn list_renderers(
    exe: &Path,
    env: &Option<Vec<(String, String)>>,
    limit: Duration,
) -> Result<Vec<(String, String)>, String> {
    let mut c = helper::command(exe);
    c.arg("--list-renderers");
    if let Some(env) = env {
        c.env_clear().envs(env.iter().map(|(k, v)| (k, v)));
    }
    let out = helper::output(&mut c, "Listing the renderers", limit).map_err(|e| e.to_string())?;
    Ok(String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| l.split_once('\t').map(|(a, b)| (a.trim().to_string(), b.trim().to_string())))
        .collect())
}

pub fn pick(list: &[(String, String)], alias: &str) -> Option<String> {
    let a = alias.to_lowercase();
    list.iter()
        .find(|(id, _)| id == alias)
        .or_else(|| list.iter().find(|(id, _)| id.to_lowercase().contains(&a)))
        .map(|(id, _)| id.clone())
}

/// A file as an asset path in USD text. A path with an `@` takes three of them on each side.
pub fn asset_path(file: &str) -> String {
    let f = file.replace('\\', "/");
    if f.contains('@') { format!("@@@{}@@@", f.replace("@@@", "\\@@@")) } else { format!("@{f}@") }
}

/// The material binding layer the host applies for a `.mtlx` document: the shaderball's surface gets `name`.
pub fn material_usda(mtlx: &Path, name: &str) -> String {
    let asset = asset_path(&mtlx.to_string_lossy());
    // OpenUSD takes letters of any language in a name.
    let kept = |c: &char| !c.is_ascii() || c.is_ascii_alphanumeric() || *c == '_';
    let prim: String = name.chars().map(|c| if kept(&c) { c } else { '_' }).collect();
    format!(
        "#usda 1.0\nover \"standard_shader_ball_scene\"\n{{\n over \"shader_ball\"\n {{\n over \"material_surface\" (\n  prepend apiSchemas = [\"MaterialBindingAPI\"]\n )\n {{\n rel material:binding = </PreviewMaterial>\n }}\n }}\n}}\ndef Material \"PreviewMaterial\" (prepend references = {asset}</MaterialX/Materials/{prim}>) {{}}\n"
    )
}

/// What the host starts with.
pub struct Launch {
    pub renderer: String,
    pub scene: PathBuf,
    pub settings: Vec<(String, Value)>,
    pub extra: Vec<String>,
}

impl Launch {
    pub fn args(&self) -> Vec<String> {
        let mut a =
            vec!["--renderer".into(), self.renderer.clone(), "--scene".into(), self.scene.display().to_string()];
        for (k, v) in &self.settings {
            a.extend(["--setting".into(), format!("{k}={}", setting_text(v))]);
        }
        a.extend(self.extra.iter().cloned());
        a
    }
}

/// Frame metadata the host attaches (opaque to the viewport surface).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Meta {
    pub aov: String,
    /// The changes the host had handled when it drew the frame: its replies count them too (`rev`).
    pub rev: u64,
    pub converged: bool,
    /// Percent of the target samples done (0 to 100), when the delegate reports it.
    pub pd: Option<f64>,
    /// Samples per pixel done (`numCompletedSamples`), when the delegate reports it.
    pub samples: Option<f64>,
    /// PrismRT's preparation phase (`prismPhase`) and its detail, with the counters of the phases that count.
    pub phase: Option<String>,
    pub phase_detail: String,
    /// The device in use (`prismDevice`): `vulkan: <name>`, `cpu`, or `cpu (<why>)`.
    pub device: Option<String>,
    /// The colour space of the colour AOV (`prismOutputColorSpace`).
    pub color_space: Option<String>,
    pub meshes: Option<(u64, u64)>,
    pub materials: Option<(u64, u64)>,
    pub textures: Option<(u64, u64)>,
    /// Why the render, or the preparation of the scene's last edits, failed: such a frame can be converged, but
    /// its image is empty or an older one.
    pub error: Option<String>,
}

impl Meta {
    pub fn parse(s: &str) -> Self {
        let v: Value = serde_json::from_str(s).unwrap_or(Value::Null);
        let st = &v["stats"];
        let count = |name: &str| {
            let (d, t) = (st[format!("prism{name}Done")].as_u64()?, st[format!("prism{name}Total")].as_u64()?);
            (t > 0).then_some((d.min(t), t))
        };
        let failure = |key: &str, what: &str| st[key].as_str().filter(|e| !e.is_empty()).map(|e| format!("{what}{e}"));
        Self {
            aov: v["aov"].as_str().unwrap_or("").into(),
            rev: v["rv"].as_u64().unwrap_or(0),
            converged: v["conv"].as_i64().unwrap_or(0) == 1,
            pd: v["pd"].as_f64(),
            samples: st["numCompletedSamples"].as_f64(),
            phase: st["prismPhase"].as_str().map(String::from),
            phase_detail: st["prismPhaseDetail"].as_str().unwrap_or("").into(),
            device: st["prismDevice"].as_str().filter(|s| !s.is_empty()).map(String::from),
            color_space: st["prismOutputColorSpace"].as_str().filter(|s| !s.is_empty()).map(String::from),
            meshes: count("Meshes"),
            materials: count("Materials"),
            textures: count("Textures"),
            error: failure("prismError", "")
                .or_else(|| failure("renderError", "render failed: "))
                .or_else(|| failure("snapshotError", "scene conversion failed: ")),
        }
    }

    /// Whether the frame shows rendered samples: a delegate without phases counts as rendering from its first frame.
    pub fn rendering(&self) -> bool {
        self.converged
            || self.pd.is_some_and(|p| p > 0.0)
            || self.samples.is_some_and(|n| n > 0.0)
            || self.stage().is_none()
    }

    /// Whether the CPU renders because the GPU is lost or cannot be used.
    pub fn gpu_replaced(&self) -> bool {
        self.device.as_deref().is_some_and(|d| d.starts_with("cpu") && d.contains("fallback: "))
    }

    /// The device for the status line when the GPU is chosen: its name, or why the CPU renders instead.
    pub fn gpu_label(&self) -> Option<String> {
        let d = self.device.as_deref()?;
        if let Some((kind, name)) = d.split_once(": ").filter(|_| !d.starts_with("cpu")) {
            let (first, rest) = kind.split_at_checked(1)?;
            return Some(format!("{}{rest} · {name}", first.to_uppercase()));
        }
        if d.contains("preview while the GPU prepares") {
            return Some("CPU until the GPU is ready".into());
        }
        // The reason without its device kind and details; the log has the whole text.
        let why = d.split_once("fallback: ").map(|(_, r)| r.split_once(": ").map_or(r, |(_, r)| r));
        let why = why.map(|r| {
            let (a, b) = r.split_once(" (").unwrap_or((r.trim_end_matches(')'), ""));
            format!(
                "{}{}",
                a.trim_start_matches("the "),
                b.split_once(')').map_or("", |(_, b)| b.trim_end_matches(')'))
            )
        });
        Some(match why {
            Some(r) if r.starts_with("GPU ") && r.chars().count() <= 38 => format!("CPU · {r}"),
            Some(r) if !r.is_empty() && r.chars().count() <= 30 => format!("CPU · no GPU: {r}"),
            _ => "CPU · no usable GPU (see Log)".into(),
        })
    }

    /// The preparation stage in a few words, or None once the delegate renders (or reports no phases).
    pub fn stage(&self) -> Option<String> {
        let n = |c: Option<(u64, u64)>| c.map(|(d, t)| format!(" {d}/{t}")).unwrap_or_default();
        Some(match self.phase.as_deref()? {
            "rendering" | "error" => return None,
            "device" => "Starting the render device…".into(),
            "loading" => match self.meshes {
                Some(_) => format!("Loading scene{}", n(self.meshes)),
                None => "Loading scene…".into(),
            },
            "materials" => match self.materials {
                Some(_) => format!("Compiling materials{}", n(self.materials)),
                None => "Compiling materials…".into(),
            },
            "textures" => match self.textures {
                Some(_) => format!("Preparing textures{}", n(self.textures)),
                None => "Preparing textures…".into(),
            },
            "kernel" => "Compiling the GPU kernel…".into(),
            "upload" if self.phase_detail.contains("acceleration") => "Building acceleration structures…".into(),
            "upload" => "Uploading the scene…".into(),
            _ => "Preparing…".into(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_with_an_at_sign_is_one_asset_path() {
        assert_eq!(asset_path("work\\gold.mtlx"), "@work/gold.mtlx@");
        assert_eq!(asset_path("work\\@final\\gold.mtlx"), "@@@work/@final/gold.mtlx@@@");
        assert_eq!(asset_path("/work/a@@@b.hdr"), "@@@/work/a\\@@@b.hdr@@@");
        let layer = material_usda(Path::new("/work/@final/gold.mtlx"), "gold");
        assert!(layer.contains("references = @@@/work/@final/gold.mtlx@@@</MaterialX/Materials/gold>"), "{layer}");
        let named = |name| material_usda(Path::new("a.mtlx"), name);
        assert!(named("Größe").contains("</MaterialX/Materials/Größe>") && named("a.b>").contains("/a_b_>"));
    }

    #[test]
    fn app_channel_versions() {
        assert!(app_protocol_error(&json!({ "ok": true })).unwrap().contains("version 0"));
        assert_eq!(app_protocol_error(&json!({ "protocol": 1 })), None);
        assert_eq!(app_protocol_error(&json!({ "protocol": 2 })), None);
    }

    #[test]
    fn replies_are_routed_by_id() {
        let c = Client::default();
        let (tx, rx) = channel();
        c.pending.lock().unwrap().insert(7, tx);
        for other in [json!({ "event": "stage-opened" }), json!({ "re": 0, "op": "ping", "ok": true }), json!(7)] {
            c.on_message(other);
            assert_eq!(c.waiting(), Some(7));
        }
        c.on_message(json!({ "re": 7, "ok": true }));
        assert_eq!((rx.try_recv().unwrap()["ok"].clone(), c.waiting()), (json!(true), None));
    }

    #[test]
    fn broken_frame_metadata_is_not_a_converged_frame() {
        for s in ["", "{", "[]", r#"{"conv":"1","pd":"x","stats":3}"#] {
            let m = Meta::parse(s);
            assert!(!m.converged && m.pd.is_none() && m.samples.is_none(), "{s}");
        }
    }

    #[test]
    fn a_gpu_that_cannot_be_used_is_named() {
        let label = |d: &str| Meta::parse(&json!({ "stats": { "prismDevice": d } }).to_string()).gpu_label();
        assert_eq!(label("vulkan: Some GPU").as_deref(), Some("Vulkan · Some GPU"));
        assert_eq!(label("metal: Some GPU").as_deref(), Some("Metal · Some GPU"));
        assert_eq!(
            label("cpu (GPU fallback: vulkan: no Vulkan instance (incompatible driver))").as_deref(),
            Some("CPU · no GPU: no Vulkan instance")
        );
        assert_eq!(
            label("cpu (GPU fallback: vulkan: the Vulkan loader (vulkan-1.dll) is not installed)").as_deref(),
            Some("CPU · no GPU: Vulkan loader is not installed")
        );
        assert_eq!(label("cpu (preview while the GPU prepares)").as_deref(), Some("CPU until the GPU is ready"));
        assert_eq!(
            label("cpu (GPU fallback: vulkan: disabled by PRISM_DISABLE_VULKAN)").as_deref(),
            Some("CPU · no usable GPU (see Log)")
        );
        assert_eq!(label("cpu (Vulkan fallback: GPU device lost)").as_deref(), Some("CPU · GPU device lost"));
        assert_eq!(label("cpu").as_deref(), Some("CPU · no usable GPU (see Log)"));
        assert_eq!(label(""), None);
    }

    #[test]
    fn stages_come_from_the_phase_statistics() {
        let m = |stats: Value| Meta::parse(&json!({ "pd": 0.0, "stats": stats }).to_string());
        assert_eq!(m(json!({"prismPhase": "loading"})).stage().as_deref(), Some("Loading scene…"));
        let mat = m(json!({"prismPhase": "materials", "prismMaterialsDone": 3, "prismMaterialsTotal": 12}));
        assert_eq!(mat.stage().as_deref(), Some("Compiling materials 3/12"));
        assert!(!mat.rendering());
        let up = m(json!({"prismPhase": "upload", "prismPhaseDetail": "acceleration structures"}));
        assert_eq!(up.stage().as_deref(), Some("Building acceleration structures…"));
        assert!(m(json!({"prismPhase": "rendering"})).rendering());
        // A delegate without phases renders from its first frame.
        assert!(m(json!({})).rendering());
        assert_eq!(m(json!({"numCompletedSamples": 12})).samples, Some(12.0));
    }

    #[test]
    fn a_failure_is_read_from_the_statistics() {
        let error = |stats: Value| Meta::parse(&json!({ "conv": 1, "stats": stats }).to_string()).error;
        assert_eq!(
            error(json!({ "prismError": "render failed: out of memory", "renderError": "out of memory" })).as_deref(),
            Some("render failed: out of memory")
        );
        assert_eq!(
            error(json!({ "prismError": "", "renderError": "out of memory" })).as_deref(),
            Some("render failed: out of memory")
        );
        assert_eq!(error(json!({ "snapshotError": "bad mesh" })).as_deref(), Some("scene conversion failed: bad mesh"));
        assert_eq!(error(json!({ "prismError": "", "renderError": "", "snapshotError": "" })), None);
        assert_eq!(error(json!({})), None);
    }
}
