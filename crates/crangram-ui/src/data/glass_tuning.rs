// The numbers behind the glass of the app. `glass.rs` turns them into materials.

use std::fmt::Write;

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
    Transmission,
    Dispersion,
    Zoom,
    Fold,
    Absorption,
    Blur,
    Saturation,
    Contrast,
    Brightness,
    Frost,
    TintDark,
    TintLight,
    Highlight,
    Reflection,
    BorderWidth,
    BorderStrength,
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

const KNOBS: usize = 22;

impl GlassKnob {
    pub(crate) const ALL: [Self; KNOBS] = [
        Self::Bend,
        Self::Depth,
        Self::Transmission,
        Self::Dispersion,
        Self::Zoom,
        Self::Fold,
        Self::Absorption,
        Self::Blur,
        Self::Saturation,
        Self::Contrast,
        Self::Brightness,
        Self::Frost,
        Self::TintDark,
        Self::TintLight,
        Self::Highlight,
        Self::Reflection,
        Self::BorderWidth,
        Self::BorderStrength,
        Self::ShadowStrength,
        Self::ShadowRadius,
        Self::ShadowOffset,
        Self::ShadowSpread,
    ];

    pub(crate) fn spec(self) -> KnobSpec {
        use KnobGroup::{Body, Edge, Lens, Shadow};
        let (key, label, group, min, max) = match self {
            Self::Bend => ("bend", "Edge bend, dp", Lens, 0.0, 48.0),
            Self::Depth => ("depth", "Edge depth", Lens, 0.0, 2.0),
            Self::Transmission => ("transmission", "Bend of the backdrop", Lens, 0.0, 1.0),
            Self::Dispersion => ("dispersion", "Rainbow", Lens, 0.0, 1.0),
            Self::Zoom => ("zoom", "Magnification", Lens, 1.0, 1.6),
            Self::Fold => ("fold", "Rim fold, dp", Lens, 0.0, 24.0),
            Self::Absorption => ("absorption", "Rim absorption", Lens, 0.0, 1.0),
            Self::Blur => ("blur", "Blur, dp", Body, 0.0, 40.0),
            Self::Saturation => ("saturation", "Saturation", Body, 0.0, 3.0),
            Self::Contrast => ("contrast", "Contrast", Body, 0.4, 1.8),
            Self::Brightness => ("brightness", "Brightness", Body, -0.5, 0.5),
            Self::Frost => ("frost", "Adaptive frost", Body, 0.0, 1.0),
            Self::TintDark => ("tint_dark", "Tint, dark colours", Body, 0.0, 1.0),
            Self::TintLight => ("tint_light", "Tint, light colours", Body, 0.0, 1.0),
            Self::Highlight => ("highlight", "Highlight", Edge, 0.0, 2.5),
            Self::Reflection => ("reflection", "Rim reflection", Edge, 0.0, 2.0),
            Self::BorderWidth => ("border_width", "Border width, dp", Edge, 0.0, 4.0),
            Self::BorderStrength => ("border_strength", "Border strength", Edge, 0.0, 3.0),
            Self::ShadowStrength => ("shadow_strength", "Shadow strength", Shadow, 0.0, 3.0),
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

    /// The value that the app ships.
    pub(crate) fn shipped(self, surface: GlassSurface) -> f32 {
        use GlassSurface::{Accents, Bars, Bubbles, Cards, Pills};
        match (self, surface) {
            // A bubble lies on the wallpaper alone, which is smooth already. A clear lens shows
            // the crests bend at its rim and saves two blur passes for each bubble.
            (Self::Bend, Bubbles) => 13.0,
            (Self::Bend, _) => 9.5,
            (Self::Depth, _) => 0.34,
            (Self::Dispersion, Bubbles) => 0.26,
            (Self::Dispersion, _) => 0.12,
            (Self::Transmission | Self::Zoom | Self::Absorption, _) => 1.0,
            (Self::Fold | Self::Brightness | Self::Frost, _) => 0.0,
            (Self::Blur, Bubbles) => 0.0,
            (Self::Blur, _) => 10.0,
            (Self::Saturation, _) => 1.32,
            (Self::Contrast | Self::BorderStrength | Self::ShadowStrength, _) => 1.0,
            (Self::TintDark, Bars | Bubbles) => 0.42,
            (Self::TintDark, Cards) => 0.35,
            (Self::TintLight, Bars | Cards | Bubbles) => 0.52,
            (Self::TintDark | Self::TintLight, Pills) => 1.0,
            (Self::TintDark | Self::TintLight, Accents) => 0.84,
            (Self::Highlight, Accents) => 0.92,
            (Self::Highlight, _) => 0.76,
            (Self::Reflection, Accents) => 0.86,
            (Self::Reflection, _) => 0.68,
            (Self::BorderWidth, Bars | Bubbles) => 0.75,
            (Self::BorderWidth, Cards) => 0.85,
            (Self::BorderWidth, Pills) => 0.0,
            (Self::BorderWidth, Accents) => 1.0,
            (Self::ShadowRadius, _) => 10.0,
            (Self::ShadowOffset, _) => 3.0,
            (Self::ShadowSpread, _) => -6.0,
        }
    }
}

/// The numbers of one surface.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct GlassLook([f32; KNOBS]);

impl GlassLook {
    pub(crate) fn shipped(surface: GlassSurface) -> Self {
        Self(GlassKnob::ALL.map(|knob| knob.shipped(surface)))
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

/// The numbers of every surface.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct GlassTuning([GlassLook; GlassSurface::ALL.len()]);

impl Default for GlassTuning {
    fn default() -> Self {
        Self(GlassSurface::ALL.map(GlassLook::shipped))
    }
}

impl GlassTuning {
    pub(crate) fn look(&self, surface: GlassSurface) -> GlassLook {
        self.0[surface as usize]
    }

    /// The value that a slider of `target` shows.
    pub(crate) fn value(&self, target: GlassTarget, knob: GlassKnob) -> f32 {
        self.look(target.sample()).value(knob)
    }

    /// Whether `target` has the shipped value of `knob`.
    pub(crate) fn is_shipped(&self, target: GlassTarget, knob: GlassKnob) -> bool {
        self.covered(target)
            .all(|surface| self.look(surface).value(knob) == knob.shipped(surface))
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
            self.0[surface as usize].0[knob as usize] = value.clamp(spec.min, spec.max);
        }
    }

    pub(crate) fn restore(&mut self, target: GlassTarget, knob: GlassKnob) {
        for surface in self.covered(target) {
            self.0[surface as usize].0[knob as usize] = knob.shipped(surface);
        }
    }

    fn covered(&self, target: GlassTarget) -> impl Iterator<Item = GlassSurface> + use<> {
        GlassSurface::ALL
            .into_iter()
            .filter(move |surface| target.covers(*surface))
    }

    /// The values that differ from the shipped ones, one `surface.knob = value` a line.
    pub(crate) fn to_text(self) -> String {
        let mut text = String::new();
        for surface in GlassSurface::ALL {
            for knob in GlassKnob::ALL {
                let value = self.look(surface).value(knob);
                if value != knob.shipped(surface) {
                    let (surface, knob) = (surface.key(), knob.spec().key);
                    let _ = writeln!(text, "{surface}.{knob} = {value:.3}");
                }
            }
        }
        text
    }

    /// Reads [`Self::to_text`]. A line that names no known value is skipped, so an older version
    /// of the app can read the text of a newer one.
    pub(crate) fn from_text(text: &str) -> Self {
        let mut tuning = Self::default();
        for (surface, knob, value) in text.lines().filter_map(parse_line) {
            tuning.set(GlassTarget::One(surface), knob, value);
        }
        tuning
    }
}

fn parse_line(line: &str) -> Option<(GlassSurface, GlassKnob, f32)> {
    let (name, value) = line.split_once('=')?;
    let (surface, knob) = name.trim().split_once('.')?;
    let value: f32 = value.trim().parse().ok()?;
    Some((
        GlassSurface::ALL
            .into_iter()
            .find(|known| known.key() == surface)?,
        GlassKnob::ALL
            .into_iter()
            .find(|known| known.spec().key == knob)?,
        value.is_finite().then_some(value)?,
    ))
}
