//! What a file the user opens turns into: the stage the host loads, the cameras and materials the UI lists.

use crate::dome::DomeInfo;
use crate::helper;
use crate::orbit::{CamInfo, Geom};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    /// A scene the host opens directly: USD, pbrt, Mitsuba, and glTF and OBJ with a plugin for them.
    Scene,
    /// A MaterialX document, shown on the shaderball.
    Mtlx,
    /// A Wavefront material library, converted to MaterialX first.
    Mtl,
}

pub const SCENE_EXT: &[&str] = &["usd", "usda", "usdc", "usdz", "gltf", "glb", "obj", "pbrt", "xml"];

/// The scene formats that the viewer offers only when PrismRT has an OpenUSD plugin for them.
const PLUGIN_EXT: &[&str] = &["gltf", "glb", "obj"];

/// The extensions of the scenes to offer. Any other scene of `SCENE_EXT` still opens if OpenUSD can read it.
pub fn offered() -> &'static [&'static str] {
    static L: OnceLock<Vec<&str>> = OnceLock::new();
    L.get_or_init(|| offered_by(&crate::opts().pkg.as_deref().map(plugin_infos).unwrap_or_default()))
}

fn offered_by(infos: &[String]) -> Vec<&'static str> {
    let named = |e: &str| infos.iter().any(|i| i.contains(&format!("\"{e}\"")));
    SCENE_EXT.iter().copied().filter(|e| !PLUGIN_EXT.contains(e) || named(e)).collect()
}

/// The descriptions of the OpenUSD plugins in a package's plugin folder, or on the plugin path of a build tree.
fn plugin_infos(prism: &Path) -> Vec<String> {
    let folders: Vec<PathBuf> = if crate::package::is_build(prism) {
        std::env::var_os("PXR_PLUGINPATH_NAME").map(|v| std::env::split_paths(&v).collect()).unwrap_or_default()
    } else {
        let plugins = std::fs::read_dir(prism.join("usd").join("plugin").join("usd"));
        plugins.into_iter().flatten().flatten().map(|e| e.path().join("resources")).collect()
    };
    folders.iter().filter_map(|d| std::fs::read_to_string(d.join("plugInfo.json")).ok()).collect()
}

/// The names of the offered formats before the last one, Mitsuba: "USD, pbrt".
pub fn format_names(offered: &[&str]) -> String {
    let names = [("usd", "USD"), ("gltf", "glTF"), ("obj", "OBJ"), ("pbrt", "pbrt")];
    names.iter().filter(|(e, _)| offered.contains(e)).map(|(_, n)| *n).collect::<Vec<_>>().join(", ")
}

pub fn kind_of(p: &Path) -> Option<Kind> {
    let e = p.extension()?.to_string_lossy().to_lowercase();
    match e.as_str() {
        "mtlx" => Some(Kind::Mtlx),
        "mtl" => Some(Kind::Mtl),
        e if SCENE_EXT.contains(&e) => Some(Kind::Scene),
        _ => None,
    }
}

/// Everything the host launch and the drop-downs need, computed off the UI thread.
#[derive(Clone, Debug)]
pub struct Loaded {
    pub path: PathBuf,
    pub kind: Kind,
    /// The stage the host opens.
    pub stage: PathBuf,
    /// The MaterialX document whose materials the shaderball shows; a scene has none.
    pub mtlx: Option<PathBuf>,
    pub cameras: Vec<String>,
    /// The cameras' poses and lenses, and the stage's up axis and extent, for orbiting a scene camera.
    pub cam_info: Vec<CamInfo>,
    pub geom: Geom,
    pub materials: Vec<String>,
    /// The first dome light the stage authors.
    pub dome: Option<DomeInfo>,
    /// The picture of the default dome, for a stage without any light.
    pub sky: Option<String>,
    /// The `prism:*` settings of the file's default RenderSettings prim.
    pub settings: Vec<(String, Value)>,
    /// The `resolution` of the same prim.
    pub resolution: Option<(u32, u32)>,
    /// Files the stage's plugin left out.
    pub skipped: usize,
    /// The helper that reads a scene's cameras and settings did not start: the file opens without them.
    pub unread: bool,
}

/// Where PrismRT lives: a package folder or a build tree.
pub struct Pkg {
    pub dir: PathBuf,
    pub env: Option<Vec<(String, String)>>,
}

impl Pkg {
    fn build(&self) -> bool {
        crate::package::is_build(&self.dir)
    }
    /// The folder with the PrismRT command line: `bin` in a package, the configuration folder in a build tree.
    fn bin(&self) -> PathBuf {
        if self.build() {
            crate::package::build_config_dir(&self.dir).unwrap_or_else(|| self.dir.join("RelWithDebInfo"))
        } else {
            self.dir.join("bin")
        }
    }
    /// The Python interpreter. The one of a build tree is in the folder that `PRISM_PYTHON_ROOT` names.
    pub fn python(&self) -> PathBuf {
        let named = self.env.iter().flatten().find(|(k, _)| k == "PRISM_PYTHON_ROOT").filter(|_| self.build());
        let folder = named.map_or_else(
            || self.dir.join(if cfg!(windows) { "python" } else { "python/bin" }),
            |(_, v)| PathBuf::from(v),
        );
        // A Windows package has a Python of its own for OpenUSD: its code page is UTF-8, so a path can have any letter.
        first_of(&folder, if cfg!(windows) { &["prism_python.exe", "python.exe"] } else { &["python3"] })
    }
    pub fn cli(&self) -> PathBuf {
        self.bin().join(format!("PrismRT{}", std::env::consts::EXE_SUFFIX))
    }
    /// What `PrismRT --version` prints. It opens no device; the call returns when the program has ended by itself.
    pub fn version_text(&self) -> Option<String> {
        let out = self.command(&self.cli()).arg("--version").output().ok()?;
        Some(String::from_utf8_lossy(&out.stdout).into_owned())
    }
    /// Beside the command line, except in a package off Windows, which keeps them with its libraries.
    fn resources(&self) -> PathBuf {
        if !cfg!(windows) && !self.build() {
            return self.dir.join("lib").join("resources");
        }
        self.bin().join("resources")
    }
    pub fn preview_stage(&self) -> PathBuf {
        self.resources().join("material_preview.usda")
    }
    fn command(&self, exe: &Path) -> Command {
        let mut c = helper::command(exe);
        if let Some(env) = &self.env {
            c.env_clear().envs(env.iter().map(|(k, v)| (k, v)));
        }
        c
    }
}

/// The first of the `names` that `folder` has, else the last one.
fn first_of(folder: &Path, names: &[&str]) -> PathBuf {
    let found = names.iter().find(|n| folder.join(n).is_file());
    folder.join(found.or(names.last()).copied().unwrap_or_default())
}

/// What one run of the helper reads from a stage: the fields of the same names in `Loaded`.
#[derive(Default)]
struct StageInfo {
    cam_info: Vec<CamInfo>,
    geom: Geom,
    dome: Option<DomeInfo>,
    sky: Option<String>,
    settings: Vec<(String, Value)>,
    resolution: Option<(u32, u32)>,
    skipped: usize,
    unread: bool,
    /// All that the helper printed, for `shown_materials`.
    printed: String,
}

/// `-P`: Python does not look for modules in the working folder. `-B`: it writes no byte code into the package, which
/// would break the signature of an app. Its messages come as UTF-8.
const PYTHON_ARGS: [&str; 5] = ["-P", "-B", "-X", "utf8", "-c"];

/// `mtlx`: the document that the stage is to show, which the helper looks at too.
fn read_stage(pkg: &Pkg, stage: &Path, mtlx: Option<&Path>) -> Result<StageInfo, String> {
    let script = format!("{}{}{MTLX_PY}", crate::orbit::INFO_PY, crate::dome::DOME_PY);
    let mut cmd = pkg.command(&pkg.python());
    let out = helper::output(
        cmd.args(PYTHON_ARGS).arg(script).arg(stage).args(mtlx),
        "Reading the scene's cameras",
        helper::STAGE_LIMIT,
    );
    match out {
        Ok(o) => {
            let text = String::from_utf8_lossy(&o.stdout);
            let err = String::from_utf8_lossy(&o.stderr);
            let warned = warnings(&err);
            warned.iter().take(20).for_each(|w| crate::logbuf::log(&format!("warning: {w}")));
            // The stage comes first: a helper that fails after it has still opened the file.
            if !o.status.success() && !text.contains("{\"geom\"") {
                let why = last_line(&err).unwrap_or_else(|| o.status.to_string());
                return Err(format!(
                    "{} cannot be opened: {}",
                    split_path(stage).1,
                    explain(&warned, reason(stage, why))
                ));
            }
            let (geom, cam_info) = crate::orbit::parse(&text);
            let dome = crate::dome::parse(&text, geom.up_z);
            let (settings, notes) = crate::settings::file_settings(&text);
            notes.iter().for_each(|n| crate::logbuf::log(n));
            let (sky, resolution) = (crate::dome::parse_sky(&text), crate::picture::file_resolution(&text));
            Ok(StageInfo {
                cam_info,
                geom,
                dome,
                sky,
                settings,
                resolution,
                skipped: skipped(&warned),
                unread: false,
                printed: text.into_owned(),
            })
        }
        Err(e) if e.kind() == std::io::ErrorKind::TimedOut => Err(e.to_string()),
        Err(e) => {
            crate::logbuf::log(&format!("the file's cameras and settings could not be read: {e}"));
            Ok(StageInfo { unread: true, ..Default::default() })
        }
    }
}

/// The messages of the warnings that OpenUSD and its plugins print, without repeats.
fn warnings(stderr: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for line in stderr.lines().filter(|l| l.starts_with("Warning")) {
        let Some((_, message)) = line.split_once(" -- ") else { continue };
        let message = message.trim().to_string();
        if !out.contains(&message) {
            out.push(message);
        }
    }
    out
}

/// A plugin often gives its reason as a warning and leaves OpenUSD to say only that the layer did not open: the
/// last two warnings, cut short, take that line's place.
fn explain(warned: &[String], why: String) -> String {
    if warned.is_empty() {
        return why;
    }
    let cut = |s: &String| {
        if s.chars().count() > 220 { s.chars().take(220).chain("...".chars()).collect() } else { s.clone() }
    };
    let mut lines: Vec<String> = warned[warned.len().saturating_sub(2)..].iter().map(cut).collect();
    if !why.starts_with("Failed to open layer") {
        lines.push(cut(&why));
    }
    lines.push("The log has the details.".into());
    lines.join("\n")
}

/// How many files a plugin says it left out.
fn skipped(warned: &[String]) -> usize {
    let file = |w: &&String| w.starts_with("Skipping ") && (w.contains('"') || w.contains(" dependency "));
    warned.iter().filter(file).count()
}

/// OpenUSD's reason, or a clearer one for a format that needs a plugin which this PrismRT does not have.
fn reason(stage: &Path, why: String) -> String {
    let ext = stage.extension().unwrap_or_default().to_string_lossy().to_lowercase();
    if why.starts_with("Cannot determine file format") && !ext.starts_with("usd") {
        if PLUGIN_EXT.contains(&ext.as_str()) {
            return "this version of the viewer does not open glTF and OBJ files. PrismRT's command line and Python open them.".into();
        }
        return format!("this PrismRT has no OpenUSD plugin for .{ext} files");
    }
    why
}

/// An XML text without its comments: they may hold elements too.
fn without_comments(text: &str) -> String {
    let mut parts = text.split("<!--");
    let first = parts.next();
    first.into_iter().chain(parts.filter_map(|p| Some(p.split_once("-->")?.1))).collect()
}

/// The names of the `surfacematerial` elements of a MaterialX document, in file order: for when OpenUSD does not say
/// which materials it has.
fn mtlx_materials(text: &str) -> Vec<String> {
    without_comments(text).split("<surfacematerial").skip(1).filter_map(|tag| attribute(tag, "name")).collect()
}

/// Whether the first element of a text is that of a MaterialX document.
fn is_mtlx(text: &str) -> bool {
    let text = without_comments(text);
    let first = text.split('<').skip(1).find(|tag| !tag.starts_with(['?', '!']));
    let rest = first.and_then(|tag| tag.strip_prefix("materialx"));
    rest.is_some_and(|r| r.starts_with(|c: char| c.is_whitespace() || c == '>' || c == '/'))
}

/// Appended to the stage helper with a MaterialX document as the second argument: why OpenUSD's reader refuses the
/// document, or its materials, also included ones: with a surface, with something else only, such as a volume, or with
/// no output, as when their shader is not there. Other complaints of the reader say nothing about the document.
const MTLX_PY: &str = r#"
from pxr import Sdf, UsdShade
if len(sys.argv) > 2:
    try:
        doc = Usd.Stage.Open(Sdf.Layer.FindOrOpen(sys.argv[2]))
        folder = doc.GetPrimAtPath("/MaterialX/Materials")
        found = {"shown": [], "other": [], "bare": []}
        for p in folder.GetChildren() if folder else ():
            if p.IsA(UsdShade.Material):
                outputs = [o.GetBaseName() for o in UsdShade.Material(p).GetOutputs() if o.HasConnectedSource()]
                kind = "shown" if any(o.split(":")[-1] == "surface" for o in outputs) else "other" if outputs else "bare"
                found[kind].append(p.GetName())
        print(json.dumps(found))
    except Tf.ErrorException as e:
        why = [" ".join(x.commentary.split()) for x in e.args]
        print(json.dumps({"unread": next((w for w in why if w.startswith("MaterialX error reading")), "")}))
"#;

/// Whether OpenUSD takes the name: an identifier by Unicode's rule, which may also start with an underscore.
fn is_prim_name(name: &str) -> bool {
    name.starts_with(|c: char| unicode_ident::is_xid_start(c) || c == '_')
        && name.chars().all(unicode_ident::is_xid_continue)
}

/// The materials of a document that can be shown, by what `MTLX_PY` prints: OpenUSD would leave the shaderball as it is
/// for the others, without a word. `materials`: the ones that its text names, for when the reader does not say.
fn shown_materials(name: &str, materials: Vec<String>, said: &str) -> Result<Vec<String>, String> {
    let said = said.lines().filter_map(|l| serde_json::from_str::<Value>(l).ok());
    let said = said.filter(|v| v["shown"].is_array() || v["unread"].is_string()).last().unwrap_or_default();
    if let Some(why) = said["unread"].as_str().filter(|w| !w.is_empty()) {
        crate::logbuf::log(why);
        // The reason stands in brackets behind the path, or after the document's path in quotes.
        let short = match why.rsplit_once(" (").filter(|_| why.contains("XML parse error")) {
            Some((_, s)) => s.trim_end_matches([')', '.']),
            None => why.split_once(&format!("{name}': ")).map_or(why, |(_, s)| s),
        };
        return Err(format!("{name} cannot be read: {short}"));
    }
    if !said["shown"].is_array() {
        if materials.is_empty() {
            return Err(format!("{name} has no material to show"));
        }
        let (good, bad): (Vec<_>, Vec<_>) = materials.into_iter().partition(|m| is_prim_name(m));
        if good.is_empty() {
            return Err(format!("{name} cannot be shown: OpenUSD does not take the name of {}", bad.join(", ")));
        }
        return Ok(good);
    }
    let names = |kind: &str| -> Vec<String> {
        said[kind].as_array().into_iter().flatten().filter_map(|n| n.as_str().map(String::from)).collect()
    };
    let (shown, other, bare) = (names("shown"), names("other").join(", "), names("bare").join(", "));
    let mut why = Vec::new();
    if !bare.is_empty() {
        why.push(format!(
            "the shader of {bare} is missing, is not one that OpenUSD knows, or has an input that it does not know"
        ));
    }
    if !other.is_empty() {
        why.push(format!("the preview needs a surface, and {other} has none"));
    }
    match (shown.is_empty(), why.is_empty()) {
        (true, true) => return Err(format!("{name} has no material to show")),
        (true, false) => return Err(format!("{name} cannot be shown: {}", why.join("; "))),
        (false, true) => {}
        (false, false) => crate::logbuf::log(&format!("{name}: {}", why.join("; "))),
    }
    Ok(shown)
}

/// The value of an attribute, from the text behind the name of an XML element.
fn attribute(tag: &str, name: &str) -> Option<String> {
    let mut rest = tag;
    while let Some((key, value)) = rest.split_once('=').filter(|(key, _)| !key.contains('>')) {
        let value = value.trim_start();
        let quote = value.chars().next().filter(|c| matches!(c, '"' | '\''))?;
        let (value, next) = value[1..].split_once(quote)?;
        if key.trim() == name {
            return Some(value.into());
        }
        rest = next;
    }
    None
}

/// `.mtl` to MaterialX through the PrismRT command line, into `dir`.
fn convert_mtl(pkg: &Pkg, mtl: &Path, dir: &Path) -> Result<PathBuf, String> {
    let name = split_path(mtl).1;
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut file = mtl.file_stem().unwrap_or_default().to_os_string();
    file.push(".mtlx");
    let out = dir.join(file);
    let _ = std::fs::remove_file(&out);
    // The command line goes on to render a preview after the export: it is ended once the document is complete. The
    // preview renders on the CPU, as a program must not be ended while the graphics card works for it.
    let complete = || std::fs::read_to_string(&out).is_ok_and(|t| t.trim_end().ends_with("</materialx>"));
    let mut cmd = pkg.command(&pkg.cli());
    cmd.args(["--device", "cpu", "--material"]).arg(mtl).arg("--export-mtlx").arg(&out);
    let ended = helper::output_until(&mut cmd, "Converting the material", helper::CONVERT_LIMIT, complete);
    let ended = ended.map_err(|e| {
        if e.kind() == std::io::ErrorKind::TimedOut { e.to_string() } else { format!("cannot run PrismRT: {e}") }
    })?;
    if complete() {
        return Ok(out);
    }
    let why = last_line(&String::from_utf8_lossy(&ended.stderr)).unwrap_or_else(|| ended.status.to_string());
    Err(format!("{name} cannot be converted: {}", why.trim_start_matches("PrismRT: ")))
}

fn last_line(text: &str) -> Option<String> {
    text.lines().rev().map(str::trim).find(|l| !l.is_empty()).map(String::from)
}

pub fn prepare(pkg: &Pkg, path: &Path) -> Result<Loaded, String> {
    // OpenUSD's paths are UTF-8, and so are the host's messages.
    if path.to_str().is_none() {
        return Err(format!(
            "{} cannot be opened: the name of the file or of a folder is not valid Unicode. Rename it, then open the file again.",
            path.display()
        ));
    }
    if !path.exists() {
        return Err(format!("{} does not exist", path.display()));
    }
    let kind = kind_of(path).ok_or_else(|| {
        format!(
            "{} cannot be opened. The viewer opens {}, Mitsuba, .mtlx and .mtl files.",
            split_path(path).1,
            format_names(offered())
        )
    })?;
    match kind {
        Kind::Scene => {
            let info = read_stage(pkg, path, None)?;
            let StageInfo { cam_info, geom, dome, sky, settings, resolution, skipped, unread, .. } = info;
            let cameras = cam_info.iter().map(|c| c.path.clone()).collect();
            Ok(Loaded {
                path: path.into(),
                kind,
                stage: path.into(),
                mtlx: None,
                cameras,
                cam_info,
                geom,
                materials: Vec::new(),
                dome,
                sky,
                settings,
                resolution,
                skipped,
                unread,
            })
        }
        Kind::Mtlx | Kind::Mtl => {
            let mtlx = if kind == Kind::Mtl {
                convert_mtl(pkg, path, &crate::folders::work_dir())?
            } else {
                path.to_path_buf()
            };
            let text = std::fs::read(&mtlx).map_err(|e| format!("{} cannot be read: {e}", split_path(&mtlx).1))?;
            let text = String::from_utf8_lossy(&text);
            let materials = mtlx_materials(&text);
            if materials.is_empty() && !is_mtlx(&text) {
                return Err(format!("{} is not a MaterialX file", split_path(path).1));
            }
            let stage = pkg.preview_stage();
            let cameras = vec!["/standard_shader_ball_scene/camera".to_string()];
            // The preview stage's settings are not the document's.
            let StageInfo { cam_info, geom, dome, sky, printed, .. } = read_stage(pkg, &stage, Some(&mtlx))?;
            let materials = shown_materials(&split_path(path).1, materials, &printed)?;
            Ok(Loaded {
                path: path.into(),
                kind,
                stage,
                mtlx: Some(mtlx),
                cameras,
                cam_info,
                geom,
                materials,
                dome,
                sky,
                settings: Vec::new(),
                resolution: None,
                skipped: 0,
                unread: false,
            })
        }
    }
}

/// `folder/` and `name` of a path, for the header's centred label.
pub fn split_path(p: &Path) -> (String, String) {
    let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let dir = p.parent().map(|d| d.to_string_lossy().replace('\\', "/")).unwrap_or_default();
    let dir = if dir.is_empty() {
        String::new()
    } else if dir.ends_with('/') {
        dir
    } else {
        format!("{dir}/")
    };
    (dir, name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_kind_of_a_file_is_its_extension() {
        for name in [
            "a.usd",
            "a.usda",
            "a.usdc",
            "a.usdz",
            "a.gltf",
            "a.glb",
            "a.obj",
            "a.pbrt",
            "a.xml",
            "A.XML",
            "dir.txt/b.Pbrt",
        ] {
            assert_eq!(kind_of(Path::new(name)), Some(Kind::Scene), "{name}");
        }
        assert_eq!(kind_of(Path::new("a.mtlx")), Some(Kind::Mtlx));
        assert_eq!(kind_of(Path::new("a.mtl")), Some(Kind::Mtl));
        for name in ["a.png", "a.pbrt.gz", "xml", ".pbrt", "a."] {
            assert_eq!(kind_of(Path::new(name)), None, "{name}");
        }
    }

    #[test]
    fn the_materials_of_a_document_are_its_elements_in_file_order() {
        let text = r#"<materialx version="1.39">
            <!-- <surfacematerial name="old" type="material"/> -->
            <surfacematerial name="gold" type="material"><input name="surfaceshader" type="surfaceshader"/></surfacematerial>
            <surfacematerial uiname="Sky" doc="a > b" type='material' name = 'blue'/>
            <surfacematerial type="material"><input type="surfaceshader" name="surfaceshader"/></surfacematerial>
            <surfacematerial name="cut"#;
        assert_eq!(mtlx_materials(text), ["gold", "blue"]);
        assert!(mtlx_materials("").is_empty());
    }

    #[test]
    fn the_first_program_that_is_there_is_taken() {
        let folder = std::env::temp_dir().join(format!("prismrt-viewer-first-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let first = || first_of(&folder, &["own", "plain"]);
        assert_eq!(first(), folder.join("plain"));
        for name in ["plain", "own"] {
            std::fs::write(folder.join(name), "").unwrap();
            assert_eq!(first(), folder.join(name));
        }
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_document_that_cannot_be_read_says_why() {
        // A folder has the name of a document.
        let folder = std::env::temp_dir().join(format!("prismrt-viewer-{}.mtlx", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let e = prepare(&Pkg { dir: folder.clone(), env: None }, &folder).unwrap_err();
        assert!(e.starts_with(&format!("{} cannot be read: ", split_path(&folder).1)), "{e}");
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_format_without_its_plugin_says_so() {
        let of = |file: &str, why: &str| reason(Path::new(file), why.into());
        assert_eq!(
            of("a/b.PBRT", "Cannot determine file format for @a/b.PBRT@"),
            "this PrismRT has no OpenUSD plugin for .pbrt files"
        );
        for file in ["b.gltf", "b.GLB", "a/b.obj"] {
            let why = of(file, "Cannot determine file format for @b@");
            assert_eq!(
                why,
                "this version of the viewer does not open glTF and OBJ files. PrismRT's command line and Python open them.",
                "{file}"
            );
        }
        for (file, why) in [
            ("a.usd", "Cannot determine file format for @a.usd@"),
            ("a.xml", "not a Mitsuba scene: the root element is not <scene>"),
        ] {
            assert_eq!(of(file, why), why);
        }
    }

    #[test]
    fn gltf_and_obj_are_offered_with_a_plugin_for_them() {
        let dir = std::env::temp_dir().join(format!("prismrt-viewer-plugins-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let offers = || offered_by(&plugin_infos(&dir));
        assert_eq!(offers(), ["usd", "usda", "usdc", "usdz", "pbrt", "xml"]);
        assert_eq!(format_names(&offers()), "USD, pbrt");
        for (plugin, info) in [
            ("hioAvif", r#"{"extensions": ["avif"]}"#),
            ("usdGltf", r#"{"extensions": [ "gltf", "glb" ]}"#),
            ("usdObj", r#"{"extensions": ["obj"]}"#),
        ] {
            let resources = dir.join("usd").join("plugin").join("usd").join(plugin).join("resources");
            std::fs::create_dir_all(&resources).unwrap();
            std::fs::write(resources.join("plugInfo.json"), info).unwrap();
        }
        assert_eq!(offers(), SCENE_EXT);
        assert_eq!(format_names(&offers()), "USD, glTF, OBJ, pbrt");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_package_keeps_its_resources_by_platform() {
        let dir = PathBuf::from("no-such-package");
        let pkg = Pkg { dir: dir.clone(), env: None };
        let folder = if cfg!(windows) { "bin" } else { "lib" };
        assert_eq!(pkg.preview_stage(), dir.join(folder).join("resources").join("material_preview.usda"));
        assert_eq!(pkg.cli(), dir.join("bin").join(format!("PrismRT{}", std::env::consts::EXE_SUFFIX)));
    }

    /// A package folder in which this test program stands in for Python: it knows none of Python's options,
    /// says so and fails.
    fn package(name: &str) -> Pkg {
        let dir = std::env::temp_dir().join(format!("prismrt-viewer-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let pkg = Pkg { dir, env: None };
        std::fs::create_dir_all(pkg.python().parent().unwrap()).unwrap();
        let program = std::env::current_exe().unwrap();
        // A link, not a copy: a process that another test starts during the copy holds the file open for writing,
        // and then Linux does not run it.
        #[cfg(unix)]
        std::os::unix::fs::symlink(program, pkg.python()).unwrap();
        #[cfg(windows)]
        std::fs::copy(program, pkg.python()).unwrap();
        pkg
    }

    #[test]
    fn a_plugin_s_warnings_are_the_reason_and_the_count_of_skipped_files() {
        let err = "Warning: in ImportImage at line 7 of a.cpp -- Skipping dependency \"a.png\"\n\
            Warning: in Read at line 9 of b.cpp -- Skipping dependency \"walls.pbrt\": it is not there.\n\
            Warning (secondary thread): in Read at line 3 of b.cpp -- Failed to parse the scene: a file was skipped\n\
            Failed to open layer @x.pbrt@\n";
        let warned = warnings(err);
        assert_eq!(skipped(&warned), 2);
        assert_eq!(skipped(&["Skipping empty mesh Ball".into(), "Skipping file \"b.png\".".into()]), 1);
        let why = explain(&warned, "Failed to open layer @x.pbrt@".into());
        assert_eq!(
            why,
            "Skipping dependency \"walls.pbrt\": it is not there.\nFailed to parse the scene: a file was skipped\nThe log has the details."
        );
        assert_eq!(explain(&[], "Failed to open layer @x@".into()), "Failed to open layer @x@");
        assert!(explain(&["x".repeat(900)], "why".into()).len() < 260);
    }

    #[test]
    fn a_scene_opens_when_the_helper_cannot_start_and_says_so() {
        let pkg = package("nohelper");
        std::fs::remove_file(pkg.python()).unwrap();
        let file = pkg.dir.join("a.usda");
        std::fs::write(&file, "").unwrap();
        let loaded = prepare(&pkg, &file).unwrap();
        assert!(loaded.unread && loaded.cameras.is_empty());
        std::fs::remove_dir_all(&pkg.dir).unwrap();
    }

    /// A script stands in for PrismRT's command line, whose last argument is the document to write.
    #[cfg(unix)]
    #[test]
    fn a_material_library_is_converted_whole_or_not_at_all() {
        let pkg = package("convert");
        std::fs::create_dir_all(pkg.cli().parent().unwrap()).unwrap();
        let convert = |script: &str| {
            // A shell writes it, so that no process of another test holds it open for writing.
            let text = format!("#!/bin/sh\nfor out; do :; done\n{script}");
            let write = "printf %s \"$1\" > \"$2\" && chmod 755 \"$2\"";
            let mut shell = std::process::Command::new("/bin/sh");
            assert!(shell.args(["-c", write, "sh", &text]).arg(pkg.cli()).status().unwrap().success());
            convert_mtl(&pkg, Path::new("/some/red.v2.mtl"), &pkg.dir.join("work"))
        };
        // It writes the document in two parts, and goes on after it.
        let file =
            convert("printf '<materialx>' > \"$out\"; sleep 1; printf '</materialx>\\n' >> \"$out\"; exec sleep 300")
                .unwrap();
        assert_eq!(file, pkg.dir.join("work").join("red.v2.mtlx"));
        assert_eq!(std::fs::read_to_string(file).unwrap(), "<materialx></materialx>\n");
        let cut = convert("printf '<materialx>' > \"$out\"; echo 'PrismRT: no space left' >&2; exit 1");
        assert_eq!(cut.unwrap_err(), "red.v2.mtl cannot be converted: no space left");
        std::fs::remove_dir_all(&pkg.dir).unwrap();
    }

    #[test]
    fn a_material_library_opens_with_its_first_material() {
        let Ok(dir) = std::env::var("PRISM_PKG_DIR") else {
            eprintln!("PRISM_PKG_DIR not set: skipped");
            return;
        };
        let env = crate::package::package_env_cached(dir.as_ref(), true).unwrap();
        let pkg = Pkg { dir: dir.into(), env: Some(env) };
        let folder = std::env::temp_dir().join(format!("prismrt-viewer-mtl-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("two.mtl");
        std::fs::write(&file, "newmtl red\nKd 0.8 0.1 0.1\nnewmtl blue\nKd 0.1 0.1 0.8\n").unwrap();
        assert_eq!(
            mtlx_materials(&std::fs::read_to_string(convert_mtl(&pkg, &file, &folder).unwrap()).unwrap()),
            ["red"]
        );
        std::fs::write(&file, "Kd 1 1 1\n").unwrap();
        let e = convert_mtl(&pkg, &file, &folder).unwrap_err();
        assert!(e.starts_with("two.mtl cannot be converted: ") && e.ends_with("has no material"), "{e}");
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_config_given_as_an_asset_path_is_read_as_the_file_it_names() {
        let Ok(dir) = std::env::var("PRISM_PKG_DIR") else {
            eprintln!("PRISM_PKG_DIR not set: skipped");
            return;
        };
        let env = crate::package::package_env_cached(dir.as_ref(), true).unwrap();
        let pkg = Pkg { dir: dir.into(), env: Some(env) };
        let folder = std::env::temp_dir().join(format!("prismrt-viewer-asset-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("own.ocio"), "").unwrap();
        let file = folder.join("a.usda");
        std::fs::write(&file, "#usda 1.0\n(\n    renderSettingsPrimPath = \"/R\"\n)\ndef RenderSettings \"R\" {\n    asset prism:color:ocioConfig = @./own.ocio@\n}\n").unwrap();
        let loaded = prepare(&pkg, &file).unwrap();
        let config = loaded.settings.iter().find(|(k, _)| k == "prism:color:ocioConfig").and_then(|(_, v)| v.as_str());
        assert!(config.is_some_and(|c| Path::new(c).is_absolute() && c.ends_with("own.ocio")), "{:?}", loaded.settings);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn the_helper_leaves_no_byte_code_in_the_package() {
        let folder = std::env::temp_dir().join(format!("prismrt-viewer-bytecode-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("prismrt_viewer_module.py"), "").unwrap();
        let python = if cfg!(windows) { "python" } else { "python3" };
        // Without the first one, which an older Python than the package's does not know.
        let out = Command::new(python)
            .args(&PYTHON_ARGS[1..])
            .arg("import prismrt_viewer_module")
            .env("PYTHONPATH", &folder)
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_name_that_is_not_unicode_is_refused() {
        use std::os::unix::ffi::OsStrExt;
        let pkg = Pkg { dir: "/none".into(), env: None };
        for name in [&b"/a/\xff.usda"[..], b"/a/\xff/b.usda"] {
            let e = prepare(&pkg, Path::new(std::ffi::OsStr::from_bytes(name))).unwrap_err();
            assert!(e.contains("Rename it"), "{e}");
        }
    }

    #[test]
    fn a_document_without_a_material_and_another_file_are_told_apart() {
        let pkg = package("mtlx");
        let file = pkg.dir.join("gold.mtlx");
        let error = |text: &[u8]| {
            std::fs::write(&file, text).unwrap();
            prepare(&pkg, &file).unwrap_err()
        };
        for text in ["", "#usda 1.0\n", "<html><body/></html>", "<!-- <materialx/> --><materials/>", "{\"a\": \"<b>\"}"]
        {
            assert_eq!(error(text.as_bytes()), "gold.mtlx is not a MaterialX file", "{text}");
        }
        assert_eq!(error(b"\x89PNG\r\n\x1a\n\xff"), "gold.mtlx is not a MaterialX file");
        // OpenUSD's reader says which materials the others have, and it is not there in this test.
        for text in [
            "<materialx/>",
            "\u{feff}<?xml version=\"1.0\"?>\n<!-- <a> -->\n<materialx version=\"1.39\">\n</materialx>\n",
            "<materialx\n version=\"1.39\"><nodegraph name=\"n\"/></materialx>",
        ] {
            assert!(is_mtlx(text) && mtlx_materials(text).is_empty(), "{text}");
            assert!(!error(text.as_bytes()).starts_with("gold.mtlx"), "{text}");
        }
        std::fs::remove_dir_all(&pkg.dir).unwrap();
    }

    #[test]
    fn a_document_that_openusd_cannot_show_is_an_error() {
        let shown = |said: &str| shown_materials("a.mtlx", vec!["gold".into(), "lost".into()], said);
        let all = Ok(vec!["gold".to_string(), "lost".to_string()]);
        // No answer, or a complaint that is not about the document's text: the text's own names, if it has some.
        for said in ["", "{\"geom\": {}}\nnoise", r#"{"unread": ""}"#] {
            assert_eq!(shown(said), all, "{said}");
            assert_eq!(shown_materials("a.mtlx", vec![], said).unwrap_err(), "a.mtlx has no material to show");
        }
        // A name that OpenUSD does not take: the reader gives no answer.
        let named = |names: &[&str]| {
            shown_materials("a.mtlx", names.iter().map(|n| n.to_string()).collect(), r#"{"unread": ""}"#)
        };
        assert_eq!(named(&["1gold", "Größe", "a b", "_2"]), Ok(vec!["Größe".to_string(), "_2".to_string()]));
        // Letters with a mark of their own, and a digit of another script; a letter in a circle is a symbol.
        let good = ["cafe\u{301}", "\u{939}\u{93f}\u{928}\u{94d}\u{926}\u{940}", "gold\u{663}"];
        assert_eq!(named(&[&good[..], &["\u{24d0}"]].concat()), Ok(good.map(String::from).to_vec()));
        let refused = "a.mtlx cannot be shown: OpenUSD does not take the name of 1gold, gold–2";
        assert_eq!(named(&["1gold", "gold–2"]).unwrap_err(), refused);
        // Its answer counts, not the text: included materials are in it, and those in a node graph are not.
        let one = "{\"geom\": {}}\n{\"shown\": [\"included\"], \"other\": [\"fog\"], \"bare\": [\"lost\"]}\n";
        assert_eq!(shown(one), Ok(vec!["included".to_string()]));
        let none = |other: &str, bare: &str| {
            shown(&format!(r#"{{"shown": [], "other": [{other}], "bare": [{bare}]}}"#)).unwrap_err()
        };
        assert_eq!(none("", ""), "a.mtlx has no material to show");
        assert_eq!(
            none("", r#""gold", "lost""#),
            "a.mtlx cannot be shown: the shader of gold, lost is missing, is not one that OpenUSD knows, or has an input that it does not know"
        );
        assert_eq!(none(r#""fog""#, ""), "a.mtlx cannot be shown: the preview needs a surface, and fog has none");
        let why = "MaterialX error reading '/w (1)/a.mtlx': XML parse error in /w (1)/a.mtlx \
            (Start-end tags mismatch at character 303)";
        let said = json!({ "unread": why }).to_string();
        assert_eq!(shown(&said).unwrap_err(), "a.mtlx cannot be read: Start-end tags mismatch at character 303");
        for (path, shorter) in [("/it's': a/a.mtlx", true), ("converted.mtlx", false)] {
            let why = format!("MaterialX error reading '{path}': Failed to open file for reading: b (1).mtlx");
            let said = json!({ "unread": why }).to_string();
            let reason = if shorter { "Failed to open file for reading: b (1).mtlx" } else { &why };
            assert_eq!(shown(&said).unwrap_err(), format!("a.mtlx cannot be read: {reason}"));
        }
    }

    #[test]
    fn the_materials_are_the_ones_that_openusd_reads() {
        let Ok(dir) = std::env::var("PRISM_PKG_DIR") else {
            eprintln!("PRISM_PKG_DIR not set: skipped");
            return;
        };
        let env = crate::package::package_env_cached(dir.as_ref(), true).unwrap();
        let pkg = Pkg { dir: dir.into(), env: Some(env) };
        let folder = std::env::temp_dir().join(format!("prismrt-viewer-documents-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let read = |name: &str, version: &str, body: &str| {
            let file = folder.join(name);
            std::fs::write(
                &file,
                format!("<?xml version=\"1.0\"?>\n<materialx version=\"{version}\">{body}</materialx>\n"),
            )
            .unwrap();
            prepare(&pkg, &file).map(|loaded| loaded.materials)
        };
        let all = |names: &[&str]| Ok(names.iter().map(|n| n.to_string()).collect::<Vec<_>>());
        let gold = r#"<standard_surface name="S" type="surfaceshader"/><surfacematerial name="gold" type="material"><input name="surfaceshader" type="surfaceshader" nodename="S"/></surfacematerial>"#;
        assert_eq!(read("gold.mtlx", "1.39", gold), all(&["gold"]));
        let include = r#"<xi:include href="gold.mtlx" xmlns:xi="http://www.w3.org/2001/XInclude"/>"#;
        assert_eq!(read("include.mtlx", "1.39", include), all(&["gold"]));
        let blue = gold.replace("gold", "blue").replace("\"S\"", "\"T\"");
        let both = read("both.mtlx", "1.39", &format!("{include}{blue}")).unwrap();
        assert!(both.len() == 2 && both.iter().all(|m| m == "gold" || m == "blue"), "{both:?}");
        // The materials of an older version.
        let old = r#"<material name="paint"><shaderref name="S" node="standard_surface"/></material>"#;
        assert_eq!(read("old.mtlx", "1.37", old), all(&["paint"]));
        // OpenUSD leaves out a material within a node graph.
        let graph = format!(r#"<nodegraph name="N">{}</nodegraph>"#, blue);
        assert_eq!(read("graph.mtlx", "1.39", &format!("{gold}{graph}")), all(&["gold"]));
        assert_eq!(read("only.mtlx", "1.39", &graph).unwrap_err(), "only.mtlx has no material to show");
        assert_eq!(read("empty.mtlx", "1.39", "").unwrap_err(), "empty.mtlx has no material to show");
        let fog = r#"<anisotropic_vdf name="v" type="VDF"/><volume name="V" type="volumeshader"><input name="vdf" type="VDF" nodename="v"/></volume><volumematerial name="fog" type="material"><input name="volumeshader" type="volumeshader" nodename="V"/></volumematerial>"#;
        assert_eq!(
            read("fog.mtlx", "1.39", fog).unwrap_err(),
            "fog.mtlx cannot be shown: the preview needs a surface, and fog has none"
        );
        let wrong = gold.replace(
            "type=\"surfaceshader\"/>",
            "type=\"surfaceshader\"><input name=\"shine\" type=\"float\" value=\"1\"/></standard_surface>",
        );
        let e = read("wrong.mtlx", "1.39", &wrong).unwrap_err();
        assert!(e.contains("the shader of gold is missing, ") && e.ends_with("an input that it does not know"), "{e}");
        let e = read("lost.mtlx", "1.39", &include.replace("gold.mtlx", "nothing.mtlx")).unwrap_err();
        assert_eq!(e, "lost.mtlx cannot be read: Failed to open file for reading: nothing.mtlx");
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_file_that_the_helper_cannot_open_is_an_error() {
        let pkg = package("helper");
        let file = pkg.dir.join("broken.usda");
        std::fs::write(&file, "").unwrap();
        let e = prepare(&pkg, &file).unwrap_err();
        assert!(e.starts_with("broken.usda cannot be opened: error: "), "{e}");
        let other = pkg.dir.join("notes.txt");
        std::fs::write(&other, "").unwrap();
        let e = prepare(&pkg, &other).unwrap_err();
        assert!(e.starts_with("notes.txt cannot be opened. The viewer opens USD, "), "{e}");
        std::fs::remove_dir_all(&pkg.dir).unwrap();
    }
}
