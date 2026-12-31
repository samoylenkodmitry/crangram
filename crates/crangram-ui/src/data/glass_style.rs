// The glasses that the app ships.

use super::{GlassKnob, GlassSurface};

/// A shipped glass. The user tunes each one on its own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum GlassStyle {
    /// Glass with a colour of its own.
    #[default]
    Tinted,
    /// Glass with a bright rim that shows the background as it is.
    Clear,
}

impl GlassStyle {
    pub(crate) const ALL: [Self; 2] = [Self::Tinted, Self::Clear];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Tinted => "Tinted",
            Self::Clear => "Clear",
        }
    }

    pub(super) fn key(self) -> &'static str {
        match self {
            Self::Tinted => "tinted",
            Self::Clear => "clear",
        }
    }

    /// The value of `knob` that the app ships.
    pub(crate) fn shipped(self, surface: GlassSurface, knob: GlassKnob) -> f32 {
        match self {
            Self::Tinted => knob.shipped(surface),
            Self::Clear => clear(surface, knob).unwrap_or_else(|| knob.shipped(surface)),
        }
    }
}

// The values in which clear glass differs from tinted glass.
fn clear(surface: GlassSurface, knob: GlassKnob) -> Option<f32> {
    use GlassKnob as Knob;
    use GlassSurface::{Accents, Bars, Bubbles, Cards, Pills};
    let value = match (knob, surface) {
        (Knob::Bend, Bars | Cards) => 30.0,
        // The text of a short message stays off the bent edge.
        (Knob::Bend, Bubbles) => 18.0,
        (Knob::Depth, Bubbles) => 12.0,
        // A bright background under a strong rainbow shows as coloured spots.
        (Knob::Dispersion, _) => 0.06,
        (Knob::Saturation, _) => 1.3,
        (Knob::Brightness, Bubbles) => 0.0,
        // White labels stay readable on a coloured button in daylight.
        (Knob::Brightness, Accents) => -0.16,
        (Knob::TintDark, Accents) => 0.86,
        (Knob::Brightness, _) => 0.03,
        (Knob::TintDark, Bars) => 0.24,
        (Knob::TintDark, Cards) => 0.42,
        (Knob::TintDark, Bubbles) => 0.46,
        (Knob::TintDark, Pills) => 0.36,
        (Knob::TintLight, Bars) => 0.3,
        (Knob::TintLight, Cards) => 0.74,
        (Knob::TintLight, Bubbles) => 0.48,
        (Knob::TintLight, Pills) => 0.55,
        (Knob::RimWidth, _) => 0.9,
        (Knob::RimLight, Bubbles) => 0.38,
        (Knob::RimLight, Bars) => 0.46,
        (Knob::RimLight, _) => 0.56,
        (Knob::RimSpread, _) => 1.4,
        (Knob::Glow, _) => 0.2,
        (Knob::Outline, Bubbles) => 0.14,
        (Knob::Outline, _) => 0.22,
        // The second line runs close to the edge.
        (Knob::GlowDepth, Bubbles) => 4.0,
        (Knob::GlowDepth, _) => 5.0,
        (Knob::InnerLine, Accents) => 0.5,
        (Knob::InnerLine, Bubbles) => 0.8,
        (Knob::InnerLine, _) => 0.95,
        // The rim shines where the light on the water passes under it. A coloured button has a
        // bright face of its own.
        (Knob::Glints, Accents) => 0.4,
        (Knob::Glints, Bubbles) => 1.2,
        (Knob::Glints, _) => 1.3,
        (Knob::Wave, Cards) => 8.0,
        (Knob::Wave, Bubbles) => 4.0,
        (Knob::Wave, _) => 6.0,
        _ => return None,
    };
    Some(value)
}
