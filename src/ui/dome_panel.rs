//! The window of the dome light.

use crate::app::app;
use crate::dome::{self, DomeEdit};
use crate::theme::Pal;
use crate::ui::controls::{Dial, bold, digits, label, muted, outline_button, slider, small_icon_button, ts};
use crate::ui::file_dialogs::dialog_failed;
use crate::ui::icons::{CLOSE, ICON_BESIDE, RESTORE, icon};
use crate::ui::within_reach;
use crate::window::S;
use rune::{El, FileDialogOptions, Phase, Tx, col, el, row, text};

const DOME_W: f32 = 320.0;

/// A slider of the dome light and its value as `shown`; `get` and `set` reach the value in the edit state.
fn dome_slider(
    p: &Pal,
    key: &'static str,
    name: &str,
    dial: Dial,
    shown: String,
    get: fn(&DomeEdit) -> f32,
    set: fn(&mut DomeEdit, f32),
) -> El {
    let step = dial.step;
    let drag = move |_: &mut S, _: &mut rune::Drag, v: f32| {
        let v = (v / step).round() * step;
        // Against the value in force, which may be newer than the one this view was built with.
        let now = app().core.lock().unwrap().dome.as_ref().map(get);
        if now.is_some_and(|now| (v - now).abs() > f32::EPSILON) {
            app().dome_edit(move |e| set(e, v));
        }
    };
    let bar = slider(p, key, name, dial, drag, move |v| app().dome_edit(move |e| set(e, v)));
    col()
        .key(format!("{key}-control"))
        .gap(6.0)
        .child(muted(name, 12.0, p))
        .child(row().gap(10.0).center_y().child(bar).child(digits(shown, p.muted).w(56.0)))
}

fn texture_dialog(_: &mut S, tx: &mut Tx) {
    let exts: Vec<String> = dome::TEXTURE_EXT.iter().map(|s| s.to_string()).collect();
    let opts = FileDialogOptions {
        title: "Dome light texture".into(),
        filters: vec![("Environment images".into(), exts)],
        ..Default::default()
    };
    tx.open_file(opts, |_: &mut S, res, _| match res {
        Ok(Some(p)) => match p.to_str() {
            Some(f) => {
                let f = f.to_string();
                app().dome_edit(move |e| e.file = f);
            }
            // The host gets the name in a message, which is Unicode.
            None => dialog_failed("Open", &format!("{} is not valid Unicode. Rename it or its folder", p.display())),
        },
        Ok(None) => {}
        Err(e) => dialog_failed("Open", &e.to_string()),
    });
}

/// The dome light dialog: a small floating window, not modal, moved by its title bar.
pub fn dome_panel(s: &S, p: &Pal, dome: Option<&DomeEdit>) -> El {
    let place = within_reach(s, s.dome_pos.unwrap_or([16.0, 72.0]), DOME_W);
    let title = row()
        .key("dome-title")
        .h(36.0)
        .w_full()
        .px(12.0)
        .gap(8.0)
        .center_y()
        .on_drag(move |s: &mut S, d: &mut rune::Drag, _: &mut Tx| {
            if d.phase == Phase::Down {
                d.data_xy = place;
            }
            s.dome_pos = Some(within_reach(s, [d.data_xy[0] + d.dx, d.data_xy[1] + d.dy], DOME_W));
        })
        .child(bold("Dome light", 12.0, p))
        .child(el().grow(1.0))
        .child(small_icon_button(p, "dome-close", "Close", CLOSE, 24.0, |s: &mut S, _| s.dome_open = false));
    let mut body = col().key("dome-body").w_full().padding(14.0).gap(14.0);
    match dome.filter(|d| d.present()) {
        None => {
            body = body.child(muted("This scene has no dome light.", 12.0, p)).child(
                outline_button(p, "dome-add")
                    .px(12.0)
                    .label("Add dome light")
                    .on_press(|_: &mut S, _: &mut Tx| app().dome_edit(|d| d.created = true))
                    .child(label("Add dome light", p)),
            );
        }
        Some(d) => {
            let prim = d.base.as_ref().map(|b| b.path.clone()).unwrap_or_else(|| dome::NEW_PRIM.to_string());
            let file = if d.file.is_empty() { "None".to_string() } else { dome::file_name(&d.file) };
            let dial = |value: f32, range: (f32, f32), step: f32| Dial { value, range, step };
            let axis = if d.up_z { "Rotation about Z" } else { "Rotation about Y" };
            body = body
                .child(
                    el().max_w(DOME_W - 28.0).child(text(prim).font(ts(11.0, 400.0).mono()).color(p.muted).truncate()),
                )
                .child(dome_slider(
                    p,
                    "dome-intensity",
                    "Intensity",
                    dial(d.intensity, dome::RANGE_INTENSITY, 0.01),
                    format!("{:.2}", d.intensity),
                    |e| e.intensity,
                    |e, v| e.intensity = v,
                ))
                .child(dome_slider(
                    p,
                    "dome-exposure",
                    "Exposure",
                    dial(d.exposure, dome::RANGE_EXPOSURE, 0.05),
                    format!("{:.2} EV", d.exposure),
                    |e| e.exposure,
                    |e, v| e.exposure = v,
                ))
                .child(dome_slider(
                    p,
                    "dome-rotation",
                    axis,
                    dial(d.rotation, dome::RANGE_ROTATION, 1.0),
                    format!("{:.0}\u{b0}", d.rotation),
                    |e| e.rotation,
                    |e, v| e.rotation = v,
                ))
                .child(
                    col().gap(6.0).child(muted("Texture", 12.0, p)).child(
                        row()
                            .gap(8.0)
                            .center_y()
                            .child(
                                el().grow(1.0)
                                    .shrink()
                                    .child(text(file).font(ts(12.0, 600.0)).color(p.text).truncate()),
                            )
                            .child(
                                outline_button(p, "dome-file")
                                    .px(12.0)
                                    .label("Choose texture")
                                    .on_press(texture_dialog)
                                    .child(label("Choose...", p)),
                            ),
                    ),
                );
            if d.changed() {
                let name = if d.base.is_none() && d.sky.is_none() { "Remove the dome light" } else { "Reset changes" };
                body = body.child(
                    outline_button(p, "dome-reset")
                        .px(12.0)
                        .gap(8.0)
                        .label(name)
                        .on_press(|_: &mut S, _: &mut Tx| app().dome_reset())
                        .child(icon(RESTORE, p.text, ICON_BESIDE))
                        .child(label(name, p)),
                );
            }
        }
    }
    col()
        .key("dome-panel")
        .role("dialog")
        .label("Dome light")
        .w(DOME_W)
        .fill(p.panel)
        .border(1.0, p.border)
        .radius(10.0)
        .shadow(6.0, 24.0, p.shadow)
        .pin(Some(place[0]), Some(place[1]), None, None)
        .child(title)
        .child(el().w_full().h(1.0).fill(p.border))
        .child(body)
}
