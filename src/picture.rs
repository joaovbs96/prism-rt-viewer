//! The size of the picture: the window's, the camera's shape within the window, or a chosen one, and where it shows.

use serde_json::Value;

pub const SIZES: [(u32, u32); 4] = [(1280, 720), (1920, 1080), (2560, 1440), (3840, 2160)];
/// What a typed width or height is kept within.
pub const LIMITS: (u32, u32) = (16, 8192);
/// The most pixels of a chosen size: more takes tens of gigabytes.
pub const MAX_PIXELS: u64 = 7680 * 4320;

/// Whether a size may be rendered.
pub fn fits(w: u32, h: u32) -> bool {
    w <= LIMITS.1 && h <= LIMITS.1 && w as u64 * h as u64 <= MAX_PIXELS
}

/// A typed side, reduced to what fits beside the other one.
pub fn side(n: u32, other: u32) -> u32 {
    let most = (MAX_PIXELS / other.max(1) as u64).min(LIMITS.1 as u64) as u32;
    n.min(most).max(LIMITS.0)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Size {
    /// The window's size and shape: a camera shows more than its own frame where the two differ.
    Fill,
    /// The camera's shape as large as the window allows.
    Fit,
    /// The resolution of the file's RenderSettings.
    File,
    Fixed(u32, u32),
    Custom(u32, u32),
}

impl Size {
    /// What a file opens with.
    pub const DEFAULT: Self = Self::Fill;

    /// How `--render-size` opens a scene.
    pub fn given(size: Option<(u32, u32)>) -> Self {
        match size {
            None => Self::DEFAULT,
            Some((w, h)) if SIZES.contains(&(w, h)) => Self::Fixed(w, h),
            Some((w, h)) if fits(w, h) => Self::Custom(w, h),
            Some((w, h)) => Self::Custom(w.min(LIMITS.1), side(h, w.min(LIMITS.1))),
        }
    }
}

/// Frame pixels to render. `window` is the viewport in device pixels; `shape` is the aperture's width over its
/// height, for a picture through a scene camera. Only `Fit` follows that shape, as does a file's size that cannot be
/// rendered.
pub fn frame(size: Size, window: (u32, u32), file: Option<(u32, u32)>, shape: Option<f64>) -> (u32, u32) {
    match (size, file) {
        (Size::Fixed(w, h) | Size::Custom(w, h), _) => (w, h),
        (Size::File, Some((w, h))) if fits(w, h) => (w, h),
        (Size::Fill, _) => (window.0.max(1), window.1.max(1)),
        _ => {
            let (w, h) = (window.0.max(1), window.1.max(1));
            match shape.filter(|a| a.is_finite() && *a > 0.0) {
                Some(a) if w as f64 / h as f64 > a => (((h as f64 * a).round() as u32).max(1), h),
                Some(a) => (w, ((w as f64 / a).round() as u32).max(1)),
                None => (w, h),
            }
        }
    }
}

/// The picture's scale and top left corner in an element of `elem` points: whole, centred, as large as it fits.
fn fit(frame: (u32, u32), elem: (f32, f32)) -> (f32, f32, f32) {
    let (fw, fh) = (frame.0.max(1) as f32, frame.1.max(1) as f32);
    let (ew, eh) = (elem.0.max(1.0), elem.1.max(1.0));
    let k = (ew / fw).min(eh / fh);
    (k, (ew - fw * k) * 0.5, (eh - fh * k) * 0.5)
}

/// Element points to frame pixels.
pub fn to_frame(frame: (u32, u32), elem: (f32, f32), x: f32, y: f32) -> (f32, f32) {
    let (k, ox, oy) = fit(frame, elem);
    ((x - ox) / k, (y - oy) / k)
}

/// Whether a point in frame pixels is on the picture and not on a border.
pub fn on_picture(frame: (u32, u32), x: f32, y: f32) -> bool {
    x >= 0.0 && y >= 0.0 && x < frame.0 as f32 && y < frame.1 as f32
}

/// Frame pixels per point on screen.
pub fn pixel_ratio(frame: (u32, u32), elem: (f32, f32)) -> f32 {
    1.0 / fit(frame, elem).0
}

/// The resolution that the file's default RenderSettings authors, from the helper's lines.
pub fn file_resolution(out: &str) -> Option<(u32, u32)> {
    out.lines().map(str::trim).filter(|l| l.starts_with('{')).find_map(|l| {
        let v = serde_json::from_str::<Value>(l).ok()?;
        // As authored, whether or not it may be rendered: the list says so.
        let side = |i: usize| v["res"][i].as_u64().and_then(|n| u32::try_from(n).ok()).filter(|n| *n >= 1);
        Some((side(0)?, side(1)?))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_takes_the_cameras_shape_and_fill_the_windows() {
        let wide = (1600, 900);
        // A 4:3, a portrait and an anamorphic camera.
        for (shape, fitted) in [(4.0 / 3.0, (1200, 900)), (0.75, (675, 900)), (2.39, (1600, 669))] {
            assert_eq!(frame(Size::Fit, wide, None, Some(shape)), fitted);
            assert_eq!(frame(Size::Fill, wide, None, Some(shape)), wide);
        }
        assert_eq!(frame(Size::Fit, (900, 1600), None, Some(16.0 / 9.0)), (900, 506));
        for size in [Size::Fit, Size::Fill] {
            assert_eq!(frame(size, wide, None, None), wide);
            assert_eq!(frame(size, wide, None, Some(f64::NAN)), wide);
        }
    }

    #[test]
    fn a_file_opens_filling_the_window_unless_a_size_is_given() {
        assert_eq!(Size::given(None), Size::Fill);
    }

    #[test]
    fn a_chosen_size_does_not_follow_the_window() {
        assert_eq!(frame(Size::Fixed(1920, 1080), (400, 900), None, Some(1.0)), (1920, 1080));
        assert_eq!(frame(Size::File, (400, 900), Some((2048, 858)), None), (2048, 858));
        assert_eq!(frame(Size::File, (400, 900), None, None), (400, 900));
        assert_eq!(Size::given(Some((1280, 720))), Size::Fixed(1280, 720));
        assert_eq!(Size::given(Some((640, 480))), Size::Custom(640, 480));
    }

    #[test]
    fn a_chosen_size_stays_within_the_limit() {
        assert!(fits(7680, 4320) && fits(8192, 4050) && !fits(8192, 4320) && !fits(8193, 16));
        assert_eq!(side(8000, 4320), 7680);
        assert_eq!(side(20000, 1000), 8192);
        assert_eq!(side(7, 8192), 16);
        assert_eq!(Size::given(Some((16384, 16384))), Size::Custom(8192, 4050));
        // A file's larger resolution is not rendered.
        assert_eq!(frame(Size::File, (800, 600), Some((16384, 16384)), None), (800, 600));
        assert_eq!(file_resolution("{\"res\": [16384, 8640]}"), Some((16384, 8640)));
    }

    #[test]
    fn the_pointer_maps_onto_the_picture_and_not_its_borders() {
        // A 16:9 picture in a square element: bars above and below. The same at any display scale, as points count.
        let (f, elem) = ((1920, 1080), (960.0, 960.0));
        assert_eq!(to_frame(f, elem, 0.0, 210.0), (0.0, 0.0));
        assert_eq!(to_frame(f, elem, 480.0, 480.0), (960.0, 540.0));
        assert!(!on_picture(f, 100.0, to_frame(f, elem, 0.0, 100.0).1));
        assert!(on_picture(f, 0.0, 0.0) && !on_picture(f, 1920.0, 10.0));
        assert_eq!(pixel_ratio(f, elem), 2.0);
        // A window-sized frame at 150 %: one and a half pixels per point.
        assert_eq!(pixel_ratio((1500, 900), (1000.0, 600.0)), 1.5);
    }

    #[test]
    fn only_a_whole_resolution_is_read() {
        assert_eq!(file_resolution("{\"geom\": {}}\n{\"res\": [2048, 858]}\n"), Some((2048, 858)));
        assert_eq!(file_resolution("{\"res\": [0, 858]}"), None);
        assert_eq!(file_resolution(""), None);
    }
}
