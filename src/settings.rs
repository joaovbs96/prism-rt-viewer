//! PrismRT's render settings: the user's choices, a file's values, and what the renderer says about each.

use serde_json::{Value, json};
use std::collections::BTreeMap;

/// What the Settings popover controls. Only what the user changed is sent to the host as `prism:*` attributes
/// of its settings prim; every other setting keeps the delegate's own default.
#[derive(Clone, Debug, PartialEq)]
pub struct RenderSettings {
    pub cpu: bool,
    pub samples: Option<u32>,
    pub denoise: Option<bool>,
    /// `filtered` or `pathTraced`.
    pub preview: Option<String>,
    /// `prism:preview:minScale`: the smallest preview, as a fraction of the viewport.
    pub min_scale: Option<f32>,
    /// `prism:geometry:backdrop`: `none`, `light` or `dark`.
    pub backdrop: Option<String>,
    /// `prism:geometry:backdropShape`: `cyclorama` or `wall`.
    pub backdrop_shape: Option<String>,
    /// `prism:geometry:backdropAzimuth`, in degrees.
    pub backdrop_azimuth: Option<f32>,
    /// The stage's up axis is Z; sent as `prism:geometry:backdropUpAxis` while a backdrop is set.
    pub up_z: bool,
    /// Other settings changed in the settings window, by key.
    pub extra: BTreeMap<String, Value>,
}

/// The delegate's defaults for those settings, from the host's `discover` reply (None until it is known).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Defaults {
    pub samples: Option<u32>,
    pub denoise: Option<bool>,
    pub preview: Option<String>,
    pub min_scale: Option<f32>,
    pub backdrop: Option<String>,
    pub backdrop_shape: Option<String>,
    pub backdrop_azimuth: Option<f32>,
}

impl Defaults {
    /// The defaults while a file with these settings is open.
    pub fn with_file(&self, file: &[(String, Value)]) -> Self {
        let mut d = self.clone();
        for (k, v) in file {
            let text = || v.as_str().map(String::from);
            let number = || v.as_f64().map(|x| x as f32);
            match k.as_str() {
                "prism:sampling:samples" => d.samples = v.as_u64().map(|n| n as u32).or(d.samples),
                "prism:denoise:enabled" => d.denoise = v.as_bool().or(d.denoise),
                "prism:preview:mode" => d.preview = text().or(d.preview),
                "prism:preview:minScale" => d.min_scale = number().or(d.min_scale),
                "prism:geometry:backdrop" => d.backdrop = text().or(d.backdrop),
                "prism:geometry:backdropShape" => d.backdrop_shape = text().or(d.backdrop_shape),
                "prism:geometry:backdropAzimuth" => d.backdrop_azimuth = number().or(d.backdrop_azimuth),
                _ => {}
            }
        }
        d
    }

    /// Reads the `settings` array of a `discover` reply (`key`, typed `value`).
    pub fn from_discover(d: &Value) -> Self {
        let find = |key: &str| {
            d["settings"]
                .as_array()
                .and_then(|a| a.iter().find(|s| s["key"].as_str() == Some(key)))
                .map(|s| s["value"].clone())
        };
        Self {
            samples: find("prism:sampling:samples").and_then(|v| v.as_u64()).map(|v| v as u32),
            denoise: find("prism:denoise:enabled").and_then(|v| v.as_bool()),
            preview: find("prism:preview:mode").and_then(|v| v.as_str().map(String::from)),
            min_scale: find("prism:preview:minScale").and_then(|v| v.as_f64()).map(|v| v as f32),
            backdrop: find("prism:geometry:backdrop").and_then(|v| v.as_str().map(String::from)),
            backdrop_shape: find("prism:geometry:backdropShape").and_then(|v| v.as_str().map(String::from)),
            backdrop_azimuth: find("prism:geometry:backdropAzimuth").and_then(|v| v.as_f64()).map(|v| v as f32),
        }
    }
}

impl RenderSettings {
    pub fn new(cpu: bool) -> Self {
        Self {
            cpu,
            samples: None,
            denoise: None,
            preview: None,
            min_scale: None,
            backdrop: None,
            backdrop_shape: None,
            backdrop_azimuth: None,
            up_z: false,
            extra: BTreeMap::new(),
        }
    }

    /// The override of `key`, None when it keeps the delegate's default.
    pub fn get(&self, key: &str) -> Option<Value> {
        match key {
            "prism:device:type" => self.cpu.then(|| json!("cpu")),
            "prism:sampling:samples" => self.samples.map(|v| json!(v)),
            "prism:denoise:enabled" => self.denoise.map(|v| json!(v)),
            "prism:preview:mode" => self.preview.clone().map(Value::String),
            "prism:preview:minScale" => self.min_scale.map(|v| json!(v as f64)),
            "prism:geometry:backdrop" => self.backdrop.clone().map(Value::String),
            "prism:geometry:backdropShape" => self.backdrop_shape.clone().map(Value::String),
            "prism:geometry:backdropAzimuth" => self.backdrop_azimuth.map(|v| json!(v as f64)),
            _ => self.extra.get(key).cloned(),
        }
    }

    /// Sets `d`'s value; a value equal to the default (or None) drops the override.
    pub fn put(&mut self, d: &Desc, value: Option<Value>) {
        let v = value.and_then(|v| d.coerce(&v)).filter(|v| !d.is_default(v));
        let s = |v: &Option<Value>| v.as_ref().and_then(|v| v.as_str().map(String::from));
        let f = |v: &Option<Value>| v.as_ref().and_then(|v| v.as_f64()).map(|x| x as f32);
        match d.key.as_str() {
            "prism:device:type" => self.cpu = s(&v).as_deref() == Some("cpu"),
            "prism:sampling:samples" => self.samples = v.as_ref().and_then(|v| v.as_u64()).map(|n| n as u32),
            "prism:denoise:enabled" => self.denoise = v.as_ref().and_then(|v| v.as_bool()),
            "prism:preview:mode" => self.preview = s(&v),
            "prism:preview:minScale" => self.min_scale = f(&v),
            "prism:geometry:backdrop" => self.backdrop = s(&v),
            "prism:geometry:backdropShape" => self.backdrop_shape = s(&v),
            "prism:geometry:backdropAzimuth" => self.backdrop_azimuth = f(&v),
            _ => {
                match v {
                    Some(v) => self.extra.insert(d.key.clone(), v),
                    None => self.extra.remove(&d.key),
                };
            }
        }
    }

    /// Drops every override; the device stays.
    pub fn clear_all(&mut self) {
        *self = Self { up_z: self.up_z, ..Self::new(self.cpu) };
    }

    pub fn samples_eff(&self, d: &Defaults) -> Option<u32> {
        self.samples.or(d.samples)
    }
    pub fn denoise_eff(&self, d: &Defaults) -> Option<bool> {
        self.denoise.or(d.denoise)
    }
    pub fn preview_eff(&self, d: &Defaults) -> Option<String> {
        self.preview.clone().or_else(|| d.preview.clone())
    }
    pub fn min_scale_eff(&self, d: &Defaults) -> Option<f32> {
        self.min_scale.or(d.min_scale)
    }

    /// The backdrop style in effect; `none` when neither the user nor the delegate says.
    pub fn backdrop_eff(&self, d: &Defaults) -> String {
        self.backdrop.clone().or_else(|| d.backdrop.clone()).unwrap_or_else(|| "none".into())
    }
    pub fn backdrop_on(&self, d: &Defaults) -> bool {
        self.backdrop_eff(d) != "none"
    }
    pub fn backdrop_shape_eff(&self, d: &Defaults) -> String {
        self.backdrop_shape.clone().or_else(|| d.backdrop_shape.clone()).unwrap_or_else(|| "cyclorama".into())
    }
    pub fn backdrop_azimuth_eff(&self, d: &Defaults) -> f32 {
        self.backdrop_azimuth.or(d.backdrop_azimuth).unwrap_or(0.0)
    }

    pub fn backdrop_changed(&self) -> bool {
        self.backdrop.is_some() || self.backdrop_shape.is_some() || self.backdrop_azimuth.is_some()
    }

    /// Sets a value, or drops the override when it equals the delegate's default.
    pub fn set<T: PartialEq + Clone>(slot: &mut Option<T>, value: T, default: &Option<T>) {
        *slot = if default.as_ref() == Some(&value) { None } else { Some(value) };
    }

    /// Only the changed settings; the device is the user's choice too, sent when it is the CPU.
    pub fn attrs(&self) -> Vec<(String, Value)> {
        let rounded = |x: f32, steps: f64| json!((x as f64 * steps).round() / steps);
        let own = [
            ("prism:device:type", self.cpu.then(|| json!("cpu"))),
            ("prism:sampling:samples", self.samples.map(|n| json!(n))),
            ("prism:denoise:enabled", self.denoise.map(|on| json!(on))),
            ("prism:preview:mode", self.preview.as_ref().map(|m| json!(m))),
            ("prism:preview:minScale", self.min_scale.map(|s| rounded(s.clamp(0.1, 1.0), 100.0))),
            ("prism:geometry:backdrop", self.backdrop.as_ref().map(|b| json!(b))),
            ("prism:geometry:backdropShape", self.backdrop_shape.as_ref().map(|s| json!(s))),
            ("prism:geometry:backdropAzimuth", self.backdrop_azimuth.map(|a| rounded(a.clamp(-180.0, 180.0), 10.0))),
            (UP_AXIS, (self.backdrop_changed() && !self.extra.contains_key(UP_AXIS)).then(|| self.up_axis())),
        ];
        let own = own.into_iter().filter_map(|(k, v)| Some((k.to_string(), v?)));
        own.chain(self.extra.iter().map(|(k, v)| (k.clone(), v.clone()))).collect()
    }

    fn up_axis(&self) -> Value {
        json!(if self.up_z { "z" } else { "y" })
    }

    /// Drops `key`'s override.
    pub fn forget(&mut self, key: &str) {
        self.take_from(&Self::new(self.cpu), key);
    }

    /// Takes `key`'s override, or its absence, from `other`.
    pub fn take_from(&mut self, other: &Self, key: &str) {
        match key {
            "prism:device:type" => self.cpu = other.cpu,
            "prism:sampling:samples" => self.samples = other.samples,
            "prism:denoise:enabled" => self.denoise = other.denoise,
            "prism:preview:mode" => self.preview = other.preview.clone(),
            "prism:preview:minScale" => self.min_scale = other.min_scale,
            "prism:geometry:backdrop" => self.backdrop = other.backdrop.clone(),
            "prism:geometry:backdropShape" => self.backdrop_shape = other.backdrop_shape.clone(),
            "prism:geometry:backdropAzimuth" => self.backdrop_azimuth = other.backdrop_azimuth,
            _ => {
                match other.extra.get(key) {
                    Some(v) => self.extra.insert(key.into(), v.clone()),
                    None => self.extra.remove(key),
                };
            }
        }
    }

    /// Whether a setting differs from `other`'s; the device and the stage's up axis do not count.
    pub fn differs(&self, other: &Self) -> bool {
        let plain = |s: &Self| Self { cpu: false, up_z: false, ..s.clone() };
        plain(self) != plain(other)
    }

    /// What the host gets: the user's overrides, and the file's settings where the user has none.
    pub fn sent(&self, file: &[(String, Value)]) -> Vec<(String, Value)> {
        let mut v = self.attrs();
        for (k, value) in file {
            if !v.iter().any(|(key, _)| key == k) {
                v.push((k.clone(), value.clone()));
            }
        }
        let backdrop = file.iter().any(|(k, _)| k.starts_with("prism:geometry:backdrop"));
        if backdrop && !v.iter().any(|(k, _)| k == UP_AXIS) {
            v.push((UP_AXIS.into(), self.up_axis()));
        }
        v
    }

    /// The settings layer for the host's `usda` op: the settings prim of the host itself.
    pub fn usda(attrs: &[(String, Value)]) -> String {
        let mut t = String::new();
        for (k, v) in attrs {
            let text = setting_text(v);
            let (ty, text) = match v {
                Value::Bool(_) => ("bool", text),
                Value::Number(n) => (if n.is_f64() { "float" } else { "int" }, text),
                _ => ("string", quoted(&text)),
            };
            t.push_str(&format!("        {ty} {k} = {text}\n"));
        }
        format!(
            "#usda 1.0\ndef Scope \"__HydraHost\"\n{{\n    def RenderSettings \"Settings\"\n    {{\n{t}    }}\n}}\n"
        )
    }
}

const UP_AXIS: &str = "prism:geometry:backdropUpAxis";

/// A setting's value as plain text. The number of a float always has a decimal point or an exponent.
pub fn setting_text(value: &Value) -> String {
    value.as_str().map_or_else(|| value.to_string(), String::from)
}

/// A string in USD text.
fn quoted(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n").replace('\r', "\\r"))
}

/// The `prism:*` settings a file stores, from the helper's lines, and a line for the log for each one that is
/// not taken. Device settings, the caches' among them, are the machine's and not a scene's.
pub fn file_settings(out: &str) -> (Vec<(String, Value)>, Vec<String>) {
    let (mut taken, mut notes) = (Vec::new(), Vec::new());
    for l in out.lines().map(str::trim).filter(|l| l.starts_with('{')) {
        let Ok(v) = serde_json::from_str::<Value>(l) else { continue };
        let Some(key) = v["set"].as_str() else { continue };
        let value = v["value"].clone();
        // The text goes into a layer and onto the host's command line.
        let plain = |s: &str| !s.chars().any(|c| c.is_control() || c == '"' || c == '\\');
        let why = if !key.chars().all(|c| c.is_ascii_alphanumeric() || c == ':' || c == '_') {
            "has a name that is not read"
        } else if key.starts_with("prism:device:") {
            "is for the machine to say, not a scene"
        } else if value.is_null() || too_large(&value) || value.as_str().is_some_and(|s| !plain(s)) {
            "has a value that is not read"
        } else {
            taken.push((key.to_string(), value));
            continue;
        };
        notes.push(format!("the file's {key:?} {why}; ignored"));
    }
    (taken, notes)
}

/// Whether a whole number needs more than the 32 bits of USD's `int`.
fn too_large(value: &Value) -> bool {
    (value.is_i64() || value.is_u64()) && value.as_i64().is_none_or(|n| i32::try_from(n).is_err())
}

/// The file's settings that PrismRT's descriptors accept, and a line for the log for each other one.
pub fn check_file_settings(file: &[(String, Value)], descs: &[Desc]) -> (Vec<(String, Value)>, Vec<String>) {
    let (mut taken, mut notes) = (Vec::new(), Vec::new());
    for (key, value) in file {
        let Some(d) = descs.iter().find(|d| d.key == *key) else {
            // Not listed, so it has no control: it stays for the delegate to judge.
            if !descs.is_empty() {
                notes.push(format!("PrismRT lists no setting {key}, which the file sets"));
            }
            taken.push((key.clone(), value.clone()));
            continue;
        };
        match d
            .coerce(value)
            .filter(|v| d.choices.is_empty() || v.as_str().is_some_and(|s| d.choices.iter().any(|c| c == s)))
        {
            Some(v) => taken.push((key.clone(), v)),
            None => notes.push(format!("the file's {key} has a wrong value, {value}; ignored")),
        }
    }
    (taken, notes)
}

/// The descriptors with the file's values as their defaults.
pub fn with_file_defaults(descs: &[Desc], file: &[(String, Value)]) -> Vec<Desc> {
    let mut out = descs.to_vec();
    for d in &mut out {
        if let Some((_, v)) = file.iter().find(|(k, _)| *k == d.key) {
            d.default = v.clone();
        }
    }
    out
}

/// One render setting as the delegate describes it (`prism:device:settingDescriptors`).
#[derive(Clone, Debug, PartialEq)]
pub struct Desc {
    pub key: String,
    pub group: String,
    pub label: String,
    /// `bool`, `int`, `float` or `string`.
    pub ty: String,
    pub default: Value,
    pub choices: Vec<String>,
    pub min: Option<f64>,
    pub max: Option<f64>,
}

/// The setting that holds the descriptor table as JSON (read through `discover`'s `settingValues`).
pub const DESCRIPTORS_KEY: &str = "prism:device:settingDescriptors";

/// The descriptors in the delegate's order, from the JSON text of `DESCRIPTORS_KEY`.
pub fn parse_descriptors(text: &str) -> Vec<Desc> {
    let v: Value = serde_json::from_str(text).unwrap_or(Value::Null);
    let Some(a) = v.as_array() else { return Vec::new() };
    a.iter()
        .filter_map(|d| {
            let key = d["key"].as_str().filter(|k| !k.is_empty())?.to_string();
            Some(Desc {
                group: d["group"].as_str().filter(|g| !g.is_empty()).unwrap_or("Other").into(),
                label: d["label"].as_str().filter(|l| !l.is_empty()).unwrap_or(&key).into(),
                ty: d["type"].as_str().unwrap_or("string").into(),
                default: d["default"].clone(),
                choices: d["choices"]
                    .as_array()
                    .map(|c| c.iter().filter_map(|x| x.as_str().map(String::from)).collect())
                    .unwrap_or_default(),
                min: d["min"].as_f64(),
                max: d["max"].as_f64(),
                key,
            })
        })
        .collect()
}

impl Desc {
    /// `value` as this setting's type, clamped to its range; None when it does not convert.
    pub fn coerce(&self, value: &Value) -> Option<Value> {
        let clamp = |x: f64| x.max(self.min.unwrap_or(f64::MIN)).min(self.max.unwrap_or(f64::MAX));
        let num = || {
            value
                .as_f64()
                .or_else(|| value.as_str().and_then(|s| s.trim().parse::<f64>().ok()))
                .filter(|x| x.is_finite())
        };
        match self.ty.as_str() {
            "bool" => value.as_bool().or_else(|| value.as_str().and_then(|s| s.trim().parse().ok())).map(Value::Bool),
            // USD's whole numbers have 32 bits: a larger one makes the whole layer unreadable.
            "int" => num().map(|x| json!(clamp(x.round()) as i32)),
            "float" => num().map(|x| json!(clamp(x))),
            _ => Some(Value::String(value.as_str().map(String::from).unwrap_or_else(|| value.to_string()))),
        }
    }

    /// Whether `value` equals the default (floats within a relative 1e-6).
    pub fn is_default(&self, value: &Value) -> bool {
        match (self.coerce(value), self.coerce(&self.default)) {
            (Some(Value::Number(a)), Some(Value::Number(b))) if self.ty == "float" => {
                let (a, b) = (a.as_f64().unwrap_or(0.0), b.as_f64().unwrap_or(0.0));
                (a - b).abs() <= 1e-6 * b.abs().max(1.0)
            }
            (a, b) => a == b,
        }
    }

    /// A value as the settings popup shows it.
    pub fn show(&self, value: &Value) -> String {
        match value {
            Value::Number(n) if self.ty == "float" => {
                let x = n.as_f64().unwrap_or(0.0);
                let s = format!("{x:.4}");
                s.trim_end_matches('0').trim_end_matches('.').to_string()
            }
            Value::String(s) => s.clone(),
            other => other.to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hydra::Launch;

    fn defaults() -> Defaults {
        Defaults::from_discover(&json!({"settings": [
            {"key": "prism:geometry:backdrop", "value": "none"},
            {"key": "prism:geometry:backdropShape", "value": "cyclorama"},
            {"key": "prism:geometry:backdropAzimuth", "value": 0.0},
        ]}))
    }

    #[test]
    fn a_files_settings_are_read_and_wrong_ones_are_only_noted() {
        let out = [
            r#"{"geom": {"up": "Y"}}"#,
            r#"{"set": "prism:geometry:backdrop", "value": "light"}"#,
            r#"{"set": "prism:sampling:samples", "value": "many"}"#,
            r#"{"set": "prism:preview:mode", "value": "fast"}"#,
            r#"{"set": "prism:denoise:enabled", "value": null}"#,
            r#"{"set": "prism:device:cacheBudgetGB", "value": 1}"#,
            r#"{"set": "prism:color:view", "value": "a \"quoted\" view"}"#,
            r#"{"set": "prism:nothing", "value": 1.5}"#,
            r#"{"set": "prism:large", "value": 5000000000}"#,
            r#"{"set": "prism:larger", "value": 18446744073709551615}"#,
        ]
        .join("\n");
        let (read, notes) = file_settings(&out);
        let keys: Vec<_> = read.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(keys, ["prism:geometry:backdrop", "prism:sampling:samples", "prism:preview:mode", "prism:nothing"]);
        assert_eq!(notes.len(), 5, "{notes:?}");
        let descs = parse_descriptors(
            r#"[{"key": "prism:geometry:backdrop", "type": "string", "default": "none", "choices": ["none", "light", "dark"]},
            {"key": "prism:sampling:samples", "type": "int", "default": 64},
            {"key": "prism:preview:mode", "type": "string", "default": "pathTraced", "choices": ["pathTraced", "filtered"]}]"#,
        );
        let (taken, notes) = check_file_settings(&read, &descs);
        assert_eq!(
            taken,
            [("prism:geometry:backdrop".to_string(), json!("light")), ("prism:nothing".to_string(), json!(1.5))]
        );
        assert_eq!(notes.len(), 3, "{notes:?}");
        assert_eq!(with_file_defaults(&descs, &taken)[0].default, json!("light"));
        let d = Defaults::default().with_file(&taken);
        assert_eq!((d.backdrop.as_deref(), d.samples), (Some("light"), None));
    }

    #[test]
    fn defaults_are_read_from_discover() {
        let d = defaults();
        assert_eq!(d.backdrop.as_deref(), Some("none"));
        assert_eq!(d.backdrop_shape.as_deref(), Some("cyclorama"));
        assert_eq!(d.backdrop_azimuth, Some(0.0));
        let s = RenderSettings::new(false);
        assert!(!s.backdrop_on(&d));
        assert!(s.attrs().is_empty());
    }

    #[test]
    fn only_changed_backdrop_settings_are_sent() {
        let d = defaults();
        let mut s = RenderSettings::new(false);
        RenderSettings::set(&mut s.backdrop, "none".to_string(), &d.backdrop);
        RenderSettings::set(&mut s.backdrop_shape, "cyclorama".to_string(), &d.backdrop_shape);
        assert!(s.attrs().is_empty());
        RenderSettings::set(&mut s.backdrop, "dark".to_string(), &d.backdrop);
        s.up_z = true;
        let a = s.attrs();
        assert_eq!(a, vec![("prism:geometry:backdrop".to_string(), json!("dark")), (UP_AXIS.to_string(), json!("z"))]);
        assert!(s.backdrop_on(&d));
        RenderSettings::set(&mut s.backdrop_azimuth, 30.0, &d.backdrop_azimuth);
        assert!(s.attrs().contains(&("prism:geometry:backdropAzimuth".to_string(), json!(30.0))));
        assert!(RenderSettings::usda(&s.attrs()).contains("float prism:geometry:backdropAzimuth = 30.0"));
        assert!(RenderSettings::usda(&s.attrs()).contains("string prism:geometry:backdrop = \"dark\""));
        // A scene may have settings of its own under `/Render`.
        let layer = RenderSettings::usda(&s.attrs());
        assert!(layer.contains("def Scope \"__HydraHost\"") && layer.matches("def Scope").count() == 1, "{layer}");
    }

    #[test]
    fn a_setting_keeps_its_type_whatever_it_looks_like() {
        let set = |v: Value| vec![("prism:x".to_string(), v)];
        let layer = |v: Value| {
            RenderSettings::usda(&set(v))
                .lines()
                .find_map(|l| l.trim().split_once(" prism:x = ").map(|(ty, v)| format!("{ty} {v}")))
                .unwrap()
        };
        assert_eq!(layer(json!(true)), "bool true");
        assert_eq!(layer(json!(-3)), "int -3");
        assert_eq!(layer(json!(30.0)), "float 30.0");
        assert_eq!(layer(json!(1e-7)), "float 1e-7");
        for (text, written) in [
            ("709", r#"string "709""#),
            ("true", r#"string "true""#),
            ("", r#"string """#),
            (r#"..\new "a".ocio"#, r#"string "..\\new \"a\".ocio""#),
        ] {
            assert_eq!(layer(json!(text)), written);
        }
        let start = |v: Value| {
            Launch { renderer: "r".into(), scene: "s".into(), settings: set(v), extra: vec![] }.args().pop().unwrap()
        };
        assert_eq!(
            [start(json!(30.0)), start(json!(2)), start(json!("a b"))],
            ["prism:x=30.0", "prism:x=2", "prism:x=a b"]
        );
    }

    #[test]
    fn window_overrides_are_typed_and_dropped_at_the_default() {
        let d = parse_descriptors(&json!([
            {"key": "prism:sampling:seed", "group": "Sampling", "label": "Seed", "type": "int", "default": 0, "min": 0},
            {"key": "prism:paths:maxDepth", "group": "Paths", "label": "Depth", "type": "float", "default": 8.0, "max": 64.0},
            {"key": "prism:sampling:samples", "group": "Sampling", "label": "Samples", "type": "int", "default": 64},
        ]).to_string());
        assert_eq!(d.len(), 3);
        let mut s = RenderSettings::new(false);
        s.put(&d[0], Some(json!("-5")));
        assert!(s.get("prism:sampling:seed").is_none(), "clamped to the minimum, which is the default");
        s.put(&d[1], Some(json!("100")));
        assert_eq!(s.get("prism:paths:maxDepth"), Some(json!(64.0)));
        assert!(RenderSettings::usda(&s.attrs()).contains("float prism:paths:maxDepth = 64.0"));
        s.put(&d[0], Some(json!("99999999999")));
        assert_eq!(s.get("prism:sampling:seed"), Some(json!(i32::MAX)));
        s.put(&d[2], Some(json!(16)));
        assert_eq!(s.samples, Some(16));
        s.put(&d[2], Some(json!(64)));
        assert_eq!(s.samples, None);
        s.clear_all();
        assert!(s.attrs().is_empty());
    }
}
