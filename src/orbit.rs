//! Orbiting a scene camera: the viewer moves a copy of the camera (same lens, same start pose) and
//! gives the host that copy as a scene camera, so the view never jumps.

use serde_json::Value;

pub const PRIM: &str = "/ViewerOrbitCamera";

type V3 = [f64; 3];

fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn mul(a: V3, k: f64) -> V3 {
    [a[0] * k, a[1] * k, a[2] * k]
}
fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn norm(a: V3) -> V3 {
    let l = dot(a, a).sqrt();
    if l > 0.0 { mul(a, 1.0 / l) } else { a }
}
/// Rodrigues: `v` turned by `ang` radians about the unit `axis`.
fn rot(v: V3, axis: V3, ang: f64) -> V3 {
    let (s, c) = ang.sin_cos();
    add(add(mul(v, c), mul(cross(axis, v), s)), mul(axis, dot(axis, v) * (1.0 - c)))
}

/// A scene camera's world pose and lens, as USD stores them.
#[derive(Clone, Debug)]
pub struct CamInfo {
    pub path: String,
    /// Camera to world, row-major, translation in the last row (USD's row-vector convention).
    pub xf: [f64; 16],
    pub focal: f64,
    pub h_ap: f64,
    pub v_ap: f64,
    pub clip: [f64; 2],
    pub focus: f64,
    pub projection: String,
    /// The other lens, exposure and shutter values that the scene authors: type, name, value.
    pub lens: Vec<(String, String, f64)>,
}

impl CamInfo {
    /// Without depth of field the focus distance has no effect on the picture and can be anything.
    fn has_depth_of_field(&self) -> bool {
        self.focus > 0.0 && self.lens.iter().any(|(_, name, v)| name == "fStop" && *v > 0.0)
    }
}

/// The stage's up axis and extent.
#[derive(Clone, Debug, Default)]
pub struct Geom {
    pub up_z: bool,
    pub center: V3,
    pub radius: f64,
}

pub const INFO_PY: &str = r#"import sys, json, math
from pxr import Tf, Usd, UsdGeom
try:
    s = Usd.Stage.Open(sys.argv[1])
except Tf.ErrorException as e:
    # The last error only says that the layer did not open; the one before it says why.
    why = [" ".join(x.commentary.split()) for x in e.args]
    sys.exit(why[-2] if len(why) > 1 else why[0])
# The time at which the host shows the stage.
T = Usd.TimeCode(s.GetStartTimeCode())
up = str(UsdGeom.GetStageUpAxis(s))
g = {"up": up, "c": [0, 0, 0], "r": 0}
try:
    r = UsdGeom.BBoxCache(T, [UsdGeom.Tokens.default_, UsdGeom.Tokens.render]).ComputeWorldBound(s.GetPseudoRoot()).ComputeAlignedRange()
    if not r.IsEmpty():
        g["c"] = [float(x) for x in r.GetMidpoint()]
        g["r"] = float(r.GetSize().GetLength()) * 0.5
except Exception:
    pass
print(json.dumps({"geom": g}))
# The prism:* settings of the stage's default RenderSettings prim, at the time shown.
try:
    path = s.GetMetadata("renderSettingsPrimPath")
    rs = s.GetPrimAtPath(path) if path else None
except Exception:
    rs = None
for a in rs.GetAuthoredAttributes() if rs else ():
    v = a.Get(T) if a.GetName().startswith("prism:") else None
    if v is not None:
        # An asset path, such as a colour config next to the file, is given as the path it resolves to.
        v = (getattr(v, "resolvedPath", None) or v.path).replace("\\", "/") if hasattr(v, "path") else v
        ok = isinstance(v, (bool, int, str)) or (isinstance(v, float) and math.isfinite(v))
        print(json.dumps({"set": a.GetName(), "value": v if ok else None}))
a = rs.GetAttribute("resolution") if rs else None
if a and a.HasAuthoredValue() and a.Get(T) is not None:
    print(json.dumps({"res": [int(a.Get(T)[0]), int(a.Get(T)[1])]}))
for p in s.Traverse():
    if p.IsA(UsdGeom.Camera):
        c = UsdGeom.Camera(p)
        m = UsdGeom.Xformable(p).ComputeLocalToWorldTransform(T)
        def val(a, d):
            v = a.Get(T)
            return d if v is None else v
        clip = val(c.GetClippingRangeAttr(), (1.0, 1000000.0))
        lens = []
        for n in ("fStop", "horizontalApertureOffset", "verticalApertureOffset", "shutter:open", "shutter:close",
                  "exposure", "exposure:time", "exposure:iso", "exposure:fStop", "exposure:responsivity"):
            a = p.GetAttribute(n)
            v = a.Get(T) if a.HasAuthoredValue() else None
            if v is not None and math.isfinite(v):
                lens.append([str(a.GetTypeName()), n, float(v)])
        print(json.dumps({"cam": str(p.GetPath()), "xf": [float(m[i][j]) for i in range(4) for j in range(4)],
            "f": float(val(c.GetFocalLengthAttr(), 50.0)), "h": float(val(c.GetHorizontalApertureAttr(), 20.955)),
            "v": float(val(c.GetVerticalApertureAttr(), 15.2908)), "clip": [float(clip[0]), float(clip[1])],
            "focus": float(val(c.GetFocusDistanceAttr(), 0.0)), "proj": str(val(c.GetProjectionAttr(), "perspective")), "lens": lens}))
"#;

/// A camera's projection, which goes into the text of a layer: a token that USD does not know counts as its fallback.
fn projection(token: Option<&str>) -> &'static str {
    if token == Some("orthographic") { "orthographic" } else { "perspective" }
}

/// Parses the helper's output: the stage geometry and its cameras.
pub fn parse(out: &str) -> (Geom, Vec<CamInfo>) {
    let mut g = Geom::default();
    let mut cams = Vec::new();
    for l in out.lines().map(str::trim).filter(|l| l.starts_with('{')) {
        let Ok(v) = serde_json::from_str::<Value>(l) else { continue };
        if let Some(j) = v.get("geom") {
            let c = j["c"]
                .as_array()
                .map(|a| a.iter().map(|x| x.as_f64().unwrap_or(0.0)).collect::<Vec<_>>())
                .unwrap_or_default();
            g = Geom {
                up_z: j["up"].as_str() == Some("Z"),
                center: [*c.first().unwrap_or(&0.0), *c.get(1).unwrap_or(&0.0), *c.get(2).unwrap_or(&0.0)],
                radius: j["r"].as_f64().unwrap_or(0.0),
            };
        } else if let Some(p) = v["cam"].as_str() {
            let xf: Vec<f64> =
                v["xf"].as_array().map(|a| a.iter().map(|x| x.as_f64().unwrap_or(0.0)).collect()).unwrap_or_default();
            if xf.len() != 16 {
                continue;
            }
            let clip = v["clip"]
                .as_array()
                .map(|a| [a[0].as_f64().unwrap_or(1.0), a[1].as_f64().unwrap_or(1e6)])
                .unwrap_or([1.0, 1e6]);
            cams.push(CamInfo {
                path: p.to_string(),
                xf: xf.try_into().unwrap(),
                focal: v["f"].as_f64().unwrap_or(50.0),
                h_ap: v["h"].as_f64().unwrap_or(20.955),
                v_ap: v["v"].as_f64().unwrap_or(15.2908),
                clip,
                focus: v["focus"].as_f64().unwrap_or(0.0),
                projection: projection(v["proj"].as_str()).to_string(),
                lens: v["lens"]
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .filter_map(|l| {
                                Some((l[0].as_str()?.to_string(), l[1].as_str()?.to_string(), l[2].as_f64()?))
                            })
                            .collect()
                    })
                    .unwrap_or_default(),
            });
        }
    }
    (g, cams)
}

/// The moved copy of a scene camera.
#[derive(Clone, Debug)]
pub struct Orbit {
    base: CamInfo,
    eye: V3,
    right: V3,
    up: V3,
    fwd: V3,
    world_up: V3,
    dist: f64,
}

impl Orbit {
    pub fn new(c: &CamInfo, g: &Geom) -> Orbit {
        let row = |i: usize| norm([c.xf[i * 4], c.xf[i * 4 + 1], c.xf[i * 4 + 2]]);
        let (right, up, back) = (row(0), row(1), row(2));
        let fwd = mul(back, -1.0);
        let eye = [c.xf[12], c.xf[13], c.xf[14]];
        // Pivot: the point in focus, else the stage centre projected on the view axis.
        let proj = dot(add(g.center, mul(eye, -1.0)), fwd);
        let floor = (g.radius * 0.05).max(1e-3);
        let dist = if c.has_depth_of_field() {
            c.focus
        } else if proj > floor {
            proj
        } else if g.radius > 0.0 {
            g.radius
        } else {
            10.0
        };
        Orbit {
            base: c.clone(),
            eye,
            right,
            up,
            fwd,
            world_up: if g.up_z { [0.0, 0.0, 1.0] } else { [0.0, 1.0, 0.0] },
            dist,
        }
    }

    fn pivot(&self) -> V3 {
        add(self.eye, mul(self.fwd, self.dist))
    }

    /// Turns the camera about the pivot: `yaw` about the world up axis, `pitch` about the camera's right axis.
    pub fn orbit(&mut self, dx: f64, dy: f64) {
        let p = self.pivot();
        let yaw = -dx * 0.008;
        let pitch = -dy * 0.008;
        let (r, u, f) =
            (rot(self.right, self.world_up, yaw), rot(self.up, self.world_up, yaw), rot(self.fwd, self.world_up, yaw));
        let (u2, f2) = (rot(u, r, pitch), rot(f, r, pitch));
        // Stay clear of the poles.
        let (u, f) = if dot(f2, self.world_up).abs() < 0.998 { (u2, f2) } else { (u, f) };
        self.right = norm(cross(f, u));
        self.up = norm(u);
        self.fwd = norm(f);
        self.eye = add(p, mul(self.fwd, -self.dist));
    }

    /// Moves across the view by frame pixels. `frame` is the picture's size: one that is narrower than the camera
    /// shows more above and below.
    pub fn pan(&mut self, dx: f64, dy: f64, frame: (f64, f64)) {
        let (w, h) = (frame.0.max(1.0), frame.1.max(1.0));
        let v_ap = self.base.v_ap.max(self.base.h_ap * h / w);
        let s = self.dist * v_ap / (self.base.focal.max(1e-6) * h);
        self.eye = add(self.eye, add(mul(self.right, -dx * s), mul(self.up, dy * s)));
    }

    /// Moves along the view axis by a factor of the pivot distance.
    pub fn dolly(&mut self, amount: f64) {
        let p = self.pivot();
        self.dist = (self.dist * amount.exp()).clamp(1e-4, 1e9);
        self.eye = add(p, mul(self.fwd, -self.dist));
    }

    /// The camera as a USD layer for the host's `usda` slot.
    pub fn usda(&self) -> String {
        let back = mul(self.fwd, -1.0);
        let m = |v: V3, w: f64| format!("({}, {}, {}, {})", v[0], v[1], v[2], w);
        let b = &self.base;
        let lens: String = b.lens.iter().map(|(t, n, v)| format!(" {t} {n} = {v}\n")).collect();
        // The focus stays on the pivot; a camera without depth of field keeps its authored distance.
        let focus = if b.has_depth_of_field() { self.dist } else { b.focus };
        format!(
            "#usda 1.0\ndef Camera \"{}\"\n{{\n token projection = \"{}\"\n float focalLength = {}\n float horizontalAperture = {}\n float verticalAperture = {}\n float2 clippingRange = ({:?}, {:?})\n float focusDistance = {}\n{lens} matrix4d xformOp:transform = ({}, {}, {}, {})\n uniform token[] xformOpOrder = [\"xformOp:transform\"]\n}}\n",
            PRIM.trim_start_matches('/'),
            b.projection,
            b.focal,
            b.h_ap,
            b.v_ap,
            b.clip[0],
            b.clip[1],
            focus,
            m(self.right, 0.0),
            m(self.up, 0.0),
            m(back, 0.0),
            m(self.eye, 1.0)
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn moved(focus: f64) -> String {
        let line = format!(
            r#"{{"cam": "/cam", "xf": [1,0,0,0,0,1,0,0,0,0,1,0,0,0,5,1], "f": 35.0, "h": 36.0, "v": 24.0, "clip": [0.1, 100.0], "focus": {focus}, "proj": "perspective", "lens": [["float", "fStop", 2.8], ["float", "horizontalApertureOffset", 1.5], ["float", "exposure:iso", 200.0], ["double", "shutter:close", 0.5]]}}"#
        );
        let (g, cams) = parse(&line);
        let mut o = Orbit::new(&cams[0], &g);
        o.orbit(10.0, 0.0);
        o.usda()
    }

    #[test]
    fn a_pan_follows_the_pointer_in_a_frame_narrower_than_the_camera() {
        let line = r#"{"cam": "/cam", "xf": [1,0,0,0,0,1,0,0,0,0,1,0,0,0,5,1], "f": 35.0, "h": 36.0, "v": 24.0, "clip": [0.1, 100.0], "focus": 0.0, "proj": "perspective", "lens": []}"#;
        let (g, cams) = parse(line);
        let pan = |frame| {
            let mut o = Orbit::new(&cams[0], &g);
            let before = o.eye;
            o.pan(0.0, 10.0, frame);
            o.eye[1] - before[1]
        };
        // A square frame shows the camera's width, so 36 and not 24 mm of film from top to bottom.
        let (own, square) = (pan((900.0, 600.0)), pan((600.0, 600.0)));
        assert!((square / own - 1.5).abs() < 1e-9, "{own} {square}");
        assert_eq!(pan((1600.0, 600.0)), own);
    }

    #[test]
    fn a_moved_camera_keeps_the_lens_and_the_exposure() {
        let t = moved(4.0);
        for l in [
            "focalLength = 35",
            "focusDistance = 4",
            "fStop = 2.8",
            "horizontalApertureOffset = 1.5",
            "exposure:iso = 200",
        ] {
            assert!(t.contains(&format!("\n float {l}\n")), "{l} is missing in {t}");
        }
        assert!(t.contains("\n double shutter:close = 0.5\n"), "{t}");
    }

    #[test]
    fn a_moved_camera_gets_no_depth_of_field_of_its_own() {
        assert!(moved(0.0).contains("\n float focusDistance = 0\n"));
    }

    #[test]
    fn a_moved_camera_has_a_projection_that_usd_knows() {
        for (token, written) in [
            ("perspective", "perspective"),
            ("orthographic", "orthographic"),
            ("fisheye", "perspective"),
            ("Orthographic", "perspective"),
            ("", "perspective"),
            ("ortho\"graphic", "perspective"),
            ("orthographic\n", "perspective"),
            ("a\"\n float focalLength = 1\n token b = \"", "perspective"),
        ] {
            let cam = serde_json::json!({ "cam": "/cam", "xf": [1,0,0,0,0,1,0,0,0,0,1,0,0,0,5,1], "proj": token });
            let (g, cams) = parse(&cam.to_string());
            let t = Orbit::new(&cams[0], &g).usda();
            assert!(t.contains(&format!("\n{{\n token projection = \"{written}\"\n float focalLength = 50\n")), "{t}");
        }
    }

    /// The camera of the CornellBox sample: 800 units in front of a room of 555, with a focus distance of 10.
    fn cornell_box(f_stop: f64) -> Orbit {
        let geom = r#"{"geom": {"up": "Y", "c": [277.5, 277.5, 277.5], "r": 480.6}}"#;
        let cam = format!(
            r#"{{"cam": "/World/Camera", "xf": [-1,0,0,0,0,1,0,0,0,0,-1,0,278,278,-800,1], "f": 50.0, "h": 36.4, "v": 36.4, "clip": [0.001, 1e30], "focus": 10.0, "proj": "perspective", "lens": [["float", "fStop", {f_stop}]]}}"#
        );
        let (g, cams) = parse(&format!("{geom}\n{cam}"));
        Orbit::new(&cams[0], &g)
    }

    #[test]
    fn a_camera_without_depth_of_field_turns_about_the_stage() {
        let mut o = cornell_box(0.0);
        assert_eq!(o.pivot(), [278.0, 278.0, 277.5]);
        // A quarter turn: the camera stands beside the room.
        o.orbit(std::f64::consts::FRAC_PI_2 / 0.008, 0.0);
        let off = add(o.eye, mul([278.0 + 1077.5, 278.0, 277.5], -1.0));
        assert!(dot(off, off) < 1e-6, "{:?}", o.eye);
        assert!(o.usda().contains("\n float focusDistance = 10\n"));
        assert!(o.usda().contains("\n float2 clippingRange = (0.001, 1e30)\n"), "{}", o.usda());
    }

    #[test]
    fn a_camera_with_depth_of_field_turns_about_the_point_in_focus() {
        let mut o = cornell_box(2.8);
        assert_eq!(o.pivot(), [278.0, 278.0, -790.0]);
        o.dolly(1.0);
        assert!((o.dist - 10.0 * 1f64.exp()).abs() < 1e-9);
        assert!(o.usda().contains(&format!("\n float focusDistance = {}\n", o.dist)));
    }
}
