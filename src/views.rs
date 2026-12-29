//! The displays and views of the colour config in force, as the host lists them.

use serde_json::Value;

#[derive(Clone, Debug, PartialEq)]
pub struct Display {
    pub name: String,
    pub default_view: String,
    pub views: Vec<String>,
}

/// Empty until the host has answered, and with a host that cannot list them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ViewList {
    pub default_display: String,
    pub displays: Vec<Display>,
}

/// One entry of a list: `current` is the one in force, `available` is false for a name the config lacks.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub name: String,
    pub current: bool,
    pub available: bool,
}

fn same(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

impl ViewList {
    pub fn from_reply(reply: &Value) -> Self {
        let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
        let list = |v: &Value| v.as_array().cloned().unwrap_or_default();
        Self {
            default_display: text(&reply["defaultDisplay"]),
            displays: list(&reply["displays"])
                .iter()
                .map(|d| Display {
                    name: text(&d["name"]),
                    default_view: text(&d["defaultView"]),
                    views: list(&d["views"]).iter().map(text).collect(),
                })
                .collect(),
        }
    }

    /// The display named, or the config's default for no name.
    fn display(&self, name: &str) -> Option<&Display> {
        let name = if name.is_empty() { &self.default_display } else { name };
        self.displays.iter().find(|d| same(&d.name, name))
    }

    pub fn has_display(&self, name: &str) -> bool {
        self.display(name).is_some()
    }

    pub fn displays_for(&self, display: &str) -> Vec<Entry> {
        let now = self.display(display).map(|d| d.name.as_str());
        let mut out: Vec<Entry> = self
            .displays
            .iter()
            .map(|d| Entry { name: d.name.clone(), current: now == Some(d.name.as_str()), available: true })
            .collect();
        if now.is_none() && !display.is_empty() {
            out.push(Entry { name: display.into(), current: true, available: false });
        }
        out
    }

    /// What shows with neither a display nor a view named.
    pub fn unnamed_view(&self) -> Option<&str> {
        self.display("").map(|d| d.default_view.as_str())
    }

    /// The views of the display in force (the default display's when the config lacks it), the one in force marked.
    pub fn views_for(&self, display: &str, view: &str) -> Vec<Entry> {
        let Some(d) = self.display(display).or_else(|| self.display("")) else { return Vec::new() };
        // The host's default is the view PrismRT writes: Un-tone-mapped with the built-in config.
        let shown = if view.is_empty() { d.default_view.as_str() } else { view };
        let mut out: Vec<Entry> =
            d.views.iter().map(|v| Entry { name: v.clone(), current: same(v, shown), available: true }).collect();
        if !view.is_empty() && !out.iter().any(|c| c.current) {
            out.push(Entry { name: view.into(), current: true, available: false });
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const PLAIN: &str = "Un-tone-mapped";

    fn list() -> ViewList {
        ViewList::from_reply(&json!({
            "defaultDisplay": "sRGB",
            "displays": [
                { "name": "sRGB", "defaultView": PLAIN, "views": ["Film", PLAIN, "Raw"] },
                { "name": "P3", "defaultView": "Film P3", "views": ["Film P3", "Raw"] },
            ],
        }))
    }

    fn current(c: &[Entry]) -> Vec<(&str, bool)> {
        c.iter().filter(|c| c.current).map(|c| (c.name.as_str(), c.available)).collect()
    }

    #[test]
    fn the_view_in_force_is_marked() {
        let l = list();
        assert_eq!(current(&l.views_for("", "")), [(PLAIN, true)]);
        assert_eq!(current(&l.views_for("P3", "")), [("Film P3", true)]);
        // A config of one's own, with nothing named: the default display's own view is in force.
        let own = ViewList::from_reply(
            &json!({ "defaultDisplay": "sRGB", "displays": [{ "name": "sRGB", "defaultView": "Film", "views": ["Film", PLAIN] }] }),
        );
        assert_eq!(current(&own.views_for("", "")), [("Film", true)]);
        assert_eq!(current(&l.views_for("", "raw")), [("Raw", true)]);
        assert_eq!(current(&l.displays_for("")), [("sRGB", true)]);
        assert_eq!(current(&l.displays_for("p3")), [("P3", true)]);
    }

    #[test]
    fn a_name_the_config_lacks_stays_in_the_list() {
        let l = list();
        let views = l.views_for("", "Filmic");
        assert_eq!(views.len(), 4);
        assert_eq!(current(&views), [("Filmic", false)]);
        assert_eq!(current(&l.displays_for("Rec.2100")), [("Rec.2100", false)]);
        // The default display's views are still on offer.
        assert_eq!(l.views_for("Rec.2100", "").len(), 3);
    }

    #[test]
    fn no_list_no_choices() {
        let l = ViewList::from_reply(&json!({ "ok": false }));
        assert!(l.views_for("", "Raw").is_empty() && l.displays.is_empty());
    }
}
