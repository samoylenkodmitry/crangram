//! Gives the colours of a palette another hue and keeps their lightness, so text stays as readable
//! as it was.

use crangram_client::AppearanceAccent;
use cranpose::prelude::Color;

use crate::data::GlassTint;

// The hue of the shipped palette in degrees.
const SHIPPED_HUE: f32 = 250.0;
// Two blues of the shipped palette keep this share of the distance between their hues.
const HUE_SPREAD: f32 = 0.35;

/// How a tint changes a colour.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Dye {
    // Degrees. `None` keeps the hue.
    hue: Option<f32>,
    // Times the strength of the colour.
    strength: f32,
}

fn dye(tint: GlassTint) -> Option<Dye> {
    let (hue, strength) = match tint {
        GlassTint::Blue => return None,
        GlassTint::Clear => (None, 0.12),
        GlassTint::Teal => (Some(190.0), 1.1),
        GlassTint::Green => (Some(152.0), 1.15),
        GlassTint::Gold => (Some(78.0), 1.15),
        GlassTint::Coral => (Some(35.0), 1.2),
        GlassTint::Rose => (Some(358.0), 1.2),
        GlassTint::Violet => (Some(300.0), 1.3),
    };
    Some(Dye { hue, strength })
}

/// `color` of a surface in `tint`.
pub(crate) fn glass(color: Color, tint: GlassTint) -> Color {
    dye(tint).map_or(color, |dye| dye.apply(color))
}

/// `color` of an accent in `tint`. Clear glass leaves the accent as it is.
pub(crate) fn accent(color: Color, tint: GlassTint) -> Color {
    dye(tint)
        .filter(|dye| dye.hue.is_some())
        .map_or(color, |dye| dye.apply(color))
}

fn accent_dye(preset: AppearanceAccent) -> Option<Dye> {
    let (hue, strength) = match preset {
        AppearanceAccent::Default => return None,
        AppearanceAccent::Ocean => (Some(245.0), 1.18),
        AppearanceAccent::Emerald => (Some(156.0), 1.2),
        AppearanceAccent::Amber => (Some(74.0), 1.18),
        AppearanceAccent::Crimson => (Some(18.0), 1.25),
        AppearanceAccent::Orchid => (Some(312.0), 1.25),
        AppearanceAccent::Slate => (None, 0.20),
        AppearanceAccent::Mint => (Some(178.0), 1.15),
    };
    Some(Dye { hue, strength })
}

/// Applies an explicit accent theme preset while keeping OKLCH lightness readable.
pub(crate) fn accent_theme(color: Color, preset: AppearanceAccent) -> Color {
    accent_dye(preset).map_or(color, |dye| dye.apply(color))
}

/// Swatch gradient endpoints for an `AppearanceAccent` chip.
pub(crate) fn accent_swatch(preset: AppearanceAccent) -> [Color; 2] {
    let base = [
        Color::from_rgb_u8(0x7C, 0xCB, 0xFF),
        Color::from_rgb_u8(0x00, 0x91, 0xEA),
    ];
    base.map(|color| accent_theme(color, preset))
}

/// `color` as linear light, as shaders count it.
pub(crate) fn light(color: Color) -> [f32; 3] {
    [color.0, color.1, color.2].map(to_linear)
}

impl Dye {
    fn apply(self, color: Color) -> Color {
        let Shade {
            lightness,
            chroma,
            hue,
        } = Shade::of(color);
        let hue = self.hue.map_or(hue, |target| {
            let away = (hue - SHIPPED_HUE + 540.0).rem_euclid(360.0) - 180.0;
            target + away * HUE_SPREAD
        });
        let shade = Shade {
            lightness,
            chroma: chroma * self.strength,
            hue,
        };
        shade.color(color.3)
    }
}

// A colour in OKLCH: equal steps of lightness look equal in every hue.
#[derive(Clone, Copy)]
struct Shade {
    lightness: f32,
    chroma: f32,
    hue: f32,
}

impl Shade {
    fn of(color: Color) -> Self {
        let [r, g, b] = light(color);
        let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
        let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
        let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
        let a = 1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s;
        let b = 0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s;
        Self {
            lightness: 0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
            chroma: a.hypot(b),
            hue: b.atan2(a).to_degrees(),
        }
    }

    fn linear(self) -> [f32; 3] {
        let (sin, cos) = self.hue.to_radians().sin_cos();
        let (a, b) = (self.chroma * cos, self.chroma * sin);
        let l = (self.lightness + 0.396_337_78 * a + 0.215_803_76 * b).powi(3);
        let m = (self.lightness - 0.105_561_346 * a - 0.063_854_17 * b).powi(3);
        let s = (self.lightness - 0.089_484_18 * a - 1.291_485_5 * b).powi(3);
        [
            4.076_741_7 * l - 3.307_711_6 * m + 0.230_969_94 * s,
            -1.268_438 * l + 2.609_757_4 * m - 0.341_319_4 * s,
            -0.004_196_086_3 * l - 0.703_418_6 * m + 1.707_614_7 * s,
        ]
    }

    // The screen shows fewer strong colours in some hues. The colour gets weaker until it fits.
    fn color(mut self, alpha: f32) -> Color {
        const STEPS: usize = 24;
        const EDGE: std::ops::RangeInclusive<f32> = -0.002..=1.002;
        for _ in 0..STEPS {
            if self.linear().iter().all(|part| EDGE.contains(part)) {
                break;
            }
            self.chroma *= 0.94;
        }
        let [r, g, b] = self.linear().map(to_display);
        Color(r, g, b, alpha)
    }
}

fn to_linear(part: f32) -> f32 {
    if part <= 0.040_45 {
        part / 12.92
    } else {
        ((part + 0.055) / 1.055).powf(2.4)
    }
}

fn to_display(part: f32) -> f32 {
    let part = part.clamp(0.0, 1.0);
    if part <= 0.003_130_8 {
        part * 12.92
    } else {
        1.055 * part.powf(1.0 / 2.4) - 0.055
    }
}
