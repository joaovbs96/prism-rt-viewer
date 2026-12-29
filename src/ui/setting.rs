//! One render setting: its name, its value and the control that changes it.

use crate::app::app;
use crate::picture::{self, Size};
use crate::settings::Desc;
use crate::theme::{self, Pal};
use crate::ui::controls::{Items, cell, digits, drop_button, segmented, switch, ts};
use crate::views::Entry;
use crate::window::S;
use rune::{Color, El, TextEdit, Tx, el, text_input};
use serde_json::{Value, json};

pub const WIDTH_KEY: &str = "size-width";
pub const HEIGHT_KEY: &str = "size-height";

/// The typed width and height edit as a setting's number does.
pub fn side_desc(key: &str, name: &str) -> Desc {
    let (min, max) = (picture::LIMITS.0 as f64, picture::LIMITS.1 as f64);
    Desc {
        key: key.into(),
        group: String::new(),
        label: name.into(),
        ty: "int".into(),
        default: json!(0),
        choices: Vec::new(),
        min: Some(min),
        max: Some(max),
    }
}

/// A setting's value from the window: the override replaces the delegate's default, or goes when equal to it.
pub fn put_setting(d: &Desc, value: Option<Value>) {
    let mut st = app().settings();
    st.put(d, value);
    app().apply_settings(st);
}

/// Applies the number or text being typed, if any.
pub fn commit_edit(s: &mut S) {
    let Some((key, edit)) = s.all_edit.take() else { return };
    if key == WIDTH_KEY || key == HEIGHT_KEY {
        let n = side_desc(&key, "").coerce(&Value::String(edit.text.clone())).and_then(|v| v.as_u64());
        let now = app().core.lock().unwrap().size();
        if let (Some(n), Size::Custom(w, h)) = (n, now) {
            let n = n as u32;
            app().set_size(if key == WIDTH_KEY {
                Size::Custom(picture::side(n, h), h)
            } else {
                Size::Custom(w, picture::side(n, w))
            });
        }
        return;
    }
    let d = app().core.lock().unwrap().descriptors.iter().find(|d| d.key == key).cloned();
    if let Some(d) = d {
        if let Some(v) = d.coerce(&Value::String(edit.text.clone())) {
            put_setting(&d, Some(v));
        }
    }
}

/// What a choice is called on screen; the value of the setting stays as it is.
pub fn choice_name(key: &str, value: &str) -> String {
    match (key, value) {
        ("prism:preview:mode", "filtered") => "Filtered",
        ("prism:preview:mode", "pathTraced") => "Path traced",
        _ => value,
    }
    .into()
}

/// A setting's label without the bracket that only lists its choices: the control beside it shows them.
pub fn setting_label(d: &Desc) -> String {
    // These two are lists: what an empty name stands for needs no words.
    if matches!(d.key.as_str(), "prism:color:display" | "prism:color:view") {
        return d.label.split(" (").next().unwrap_or_default().into();
    }
    if let Some((name, bracket)) = d.label.split_once(" (").and_then(|(n, rest)| rest.strip_suffix(')').map(|b| (n, b)))
    {
        let listed = bracket.split(';').next().unwrap_or_default();
        if !d.choices.is_empty() && listed.split(',').all(|w| d.choices.iter().any(|c| c == w.trim())) {
            return name.into();
        }
    }
    d.label.clone()
}

/// The editor for one setting: a switch, choices, or a value field that edits on click.
pub fn setting_editor(s: &S, p: &Pal, d: &Desc, value: &Value) -> El {
    let key = d.key.clone();
    if d.ty == "bool" {
        let on = value.as_bool().unwrap_or(false);
        let dd = d.clone();
        return switch(p, format!("ed-{key}"), d.label.clone(), on, move |s, _| {
            commit_edit(s);
            put_setting(&dd, Some(Value::Bool(!on)));
        });
    }
    if let Some(choices) = listed(&d.key) {
        let now = choices.iter().find(|c| c.current).map(choice_label).unwrap_or_default();
        return pick_button(s, p, format!("ed-{key}"), key, setting_label(d), now, &choices).w(190.0);
    }
    let shown = d.show(value);
    if !d.choices.is_empty() {
        let short = d.choices.len() <= 4 && d.choices.iter().map(|c| c.len()).sum::<usize>() <= 30;
        if short {
            let cells = d.choices.iter().map(|c| {
                let (dd, cv) = (d.clone(), c.clone());
                cell(choice_name(&d.key, c), *c == shown, move |s, _| {
                    commit_edit(s);
                    put_setting(&dd, Some(Value::String(cv.clone())));
                })
            });
            return segmented(p, "choice", false, cells).key(format!("ed-{key}"));
        }
        let open = s.all_menu.as_deref() == Some(key.as_str());
        let k2 = key.clone();
        return drop_button(
            p,
            format!("ed-{key}"),
            format!("{} {}", setting_label(d), choice_name(&d.key, &shown)),
            choice_name(&d.key, &shown),
            open,
        )
        .w(190.0)
        .on_press(move |s: &mut S, _: &mut Tx| {
            commit_edit(s);
            s.all_menu = if s.all_menu.as_deref() == Some(k2.as_str()) { None } else { Some(k2.clone()) };
        });
    }
    value_field(s, p, d, shown, 190.0)
}

/// A number or text, typed after a click on it; Return applies it.
pub fn value_field(s: &S, p: &Pal, d: &Desc, shown: String, width: f32) -> El {
    let key = d.key.clone();
    let editing = s.all_edit.as_ref().filter(|(k, _)| *k == key);
    let boxed = |inner: El| {
        el().key(format!("ed-{key}"))
            .h(28.0)
            .w(width)
            .px(10.0)
            .center_y()
            .radius(6.0)
            .border(1.0, p.border)
            .child(inner)
    };
    match editing {
        Some((_, edit)) => boxed(
            text_input(edit, ts(12.0, 400.0))
                .single_line()
                .key("value-input")
                .label(setting_label(d))
                .w_full()
                .color(p.text)
                .on_edit_opt(|s: &mut S| s.all_edit.as_mut().map(|e| &mut e.1))
                .on_submit(|s: &mut S, _: &mut Tx| commit_edit(s)),
        )
        .border(1.0, Color::srgb(theme::DOT_REFINING)),
        None => {
            let start = shown.clone();
            boxed(el().grow(1.0).child(digits(shown, p.text).truncate()))
                .role("button")
                .label(format!("Edit {}", d.label))
                .focusable(true)
                .hover(p.hover)
                .on_press(move |s: &mut S, tx: &mut Tx| {
                    commit_edit(s);
                    s.all_menu = None;
                    let mut e = TextEdit::new(start.clone());
                    e.anchor = 0;
                    e.focus = e.text.len();
                    e.focused = true;
                    s.all_edit = Some((key.clone(), e));
                    tx.focus("value-input", false);
                })
        }
    }
}

pub const VIEW_KEY: &str = "prism:color:view";
pub const DISPLAY_KEY: &str = "prism:color:display";

/// The names on offer for Display and View; None for another setting, and until the host has listed them.
pub fn listed(key: &str) -> Option<Vec<Entry>> {
    let c = app().core.lock().unwrap();
    let choices = match key {
        VIEW_KEY => c.views.views_for(&c.in_force(DISPLAY_KEY), &c.in_force(VIEW_KEY)),
        DISPLAY_KEY => c.views.displays_for(&c.in_force(DISPLAY_KEY)),
        _ => return None,
    };
    (!choices.is_empty()).then_some(choices)
}

pub fn choice_label(c: &Entry) -> String {
    if c.available { c.name.clone() } else { format!("{} (not available)", c.name) }
}

/// The button of a list of names; `menu` is what `all_menu` holds while the list is open.
pub fn pick_button(s: &S, p: &Pal, key: String, menu: String, title: String, shown: String, choices: &[Entry]) -> El {
    let open = s.all_menu.as_deref() == Some(menu.as_str());
    let at = choices.iter().position(|c| c.current).unwrap_or(0);
    drop_button(p, key, format!("{title} {shown}"), shown.clone(), open).help(shown).on_press(
        move |s: &mut S, tx: &mut Tx| {
            commit_edit(s);
            let open = s.all_menu.as_deref() != Some(menu.as_str());
            s.all_menu = open.then(|| menu.clone());
            if open {
                tx.focus(format!("choice-{at}"), false);
            }
        },
    )
}

/// The list's items for Display or View.
pub fn name_items(key: &'static str, choices: Vec<Entry>) -> Items {
    choices
        .into_iter()
        .map(|c| {
            let label = choice_label(&c);
            // A name the config lacks is only there to be seen.
            let pick: Box<dyn Fn()> = match (c.available, key) {
                (false, _) => Box::new(|| {}),
                (true, VIEW_KEY) => Box::new(move || pick_view(&c.name)),
                (true, _) => Box::new(move || pick_display(&c.name)),
            };
            (label, c.current, pick, "")
        })
        .collect()
}

pub fn described(key: &str) -> Option<Desc> {
    app().core.lock().unwrap().descriptors.iter().find(|d| d.key == key).cloned()
}

pub fn unset(d: &Desc) -> bool {
    d.default.as_str() == Some("")
}

fn pick_view(name: &str) {
    let Some(d) = described(VIEW_KEY) else { return };
    let (display, fallback) = {
        let c = app().core.lock().unwrap();
        let display = c.in_force(DISPLAY_KEY);
        let fallback = (!c.views.has_display(&display)).then(|| c.views.default_display.clone());
        (display, fallback)
    };
    // The list was the default display's: take that display too.
    if let (Some(to), Some(dd)) = (fallback, described(DISPLAY_KEY)) {
        put_setting(&dd, Some(Value::String(to)));
    }
    // With nothing named at all, the default view is what shows already.
    let plain = app().core.lock().unwrap().views.unnamed_view() == Some(name) && display.is_empty() && unset(&d);
    put_setting(&d, (!plain).then(|| Value::String(name.into())));
}

fn pick_display(name: &str) {
    let Some(d) = described(DISPLAY_KEY) else { return };
    let default = unset(&d) && name == app().core.lock().unwrap().views.default_display;
    put_setting(&d, (!default).then(|| Value::String(name.into())));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_label_loses_the_bracket_that_only_lists_the_choices() {
        let shown = |label: &str, choices: &[&str]| {
            let choices = choices.iter().map(|c| c.to_string()).collect();
            setting_label(&Desc {
                key: String::new(),
                group: String::new(),
                label: label.into(),
                ty: "string".into(),
                default: Value::Null,
                choices,
                min: None,
                max: None,
            })
        };
        assert_eq!(shown("Preview shading (filtered, pathTraced)", &["filtered", "pathTraced"]), "Preview shading");
        assert_eq!(shown("Backdrop up axis (y, z; hosts pass the stage's)", &["y", "z"]), "Backdrop up axis");
        assert_eq!(shown("Direct clamp (0 off)", &[]), "Direct clamp (0 off)");
        assert_eq!(
            shown("Denoise quality (of the last pass)", &["fast", "high"]),
            "Denoise quality (of the last pass)"
        );
        assert_eq!(shown("Samples", &["1"]), "Samples");
    }

    #[test]
    fn choices_are_named_on_screen_and_keep_their_values() {
        let shown = ["filtered", "pathTraced"].map(|v| choice_name("prism:preview:mode", v));
        assert_eq!(shown, ["Filtered", "Path traced"]);
        assert_eq!(choice_name("prism:geometry:backdrop", "light"), "light");
    }
}
