use rune::color::srgb_decode;
use rune::{Color, Family, OpticalSize, TextStyle};
use rune_kit::Kit;

/// Convert 8-bit sRGB + alpha into Rune's linear sRGB [`Color`].
#[inline]
pub fn srgb(r: u8, g: u8, b: u8, a: f32) -> Color {
    Color {
        r: srgb_decode(f32::from(r) / 255.0),
        g: srgb_decode(f32::from(g) / 255.0),
        b: srgb_decode(f32::from(b) / 255.0),
        a,
    }
}

/// OperaLibre's warm walnut & archival parchment surface ramp with strictly three text roles,
/// quiet 8% hairlines, and one accent color per appearance.
#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub dark: bool,

    // Warm surface ramp (deepest -> canvas -> card -> raised -> input)
    pub sidebar_bg: Color,
    pub stage_bg: Color,
    pub card_bg: Color,
    pub raised_bg: Color,
    pub dock_bg: Color,
    pub input_bg: Color,

    // Interaction states (quiet neutral surface steps)
    pub hover_bg: Color,
    pub press_bg: Color,
    pub active_bg: Color,

    // Hairline borders (primary text at 8% / 14%)
    pub hairline: Color,
    pub hairline_strong: Color,

    // Strictly three text roles
    pub primary: Color,
    pub secondary: Color,
    pub muted: Color,

    // One accent per appearance + toned semantic colors
    pub accent: Color,
    pub accent_ink: Color,
    pub positive: Color,
    pub negative: Color,

    // Neutral shadows (minimal on dark; soft on light)
    pub shadow_card: Color,
    pub shadow_float: Color,

    // Playback rail & chapter tick marks
    pub rail_bg: Color,
    pub rail_fill: Color,
    pub rail_tick: Color,
}

impl Palette {
    pub fn for_appearance_with_vision(dark: bool, vision: &str) -> Self {
        let mut p = Self::base_appearance(dark);
        match vision {
            "red-green" => {
                // High-luminance blue/amber separation for deuteranopia & protanopia
                if dark {
                    p.accent = srgb(106, 178, 242, 1.0);
                    p.positive = srgb(96, 188, 240, 1.0);
                    p.negative = srgb(235, 162, 64, 1.0);
                    p.rail_fill = p.accent;
                } else {
                    p.accent = srgb(24, 92, 168, 1.0);
                    p.positive = srgb(22, 102, 176, 1.0);
                    p.negative = srgb(184, 96, 18, 1.0);
                    p.rail_fill = p.accent;
                }
            }
            "blue-yellow" => {
                // Crimson / teal separation for tritanopia
                if dark {
                    p.accent = srgb(236, 118, 128, 1.0);
                    p.positive = srgb(76, 204, 198, 1.0);
                    p.negative = srgb(238, 92, 116, 1.0);
                    p.rail_fill = p.accent;
                } else {
                    p.accent = srgb(168, 42, 64, 1.0);
                    p.positive = srgb(18, 134, 132, 1.0);
                    p.negative = srgb(188, 36, 68, 1.0);
                    p.rail_fill = p.accent;
                }
            }
            "monochrome" => {
                if dark {
                    p.accent = srgb(228, 224, 218, 1.0);
                    p.accent_ink = srgb(20, 18, 16, 1.0);
                    p.positive = srgb(210, 206, 200, 1.0);
                    p.negative = srgb(176, 170, 162, 1.0);
                    p.rail_fill = p.accent;
                } else {
                    p.accent = srgb(42, 38, 34, 1.0);
                    p.accent_ink = srgb(250, 248, 244, 1.0);
                    p.positive = srgb(64, 60, 56, 1.0);
                    p.negative = srgb(98, 92, 86, 1.0);
                    p.rail_fill = p.accent;
                }
            }
            _ => {}
        }
        p
    }

    fn base_appearance(dark: bool) -> Self {
        if dark {
            let primary = srgb(242, 234, 220, 1.0); // #F2EADC warm parchment ink
            Self {
                dark: true,
                sidebar_bg: srgb(20, 16, 13, 1.0), // #14100D deep walnut rail
                stage_bg: srgb(24, 19, 16, 1.0),   // #181310 walnut canvas
                card_bg: srgb(33, 27, 22, 1.0),    // #211B16 folio card
                raised_bg: srgb(44, 36, 29, 1.0),  // #2C241D active row / raised control
                dock_bg: srgb(37, 30, 24, 0.97),   // #251E18 floating transport deck
                input_bg: srgb(26, 21, 17, 1.0),   // #1A1511 recessed input

                hover_bg: primary.alpha(0.055),
                press_bg: primary.alpha(0.095),
                active_bg: srgb(46, 38, 31, 1.0),

                hairline: primary.alpha(0.08),
                hairline_strong: primary.alpha(0.15),

                primary,
                secondary: srgb(184, 172, 156, 1.0), // #B8AC9C
                muted: srgb(138, 126, 112, 1.0),     // #8A7E70

                accent: srgb(214, 162, 82, 1.0), // #D6A252 burnished amber
                accent_ink: srgb(22, 17, 13, 1.0),
                positive: srgb(76, 195, 138, 1.0), // #4CC38A
                negative: srgb(229, 72, 77, 1.0),  // #E5484D

                shadow_card: Color::TRANSPARENT,
                shadow_float: srgb(0, 0, 0, 0.42),

                rail_bg: primary.alpha(0.12),
                rail_fill: srgb(214, 162, 82, 1.0),
                rail_tick: srgb(24, 19, 16, 0.65),
            }
        } else {
            let primary = srgb(31, 24, 19, 1.0); // #1F1813 espresso ink
            Self {
                dark: false,
                sidebar_bg: srgb(234, 223, 203, 1.0), // #EADFCB archival parchment rail
                stage_bg: srgb(244, 236, 222, 1.0),   // #F4ECDE warm vellum canvas
                card_bg: srgb(252, 248, 240, 1.0),    // #FCF8F0 crisp paper card
                raised_bg: srgb(239, 230, 214, 1.0),  // #EFE6D6 raised surface
                dock_bg: srgb(252, 248, 240, 0.97),   // #FCF8F0 floating deck
                input_bg: srgb(255, 253, 249, 1.0),   // #FFFDF9 input field

                hover_bg: primary.alpha(0.05),
                press_bg: primary.alpha(0.09),
                active_bg: srgb(224, 212, 192, 1.0),

                hairline: primary.alpha(0.08),
                hairline_strong: primary.alpha(0.15),

                primary,
                secondary: srgb(86, 73, 62, 1.0), // #56493E
                muted: srgb(122, 108, 94, 1.0),   // #7A6C5E

                accent: srgb(140, 45, 30, 1.0), // #8C2D1E OperaLibre oxblood
                accent_ink: srgb(252, 248, 240, 1.0),
                positive: srgb(22, 138, 74, 1.0), // #168A4A
                negative: srgb(196, 46, 42, 1.0), // #C42E2A

                shadow_card: srgb(28, 20, 12, 0.05),
                shadow_float: srgb(28, 20, 12, 0.12),

                rail_bg: primary.alpha(0.11),
                rail_fill: srgb(140, 45, 30, 1.0),
                rail_tick: srgb(252, 248, 240, 0.85),
            }
        }
    }

    /// Build a matching `rune_kit::Kit` for interactive controls (Slider, Switch).
    pub fn kit(&self) -> Kit {
        let mut k = Kit::neutral(self.dark);
        k.c.page = self.stage_bg;
        k.c.bg_base = self.stage_bg;
        k.c.layer_01 = self.card_bg;
        k.c.layer_02 = self.raised_bg;
        k.c.layer_03 = self.raised_bg;
        k.c.layer_04 = if self.dark {
            srgb(68, 57, 48, 1.0)
        } else {
            srgb(206, 194, 174, 1.0)
        };
        k.c.bg_accent = self.accent;
        k.c.knob = if self.dark {
            srgb(246, 238, 224, 1.0)
        } else {
            srgb(255, 253, 249, 1.0)
        };
        k.c.knob_on = self.accent_ink;
        k.c.text_base = self.primary;
        k.c.text_muted = self.secondary;
        k.c.text_faint = self.muted;
        k.c.text_accent = self.accent;
        k.c.border_base = self.hairline_strong;
        k.c.border_weak = self.hairline;
        k.c.border_focus = self.accent;
        k.c.hover = self.hover_bg;
        k.c.pressed = self.press_bg;
        k
    }
}

/// Disciplined type scale: literary serif reserved for large headlines & book jackets;
/// sans at weights 400 and 500 for the interface; tabular mono for clocks, counts, and shortcuts.
pub mod ty {
    use super::*;

    const SERIF: Family = Family::Named("\"New York\", \"Iowan Old Style\", Georgia, serif");

    pub const fn page_title() -> TextStyle {
        TextStyle {
            size: 28.0,
            weight: 500.0,
            family: SERIF,
            line_height: 32.0,
            tracking: -0.3,
            variations: "",
            features: "",
            optical_size: OpticalSize::Auto,
            italic: false,
        }
    }

    pub const fn hero_title() -> TextStyle {
        TextStyle {
            size: 24.0,
            weight: 500.0,
            family: SERIF,
            line_height: 28.0,
            tracking: -0.2,
            variations: "",
            features: "",
            optical_size: OpticalSize::Auto,
            italic: false,
        }
    }

    pub const fn stat_number() -> TextStyle {
        TextStyle {
            size: 28.0,
            weight: 500.0,
            family: SERIF,
            line_height: 32.0,
            tracking: -0.3,
            variations: "",
            features: "'tnum' 1",
            optical_size: OpticalSize::Auto,
            italic: false,
        }
    }

    pub const fn wordmark() -> TextStyle {
        TextStyle {
            size: 16.0,
            weight: 600.0,
            family: Family::Sans,
            line_height: 20.0,
            tracking: 0.0,
            variations: "",
            features: "",
            optical_size: OpticalSize::Auto,
            italic: false,
        }
    }

    pub const fn section_title() -> TextStyle {
        TextStyle {
            size: 16.0,
            weight: 500.0,
            family: Family::Sans,
            line_height: 22.0,
            tracking: 0.0,
            variations: "",
            features: "",
            optical_size: OpticalSize::Auto,
            italic: false,
        }
    }

    pub const fn cover_serif() -> TextStyle {
        TextStyle {
            size: 15.0,
            weight: 500.0,
            family: SERIF,
            line_height: 20.0,
            tracking: 0.0,
            variations: "",
            features: "",
            optical_size: OpticalSize::Auto,
            italic: false,
        }
    }

    pub const fn body() -> TextStyle {
        TextStyle {
            size: 14.0,
            weight: 400.0,
            family: Family::Sans,
            line_height: 20.0,
            tracking: 0.0,
            variations: "",
            features: "",
            optical_size: OpticalSize::Auto,
            italic: false,
        }
    }

    pub const fn body_medium() -> TextStyle {
        TextStyle {
            size: 14.0,
            weight: 500.0,
            family: Family::Sans,
            line_height: 20.0,
            tracking: 0.0,
            variations: "",
            features: "",
            optical_size: OpticalSize::Auto,
            italic: false,
        }
    }

    pub const fn caption() -> TextStyle {
        TextStyle {
            size: 13.0,
            weight: 400.0,
            family: Family::Sans,
            line_height: 18.0,
            tracking: 0.0,
            variations: "",
            features: "",
            optical_size: OpticalSize::Auto,
            italic: false,
        }
    }

    pub const fn meta() -> TextStyle {
        TextStyle {
            size: 12.0,
            weight: 500.0,
            family: Family::Sans,
            line_height: 16.0,
            tracking: 0.05,
            variations: "",
            features: "",
            optical_size: OpticalSize::Auto,
            italic: false,
        }
    }

    pub const fn mono() -> TextStyle {
        TextStyle {
            size: 12.0,
            weight: 400.0,
            family: Family::SystemMono,
            line_height: 16.0,
            tracking: 0.0,
            variations: "",
            features: "'tnum' 1",
            optical_size: OpticalSize::Auto,
            italic: false,
        }
    }
}

type Rgb = (u8, u8, u8);

/// Curated cloth-bound book jacket palettes for books without cover art (or while loading).
pub fn jacket_palette_for(id: &str) -> (Color, Color, Color) {
    let palettes: [(Rgb, Rgb, Rgb); 8] = [
        ((28, 44, 66), (17, 27, 42), (226, 192, 124)),
        ((116, 36, 30), (72, 21, 18), (242, 226, 194)),
        ((32, 66, 52), (19, 42, 33), (228, 208, 154)),
        ((132, 66, 34), (84, 39, 19), (246, 232, 206)),
        ((74, 38, 68), (46, 22, 43), (238, 216, 182)),
        ((28, 70, 76), (16, 44, 50), (236, 220, 188)),
        ((68, 48, 34), (40, 28, 19), (234, 196, 124)),
        ((44, 48, 82), (26, 29, 54), (234, 228, 214)),
    ];
    let hash = id.bytes().fold(0xcbf2_9ce4_8422_2325u64, |acc, b| {
        (acc ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3)
    });
    let (a, b, c) = palettes[(hash as usize) % palettes.len()];
    (
        srgb(a.0, a.1, a.2, 1.0),
        srgb(b.0, b.1, b.2, 1.0),
        srgb(c.0, c.1, c.2, 1.0),
    )
}

pub const LIGHT_THEMES: [(&str, &str); 5] = [
    ("parchment", "Parchment"),
    ("linen", "Linen"),
    ("sage", "Sage"),
    ("harbor", "Harbor"),
    ("pure-white", "Pure White"),
];
pub const DARK_THEMES: [(&str, &str); 5] = [
    ("warm", "Warm"),
    ("graphite", "Graphite"),
    ("midnight", "Midnight"),
    ("reading-room", "Reading Room"),
    ("true-black", "True Black"),
];

impl Palette {
    pub fn desktop(dark: bool, prefs: &crate::storage::DesktopPrefs) -> Self {
        let mut p = Self::for_appearance_with_vision(dark, &prefs.color_vision);
        let name = if dark {
            &prefs.dark_theme
        } else {
            &prefs.light_theme
        };
        let colors = match (dark, name.as_str()) {
            (true, "graphite") => {
                Some([0x161615, 0x222220, 0x1e1e1c, 0xefece4, 0xd6d3cb, 0xa8a59d])
            }
            (true, "midnight") => {
                Some([0x10141c, 0x1a202b, 0x161b25, 0xebe8df, 0xd2d2cf, 0x9fa8b5])
            }
            (true, "reading-room") => {
                Some([0x0f1613, 0x18231e, 0x141d19, 0xebe8da, 0xd3d3c6, 0x9ca99f])
            }
            (true, "true-black") => Some([0, 0x141414, 0x0c0c0c, 0xf5f1e8, 0xdbd8d0, 0xa09e98]),
            (false, "linen") => Some([0xf5f2eb, 0xfffdf8, 0xe8e3d8, 0x1c1a17, 0x3b3833, 0x5a554e]),
            (false, "sage") => Some([0xe8ede5, 0xf8fbf6, 0xd8e0d3, 0x17201b, 0x323f38, 0x49574f]),
            (false, "harbor") => Some([0xe7ecf1, 0xf7fbff, 0xd5dde6, 0x131a23, 0x2e3946, 0x4a5563]),
            (false, "pure-white") => {
                Some([0xffffff, 0xffffff, 0xefefef, 0x111111, 0x2e2e2e, 0x5e5e5e])
            }
            _ => None,
        };
        if let Some(colors) = colors {
            let [stage, card, bar, ink, soft, faded] =
                colors.map(|v: u32| srgb((v >> 16) as u8, (v >> 8) as u8, v as u8, 1.));
            p.stage_bg = stage;
            p.card_bg = card;
            p.sidebar_bg = bar;
            p.dock_bg = bar;
            p.active_bg = ink.alpha(0.14);
            p.raised_bg = ink.alpha(0.06);
            p.input_bg = stage;
            p.primary = ink;
            p.secondary = soft;
            p.muted = faded;
        }
        if prefs.stronger_cues {
            p.hairline = p.primary.alpha(0.28);
            p.hairline_strong = p.primary.alpha(0.58);
            p.muted = p.secondary;
            p.active_bg = p.accent.alpha(0.28);
            p.rail_tick = p.primary;
        }
        p
    }
}

#[cfg(test)]
mod desktop_tests {
    use super::*;
    use crate::storage::DesktopPrefs;
    #[test]
    fn light_and_dark_choices_are_independent_and_survive_restart() {
        let prefs = DesktopPrefs {
            dark_theme: "true-black".into(),
            light_theme: "sage".into(),
            stronger_cues: true,
            clips_enabled: true,
            ..DesktopPrefs::default()
        };
        let prefs: DesktopPrefs =
            serde_json::from_slice(&serde_json::to_vec(&prefs).unwrap()).unwrap();
        let light = Palette::desktop(false, &prefs);
        let dark = Palette::desktop(true, &prefs);
        assert_eq!(light.stage_bg.g, srgb(232, 237, 229, 1.).g);
        assert_eq!(dark.stage_bg.r, 0.);
        assert!(light.hairline.a > 0.2 && dark.hairline.a > 0.2);
        assert!(prefs.clips_enabled);
        assert!(
            !serde_json::from_str::<DesktopPrefs>("{}")
                .unwrap()
                .clips_enabled
        );
    }
}
