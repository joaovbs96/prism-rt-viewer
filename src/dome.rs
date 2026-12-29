//! The scene's dome light: what the stage authors, what the dialog edits, and the override layer
//! that carries the edits to the host (`usda`, slot `dome`). Reading goes through the same stage
//! helper that lists the cameras: the host's `query` reports no lights.

use serde_json::Value;
use std::path::Path;

pub const SLOT: &str = "dome";
/// The prim a dome light is created at when the stage has none.
pub const NEW_PRIM: &str = "/ViewerDomeLight";
/// The rotate op added to a dome that has no rotate op about the up axis of its own.
const OWN_OP: &str = "xformOp:rotateXYZ:viewerDome";

/// Appended to the stage helper (`orbit::INFO_PY`): the first dome light, its inputs and its rotate ops. For a stage
/// without any light, OpenUSD's default dome picture instead: the PrismRT command line lights such a stage with it.
pub const DOME_PY: &str = r#"
import functools
from pxr import Plug, Sdf, UsdLux, UsdShade
def shown(g):
    return g.ComputeVisibility(T) != "invisible" and g.ComputePurpose() in ("default", "render")
# The inputs whose product is a shader's emission, and whether each is on when it has no value.
EMISSION = {
    "UsdPreviewSurface": {"emissiveColor": False},
    "ND_UsdPreviewSurface_surfaceshader": {"emissiveColor": False},
    "ND_open_pbr_surface_surfaceshader": {"emission_luminance": False, "emission_color": True},
    "ND_standard_surface_surfaceshader": {"emission": False, "emission_color": True},
    "ND_gltf_pbr_surfaceshader": {"emissive": False, "emissive_strength": True},
    "ND_surface_unlit": {"emission": True, "emission_color": True},
    "ND_uniform_edf": {"color": True},
}
@functools.cache
def emits(material):
    def on(node, name, unset):
        i = node.GetInput(name)
        a = i.GetValueProducingAttributes() if i else []
        if a and UsdShade.Output.IsOutput(a[0]):
            return True  # the value of a texture or a node: taken as on
        v = a[0].Get(T) if a else None
        return unset if v is None else any(x > 0 for x in (v if hasattr(v, "__len__") else [v]))
    todo, seen = [UsdShade.Material(s.GetPrimAtPath(material)).ComputeSurfaceSource("mtlx")[0]], set()
    while todo:
        n = todo.pop()
        if not n or n.GetPath() in seen:
            continue
        seen.add(n.GetPath())
        inputs = next((e for k, e in EMISSION.items() if (n.GetShaderId() or "").startswith(k)), None)
        if inputs and all(on(n, k, unset) for k, unset in inputs.items()):
            return True
        # The parts of a mixed or layered shader are connected as tokens.
        for i in n.GetInputs():
            if i.GetTypeName() == Sdf.ValueTypeNames.Token:
                todo += [UsdShade.Shader(a.GetPrim()) for a in i.GetValueProducingAttributes() if UsdShade.Output.IsOutput(a)]
    return False
def emissive_geometry():
    prims = list(s.Traverse()) + [p for r in s.GetPrototypes() for p in Usd.PrimRange(r)]
    if not any(p.IsA(UsdShade.Material) and emits(p.GetPath()) for p in prims):
        return False
    for p in Usd.PrimRange.Stage(s, Usd.TraverseInstanceProxies()):
        if p.IsA(UsdGeom.Gprim) or p.IsA(UsdGeom.Subset):
            m = UsdShade.MaterialBindingAPI(p).ComputeBoundMaterial("full")[0]
            if m and emits(m.GetPath()) and shown(UsdGeom.Imageable(p) or UsdGeom.Imageable(p.GetParent())):
                return True
    return False
try:
    lights = [p for p in s.Traverse() if p.HasAPI(UsdLux.LightAPI) and UsdGeom.Imageable(p).ComputeVisibility(T) != "invisible"]
    doms = [p for p in lights if p.IsA(UsdLux.DomeLight)]
    if doms:
        p = doms[0]
        d = UsdLux.DomeLight(p)
        def gv(a, dflt):
            v = a.Get(T)
            return dflt if v is None else v
        f = d.GetTextureFileAttr().Get(T)
        file = "" if f is None else (f.resolvedPath or f.path)
        xf = UsdGeom.Xformable(p)
        ops = []
        for o in xf.GetOrderedXformOps():
            v = o.Get(T)
            try:
                v = [float(x) for x in v]
            except (TypeError, ValueError):  # one angle, or a matrix, whose rows are no numbers
                v = [float(v)] if isinstance(v, (int, float)) else None
            ops.append({"name": o.GetOpName(), "tn": str(o.GetAttr().GetTypeName()), "v": v})
        print(json.dumps({"dome": {"path": str(p.GetPath()), "intensity": float(gv(d.GetIntensityAttr(), 1.0)),
            "exposure": float(gv(d.GetExposureAttr(), 0.0)), "file": file, "ops": ops, "reset": bool(xf.GetResetXformStack()), "impl": p.GetAttribute("info:implementationSource").HasAuthoredValue()}}))
    elif not any(p.IsA(t) for p in lights for t in (UsdLux.DomeLight_1, UsdLux.SphereLight, UsdLux.RectLight, UsdLux.DiskLight, UsdLux.CylinderLight,
                 UsdLux.DistantLight)) and not emissive_geometry():
        hdx = Plug.Registry().GetPluginWithName("hdx")
        print(json.dumps({"sky": hdx.FindPluginResource("textures/StinsonBeach.hdr", True) if hdx else ""}))
except Exception as e:
    print("dome helper failed: " + str(e), file=sys.stderr)
"#;

/// The rotate op whose value the rotation slider edits.
#[derive(Clone, Debug, PartialEq)]
pub struct RotOp {
    pub name: String,
    pub type_name: String,
    /// X, Y, Z for a three-axis op; the single angle sits at the up axis for a one-axis op.
    pub vals: [f64; 3],
    pub three: bool,
}

/// A dome light as the stage authors it.
#[derive(Clone, Debug, PartialEq)]
pub struct DomeInfo {
    pub path: String,
    pub intensity: f32,
    pub exposure: f32,
    pub file: String,
    /// `xformOpOrder` as authored (with `!invert!` prefixes), and whether it resets the stack.
    pub order: Vec<String>,
    pub reset: bool,
    /// The scene authors `info:implementationSource` on the dome.
    pub has_impl: bool,
    pub rot: Option<RotOp>,
}

/// The edit state of the dialog.
#[derive(Clone, Debug, PartialEq)]
pub struct DomeEdit {
    /// The dome the stage already has, or None while the dialog has none to edit.
    pub base: Option<DomeInfo>,
    /// A dome created by the dialog (no dome in the stage).
    pub created: bool,
    pub intensity: f32,
    pub exposure: f32,
    /// Degrees about the stage's up axis.
    pub rotation: f32,
    pub file: String,
    pub up_z: bool,
    /// The values differ from the stage's: an override layer is applied.
    pub edited: bool,
    /// The picture of the dome the viewer gives a stage without any light.
    pub sky: Option<String>,
}

pub const RANGE_INTENSITY: (f32, f32) = (0.0, 10.0);
pub const RANGE_EXPOSURE: (f32, f32) = (-6.0, 6.0);
pub const RANGE_ROTATION: (f32, f32) = (-180.0, 180.0);

fn axis_index(up_z: bool) -> usize {
    if up_z { 2 } else { 1 }
}

/// The rotate op to edit: a three-axis op, else a single-axis one about the up axis.
fn pick_rot(ops: &[(String, String, Option<Vec<f64>>)], up_z: bool) -> Option<RotOp> {
    let kind = |name: &str| name.strip_prefix("xformOp:rotate").map(|r| r.split(':').next().unwrap_or("").to_string());
    let axis = if up_z { "Z" } else { "Y" };
    let mut single = None;
    for (name, tn, v) in ops {
        let (Some(k), Some(v)) = (kind(name), v) else { continue };
        if k.len() == 3 && v.len() == 3 {
            return Some(RotOp { name: name.clone(), type_name: tn.clone(), vals: [v[0], v[1], v[2]], three: true });
        }
        if k == axis && v.len() == 1 && single.is_none() {
            let mut vals = [0.0; 3];
            vals[axis_index(up_z)] = v[0];
            single = Some(RotOp { name: name.clone(), type_name: tn.clone(), vals, three: false });
        }
    }
    single
}

/// Parses the `dome` line of the stage helper's output.
pub fn parse(out: &str, up_z: bool) -> Option<DomeInfo> {
    for l in out.lines().map(str::trim).filter(|l| l.starts_with('{')) {
        let Ok(v) = serde_json::from_str::<Value>(l) else { continue };
        let Some(d) = v.get("dome") else { continue };
        let ops: Vec<(String, String, Option<Vec<f64>>)> = d["ops"]
            .as_array()
            .map(|a| {
                a.iter()
                    .map(|o| {
                        (
                            o["name"].as_str().unwrap_or("").to_string(),
                            o["tn"].as_str().unwrap_or("").to_string(),
                            o["v"].as_array().map(|x| x.iter().map(|n| n.as_f64().unwrap_or(0.0)).collect()),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();
        return Some(DomeInfo {
            path: d["path"].as_str()?.to_string(),
            intensity: d["intensity"].as_f64().unwrap_or(1.0) as f32,
            exposure: d["exposure"].as_f64().unwrap_or(0.0) as f32,
            file: d["file"].as_str().unwrap_or("").to_string(),
            order: ops.iter().map(|o| o.0.clone()).collect(),
            reset: d["reset"].as_bool().unwrap_or(false),
            has_impl: d["impl"].as_bool().unwrap_or(false),
            rot: pick_rot(&ops, up_z),
        });
    }
    None
}

/// OpenUSD's default dome picture, which the stage helper names only for a stage without any light.
pub fn parse_sky(out: &str) -> Option<String> {
    let lines = out.lines().map(str::trim).filter(|l| l.starts_with('{'));
    lines
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .find_map(|v| v["sky"].as_str().filter(|f| !f.is_empty()).map(String::from))
}

impl DomeEdit {
    /// The dialog's starting values: the stage's dome, or the defaults of one it would create.
    pub fn new(base: Option<DomeInfo>, up_z: bool) -> Self {
        let mut e = DomeEdit {
            base: None,
            created: false,
            intensity: 1.0,
            exposure: 0.0,
            rotation: 0.0,
            file: String::new(),
            up_z,
            edited: false,
            sky: None,
        };
        e.load(base);
        e
    }

    fn load(&mut self, base: Option<DomeInfo>) {
        if let Some(b) = &base {
            self.intensity = b.intensity;
            self.exposure = b.exposure;
            self.file = b.file.clone();
            self.rotation = b.rot.as_ref().map(|r| wrap_deg(r.vals[axis_index(self.up_z)] as f32)).unwrap_or(0.0);
        } else {
            self.intensity = 1.0;
            self.exposure = 0.0;
            self.file.clear();
            self.rotation = 0.0;
        }
        self.base = base;
        self.created = false;
        self.edited = false;
    }

    /// The dialog's values for a new host on the same file (a device switch): the edits stay while
    /// the stage still authors the same dome, otherwise the dialog starts from the stage again.
    pub fn carry_over(self, base: Option<DomeInfo>, sky: Option<String>, up_z: bool) -> Self {
        if self.edited && self.base == base && self.up_z == up_z { self } else { initial(base, sky, up_z) }
    }

    /// Back to how the file opened: the stage's dome, or the default one of a stage without any light.
    pub fn reset(&mut self) {
        *self = initial(self.base.take(), self.sky.take(), self.up_z);
    }

    /// Whether there is anything for `reset` to undo.
    pub fn changed(&self) -> bool {
        *self != initial(self.base.clone(), self.sky.clone(), self.up_z)
    }

    /// Whether there is a dome light to show sliders for.
    pub fn present(&self) -> bool {
        self.base.is_some() || self.created
    }

    /// The override layer for the current values.
    pub fn usda(&self) -> String {
        let mut body =
            format!("float inputs:intensity = {}\nfloat inputs:exposure = {}\n", self.intensity, self.exposure);
        if !self.file.is_empty() {
            body.push_str(&format!("asset inputs:texture:file = {}\n", crate::hydra::asset_path(&self.file)));
            if self.base.is_none() {
                body.push_str("token inputs:texture:format = \"latlong\"\n");
            }
        }
        if self.base.as_ref().is_none_or(|b| !b.has_impl) {
            body.push_str("uniform token info:implementationSource = \"id\"\n");
        }
        let rot = self.rotation as f64;
        match self.base.as_ref().and_then(|b| b.rot.as_ref()) {
            // The scene's own rotate op keeps its place in the op order: only its value changes.
            Some(r) => {
                let mut v = r.vals;
                v[axis_index(self.up_z)] = rot;
                if r.three {
                    body.push_str(&format!("{} {} = ({}, {}, {})\n", r.type_name, r.name, v[0], v[1], v[2]));
                } else {
                    body.push_str(&format!("{} {} = {rot}\n", r.type_name, r.name));
                }
            }
            // Otherwise the dome gets a rotate op of its own, last in the order (innermost, about the dome's own axes).
            None => {
                let mut v = [0.0; 3];
                v[axis_index(self.up_z)] = rot;
                body.push_str(&format!("float3 {OWN_OP} = ({}, {}, {})\n", v[0], v[1], v[2]));
                let mut order: Vec<String> = self.base.as_ref().map(|b| b.order.clone()).unwrap_or_default();
                if self.base.as_ref().is_some_and(|b| b.reset) {
                    order.insert(0, "!resetXformStack!".to_string());
                }
                order.push(OWN_OP.to_string());
                let list = order.iter().map(|n| format!("\"{n}\"")).collect::<Vec<_>>().join(", ");
                body.push_str(&format!("uniform token[] xformOpOrder = [{list}]\n"));
            }
        }
        match &self.base {
            Some(b) => {
                let segs: Vec<&str> = b.path.trim_matches('/').split('/').collect();
                let mut t = String::from("#usda 1.0\n");
                for (i, s) in segs.iter().enumerate() {
                    t.push_str(&format!("{}over \"{s}\"\n{}{{\n", "  ".repeat(i), "  ".repeat(i)));
                }
                t.push_str(&body);
                for i in (0..segs.len()).rev() {
                    t.push_str(&format!("{}}}\n", "  ".repeat(i)));
                }
                t
            }
            None => format!("#usda 1.0\ndef DomeLight \"{}\"\n{{\n{body}}}\n", &NEW_PRIM[1..]),
        }
    }
}

fn wrap_deg(d: f32) -> f32 {
    let m = (d + 180.0).rem_euclid(360.0) - 180.0;
    if m.is_finite() { m } else { 0.0 }
}

/// The file name of a texture path, for the dialog.
pub fn file_name(p: &str) -> String {
    Path::new(p).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

pub const TEXTURE_EXT: &[&str] = &["exr", "hdr", "png", "jpg", "jpeg", "tif", "tiff", "tx"];

/// The dome the dialog starts with for a freshly opened stage: the stage's own, or, for a stage without any light,
/// a created one with OpenUSD's picture (`sky`) that is applied at once.
pub fn initial(base: Option<DomeInfo>, sky: Option<String>, up_z: bool) -> DomeEdit {
    let mut e = DomeEdit::new(base, up_z);
    if let Some(file) = sky {
        e.sky = Some(file.clone());
        e.file = file;
        e.created = true;
        e.edited = true;
    }
    e
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stage_dome() -> DomeInfo {
        DomeInfo {
            path: "/World/Dome".into(),
            intensity: 1.0,
            exposure: 0.0,
            file: "sky.exr".into(),
            order: Vec::new(),
            reset: false,
            has_impl: false,
            rot: None,
        }
    }

    #[test]
    fn an_edit_of_one_value_keeps_the_others_exactly() {
        let ops = vec![("xformOp:rotateXYZ".into(), "double3".into(), Some(vec![0.000012, 20.0, 33.123456789]))];
        let base = DomeInfo { intensity: 0.00002, rot: pick_rot(&ops, false), ..stage_dome() };
        let mut d = DomeEdit::new(Some(base), false);
        d.rotation = 0.5;
        let layer = d.usda();
        assert!(layer.contains("float inputs:intensity = 0.00002\n"), "{layer}");
        assert!(layer.contains("double3 xformOp:rotateXYZ = (0.000012, 0.5, 33.123456789)\n"), "{layer}");
    }

    #[test]
    fn device_switch_keeps_a_created_dome() {
        let mut d = DomeEdit::new(None, false);
        d.created = true;
        d.file = "studio.hdr".into();
        d.edited = true;
        let layer = d.usda();
        let kept = d.carry_over(None, None, false);
        assert!(kept.edited && kept.created && kept.present());
        assert_eq!(kept.usda(), layer);
    }

    #[test]
    fn a_picture_with_an_at_sign_in_its_path_is_kept() {
        let mut d = DomeEdit::new(None, false);
        d.created = true;
        d.file = "skies\\@4k\\noon.hdr".into();
        assert!(d.usda().contains("asset inputs:texture:file = @@@skies/@4k/noon.hdr@@@\n"));
    }

    #[test]
    fn device_switch_keeps_edits_of_the_stage_dome() {
        let mut d = DomeEdit::new(Some(stage_dome()), true);
        d.intensity = 3.0;
        d.file = "studio.hdr".into();
        d.edited = true;
        let kept = d.carry_over(Some(stage_dome()), None, true);
        assert!(kept.edited);
        assert_eq!(kept.intensity, 3.0);
        assert_eq!(kept.file, "studio.hdr");
    }

    #[test]
    fn a_changed_stage_dome_starts_the_dialog_again() {
        let mut d = DomeEdit::new(Some(stage_dome()), true);
        d.intensity = 3.0;
        d.edited = true;
        let mut other = stage_dome();
        other.path = "/Env/Dome".into();
        let fresh = d.carry_over(Some(other.clone()), None, true);
        assert!(!fresh.edited);
        assert_eq!(fresh, DomeEdit::new(Some(other), true));
    }

    #[test]
    fn an_unedited_dialog_follows_the_stage() {
        let d = DomeEdit::new(None, false);
        assert_eq!(d.carry_over(Some(stage_dome()), None, false), DomeEdit::new(Some(stage_dome()), false));
    }

    #[test]
    fn a_stage_without_any_light_gets_the_default_dome() {
        let e = initial(None, parse_sky(r#"{"sky": "/usd/StinsonBeach.hdr"}"#), false);
        assert!(e.created && e.edited && e.present());
        let t = e.usda();
        assert!(t.contains("def DomeLight \"ViewerDomeLight\""));
        assert!(t.contains("float inputs:intensity = 1\nfloat inputs:exposure = 0\n"));
        assert!(t.contains("asset inputs:texture:file = @/usd/StinsonBeach.hdr@\n"));
    }

    #[test]
    fn a_lit_stage_gets_no_dome() {
        // A stage with other lights, a helper that failed, an OpenUSD without the picture.
        for out in [r#"{"geom": {"up": "Y"}}"#, "", r#"{"sky": ""}"#] {
            let e = initial(None, parse_sky(out), false);
            assert!(!e.present() && !e.edited, "{out}");
        }
    }

    #[test]
    fn reset_on_a_stage_without_lights_brings_the_default_dome_back() {
        let opened = initial(None, Some("sky.hdr".into()), false);
        let mut e = opened.clone();
        assert!(!e.changed());
        (e.intensity, e.rotation, e.file) = (3.0, 40.0, "studio.hdr".into());
        assert!(e.changed());
        e.reset();
        assert!(e == opened && e.present() && e.usda().contains("@sky.hdr@"));
        // A dome added to a lit stage without one goes away again.
        let mut e = initial(None, None, false);
        (e.created, e.edited) = (true, true);
        e.reset();
        assert!(!e.present() && !e.edited);
    }

    #[test]
    fn reset_on_a_stage_with_a_dome_brings_the_file_s_dome_back() {
        let mut e = initial(Some(stage_dome()), None, false);
        assert!(!e.changed());
        (e.intensity, e.file, e.edited) = (3.0, "studio.hdr".into(), true);
        assert!(e.changed());
        e.reset();
        assert!(!e.edited && !e.changed() && e.file == "sky.exr" && e.intensity == 1.0);
    }

    #[test]
    fn stage_dome_is_left_alone() {
        let e = initial(Some(stage_dome()), None, false);
        assert!(!e.created && !e.edited);
        assert_eq!(e.base.as_ref().unwrap().path, "/World/Dome");
        assert_eq!(e.intensity, 1.0);
    }

    #[test]
    fn parse_finds_a_dome_in_helper_output() {
        let out = r#"{"dome": {"path": "/a", "intensity": 1.0, "exposure": 0.0, "file": "", "ops": [], "reset": false, "impl": false}}"#;
        assert!(parse(out, false).is_some());
        assert!(parse("{\"cams\": []}", false).is_none());
    }

    /// Reads, edits and composes a stage with the real helper (`PRISM_PKG_DIR`: a PrismRT package), or skips itself.
    #[test]
    fn an_edit_keeps_the_matrix_of_the_scene_dome() {
        const STAGE: &str = r##"#usda 1.0
(
    endTimeCode = 2
    startTimeCode = 1
    upAxis = "Y"
)
def Xform "lights"
{
    double3 xformOp:rotateXYZ = (10, 20, 0)
    uniform token[] xformOpOrder = ["xformOp:rotateXYZ"]
    def DomeLight "studio"
    {
        float inputs:intensity = 1
        matrix4d xformOp:transform.timeSamples = {
            1: ( (0, 0, -1, 0), (0, 1, 0, 0), (1, 0, 0, 0), (0, 0, 0, 1) ),
            2: ( (1, 0, 0, 0), (0, 1, 0, 0), (0, 0, 1, 0), (0, 0, 0, 1) ),
        }
        matrix4d xformOp:transform:offset = ( (0.6, 0, -0.8, 0), (0, 1, 0, 0), (0.8, 0, 0.6, 0), (0, 0, 0, 1) )
        uniform token[] xformOpOrder = ["xformOp:transform", "xformOp:transform:offset"]
    }
}
"##;
        const COMPOSE: &str = r#"import json, sys
from pxr import Gf, Usd, UsdGeom, UsdLux
s = Usd.Stage.Open(sys.argv[1])
def domes():
    return [p for p in s.Traverse() if p.IsA(UsdLux.DomeLight)]
def world():
    return UsdGeom.Xformable(domes()[0]).ComputeLocalToWorldTransform(1)
before = world()
s.GetSessionLayer().subLayerPaths.insert(0, sys.argv[2])
turn = Gf.Matrix4d().SetRotate(Gf.Rotation(Gf.Vec3d(0, 1, 0), 30))
print(json.dumps({"domes": [str(p.GetPath()) for p in domes()], "intensity": UsdLux.DomeLight(domes()[0]).GetIntensityAttr().Get(1),
    "turned": Gf.IsClose(world(), turn * before, 1e-4)}))
"#;
        let Some(dir) = std::env::var_os("PRISM_PKG_DIR").map(std::path::PathBuf::from) else {
            eprintln!("PRISM_PKG_DIR not set: skipped");
            return;
        };
        let pkg = crate::scene::Pkg { env: Some(crate::package::prism_env_cached(&dir, true).unwrap()), dir };
        let work = std::env::temp_dir().join(format!("prismrt-viewer-dome-{}", std::process::id()));
        std::fs::create_dir_all(&work).unwrap();
        let (stage, layer) = (work.join("stage.usda"), work.join("dome.usda"));
        std::fs::write(&stage, STAGE).unwrap();

        let read = crate::scene::prepare(&pkg, &stage).unwrap();
        let mut e = initial(read.dome, read.sky, read.geom.up_z);
        assert_eq!(e.base.as_ref().map(|b| b.path.as_str()), Some("/lights/studio"));
        assert!(!e.created && !e.edited);
        e.intensity = 2.0;
        e.rotation = 30.0;
        std::fs::write(&layer, e.usda()).unwrap();
        let env = pkg.env.clone().unwrap();
        let out = crate::helper::command(&pkg.python())
            .env_clear()
            .envs(env)
            .args(["-P", "-c", COMPOSE])
            .arg(&stage)
            .arg(&layer)
            .output()
            .unwrap();
        let v: Value =
            serde_json::from_slice(&out.stdout).unwrap_or_else(|_| panic!("{}", String::from_utf8_lossy(&out.stderr)));
        assert_eq!(v, serde_json::json!({ "domes": ["/lights/studio"], "intensity": 2.0, "turned": true }));
        std::fs::remove_dir_all(&work).unwrap();
    }
}
