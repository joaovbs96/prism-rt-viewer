//! What the header, the status line and the messages say.

#[cfg(windows)]
use crate::helper;
use crate::logbuf;
use crate::state::{Core, Stage, default_settings};
use crate::window::S;
use hydra_viewport_ipc_rune::{Problem, State};

/// The derived status the overlays draw; a view is committed only when it changes.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Snap {
    pub stage: Stage,
    pub label: String,
    pub detail: String,
    pub progress: Option<f32>,
    pub device: String,
    /// How the frames reach the window, once one has.
    pub frames: &'static str,
    pub resolution: String,
    pub rate: String,
    pub loading_note: String,
    pub loading_tick: u64,
    /// The host does not answer, or was stopped for good.
    pub problem: Option<Problem>,
    /// Why the image on screen is not the scene's.
    pub failure: Option<String>,
    /// The message of the viewer itself, and one that is not an error.
    pub error: Option<String>,
    pub notice: Option<String>,
    /// The scene camera's view has been moved from its own.
    pub moved: bool,
    pub edits: u64,
}

/// How long the status line names a saved picture, in microseconds.
const SAVED_SHOWS: u64 = 5_000_000;

/// Has the status made again where time alone changes it: while something moves (loading, a stream of frames, a
/// recent input), and when a saved picture was named for long enough.
pub fn tick(c: &mut Core, now: u64) -> bool {
    let named = c.saved.take_if(|(_, at)| now.saturating_sub(*at) >= SAVED_SHOWS).is_some();
    let moves = c.loading.is_some()
        || (c.last_draw_us != 0 && now.saturating_sub(c.last_draw_us) < 1_800_000)
        || now.saturating_sub(c.last_input_us) < 1_500_000;
    c.dirty |= named || moves;
    named || moves
}

#[cfg(target_os = "macos")]
pub fn cpu_name() -> String {
    let mut buf = [0u8; 128];
    let mut len = buf.len();
    // SAFETY: `len` is the size of `buf`, where the name goes.
    let ok = unsafe {
        libc::sysctlbyname(
            c"machdep.cpu.brand_string".as_ptr(),
            buf.as_mut_ptr().cast(),
            &mut len,
            std::ptr::null_mut(),
            0,
        )
    } == 0;
    let name =
        if ok { String::from_utf8_lossy(&buf[..len]).trim_end_matches('\0').trim().to_string() } else { String::new() };
    if name.is_empty() { "CPU".into() } else { name }
}

#[cfg(all(unix, not(target_os = "macos")))]
pub fn cpu_name() -> String {
    let info = std::fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
    info.lines()
        .find_map(|l| l.strip_prefix("model name"))
        .and_then(|v| v.split_once(':'))
        .map(|(_, v)| v.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "CPU".into())
}

#[cfg(windows)]
pub fn cpu_name() -> String {
    let mut cmd = helper::command(&crate::package::reg_exe());
    cmd.args(["query", r"HKLM\HARDWARE\DESCRIPTION\System\CentralProcessor\0", "/v", "ProcessorNameString"]);
    let Ok(o) = helper::output(&mut cmd, "Reading the processor's name", helper::SYSTEM_LIMIT) else {
        return "CPU".into();
    };
    let t = String::from_utf8_lossy(&o.stdout);
    t.lines()
        .find_map(|l| l.split("REG_SZ").nth(1))
        .map(|s| s.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "CPU".into())
}

/// Frame pixels the host should render.
pub fn frame_size(s: &S, c: &Core) -> (u32, u32) {
    let v = c.frame_through(&c.camera, (s.elem[2], s.elem[3], s.scale));
    (v.0, v.1)
}

fn fmt_secs(s: f32) -> String {
    if s < 10.0 {
        format!("{s:.1} s")
    } else if s < 120.0 {
        format!("{s:.0} s")
    } else {
        format!("{}:{:02} min", (s / 60.0) as u32, (s as u32) % 60)
    }
}

/// The header's device: the CPU, the device a frame named, else what is known before that. The host's
/// adapter is the one that shows the frames: only on Windows is it surely the one that PrismRT renders on.
fn device_text(cpu: bool, cpu_name: &str, named: Option<String>, adapter: Option<&str>) -> String {
    if cpu {
        return format!("CPU · {cpu_name}");
    }
    if let Some(d) = named {
        return d;
    }
    if !cfg!(windows) {
        return "GPU".into();
    }
    match adapter.filter(|a| !a.is_empty()) {
        Some(a) => format!("Vulkan · {a}"),
        None => "Vulkan".into(),
    }
}

/// How the frames of the host reach the window. The log has the reason for the way through memory.
fn frames_text(through_memory: bool) -> &'static str {
    if through_memory { "through memory" } else { "shared on the graphics card" }
}

/// The note while an earlier host has to end before the new one starts.
pub const STOPPING: &str = "Stopping the previous render";

fn samples_noun(count: &str) -> &'static str {
    if count == "1" { "sample" } else { "samples" }
}

/// Derives the overlay status from the core.
pub fn derive(s: &S, c: &Core) -> Snap {
    let now = logbuf::wall_us();
    let settings = c.settings.clone().unwrap_or_else(default_settings);
    let notice = c.notice.clone().or_else(|| c.view_error.clone());
    let mut sn =
        Snap { moved: c.orbit.is_some(), edits: c.edits, error: c.error.clone(), notice, ..Default::default() };
    let host_status = c.host.as_ref().map(|h| h.status());
    sn.problem = c.host.as_ref().and_then(|h| h.problem());
    let stopped = matches!(sn.problem, Some(Problem::Stopped { .. }));
    let not_shown = matches!(sn.problem, Some(Problem::NotShown(_)));
    let named = c.last.as_ref().and_then(|l| l.0.gpu_label());
    let adapter = host_status.as_ref().map(|s| s.adapter.as_str());
    sn.device = device_text(settings.cpu, &c.cpu_name, named, adapter);
    if let (Some(h), Some(_)) = (&host_status, &c.last) {
        sn.frames = frames_text(h.cpu);
    }
    if let Some(l) = &c.loading {
        sn.stage = Stage::Loading;
        sn.label = if stopped { "Stopped" } else { "Loading" }.into();
        let waits = host_status.as_ref().is_some_and(|s| s.state == State::Waiting);
        sn.loading_note = if waits { STOPPING.into() } else { l.note.clone() };
        sn.detail = if stopped { String::new() } else { sn.loading_note.to_lowercase() };
        sn.loading_tick = (l.started.elapsed().as_millis() / 120) as u64;
        let (w, h) = frame_size(s, c);
        sn.resolution = format!("{w} × {h}");
        sn.rate = "—".into();
        return sn;
    }
    let Some((meta, w, h)) = &c.last else {
        let waiting = c.file.is_some() && !not_shown;
        sn.stage = if waiting { Stage::Loading } else { Stage::Empty };
        if waiting {
            sn.label = "Loading".into();
            sn.loading_note = "Rendering the first frame".into();
            sn.loading_tick = (now / 120_000) % 1000;
        }
        return sn;
    };
    sn.resolution = format!("{w} × {h}");
    if stopped || not_shown {
        // The last frame stays on screen.
        sn.stage = Stage::Refining;
        sn.label = if stopped { "Stopped" } else { "Not shown" }.into();
        sn.rate = "—".into();
        return sn;
    }
    let samples = settings.samples_eff(&c.defaults);
    let samples_txt = samples.map(|n| n.to_string()).unwrap_or_else(|| "default".into());
    let target = samples.unwrap_or(256) as f64;
    // The delegate's sample count, else its percentage of the target; never past the target.
    let done =
        meta.samples.or(meta.pd.map(|p| p / 100.0 * target)).map(|d| if samples.is_some() { d.min(target) } else { d });
    let moving = now.saturating_sub(c.last_input_us) < 700_000;
    let secs = now.saturating_sub(c.change_us) as f32 / 1e6;
    if let Some(e) = &meta.error {
        sn.stage = Stage::Failed;
        sn.label = "Failed".into();
        sn.detail = e.clone();
        sn.failure = Some(e.clone());
        sn.rate = "—".into();
    } else if let (Some(n), None) = (c.host.as_ref().and_then(|h| h.quiet()), meta.stage()) {
        // It may hang or have crashed. A stage it announced, such as compiling, is silent too and stays as it is.
        sn.stage = Stage::Refining;
        sn.label = "Waiting".into();
        sn.detail = format!("PrismRT has not answered for {n} s");
        sn.rate = "—".into();
    } else if moving {
        sn.stage = Stage::Moving;
        sn.label = "Moving".into();
        sn.detail = match settings.preview_eff(&c.defaults).as_deref() {
            Some("filtered") => "filtered preview".into(),
            Some("pathTraced") => "path-traced preview".into(),
            _ => "preview".into(),
        };
        sn.rate = format!("{} fps", c.recent.iter().filter(|t| now.saturating_sub(**t) < 1_000_000).count());
    } else if meta.converged {
        sn.stage = Stage::Converged;
        sn.label = c.conv_secs.map(|t| format!("Converged in {}", fmt_secs(t))).unwrap_or_else(|| "Converged".into());
        sn.progress = Some(1.0);
        // Only the colour picture and the AOV of that name are the denoiser's.
        let denoised = match meta.aov.as_str() {
            "denoised" => true,
            "color" | "" => settings.denoise_eff(&c.defaults).unwrap_or(false),
            _ => false,
        };
        let dn = if denoised { " · denoised" } else { "" };
        let n = done.map(|d| (d.round() as u32).to_string()).unwrap_or(samples_txt);
        sn.detail = format!("{n} {}{dn}", samples_noun(&n));
        sn.rate = "idle".into();
    } else if let Some(note) = meta.stage() {
        // An edit the delegate prepares again (a material to compile, say) before it renders.
        sn.stage = Stage::Refining;
        sn.label = "Preparing".into();
        sn.detail = note;
        sn.rate = "—".into();
    } else {
        sn.stage = Stage::Refining;
        // With every sample taken and no convergence yet, what is left is the denoiser.
        let denoising = settings.denoise_eff(&c.defaults).unwrap_or(false)
            && samples.is_some()
            && done.is_some_and(|d| d >= target);
        sn.label = if denoising { "Denoising" } else { "Refining" }.into();
        sn.progress = Some(meta.pd.map(|p| (p / 100.0) as f32).unwrap_or(0.0).clamp(0.0, 1.0));
        sn.detail = match done {
            Some(d) => {
                format!("{} / {} {} · {}", d.round() as u32, samples_txt, samples_noun(&samples_txt), fmt_secs(secs))
            }
            None => format!("{} {} · {}", samples_txt, samples_noun(&samples_txt), fmt_secs(secs)),
        };
        let rate = match (c.samples.front(), c.samples.back()) {
            (Some(a), Some(b)) if b.0 > a.0 + 300_000 && b.1 >= a.1 => Some((b.1 - a.1) / ((b.0 - a.0) as f64 / 1e6)),
            _ => None,
        };
        sn.rate = rate
            .map(|r| if r >= 10.0 { format!("{r:.0} samples/s") } else { format!("{r:.1} samples/s") })
            .unwrap_or_else(|| "—".into());
    }
    if let Some((name, _)) = c.saved.as_ref().filter(|_| sn.failure.is_none()) {
        sn.detail = format!("Saved to {name}");
    }
    sn
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hydra::Meta;
    use crate::settings::RenderSettings;
    use crate::testing::STAND_IN;
    use crate::window::init;
    use hydra_viewport_ipc_rune::testing::{age, wait};
    use serde_json::{Value, json};

    #[test]
    fn the_device_is_named_only_once_it_is_known() {
        assert_eq!(device_text(true, "A CPU", Some("Vulkan · A GPU".into()), Some("x")), "CPU · A CPU");
        assert_eq!(device_text(false, "A CPU", Some("Metal · A GPU".into()), Some("CPU")), "Metal · A GPU");
        let before = if cfg!(windows) { "Vulkan · An adapter" } else { "GPU" };
        assert_eq!(device_text(false, "A CPU", None, Some("An adapter")), before);
        assert_eq!(device_text(false, "A CPU", None, None), if cfg!(windows) { "Vulkan" } else { "GPU" });
    }

    /// The status for a last frame with these render statistics.
    fn status(stats: Value) -> Snap {
        let meta = Meta::parse(&json!({ "conv": 1, "pd": 100.0, "stats": stats }).to_string());
        derive(&init(), &Core { last: Some((meta, 64, 48)), ..Default::default() })
    }

    #[test]
    fn the_way_of_the_frames_is_known_once_one_came() {
        // The stand-in sends its frames as pixels.
        let h = STAND_IN.host("silent");
        assert!(wait(|| h.running()));
        let mut c = Core { host: Some(h.clone()), ..Default::default() };
        assert_eq!(derive(&init(), &c).frames, "");
        c.last = Some((Meta::default(), 64, 48));
        assert_eq!(derive(&init(), &c).frames, "through memory");
        h.stop();
        assert_eq!(frames_text(false), "shared on the graphics card");
    }

    #[test]
    fn a_host_without_an_answer_is_named_in_the_status_line() {
        let h = STAND_IN.host("silent");
        assert!(wait(|| h.running()));
        age(&h);
        let status = |converged: i32, phase: &str| {
            let meta = Meta::parse(&json!({ "conv": converged, "stats": { "prismPhase": phase } }).to_string());
            derive(&init(), &Core { host: Some(h.clone()), last: Some((meta, 64, 48)), ..Default::default() })
        };
        let quiet = status(1, "rendering");
        assert_eq!((quiet.label.as_str(), quiet.rate.as_str()), ("Waiting", "—"));
        assert!(quiet.detail.starts_with("PrismRT has not answered for "), "{}", quiet.detail);
        assert_eq!(status(0, "materials").label, "Preparing", "a compile is silent too");
        h.stop();
    }

    #[test]
    fn the_last_step_after_all_samples_is_named_denoising() {
        let label = |denoise: bool, samples: u32| {
            let meta = Meta::parse(
                &json!({ "conv": 0, "pd": samples as f64 * 25.0, "stats": { "prismPhase": "rendering" } }).to_string(),
            );
            let settings = RenderSettings { samples: Some(4), denoise: Some(denoise), ..RenderSettings::new(false) };
            derive(&init(), &Core { settings: Some(settings), last: Some((meta, 64, 48)), ..Default::default() }).label
        };
        assert_eq!([label(true, 2), label(true, 4), label(false, 4)], ["Refining", "Denoising", "Refining"]);
    }

    #[test]
    fn the_converged_line_counts_the_samples_and_names_a_denoised_picture() {
        let detail = |aov: &str, denoise: bool, samples: u32| {
            let meta = Meta::parse(&json!({ "conv": 1, "pd": 100.0, "aov": aov }).to_string());
            let settings =
                RenderSettings { samples: Some(samples), denoise: Some(denoise), ..RenderSettings::new(false) };
            derive(&init(), &Core { settings: Some(settings), last: Some((meta, 64, 48)), ..Default::default() }).detail
        };
        assert_eq!(detail("color", true, 16), "16 samples · denoised");
        assert_eq!(detail("color", false, 1), "1 sample");
        assert_eq!(detail("denoised", true, 4), "4 samples · denoised");
        for aov in ["normal", "depth", "primId", "diffuse", "specular", "emission"] {
            assert_eq!(
                (detail(aov, true, 1), detail(aov, true, 16)),
                ("1 sample".into(), "16 samples".into()),
                "{aov}"
            );
        }
    }

    #[test]
    fn a_saved_picture_is_named_for_a_moment() {
        let meta = Meta::parse(&json!({ "conv": 1, "pd": 100.0 }).to_string());
        let mut c = Core { last: Some((meta, 64, 48)), ..Default::default() };
        let before = derive(&init(), &c);
        let at = 1_000_000_000;
        c.saved = Some(("a.png".into(), at));
        assert!(!tick(&mut c, at + SAVED_SHOWS - 1) && !c.dirty);
        assert_eq!(derive(&init(), &c), Snap { detail: "Saved to a.png".into(), ..before.clone() });
        assert!(tick(&mut c, at + SAVED_SHOWS) && c.dirty);
        assert_eq!(derive(&init(), &c), before);
        assert!(!tick(&mut c, at + SAVED_SHOWS + 1));
    }

    #[test]
    fn a_failed_render_is_not_shown_as_converged() {
        let ok = status(json!({ "prismPhase": "rendering", "prismError": "", "renderError": "" }));
        assert_eq!((ok.stage, ok.failure), (Stage::Converged, None));
        let failed = status(json!({ "prismPhase": "error", "prismError": "render failed: out of memory" }));
        assert_eq!(
            (failed.stage, failed.label.as_str(), failed.detail.as_str()),
            (Stage::Failed, "Failed", "render failed: out of memory")
        );
        assert_eq!(failed.failure.as_deref(), Some("render failed: out of memory"));
    }
}
