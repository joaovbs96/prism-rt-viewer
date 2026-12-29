//! What the viewer does when a host starts, ends, shows a frame or answers.

use crate::app::App;
use crate::hydra::{self, Meta};
use crate::settings::{DESCRIPTORS_KEY, Defaults, parse_descriptors};
use crate::state::FREE_CAMERA;
use crate::{aov, dome, logbuf, orbit};
use hydra_viewport_ipc_rune::{Drawn, Event, Problem, SurfaceHost};
use serde_json::{Value, json};
use std::sync::Arc;

pub fn on_host_event(a: &Arc<App>, gen_: u64, e: Event) {
    if a.core.lock().unwrap().generation != gen_ {
        return;
    }
    match e {
        Event::Drawn(d) => on_drawn(a, d),
        Event::App(bytes) => on_app_message(a, &bytes),
        Event::Status => on_status(a),
    }
    a.wake();
}

/// A frame of the host is on the screen.
fn on_drawn(a: &Arc<App>, d: Drawn) {
    let meta = Meta::parse(&d.meta);
    let (first, failed) = {
        let mut c = a.core.lock().unwrap();
        c.recent.push_back(d.draw_wall_us);
        while c.recent.front().is_some_and(|t| d.draw_wall_us.saturating_sub(*t) > 1_000_000) {
            c.recent.pop_front();
        }
        if c.last.as_ref().is_some_and(|l| l.0.pd.unwrap_or(0.0) <= 0.0) && meta.pd.unwrap_or(0.0) > 0.0 {
            logbuf::log(&format!("first refined frame pd={:?}", meta.pd));
        }
        if meta.converged && c.conv_secs.is_none() {
            c.conv_secs = Some(d.draw_wall_us.saturating_sub(c.change_us) as f32 / 1e6);
            logbuf::log("converged frame drawn");
        }
        if let (Some(pd), false) = (meta.pd, meta.converged) {
            let target =
                c.settings.as_ref().and_then(|s| s.samples_eff(&c.defaults)).or(c.defaults.samples).unwrap_or(256)
                    as f64;
            c.samples.push_back((d.draw_wall_us, meta.samples.unwrap_or(pd / 100.0 * target)));
            while c.samples.len() > 60 {
                c.samples.pop_front();
            }
        }
        if c.last.is_none() {
            logbuf::log(&format!("first frame drawn {}x{} pd={:?}", d.w, d.h, meta.pd));
        }
        // Loading shows until the delegate renders samples, with its preparation stage as the note.
        // While another file is read, the frames are still those of the scene on screen.
        if c.loading.is_some() && c.generation == c.request {
            if meta.rendering() {
                logbuf::log("loading done, rendering");
                c.loading = None;
                c.change_us = d.draw_wall_us;
                c.samples.clear();
            } else if let Some(note) = meta.stage() {
                if c.loading.as_ref().is_some_and(|l| l.note != note) {
                    logbuf::log(&format!("stage: {note}"));
                }
                if let Some(l) = c.loading.as_mut() {
                    l.note = note;
                }
            }
        }
        if let Some(e) = meta.error.as_ref().filter(|_| c.last.as_ref().is_none_or(|l| l.0.error != meta.error)) {
            logbuf::log(e);
        }
        if meta.device.is_some() && c.last.as_ref().is_none_or(|l| l.0.device != meta.device) {
            logbuf::log(&format!("device: {}", meta.device.as_deref().unwrap_or_default()));
        }
        if meta.color_space.is_some() {
            c.out_space = meta.color_space.clone();
        }
        if c.size_before.is_some()
            && meta.error.is_none()
            && (meta.converged || meta.pd.unwrap_or(0.0) > 0.0)
            && c.layout_px.is_some_and(|v| (v.0, v.1) == (d.w, d.h))
        {
            c.size_before = None;
        }
        // The host reads the progress after it drew the frame: the first one with samples may be drawn without them.
        let after_samples = c
            .last
            .as_ref()
            .is_some_and(|(l, ..)| l.pd.is_some_and(|p| p > 0.0) && (&l.aov, l.rev) == (&meta.aov, meta.rev));
        if meta.converged || meta.pd.is_none_or(|p| p > 0.0 && after_samples) {
            c.pictured = Some((meta.aov.clone(), meta.rev));
        }
        let failed = meta.error.is_some().then_some((d.w, d.h));
        c.last = Some((meta, d.w, d.h));
        c.last_draw_us = d.draw_wall_us;
        c.dirty = true;
        let first = !c.discovered;
        c.discovered = true;
        // A stage that was long to open let the questions about its views run out: they are asked again.
        if first && c.views.displays.is_empty() {
            (c.views_for, c.view_sent) = (None, None);
        }
        (first, failed)
    };
    if let Some(size) = failed {
        a.refuse_size(Some(size));
    }
    a.sync_view();
    if first {
        a.discover();
        // A stage with cameras opens through the first one, as usdview does; the shaderball through its own.
        // A kept view has its camera already.
        let cam = {
            let c = a.core.lock().unwrap();
            c.file.as_ref().filter(|_| !c.view_kept).and_then(|f| f.cameras.first().cloned())
        };
        if let Some(cam) = cam {
            a.core.lock().unwrap().initial_camera = cam.clone();
            a.set_camera(&cam);
        }
    }
}

fn on_app_message(a: &App, bytes: &[u8]) {
    if let Ok(v) = serde_json::from_slice::<Value>(bytes) {
        if v["event"] == "resize-failed" {
            let number = |key: &str| v[key].as_u64().and_then(|n| u32::try_from(n).ok()).unwrap_or(0);
            a.refuse_size(Some((number("width"), number("height"))));
        }
        if v["freeCamera"].is_object() {
            a.core.lock().unwrap().pose = Some(v["freeCamera"].clone());
        }
        a.client.on_message(v);
    }
}

/// The host started, ended or changed how it shows its frames.
fn on_status(a: &Arc<App>) {
    let (started, replay, take_over, dome_replay, settings) = {
        let mut c = a.core.lock().unwrap();
        c.dirty = true;
        let running = c.host.as_ref().is_some_and(SurfaceHost::running);
        // The new host can't show its frames: that ends the loading of its file.
        let not_shown = c.host.as_ref().is_some_and(|h| matches!(h.problem(), Some(Problem::NotShown(_))));
        if not_shown && c.generation == c.request {
            c.loading = None;
        }
        // Status also fires for visibility and frame-mode changes: only a new start of the host counts.
        let started = running && !c.was_running;
        c.was_running = running;
        if started {
            // A new process has its plain view.
            c.view_sent = None;
            c.views_for = None;
            c.dome_inflight = None;
            c.pictured = None;
            c.runs += 1;
        }
        let settings = started && c.settings.is_some() && c.sent() != c.host_settings;
        (
            started,
            started && c.runs > 1,
            started && c.runs == 1 && c.view_kept,
            started && std::mem::take(&mut c.dome_replay),
            settings,
        )
    };
    if replay {
        // A host that ended over a new size does not get it again.
        a.refuse_size(None);
        a.client.forget_all();
    }
    if started {
        // The background can be transparent. Only a host that knows that gives the half transparent edges their colours.
        a.tell("viewport", json!({ "clear": [0, 0, 0, 0] }));
    }
    // Changed while the host started, or before it was started again.
    if settings {
        a.send_settings();
    }
    a.sync_view();
    if replay || take_over {
        a.replay();
    } else if dome_replay {
        // First start of a host that replaced one on the same file: it has the stage's dome.
        a.dome_send();
    }
}

impl App {
    fn discover(self: &Arc<Self>) {
        self.call(
            "discover",
            json!({ "aovCandidates": aov::candidates(), "settingValues": [DESCRIPTORS_KEY] }),
            |me, d| {
                logbuf::log(&format!("host commands version {}, OpenUSD {}", d["protocol"], d["usdVersion"]));
                let mut c = me.core.lock().unwrap();
                if let Some(e) = hydra::app_protocol_error(&d) {
                    logbuf::mark_error();
                    c.error = Some(e);
                }
                c.versions = d["protocol"].as_u64().zip(d["usdVersion"].as_u64());
                c.renderers = d["renderers"]
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .map(|r| {
                                (
                                    r["id"].as_str().unwrap_or("").to_string(),
                                    r["name"].as_str().unwrap_or("").to_string(),
                                )
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                c.base_defaults = Defaults::from_discover(&d);
                c.base_descriptors =
                    d["settingValues"][DESCRIPTORS_KEY].as_str().map(parse_descriptors).unwrap_or_default();
                let resend = c.check_file_set();
                c.aovs = aov::ordered(
                    d["aovs"]
                        .as_array()
                        .map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect())
                        .unwrap_or_default(),
                );
                let gone = c.aov_gone();
                c.edits += 1;
                drop(c);
                if resend {
                    me.send_settings();
                }
                if gone {
                    me.set_aov("color");
                }
            },
        );
    }

    /// A new process starts from its command line: replay what changed, after a restart or on a host that takes
    /// over the view.
    fn replay(self: &Arc<Self>) {
        let (aov, sel, cam, mat, mtlx) = {
            let c = self.core.lock().unwrap();
            (
                c.want_aov.clone(),
                c.selected.clone(),
                c.camera.clone(),
                c.material.clone(),
                c.file.as_ref().and_then(|f| f.mtlx.clone()),
            )
        };
        let dome = {
            let mut c = self.core.lock().unwrap();
            c.dome_inflight = None;
            c.dome_dirty = false;
            c.dome.as_ref().filter(|d| d.edited).map(|d| d.usda())
        };
        if let Some(text) = dome {
            self.tell("usda", json!({ "slot": dome::SLOT, "text": text }));
        }
        let mut m = serde_json::Map::new();
        if !aov.is_empty() && aov != "color" {
            m.insert("aov".into(), json!(aov));
        }
        if let Some(s) = sel {
            m.insert("select".into(), json!([s]));
        }
        if cam != FREE_CAMERA && !cam.is_empty() {
            let moved = self.core.lock().unwrap().orbit.as_ref().map(|o| o.usda());
            if let Some(text) = moved {
                self.tell("usda", json!({ "slot": "orbit-camera", "text": text }));
                m.insert("camera".into(), json!(orbit::PRIM));
            } else {
                m.insert("camera".into(), json!(cam));
            }
        } else if let Some(pose) = self.core.lock().unwrap().pose.clone() {
            m.insert("freeCamera".into(), pose);
        }
        if !m.is_empty() {
            self.tell("viewport", Value::Object(m));
        }
        if let Some(mtlx) = mtlx.filter(|_| !mat.is_empty()) {
            self.tell("usda", json!({ "slot": "material", "text": hydra::material_usda(&mtlx, &mat) }));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::picture;
    use crate::settings::RenderSettings;
    use crate::testing::{STAND_IN, new_app, pid, request, view_of, viewed};
    use hydra_viewport_ipc_rune::testing::wait;
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    #[test]
    fn a_host_that_takes_over_gets_the_view() {
        // A host that reports the pose, one without the field, and one that never answers.
        let pose = r#"{"distance":4.5,"fov":40.0,"pitch":0.25,"target":[1.0,2.0,3.0],"yaw":-1.5}"#;
        for (mode, reply) in [
            ("echo", Some(format!(r#"{{"re":1,"ok":true,"freeCamera":{pose}}}"#))),
            ("echo", Some(r#"{"re":1,"ok":true}"#.into())),
            ("silent", None),
        ] {
            let a = viewed("a.usda");
            let answers = reply.as_deref().is_some_and(|r| r.contains("freeCamera"));
            let before = {
                let mut c = a.core.lock().unwrap();
                c.pose = None;
                view_of(&c)
            };
            let n = request(&a, "old");
            let b = a.clone();
            a.replace_host(n, || STAND_IN.host_with("silent", move |e| on_host_event(&b, n, e)));
            let t0 = Instant::now();
            a.ask_pose();
            assert!(t0.elapsed() < Duration::from_secs(1));
            if let Some(reply) = reply {
                on_host_event(&a, n, Event::App(reply.into_bytes()));
            }
            {
                let mut c = a.core.lock().unwrap();
                let loaded = c.file.clone().unwrap();
                c.reopen = true;
                c.enter_view(&loaded);
                assert_eq!(view_of(&c), (before.0, before.1, before.2, before.3, answers), "{mode}");
            }
            a.host().unwrap().stop();
            let sent = Arc::new(Mutex::new(Vec::new()));
            let (n, b, seen) = (request(&a, "new"), a.clone(), sent.clone());
            a.replace_host(n, || {
                STAND_IN.host_with("echo", move |e| {
                    if let Event::App(bytes) = &e {
                        seen.lock()
                            .unwrap()
                            .extend(serde_json::from_slice::<Value>(bytes).ok().filter(|m| !m["select"].is_null()));
                    }
                    on_host_event(&b, n, e);
                })
            });
            assert!(wait(|| !sent.lock().unwrap().is_empty()), "nothing replayed");
            let m = sent.lock().unwrap()[0].clone();
            assert_eq!((&m["select"], &m["aov"]), (&json!(["/Box"]), &json!("normal")));
            assert_eq!(m["freeCamera"], if answers { serde_json::from_str(pose).unwrap() } else { Value::Null });
            a.host().unwrap().stop();
        }
    }

    #[test]
    fn a_new_host_that_was_asked_for_keeps_the_chosen_size() {
        let a = new_app();
        let start = |a: &Arc<App>| {
            let n = request(a, "scene");
            let b = a.clone();
            a.replace_host(n, || STAND_IN.host_with("echo", move |e| on_host_event(&b, n, e)));
            assert!(wait(|| a.core.lock().unwrap().runs == 1));
        };
        let kept = |a: &Arc<App>| {
            let c = a.core.lock().unwrap();
            (c.size(), c.notice.clone())
        };
        let chosen = picture::Size::Fixed(1920, 1080);
        start(&a);
        a.core.lock().unwrap().elem = Some((800.0, 600.0, 1.0));
        // A restart from the window.
        a.set_size(chosen);
        let old = pid(&a);
        a.restart_host();
        assert!(wait(|| pid(&a) != old && a.core.lock().unwrap().runs == 2));
        assert_eq!(kept(&a), (chosen, None));
        // Another host, as for the other device.
        a.set_size(picture::Size::Fixed(2560, 1440));
        start(&a);
        assert_eq!(kept(&a), (picture::Size::Fixed(2560, 1440), None));
        // One that starts again by itself does not get the size once more.
        a.set_size(picture::Size::Fixed(3840, 2160));
        a.host().unwrap().restart();
        assert!(wait(|| a.core.lock().unwrap().notice.is_some()), "no message");
        // Back to the last one that was not doubted: no frame has arrived since the restart.
        assert_eq!(kept(&a).0, chosen);
        a.host().unwrap().stop();
    }

    #[test]
    fn a_host_that_starts_again_gets_the_changed_settings() {
        let a = new_app();
        let n = request(&a, "scene");
        a.core.lock().unwrap().settings = Some(RenderSettings::new(false));
        let got = Arc::new(Mutex::new(Vec::new()));
        let (b, seen) = (a.clone(), got.clone());
        a.replace_host(n, || {
            STAND_IN.host_with("echo", move |e| {
                if let Event::App(bytes) = &e {
                    seen.lock().unwrap().push(String::from_utf8_lossy(bytes).into_owned());
                }
                on_host_event(&b, n, e);
            })
        });
        let samples = |k: &str| {
            got.lock().unwrap().iter().filter(|m| m.contains(&format!("prism:sampling:samples = {k}"))).count()
        };
        let with = |k: u32| RenderSettings { samples: Some(k), ..RenderSettings::new(false) };
        // The run counts once its event is handled; a setting that changes before that is sent twice.
        assert!(wait(|| a.core.lock().unwrap().runs == 1));
        assert!(
            got.lock().unwrap().iter().all(|m| !m.contains("prism:")),
            "a host has the settings of its command line"
        );
        let clear = || got.lock().unwrap().iter().filter(|m| m.contains(r#""clear":[0,0,0,0]"#)).count();
        assert!(wait(|| clear() == 1), "the host does not know of the transparent background");
        a.apply_settings(with(7));
        assert!(wait(|| samples("7") == 1));
        a.host().unwrap().restart();
        assert!(wait(|| samples("7") == 2), "the next run has no changed settings");
        assert!(wait(|| clear() == 2));
        // The setting changes while a run starts.
        let old = pid(&a);
        a.host().unwrap().restart();
        assert!(wait(|| pid(&a) != old));
        a.apply_settings(with(9));
        assert!(wait(|| samples("9") > 0));
        a.host().unwrap().stop();
    }
}
