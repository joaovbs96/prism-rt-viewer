//! Dark and light palettes, with the viewer's one accent per theme.

use rune::Color;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Choice {
    System,
    Dark,
    Light,
}

impl Choice {
    pub fn label(self) -> &'static str {
        match self {
            Choice::System => "System",
            Choice::Dark => "Dark",
            Choice::Light => "Light",
        }
    }
    pub fn resolve(self, system_dark: bool) -> bool {
        match self {
            Choice::System => system_dark,
            Choice::Dark => true,
            Choice::Light => false,
        }
    }
}

/// The colour of a text that tells an error, in both themes.
pub fn error_text() -> Color {
    Color::srgb(0xe0644a)
}

#[derive(Clone, Copy)]
pub struct Pal {
    pub dark: bool,
    pub bg: Color,
    pub surface: Color,
    pub surface2: Color,
    pub border: Color,
    /// The fill of a button on the header or in a popover or dialog, and the edge of every button and canvas box.
    pub button: Color,
    pub button_border: Color,
    pub text: Color,
    pub muted: Color,
    pub link: Color,
    pub panel: Color,
    pub track: Color,
    pub bar: Color,
    pub viewport: Color,
    pub menu: Color,
    pub hover: Color,
    /// The shadow of a box over the window, and what a dialog lays over everything else.
    pub shadow: Color,
    pub dim: Color,
}

impl Pal {
    pub fn new(dark: bool) -> Self {
        let c = Color::srgb;
        if dark {
            Pal {
                dark,
                bg: c(0x0b0c10),
                surface: c(0x13151b),
                surface2: c(0x1a1d25),
                border: c(0x262a35),
                button: c(0x262b38),
                button_border: c(0x4a5268),
                text: c(0xe7e9ee),
                muted: c(0xa6acba),
                link: c(0x74c3ee),
                panel: Color::srgba(0x13151beb),
                track: c(0x262a35),
                bar: c(0x3fa6e0),
                viewport: c(0x000000),
                menu: c(0x13151b),
                hover: Color::srgba(0xffffff12),
                shadow: Color::BLACK.alpha(0.5),
                dim: Color::BLACK.alpha(0.35),
            }
        } else {
            Pal {
                dark,
                bg: c(0xfbfbfd),
                surface: c(0xf1f3f8),
                surface2: c(0xe8ebf2),
                border: c(0xd5d9e3),
                button: c(0xe0e5ef),
                button_border: c(0xaab3c5),
                text: c(0x14161c),
                muted: c(0x4a5163),
                link: c(0x0a54a6),
                panel: Color::srgba(0xfbfbfdf0),
                track: c(0xd5d9e3),
                bar: c(0x0a54a6),
                viewport: c(0xe8ebf2),
                menu: c(0xfbfbfd),
                hover: Color::srgba(0x14161c0f),
                shadow: Color::BLACK.alpha(0.18),
                dim: Color::BLACK.alpha(0.2),
            }
        }
    }
}

/// The accent behind the active segment of a switch.
pub const ACCENT: u32 = 0x0a54a6;

/// The spectrum strip under the header.
pub fn spectrum() -> [(f32, Color); 5] {
    let c = Color::srgb;
    [(0.0, c(0x0a54a6)), (0.28, c(0x00a6e0)), (0.52, c(0xfcc22e)), (0.76, c(0x2a8c3c)), (1.0, c(0xc8401c))]
}

pub const DOT_LOADING: u32 = 0x00a6e0;
pub const DOT_MOVING: u32 = 0xfcc22e;
pub const DOT_REFINING: u32 = 0x3fa6e0;
pub const DOT_CONVERGED: u32 = 0x2a8c3c;
pub const DOT_FAILED: u32 = 0xc8401c;
