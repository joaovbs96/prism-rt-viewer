//! What the tests of several files share: a host without a renderer, the one `app()` by turns, and apps and files of
//! their own.

use crate::app::{App, app};
use crate::hydra::Client;
use crate::scene::{Kind, Loaded};
use crate::state::{Core, FREE_CAMERA, LoadState};
use hydra_viewport_ipc_rune::Producers;
use hydra_viewport_ipc_rune::testing::{self, StandIn};
use serde_json::json;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Instant;

/// A host's process without a renderer: this test program, started again for the test below.
pub const STAND_IN: StandIn = StandIn("testing::stand_in_producer");

#[test]
fn stand_in_producer() {
    testing::stand_in_producer();
}

/// The one `app()`, for the tests that read or change it: they take turns, and it is empty again afterwards.
pub struct OneApp {
    _turn: MutexGuard<'static, ()>,
}

pub fn one_app() -> OneApp {
    static TURN: Mutex<()> = Mutex::new(());
    OneApp { _turn: TURN.lock().unwrap_or_else(|e| e.into_inner()) }
}

impl OneApp {
    /// A file on a running host.
    pub fn show(&self, name: &str) {
        let host = STAND_IN.host("silent");
        assert!(testing::wait(|| host.running()));
        let mut c = app().core.lock().unwrap();
        c.host = Some(host);
        c.file = Some(file(name));
    }
}

impl Drop for OneApp {
    fn drop(&mut self) {
        let mut c = app().core.lock().unwrap_or_else(|e| e.into_inner());
        let last = std::mem::replace(
            &mut *c,
            Core { want_aov: "color".into(), camera: FREE_CAMERA.into(), ..Default::default() },
        );
        drop(c);
        if let Some(h) = last.host {
            h.stop();
            h.ended(h.end_limit());
        }
    }
}

pub fn file(name: &str) -> Loaded {
    Loaded {
        path: name.into(),
        kind: Kind::Scene,
        stage: name.into(),
        mtlx: None,
        cameras: vec![],
        cam_info: vec![],
        geom: Default::default(),
        materials: vec![],
        dome: None,
        sky: None,
        settings: vec![],
        skipped: 0,
        resolution: None,
        unread: false,
    }
}

pub fn new_app() -> Arc<App> {
    Arc::new(App {
        core: Mutex::default(),
        client: Client::default(),
        waker: Mutex::default(),
        turn: Mutex::default(),
        producers: Producers::default(),
    })
}

/// What `open_on` leaves for the thread that reads the file.
pub fn request(a: &App, name: &str) -> u64 {
    let mut c = a.core.lock().unwrap();
    c.request += 1;
    c.loading = Some(LoadState { path: name.into(), name: name.into(), note: String::new(), started: Instant::now() });
    c.request
}

pub fn pid(a: &App) -> u32 {
    a.host().map_or(0, |h| h.child_pid())
}

/// An app that shows a view of the user's own on `name`, after its host's first frame.
pub fn viewed(name: &str) -> Arc<App> {
    let a = new_app();
    {
        let mut c = a.core.lock().unwrap();
        c.file = Some(Loaded { cameras: vec!["/Cam".into()], materials: vec!["a".into(), "b".into()], ..file(name) });
        (c.camera, c.initial_camera) = (FREE_CAMERA.into(), "/Cam".into());
        (c.selected, c.want_aov, c.material) = (Some("/Box".into()), "normal".into(), "b".into());
        c.pose = Some(json!({ "target": [1.0, 2.0, 3.0], "yaw": 0.1, "pitch": 0.2, "distance": 4.0, "fov": 40.0 }));
        c.discovered = true;
    }
    a
}

pub fn view_of(c: &Core) -> (String, Option<String>, String, String, bool) {
    (c.camera.clone(), c.selected.clone(), c.want_aov.clone(), c.material.clone(), c.pose.is_some())
}
