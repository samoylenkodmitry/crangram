// The glasses that the app ships.

use super::{GlassKnob, GlassSurface};

/// A shipped glass. The user tunes each one on its own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum GlassStyle {
    /// Glass with a colour of its own.
    #[default]
    Tinted,
    /// A drop of water: it bends and mirrors the background and has no colour of its own.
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
        // The drop. A large pane is flat between its edges.
        (Knob::LensWidth, Bars) => 22.0,
        (Knob::LensWidth, Cards) => 18.0,
        (Knob::LensWidth, Bubbles) => 17.0,
        (Knob::LensWidth, _) => 20.0,
        (Knob::LensDepth, Bars) => 34.0,
        (Knob::LensDepth, Cards) => 30.0,
        (Knob::LensDepth, _) => 32.0,
        (Knob::LensBulge, Bars) => 1.1,
        (Knob::LensBulge, Cards) => 0.6,
        (Knob::LensBulge, _) => 1.0,
        (Knob::LensLight, Accents) => 0.8,
        (Knob::LensLight, _) => 1.5,
        (Knob::LensCalm, _) => 0.55,
        // Water has no colour of its own.
        (Knob::TintDark | Knob::TintLight, Bars | Bubbles) => 0.0,
        (Knob::TintDark, Cards) => 0.24,
        (Knob::TintLight, Cards) => 0.5,
        (Knob::TintDark, Pills) => 0.12,
        (Knob::TintLight, Pills) => 0.3,
        (Knob::TintDark, Accents) => 0.62,
        (Knob::Saturation, _) => 1.05,
        (Knob::Brightness, Accents) => -0.1,
        (Knob::Brightness, _) => -0.03,
        (Knob::Outline | Knob::RimLight | Knob::Glow, _) => 0.0,
        (Knob::Wave, Cards) => 10.0,
        (Knob::Wave, Bubbles) => 9.0,
        (Knob::Wave, _) => 9.0,
        _ => return None,
    };
    Some(value)
}
