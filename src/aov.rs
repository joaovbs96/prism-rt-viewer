//! The AOVs the viewer offers, by PrismRT's names (the ones its documentation and usdview use).

/// Name, group and hint, in the menu's order. A line separates the groups.
const AOVS: [(&str, u8, &str); 16] = [
    ("color", 0, "The rendered picture"),
    ("denoised", 0, "The picture after the denoiser"),
    ("diffuse", 1, "The diffuse part of the picture"),
    ("specular", 1, "The specular part of the picture"),
    ("emission", 1, "Light from emitters and the background"),
    ("albedo", 1, "Surface colour without lighting"),
    ("normal", 2, "Surface normals in world space"),
    ("Neye", 2, "Surface normals in camera space"),
    ("Pworld", 2, "Positions in world space"),
    ("Peye", 2, "Positions in camera space"),
    ("primvars:st", 2, "Texture coordinates"),
    ("depth", 3, "Device depth, from 0 to 1"),
    ("cameraDepth", 3, "Distance along the view axis"),
    ("primId", 4, "One colour for each prim"),
    ("instanceId", 4, "One colour for each instance; black where nothing is instanced"),
    ("elementId", 4, "One colour for each face"),
];

/// What the host is asked about: it lists the names the renderer answers for.
pub fn candidates() -> Vec<&'static str> {
    AOVS.iter().map(|a| a.0).collect()
}

fn at(name: &str) -> usize {
    AOVS.iter().position(|a| a.0 == name).unwrap_or(AOVS.len())
}

/// The host's names once each, in the menu's order; one that is not known here comes last.
pub fn ordered(mut names: Vec<String>) -> Vec<String> {
    names.sort_by_key(|n| (at(n), n.clone()));
    names.dedup();
    names
}

pub fn group(name: &str) -> u8 {
    AOVS.get(at(name)).map_or(u8::MAX, |a| a.1)
}

pub fn hint(name: &str) -> Option<&'static str> {
    AOVS.get(at(name)).map(|a| a.2)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_aov_of_the_renderer_is_asked_for_once() {
        // PrismRT's table (src/output/aov.h). `P` is its second name for Pworld and is not offered.
        let mut renderer = [
            "color",
            "depth",
            "cameraDepth",
            "normal",
            "Neye",
            "Peye",
            "primvars:st",
            "primId",
            "elementId",
            "instanceId",
            "albedo",
            "diffuse",
            "specular",
            "emission",
            "Pworld",
            "denoised",
        ];
        let mut asked = candidates();
        renderer.sort();
        asked.sort();
        assert_eq!(asked, renderer);
    }

    #[test]
    fn the_hosts_names_are_listed_once_by_group() {
        // The host lists some on its own and then the ones it was asked about; a refused one is in neither.
        let host = [
            "color", "depth", "primId", "normal", "other", "color", "denoised", "diffuse", "normal", "depth", "primId",
        ];
        let list = ordered(host.map(String::from).to_vec());
        assert_eq!(list, ["color", "denoised", "diffuse", "normal", "depth", "primId", "other"]);
        assert_eq!(list.iter().map(|n| group(n)).collect::<Vec<_>>(), [0, 0, 1, 2, 3, 4, u8::MAX]);
        assert_eq!((hint("Neye"), hint("other")), (Some("Surface normals in camera space"), None));
    }
}
