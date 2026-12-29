//! The samples on offer: scenes, and materials on the shaderball.

use crate::options::opts;
use crate::{KNOWN_SAMPLES, SAMPLES_WITHOUT_CARD, package};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// A sample on offer. One without a picture has a placeholder, and its file's name.
#[derive(Clone, Debug, PartialEq)]
pub struct Sample {
    pub name: String,
    pub path: PathBuf,
    /// Index into `S::thumbs`.
    pub picture: Option<usize>,
}

/// The files `<name>/<name><ending>` of a folder, and those directly in it.
fn files_of(dir: &Path, ending: &str) -> Vec<(String, PathBuf)> {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let (name, path) = (e.file_name().into_string().ok()?, e.path());
            if path.is_dir() {
                let file = format!("{name}{ending}");
                let path = path.join(&file);
                return Some((file, path));
            }
            Some((name, path))
        })
        .filter(|(f, path)| f.ends_with(ending) && path.is_file())
        .collect()
}

/// The scenes of a scenes folder and the materials of the `materials` folder beside it, but for those without a card:
/// the known ones first, in their order, then the rest by file name. A scene is `<Name>/<Name>.usda`, or `<Name>.usda`
/// in the PrismRT packages before 1.1. A material is `<name>/<name>.mtlx`.
fn list_samples(scenes: &Path) -> Vec<Sample> {
    let mut files = files_of(scenes, ".usda");
    let materials = scenes.with_file_name("materials");
    files.extend(files_of(&materials, ".mtlx").into_iter().filter(|(_, path)| path.parent() != Some(&*materials)));
    files.retain(|(f, _)| !SAMPLES_WITHOUT_CARD.contains(&f.as_str()));
    // A scene that is there in both ways is one: the one in its folder, whose path sorts first.
    files.sort();
    files.dedup_by(|b, a| a.0 == b.0);
    let mut list = Vec::new();
    for (i, (file, name, _)) in KNOWN_SAMPLES.iter().enumerate() {
        if let Some(at) = files.iter().position(|(f, _)| f == file) {
            list.push(Sample { name: (*name).into(), path: files.remove(at).1, picture: Some(i) });
        }
    }
    list.extend(files.into_iter().map(|(f, path)| Sample {
        name: f.trim_end_matches(".usda").trim_end_matches(".mtlx").into(),
        path,
        picture: None,
    }));
    list
}

/// The samples the empty window and the Open menu offer, from the PrismRT package or build tree.
pub fn sample_scenes() -> &'static [Sample] {
    static L: OnceLock<Vec<Sample>> = OnceLock::new();
    L.get_or_init(|| {
        opts().pkg.as_deref().and_then(package::sample_scenes_dir).map(|d| list_samples(&d)).unwrap_or_default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_scenes_of_the_folder_are_offered_the_known_ones_first() {
        let dir = std::env::temp_dir().join(format!("prismrt-viewer-samples-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("Sub.usda")).unwrap();
        for f in
            ["Zebra.usda", "QuadTest.usda", "Another.usda", "BackdropWalls.usda", "CornellBox.usda", "QuadTest_sky.exr"]
        {
            std::fs::write(dir.join(f), "").unwrap();
        }
        let got: Vec<_> = list_samples(&dir).into_iter().map(|s| (s.name, s.picture.is_some())).collect();
        let _ = std::fs::remove_dir_all(&dir);
        let want = [("Cornell Box", true), ("Backdrop Walls", true), ("Another", false), ("Zebra", false)];
        assert_eq!(got, want.map(|(n, p)| (n.to_string(), p)));
    }

    #[test]
    fn a_scene_in_a_folder_of_its_own_is_offered_once() {
        let dir = std::env::temp_dir().join(format!("prismrt-viewer-folders-{}", std::process::id()));
        for f in [
            "CornellBox/CornellBox.usda",
            "CornellBox/README.md",
            "InOneWeekend/InOneWeekend.usda",
            "InOneWeekend.usda",
            "QuadTest/QuadTest.usda",
            "Another/Another.usda",
            "Another/part.usda",
            "Another/layers/layers.usda",
            "Empty/other.usda",
            "BackdropToys.usda",
        ] {
            std::fs::create_dir_all(dir.join(f).parent().unwrap()).unwrap();
            std::fs::write(dir.join(f), "").unwrap();
        }
        let got: Vec<_> = list_samples(&dir).into_iter().map(|s| (s.name, s.path)).collect();
        let _ = std::fs::remove_dir_all(&dir);
        let want = [
            ("In One Weekend", "InOneWeekend/InOneWeekend.usda"),
            ("Cornell Box", "CornellBox/CornellBox.usda"),
            ("Backdrop Toys", "BackdropToys.usda"),
            ("Another", "Another/Another.usda"),
        ];
        assert_eq!(got, want.map(|(n, p)| (n.to_string(), dir.join(p))));
    }

    #[test]
    fn a_material_in_the_folder_beside_the_scenes_is_offered() {
        let dir = std::env::temp_dir().join(format!("prismrt-viewer-materials-{}", std::process::id()));
        for f in [
            "scenes/GlassMugOfBeads/GlassMugOfBeads.usda",
            "scenes/BackdropToys/BackdropToys.usda",
            "scenes/BackdropToys/paint.mtlx",
            "scenes/loose.mtlx",
            "materials/open_pbr_car_paint/open_pbr_car_paint.mtlx",
            "materials/open_pbr_car_paint/README.md",
            "materials/gold/gold.mtlx",
            "materials/gold/part.mtlx",
            "materials/empty/other.mtlx",
            "materials/flat.mtlx",
            "materials/Scene/Scene.usda",
        ] {
            std::fs::create_dir_all(dir.join(f).parent().unwrap()).unwrap();
            std::fs::write(dir.join(f), "").unwrap();
        }
        let got: Vec<_> =
            list_samples(&dir.join("scenes")).into_iter().map(|s| (s.name, s.path, s.picture.is_some())).collect();
        let _ = std::fs::remove_dir_all(&dir);
        let want = [
            ("Backdrop Toys", "scenes/BackdropToys/BackdropToys.usda", true),
            ("Car Paint", "materials/open_pbr_car_paint/open_pbr_car_paint.mtlx", true),
            ("Glass Mug of Beads", "scenes/GlassMugOfBeads/GlassMugOfBeads.usda", true),
            ("gold", "materials/gold/gold.mtlx", false),
        ];
        assert_eq!(got, want.map(|(n, p, known)| (n.to_string(), dir.join(p), known)));
    }

    /// Checks the samples of a package (`PRISM_SCENES_DIR`, or those in `PRISM_PKG_DIR`), or skips itself.
    #[test]
    fn every_shipped_sample_scene_has_a_name_and_a_picture() {
        let dir = std::env::var_os("PRISM_SCENES_DIR")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("PRISM_PKG_DIR").and_then(|d| package::sample_scenes_dir(d.as_ref())));
        let Some(dir) = dir else {
            eprintln!("PRISM_SCENES_DIR and PRISM_PKG_DIR not set: skipped");
            return;
        };
        let list = list_samples(&dir);
        let missing: Vec<_> = list.iter().filter(|s| s.picture.is_none()).map(|s| &s.path).collect();
        assert!(
            !list.is_empty() && missing.is_empty(),
            "no name or picture in the viewer for {missing:?} in {}",
            dir.display()
        );
    }

    #[test]
    fn only_the_sample_scenes_that_are_there_have_a_card() {
        let dir = std::env::temp_dir().join(format!("prismrt-viewer-cards-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for f in ["BackdropToys.usda", "GlassMugOfBeads.usda"] {
            std::fs::write(dir.join(f), "").unwrap();
        }
        let names = || list_samples(&dir).into_iter().map(|s| s.name).collect::<Vec<_>>();
        assert_eq!(names(), ["Backdrop Toys", "Glass Mug of Beads"]);
        std::fs::write(dir.join("YarnSpiral.usda"), "").unwrap();
        assert_eq!(names(), ["Backdrop Toys", "Glass Mug of Beads", "Yarn Spiral"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
