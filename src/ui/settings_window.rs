//! The window with every render setting, by group and with a search.

use crate::app::app;
use crate::settings::{Desc, RenderSettings};
use crate::theme::{self, Pal};
use crate::ui::HEADER_H;
use crate::ui::controls::{
    bold, choice_list, icon_button, label, muted, outline_button, over_window, popup, small_icon_button, ts,
};
use crate::ui::icons::{CLOSE, ICON_BESIDE, ICON_SMALL, RESTORE, SEARCH, icon};
use crate::ui::setting::{
    DISPLAY_KEY, VIEW_KEY, choice_name, commit_edit, listed, name_items, put_setting, setting_editor, setting_label,
    unset,
};
use crate::window::S;
use rune::{Color, El, ScrollSpec, TextEdit, Tx, col, el, row, text, text_input};
use serde_json::Value;

const ALL_W: f32 = 760.0;
const ALL_H: f32 = 540.0;

pub fn open_all_settings(s: &mut S) {
    s.menu = None;
    s.all_open = true;
    s.all_edit = None;
    s.all_menu = None;
}

fn matches(d: &Desc, query: &str) -> bool {
    let hay = format!("{} {} {}", d.label, d.key, d.group).to_lowercase();
    query.to_lowercase().split_whitespace().all(|w| hay.contains(w))
}

/// The setting is not as it was when the scene opened.
fn differs_from(st: &RenderSettings, opened: &RenderSettings, d: &Desc) -> bool {
    let set = |s: &RenderSettings| s.get(&d.key).filter(|v| !d.is_default(v));
    set(st) != set(opened)
}

fn setting_row(s: &S, p: &Pal, st: &RenderSettings, opened: &RenderSettings, d: &Desc) -> El {
    let value = st.get(&d.key).unwrap_or_else(|| d.default.clone());
    let changed = differs_from(st, opened, d);
    let range = match (d.min, d.max) {
        (Some(a), Some(b)) => format!("\nRange: {a} to {b}"),
        (Some(a), None) => format!("\nAt least {a}"),
        (None, Some(b)) => format!("\nAt most {b}"),
        _ => String::new(),
    };
    let default = if unset(d) && matches!(d.key.as_str(), DISPLAY_KEY | VIEW_KEY) {
        "not set".into()
    } else {
        d.show(&d.default)
    };
    let help = format!("{}\nDefault: {default}{range}", d.key);
    let reset = if changed {
        let (dd, was) = (d.clone(), opened.get(&d.key));
        let shown = d.show(&was.clone().unwrap_or_else(|| d.default.clone()));
        small_icon_button(p, "reset", "Reset", RESTORE, 28.0, move |s: &mut S, _: &mut Tx| {
            commit_edit(s);
            put_setting(&dd, was.clone());
        })
        .key(format!("reset-{}", d.key))
        .help(format!("Back to the value the scene opened with: {shown}"))
    } else {
        el().w(28.0)
    };
    row()
        .key(format!("row-{}", d.key))
        .w_full()
        .min_h(44.0)
        .py(6.0)
        .gap(12.0)
        .center_y()
        .child(
            col()
                .grow(1.0)
                .shrink()
                .gap(2.0)
                .help(help)
                .child(text(setting_label(d)).font(ts(12.0, if changed { 600.0 } else { 400.0 })).color(p.text).wrap())
                .child(text(d.key.clone()).font(ts(10.5, 400.0).mono()).color(p.muted).truncate()),
        )
        .child(setting_editor(s, p, d, &value))
        .child(reset)
}

/// Every render setting the delegate describes, a tab per group, with a search across all of them.
/// Edits apply at once, as the quick settings do: only values that differ from the defaults are sent.
pub fn all_settings(
    s: &S,
    p: &Pal,
    st: &RenderSettings,
    (target, tip): (RenderSettings, &str),
    descs: &[Desc],
    window: (f32, f32),
) -> El {
    // In the window's middle, but never over the header, where the window's own buttons are drawn over everything.
    let (w, h) = (ALL_W.min(window.0 - 24.0), ALL_H.min(window.1 - HEADER_H - 24.0));
    let top = (2.0 * (HEADER_H + 12.0) + h - window.1).max(0.0);
    let query = s.all_search.text.trim();
    let mut groups: Vec<&str> = Vec::new();
    for d in descs {
        if !groups.contains(&d.group.as_str()) {
            groups.push(&d.group);
        }
    }
    let tab =
        if groups.contains(&s.all_tab.as_str()) { &s.all_tab } else { groups.first().copied().unwrap_or_default() };
    let mut tabs = col().key("all-tabs").w(170.0).h_full().padding(8.0).gap(2.0).scroll(ScrollSpec::default());
    for g in &groups {
        let of_group = || descs.iter().filter(|d| d.group == *g);
        let n = of_group().filter(|d| query.is_empty() || matches(d, query)).count();
        let changed = of_group().filter(|d| differs_from(st, &target, d)).count();
        tabs = tabs.child(settings_tab(p, g, query.is_empty() && *g == tab, n, changed));
    }
    let dialog = popup(p, "all-settings", 10.0)
        .role("dialog")
        .label("Render settings")
        .modal(true, |s: &mut S| {
            s.all_open = false;
            s.all_edit = None;
            s.all_menu = None;
        })
        .w(w)
        .h(h)
        .clip_rounded(10.0)
        .child(settings_title(s, p))
        .child(el().w_full().h(1.0).fill(p.border))
        .child(
            row()
                .key("all-body")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .child(tabs)
                .child(el().w(1.0).h_full().fill(p.border))
                .child(settings_list(s, p, st, &target, descs, tab, query)),
        )
        .child(el().w_full().h(1.0).fill(p.border))
        .child(settings_footer(p, st, &target, tip));
    let mut wrap = over_window(p, "all-backdrop", top, dialog);
    if let Some(d) = s.all_menu.as_ref().and_then(|k| descs.iter().find(|d| d.key == *k)) {
        wrap = wrap.child(setting_choices(p, st, d));
    }
    wrap
}

/// The settings window's name, its search and its close button.
fn settings_title(s: &S, p: &Pal) -> El {
    let search = row()
        .key("all-search")
        .h(30.0)
        .w(260.0)
        .px(10.0)
        .gap(8.0)
        .center_y()
        .radius(6.0)
        .border(1.0, p.border)
        .child(icon(SEARCH, p.muted, ICON_SMALL))
        .child(
            text_input(&s.all_search, ts(12.0, 400.0))
                .single_line()
                .key("all-search-input")
                .label("Search settings")
                .grow(1.0)
                .color(p.text)
                .placeholder("Search settings", p.muted)
                .on_edit(|s: &mut S| &mut s.all_search),
        );
    row()
        .key("all-title")
        .h(52.0)
        .w_full()
        .pl(16.0)
        .pr(10.0)
        .gap(12.0)
        .center_y()
        .child(bold("Render settings", 13.0, p))
        .child(el().grow(1.0))
        .child(search)
        .child(icon_button(p, "all-close", "Close", CLOSE, |s: &mut S, _| {
            commit_edit(s);
            s.all_open = false;
        }))
}

/// One group: `found` settings match the search, `changed` differ from how the scene was opened.
fn settings_tab(p: &Pal, group: &str, active: bool, found: usize, changed: usize) -> El {
    let name = group.to_string();
    row()
        .key(format!("tab-{group}"))
        .role("tab")
        .label(group.to_string())
        .focusable(true)
        .h(30.0)
        .px(10.0)
        .gap(6.0)
        .center_y()
        .radius(6.0)
        .fill(if active { p.surface2 } else { Color::TRANSPARENT })
        .hover(p.hover)
        .opacity(if found == 0 { 0.45 } else { 1.0 })
        .on_press(move |s: &mut S, _: &mut Tx| {
            commit_edit(s);
            s.all_menu = None;
            s.all_tab = name.clone();
            s.all_search = TextEdit::default();
        })
        .child(
            el().grow(1.0).shrink().child(
                text(group.to_string()).font(ts(12.0, if active { 600.0 } else { 400.0 })).color(p.text).truncate(),
            ),
        )
        .child(if changed > 0 {
            el().size(6.0, 6.0).radius(3.0).fill(Color::srgb(theme::ACCENT)).help(format!("{changed} changed"))
        } else {
            el()
        })
}

/// The settings of the open tab, or those the search finds under the name of their group.
fn settings_list(
    s: &S,
    p: &Pal,
    st: &RenderSettings,
    target: &RenderSettings,
    descs: &[Desc],
    tab: &str,
    query: &str,
) -> El {
    let mut list = col().key("all-list").grow(1.0).h_full().px(16.0).py(6.0).scroll(ScrollSpec::default());
    if descs.is_empty() {
        list = list.child(el().pt(12.0).child(muted("PrismRT reports its settings once a scene renders.", 12.0, p)));
    } else if query.is_empty() {
        for d in descs.iter().filter(|d| d.group == tab) {
            list = list.child(setting_row(s, p, st, target, d)).child(el().w_full().h(1.0).fill(p.border).opacity(0.5));
        }
    } else {
        let found: Vec<&Desc> = descs.iter().filter(|d| matches(d, query)).collect();
        if found.is_empty() {
            list =
                list.child(el().pt(12.0).child(muted(format!("No setting matches \u{201c}{query}\u{201d}."), 12.0, p)));
        }
        let mut group = "";
        for d in found {
            if d.group != group {
                group = &d.group;
                list = list.child(el().pt(10.0).pb(2.0).child(muted(group, 12.0, p)));
            }
            list = list.child(setting_row(s, p, st, target, d)).child(el().w_full().h(1.0).fill(p.border).opacity(0.5));
        }
    }
    list
}

fn settings_footer(p: &Pal, st: &RenderSettings, target: &RenderSettings, tip: &str) -> El {
    row()
        .key("all-footer")
        .h(48.0)
        .w_full()
        .px(16.0)
        .gap(12.0)
        .center_y()
        .child(muted("Bold settings differ from how the scene was opened.", 12.0, p))
        .child(el().grow(1.0))
        .child(if st.differs(target) || app().core.lock().unwrap().size.is_some() {
            outline_button(p, "all-reset")
                .px(12.0)
                .gap(8.0)
                .label("Reset changes")
                .help(tip)
                .on_press(|s: &mut S, _: &mut Tx| {
                    s.all_edit = None;
                    app().reset_settings();
                })
                .child(icon(RESTORE, p.text, ICON_BESIDE))
                .child(label("Reset changes", p))
        } else {
            el()
        })
}

/// The choice list of a setting with many choices, under its button.
fn setting_choices(p: &Pal, st: &RenderSettings, d: &Desc) -> El {
    let anchor = format!("ed-{}", d.key);
    if let Some(choices) = listed(&d.key) {
        let key = if d.key == VIEW_KEY { VIEW_KEY } else { DISPLAY_KEY };
        choice_list(p, anchor, 280.0, name_items(key, choices))
    } else {
        let shown = d.show(&st.get(&d.key).unwrap_or_else(|| d.default.clone()));
        let items = d
            .choices
            .iter()
            .map(|c| {
                let (dd, cv) = (d.clone(), c.clone());
                let pick: Box<dyn Fn()> = Box::new(move || put_setting(&dd, Some(Value::String(cv.clone()))));
                (choice_name(&d.key, c), *c == shown, pick, "")
            })
            .collect();
        choice_list(p, anchor, 190.0, items)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Cx, Env, Runtime};

    #[test]
    fn all_settings_resets_and_marks_against_how_the_scene_opened() {
        let _app = crate::testing::one_app();
        fn page(s: &S, cx: &mut Cx<S>) -> El {
            let opened = RenderSettings { samples: Some(8), ..RenderSettings::new(false) };
            let st =
                RenderSettings { samples: Some(if s.all_search.text.is_empty() { 8 } else { 64 }), ..opened.clone() };
            let samples = Desc {
                key: "prism:sampling:samples".into(),
                group: "Sampling".into(),
                label: "Samples".into(),
                ty: "int".into(),
                default: serde_json::json!(2048),
                choices: Vec::new(),
                min: None,
                max: None,
            };
            assert_eq!(differs_from(&st, &opened, &samples), !s.all_search.text.is_empty());
            all_settings(s, &Pal::new(true), &st, (opened, "tip"), &[samples], cx.window_size())
        }
        let mut rt = Runtime::new(crate::window::init(), page, (900.0, 700.0), Env::new(true, 1.0));
        rt.frame(0.0);
        let has = |rt: &Runtime<S>, key: &str| rt.elements().iter().any(|e| e.key.as_deref() == Some(key));
        // --spp alone is how the scene opened: nothing is marked, and there is nothing to reset.
        assert!(!has(&rt, "all-reset") && !has(&rt, "reset-prism:sampling:samples"));
        rt.update(|s, _| s.all_search.text = "Samples".into());
        rt.frame(1.0);
        assert!(has(&rt, "all-reset") && has(&rt, "reset-prism:sampling:samples"));
    }

    #[test]
    fn the_settings_window_stays_below_the_header() {
        let _app = crate::testing::one_app();
        fn page(s: &S, cx: &mut Cx<S>) -> El {
            let descs = crate::settings::parse_descriptors(
                r#"[{"key": "prism:preview:minScale", "type": "float", "default": 0.25}]"#,
            );
            all_settings(
                s,
                &Pal::new(true),
                &RenderSettings::new(false),
                (RenderSettings::new(false), ""),
                &descs,
                cx.window_size(),
            )
        }
        for (size, at) in
            [((1280.0, 800.0), [260.0, 130.0]), ((900.0, 620.0), [70.0, 64.0]), ((640.0, 480.0), [12.0, 64.0])]
        {
            let mut rt = Runtime::new(crate::window::init(), page, size, Env::new(true, 1.0));
            rt.frame(0.0);
            let all = rt.elements();
            let of = |key: &str| {
                all.iter().find(|e| e.key.as_deref() == Some(key)).unwrap_or_else(|| panic!("no {key}")).rect
            };
            let [x, y, w, h] = of("all-settings");
            assert_eq!([x, y], at, "{size:?}");
            assert!(x + w <= size.0 - 12.0 && y + h <= size.1 - 12.0, "{size:?}: {:?}", [x, y, w, h]);
            for key in ["all-search", "all-close", "all-footer", "row-prism:preview:minScale"] {
                let r = of(key);
                assert!(
                    r[0] >= x && r[0] + r[2] <= x + w && r[1] >= y && r[1] + r[3] <= y + h,
                    "{size:?}: {key} at {r:?}"
                );
            }
        }
    }
}
