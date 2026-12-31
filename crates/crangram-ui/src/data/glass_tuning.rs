// The numbers behind the glass of the app. `glass.rs` turns them into materials.

use std::fmt::Write;

use super::GlassStyle;

/// A family of surfaces that shares one glass.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GlassSurface {
    /// Bars, fields and round buttons.
    Bars,
    /// The chat list and dialogs.
    Cards,
    Bubbles,
    /// Buttons with a label and rows that act as buttons.
    Pills,
    /// Controls filled with colour.
    Accents,
}

impl GlassSurface {
    pub(crate) const ALL: [Self; 5] = [
        Self::Bars,
        Self::Cards,
        Self::Bubbles,
        Self::Pills,
        Self::Accents,
    ];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Bars => "Bars",
            Self::Cards => "Cards",
            Self::Bubbles => "Bubbles",
            Self::Pills => "Pills",
            Self::Accents => "Accent",
        }
    }

    fn key(self) -> &'static str {
        match self {
            Self::Bars => "bars",
            Self::Cards => "cards",
            Self::Bubbles => "bubbles",
            Self::Pills => "pills",
            Self::Accents => "accents",
        }
    }
}

/// The part of the glass that a knob belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum KnobGroup {
    Lens,
    Body,
    Edge,
    Shadow,
}

impl KnobGroup {
    pub(crate) const ALL: [Self; 4] = [Self::Lens, Self::Body, Self::Edge, Self::Shadow];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Lens => "Lens",
            Self::Body => "Body",
            Self::Edge => "Edge",
            Self::Shadow => "Shadow",
        }
    }
}

/// One number of a glass.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GlassKnob {
    Bend,
    Depth,
    Dispersion,
    Zoom,
    Fold,
    Blur,
    Saturation,
    Contrast,
    Brightness,
    Frost,
    TintDark,
    TintLight,
    RimWidth,
    RimLight,
    RimSpread,
    RimColour,
    Glow,
    GlowDepth,
    Outline,
    LensWidth,
    LensDepth,
    LensBulge,
    LensLight,
    LensCalm,
    Wave,
    ShadowStrength,
    ShadowRadius,
    ShadowOffset,
    ShadowSpread,
}

/// How the app names, groups and limits a knob.
#[derive(Clone, Copy, Debug)]
pub(crate) struct KnobSpec {
    pub(crate) key: &'static str,
    pub(crate) label: &'static str,
    pub(crate) group: KnobGroup,
    pub(crate) min: f32,
    pub(crate) max: f32,
}

const KNOBS: usize = 29;

impl GlassKnob {
    pub(crate) const ALL: [Self; KNOBS] = [
        Self::Bend,
        Self::Depth,
        Self::Dispersion,
        Self::Zoom,
        Self::Fold,
        Self::Blur,
        Self::Saturation,
        Self::Contrast,
        Self::Brightness,
        Self::Frost,
        Self::TintDark,
        Self::TintLight,
        Self::RimWidth,
        Self::RimLight,
        Self::RimSpread,
        Self::RimColour,
        Self::Glow,
        Self::GlowDepth,
        Self::Outline,
        Self::LensWidth,
        Self::LensDepth,
        Self::LensBulge,
        Self::LensLight,
        Self::LensCalm,
        Self::Wave,
        Self::ShadowStrength,
        Self::ShadowRadius,
        Self::ShadowOffset,
        Self::ShadowSpread,
    ];

    pub(crate) fn spec(self) -> KnobSpec {
        use KnobGroup::{Body, Edge, Lens, Shadow};
        let (key, label, group, min, max) = match self {
            Self::Bend => ("bend", "Edge bend, dp", Lens, 0.0, 60.0),
            Self::Depth => ("depth", "Edge depth, dp", Lens, 0.0, 40.0),
            Self::Dispersion => ("dispersion", "Rainbow", Lens, 0.0, 1.0),
            Self::Zoom => ("zoom", "Magnification", Lens, 1.0, 1.6),
            Self::Fold => ("fold", "Rim fold, dp", Lens, 0.0, 24.0),
            Self::Blur => ("blur", "Blur, dp", Body, 0.0, 40.0),
            Self::Saturation => ("saturation", "Saturation", Body, 0.0, 3.0),
            Self::Contrast => ("contrast", "Contrast", Body, 0.4, 1.8),
            Self::Brightness => ("brightness", "Brightness", Body, -0.5, 0.5),
            Self::Frost => ("frost", "Adaptive frost", Body, 0.0, 1.0),
            Self::TintDark => ("tint_dark", "Tint, dark colours", Body, 0.0, 1.0),
            Self::TintLight => ("tint_light", "Tint, light colours", Body, 0.0, 1.0),
            Self::RimWidth => ("rim_width", "Rim width, dp", Edge, 0.0, 4.0),
            Self::RimLight => ("rim_light", "Rim light", Edge, 0.0, 1.0),
            Self::RimSpread => ("rim_spread", "Rim light along the sides", Edge, 0.2, 6.0),
            Self::RimColour => ("rim_colour", "Rim colour", Edge, 0.0, 3.0),
            Self::Glow => ("glow", "Inner glow", Edge, 0.0, 1.0),
            Self::GlowDepth => ("glow_depth", "Inner glow depth, dp", Edge, 0.5, 40.0),
            Self::Outline => ("outline", "Dark outline", Edge, 0.0, 1.0),
            Self::LensWidth => ("lens_width", "Drop edge, dp", Lens, 0.0, 48.0),
            Self::LensDepth => ("lens_depth", "Drop depth, dp", Lens, 0.0, 80.0),
            Self::LensBulge => ("lens_bulge", "Drop bulge", Lens, 0.0, 3.0),
            Self::LensLight => ("lens_light", "Drop light", Lens, 0.0, 3.0),
            Self::LensCalm => ("lens_calm", "Dim bright water", Lens, 0.0, 1.0),
            Self::Wave => ("wave", "Water edge, dp", Edge, 0.0, 12.0),
            Self::ShadowStrength => ("shadow_strength", "Shadow strength", Shadow, 0.0, 1.0),
            Self::ShadowRadius => ("shadow_radius", "Shadow blur, dp", Shadow, 0.0, 48.0),
            Self::ShadowOffset => ("shadow_offset", "Shadow offset, dp", Shadow, -16.0, 32.0),
            Self::ShadowSpread => ("shadow_spread", "Shadow spread, dp", Shadow, -16.0, 16.0),
        };
        KnobSpec {
            key,
            label,
            group,
            min,
            max,
        }
    }

    /// The value of tinted glass.
    pub(crate) fn shipped(self, surface: GlassSurface) -> f32 {
        use GlassSurface::{Accents, Bars, Bubbles, Cards, Pills};
        match (self, surface) {
            (Self::Bend, Bars | Cards) => 26.0,
            (Self::Bend, _) => 20.0,
            (Self::Depth, Bars | Cards) => 16.0,
            (Self::Depth, _) => 14.0,
            (Self::Dispersion, _) => 0.2,
            (Self::Zoom, _) => 1.0,
            // The glass is clear: what lies under it stays sharp and bends at the edge.
            (Self::Fold | Self::Frost | Self::Blur, _) => 0.0,
            (Self::Saturation, _) => 1.6,
            (Self::Contrast, _) => 1.0,
            (Self::Brightness, Accents) => 0.16,
            (Self::Brightness, _) => 0.08,
            (Self::TintDark, Bars | Bubbles) => 0.36,
            // A menu opens over text. Its tint keeps the labels readable without a blur.
            (Self::TintDark, Cards) => 0.75,
            (Self::TintLight, Cards) => 0.82,
            (Self::TintLight, Bars | Bubbles) => 0.52,
            (Self::TintDark | Self::TintLight, Pills) => 1.0,
            (Self::TintDark | Self::TintLight, Accents) => 0.8,
            (Self::RimWidth, Accents) => 0.9,
            (Self::RimWidth, _) => 0.6,
            (Self::RimLight, _) => 0.36,
            // The light of a coloured control lies above and below and leaves its sides plain.
            (Self::RimSpread, Accents) => 0.9,
            (Self::RimSpread, _) => 1.8,
            (Self::RimColour, _) => 1.2,
            (Self::Glow, _) => 0.18,
            (Self::GlowDepth, _) => 8.0,
            (Self::Outline, Accents) => 0.3,
            (Self::Outline, _) => 0.4,
            // Tinted glass is a flat plate, not a drop.
            (
                Self::LensWidth
                | Self::LensDepth
                | Self::LensBulge
                | Self::LensLight
                | Self::LensCalm
                | Self::Wave,
                _,
            ) => 0.0,
            (Self::ShadowStrength, _) => 0.16,
            (Self::ShadowRadius, _) => 12.0,
            (Self::ShadowOffset, _) => 3.0,
            (Self::ShadowSpread, _) => -4.0,
        }
    }
}

/// The numbers of one surface.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct GlassLook([f32; KNOBS]);

impl GlassLook {
    pub(crate) fn shipped(style: GlassStyle, surface: GlassSurface) -> Self {
        Self(GlassKnob::ALL.map(|knob| style.shipped(surface, knob)))
    }

    pub(crate) fn value(&self, knob: GlassKnob) -> f32 {
        self.0[knob as usize]
    }
}

/// What a change applies to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GlassTarget {
    All,
    One(GlassSurface),
}

impl GlassTarget {
    pub(crate) const ALL: [Self; 6] = [
        Self::All,
        Self::One(GlassSurface::Bars),
        Self::One(GlassSurface::Cards),
        Self::One(GlassSurface::Bubbles),
        Self::One(GlassSurface::Pills),
        Self::One(GlassSurface::Accents),
    ];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::One(surface) => surface.label(),
        }
    }

    fn covers(self, surface: GlassSurface) -> bool {
        match self {
            Self::All => true,
            Self::One(one) => one == surface,
        }
    }

    // The surface whose numbers stand for the target.
    fn sample(self) -> GlassSurface {
        match self {
            Self::All => GlassSurface::Bars,
            Self::One(surface) => surface,
        }
    }
}

/// The numbers of every surface of one style.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct GlassTuning {
    style: GlassStyle,
    looks: [GlassLook; GlassSurface::ALL.len()],
}

impl GlassTuning {
    pub(crate) fn shipped(style: GlassStyle) -> Self {
        Self {
            style,
            looks: GlassSurface::ALL.map(|surface| GlassLook::shipped(style, surface)),
        }
    }

    pub(crate) fn style(&self) -> GlassStyle {
        self.style
    }

    pub(crate) fn look(&self, surface: GlassSurface) -> GlassLook {
        self.looks[surface as usize]
    }

    /// The value that a slider of `target` shows.
    pub(crate) fn value(&self, target: GlassTarget, knob: GlassKnob) -> f32 {
        self.look(target.sample()).value(knob)
    }

    /// Whether `target` has the shipped value of `knob`.
    pub(crate) fn is_shipped(&self, target: GlassTarget, knob: GlassKnob) -> bool {
        self.covered(target)
            .all(|surface| self.look(surface).value(knob) == self.style.shipped(surface, knob))
    }

    /// Whether every surface of `target` has the same value of `knob`.
    pub(crate) fn is_uniform(&self, target: GlassTarget, knob: GlassKnob) -> bool {
        let shown = self.value(target, knob);
        self.covered(target)
            .all(|surface| self.look(surface).value(knob) == shown)
    }

    /// Whether any knob of `target` left its shipped value.
    pub(crate) fn is_changed(&self, target: GlassTarget) -> bool {
        GlassKnob::ALL
            .into_iter()
            .any(|knob| !self.is_shipped(target, knob))
    }

    pub(crate) fn set(&mut self, target: GlassTarget, knob: GlassKnob, value: f32) {
        let spec = knob.spec();
        for surface in self.covered(target) {
            self.looks[surface as usize].0[knob as usize] = value.clamp(spec.min, spec.max);
        }
    }

    pub(crate) fn restore(&mut self, target: GlassTarget, knob: GlassKnob) {
        for surface in self.covered(target) {
            self.looks[surface as usize].0[knob as usize] = self.style.shipped(surface, knob);
        }
    }

    fn covered(&self, target: GlassTarget) -> impl Iterator<Item = GlassSurface> + use<> {
        GlassSurface::ALL
            .into_iter()
            .filter(move |surface| target.covers(*surface))
    }

    /// The values that differ from the shipped ones, one `surface.knob = value` a line. The lines
    /// of every style but the first open with the name of the style.
    pub(crate) fn to_text(self) -> String {
        let mut text = String::new();
        for surface in GlassSurface::ALL {
            for knob in GlassKnob::ALL {
                let value = self.look(surface).value(knob);
                if value != self.style.shipped(surface, knob) {
                    if self.style != GlassStyle::default() {
                        let _ = write!(text, "{}.", self.style.key());
                    }
                    let (surface, knob) = (surface.key(), knob.spec().key);
                    let _ = writeln!(text, "{surface}.{knob} = {value:.3}");
                }
            }
        }
        text
    }
}

/// The style in use and the numbers of every style.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct GlassChoice {
    pub(crate) style: GlassStyle,
    tunings: [GlassTuning; GlassStyle::ALL.len()],
}

impl GlassChoice {
    /// The numbers of the style in use.
    pub(crate) fn tuning(&self) -> GlassTuning {
        self.tunings[self.style as usize]
    }

    pub(crate) fn tuning_mut(&mut self) -> &mut GlassTuning {
        &mut self.tunings[self.style as usize]
    }

    /// The numbers of [`GlassTuning::to_text`] of every style, and the style if it is not the
    /// first.
    pub(crate) fn to_text(self) -> String {
        let mut text: String = self.tunings.map(GlassTuning::to_text).concat();
        if self.style != GlassStyle::default() {
            let _ = writeln!(text, "{STYLE} = {}", self.style.key());
        }
        text
    }

    /// Reads [`Self::to_text`]. A line that names no known value is skipped, so an older version
    /// of the app can read the text of a newer one.
    pub(crate) fn from_text(text: &str) -> Self {
        let mut choice = Self {
            style: GlassStyle::default(),
            tunings: GlassStyle::ALL.map(GlassTuning::shipped),
        };
        for (name, value) in text.lines().filter_map(|line| line.split_once('=')) {
            let (name, value) = (name.trim(), value.trim());
            if name == STYLE {
                choice.style = style_of(value).unwrap_or_default();
            } else if let Some((style, surface, knob)) = parse_name(name)
                && let Some(value) = value.parse().ok().filter(|value: &f32| value.is_finite())
            {
                choice.tunings[style as usize].set(GlassTarget::One(surface), knob, value);
            }
        }
        choice
    }
}

const STYLE: &str = "style";

fn style_of(key: &str) -> Option<GlassStyle> {
    GlassStyle::ALL.into_iter().find(|style| style.key() == key)
}

fn parse_name(name: &str) -> Option<(GlassStyle, GlassSurface, GlassKnob)> {
    let (first, rest) = name.split_once('.')?;
    let (style, surface, knob) = match rest.split_once('.') {
        Some((surface, knob)) => (style_of(first)?, surface, knob),
        None => (GlassStyle::default(), first, rest),
    };
    Some((
        style,
        GlassSurface::ALL
            .into_iter()
            .find(|known| known.key() == surface)?,
        GlassKnob::ALL
            .into_iter()
            .find(|known| known.spec().key == knob)?,
    ))
}
