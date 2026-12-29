//! The system's windows that open a file and save the picture.

use crate::app::app;
use crate::scene;
use crate::window::S;
use rune::{FileDialogOptions, Tx};
use std::path::PathBuf;

pub fn open_dialog(tx: &mut Tx) {
    let exts: Vec<String> = scene::offered().iter().chain(["mtlx", "mtl"].iter()).map(|s| s.to_string()).collect();
    let opts = FileDialogOptions {
        title: "Open".into(),
        filters: vec![("Scenes and materials".into(), exts)],
        ..Default::default()
    };
    tx.open_file(opts, |_: &mut S, res, _| match res {
        Ok(Some(p)) => app().open(p),
        Ok(None) => crate::logbuf::log("open dialog cancelled"),
        Err(e) => dialog_failed("Open", &e.to_string()),
    });
}

/// What the window says when no file dialog could show; on Linux the desktop portal provides it.
fn dialog_error(what: &str, e: &str) -> String {
    let hint = if cfg!(target_os = "linux") { " File dialogs need xdg-desktop-portal with a backend." } else { "" };
    format!("{what} failed: {e}.{hint}")
}

pub fn dialog_failed(what: &str, e: &str) {
    app().show_error(dialog_error(what, e));
}

/// How long a save waits for a busy host.
const SAVE_WAIT: std::time::Duration = std::time::Duration::from_secs(60);

/// The types that the host writes, with their endings, in the order of the save window.
const PICTURES: [(&str, &[&str]); 3] =
    [("PNG image", &["png"]), ("JPEG image", &["jpg", "jpeg"]), ("OpenEXR image", &["exr"])];

/// The file to write for the name that a dialog gave. Its ending decides; a name without a picture's ending gets that
/// of the type chosen beside it. The dialog did not ask about a file of that longer name, so an existing one stays.
pub fn save_target(path: PathBuf, chosen: Option<usize>) -> Result<PathBuf, String> {
    let ending = path.extension().unwrap_or_default();
    if PICTURES.iter().any(|(_, endings)| endings.iter().any(|e| ending.eq_ignore_ascii_case(e))) {
        return Ok(path);
    }
    let mut named = path.into_os_string();
    named.push(format!(".{}", PICTURES[chosen.unwrap_or(0)].1[0]));
    let named = PathBuf::from(named);
    if named.exists() {
        Err(format!("{} exists already. Choose its full name to replace it.", named.display()))
    } else {
        Ok(named)
    }
}

/// Saves the picture to the chosen path; the host writes it.
pub fn save_dialog(_: &mut S, tx: &mut Tx) {
    if app().host().is_none() {
        crate::logbuf::log("save: no render host");
        return;
    }
    let name = app()
        .core
        .lock()
        .unwrap()
        .file
        .as_ref()
        .and_then(|f| f.path.file_stem().map(|n| n.to_string_lossy().into_owned()))
        .unwrap_or_else(|| "render".into());
    let filters = PICTURES
        .iter()
        .map(|(name, endings)| (name.to_string(), endings.iter().map(|e| e.to_string()).collect()))
        .collect();
    let opts = FileDialogOptions {
        title: "Save image".into(),
        file_name: Some(format!("{name}.png")),
        filters,
        ..Default::default()
    };
    tx.save_file_with_filter(opts, move |_: &mut S, res, _| {
        let choice = match res {
            Ok(Some(choice)) => choice,
            Ok(None) => return,
            Err(e) => return dialog_failed("Save", &e.to_string()),
        };
        std::thread::spawn(move || {
            match save_target(choice.path, choice.filter_index).and_then(|p| app().save_picture(&p, SAVE_WAIT)) {
                Ok(()) => crate::logbuf::log("saved the image"),
                Err(e) => app().show_error(format!("Save failed: {e}")),
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Cx, Env, Runtime, el};

    #[test]
    fn a_pictures_name_ends_in_its_type_and_replaces_no_other_file() {
        let dir = std::env::temp_dir().join(format!("prismrt-viewer-target-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let target = |name: &str, chosen| {
            save_target(dir.join(name), chosen).map(|p| p.strip_prefix(&dir).unwrap().display().to_string())
        };
        for name in ["a.png", "a.JPG", "a.jpeg", "a.exr"] {
            assert_eq!(target(name, Some(1)), Ok(name.into()), "the ending decides, not the chosen type");
        }
        for (name, chosen, whole) in [
            ("a", None, "a.png"),
            ("a", Some(1), "a.jpg"),
            ("a.v2", Some(2), "a.v2.exr"),
            ("a.tif", Some(0), "a.tif.png"),
        ] {
            assert_eq!(target(name, chosen), Ok(whole.into()));
        }
        std::fs::write(dir.join("a.png"), "").unwrap();
        assert!(target("a", None).unwrap_err().contains("exists already"));
        assert_eq!(target("a.png", None), Ok("a.png".into()));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_save_window_offers_every_type() {
        let one = crate::testing::one_app();
        one.show("a scene.usda");
        let mut rt =
            Runtime::new(crate::window::init(), |_: &S, _: &mut Cx<S>| el(), (200.0, 40.0), Env::new(true, 1.0));
        rt.update(save_dialog);
        let (_, asked) = rt.file_dialog().unwrap();
        assert_eq!(asked.file_name.as_deref(), Some("a scene.png"));
        let endings: Vec<_> = asked.filters.iter().map(|(_, endings)| endings.join(" ")).collect();
        assert_eq!(endings, ["png", "jpg jpeg", "exr"]);
    }

    #[test]
    fn a_dialog_that_cannot_show_is_explained() {
        let m = dialog_error("Save", "no portal");
        assert!(m.starts_with("Save failed: no portal."), "{m}");
        assert_eq!(m.contains("xdg-desktop-portal"), cfg!(target_os = "linux"), "{m}");
    }
}
