// The glass numbers in use, and the materials made of them.

use std::cell::OnceCell;

use cranpose::{
    liquid::{Glass, GlassShadow, LiquidShape},
    prelude::*,
};

use crate::data::{GlassKnob, GlassLook, GlassSurface, GlassTuning};

// Cranpose gives a lens these values in each theme. A knob moves them from there.
const LIGHT_LIFT: f32 = 0.10;
const DARK_LIFT: f32 = -0.08;
const LIGHT_SHADOW: f32 = 0.14;
const DARK_SHADOW: f32 = 0.28;

/// The glass of the app under this part of the UI.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct LiveGlass {
    pub(crate) tuning: State<GlassTuning>,
    pub(crate) is_dark: bool,
}

fn local_live_glass() -> CompositionLocal<Option<LiveGlass>> {
    thread_local! {
        static LIVE: OnceCell<CompositionLocal<Option<LiveGlass>>> = const { OnceCell::new() };
    }
    LIVE.with(|slot| slot.get_or_init(|| compositionLocalOf(|| None)).clone())
}

/// Lets the surfaces of `content` follow `live`. A surface composes again when its numbers change.
pub(crate) fn provide_live_glass(live: LiveGlass, content: impl FnOnce()) {
    CompositionLocalProvider([local_live_glass().provides(Some(live))], content);
}

/// Gives the surfaces of `content` the shipped glass, whatever the user tuned.
pub(crate) fn provide_shipped_glass(content: impl FnOnce()) {
    CompositionLocalProvider([local_live_glass().provides(None)], content);
}

/// The numbers of one surface in one theme.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Material {
    look: GlassLook,
    is_dark: bool,
}

/// The material of `surface`. A part rendered alone gets the shipped one.
pub(crate) fn material(surface: GlassSurface) -> Material {
    match local_live_glass().current() {
        Some(live) => Material {
            look: live.tuning.with(|tuning| tuning.look(surface)),
            is_dark: live.is_dark,
        },
        None => Material {
            look: GlassLook::shipped(surface),
            is_dark: true,
        },
    }
}

impl Material {
    fn value(&self, knob: GlassKnob) -> f32 {
        self.look.value(knob)
    }

    fn moved(&self, surface: GlassSurface, knob: GlassKnob) -> bool {
        self.value(knob) != knob.shipped(surface)
    }

    /// The glass of `surface` over `tint`.
    pub(crate) fn glass(&self, surface: GlassSurface, shape: LiquidShape, tint: Color) -> Glass {
        let mut glass = Glass::lens()
            .shape(shape)
            .tint(self.tint(tint))
            .edge_refraction(self.value(GlassKnob::Bend))
            .refraction_depth(self.value(GlassKnob::Depth))
            .transmission_refraction(self.value(GlassKnob::Transmission))
            .dispersion(self.value(GlassKnob::Dispersion))
            .optical_zoom(self.value(GlassKnob::Zoom))
            .fold_depth(self.value(GlassKnob::Fold))
            .meniscus_absorption(self.value(GlassKnob::Absorption))
            .blur_radius(self.value(GlassKnob::Blur))
            .saturation(self.value(GlassKnob::Saturation))
            .contrast(self.value(GlassKnob::Contrast))
            .highlight(self.value(GlassKnob::Highlight))
            .rim_reflection(self.value(GlassKnob::Reflection));
        glass.adaptive_frost = self.value(GlassKnob::Frost);
        if self.moved(surface, GlassKnob::Brightness) {
            let lift = if self.is_dark { DARK_LIFT } else { LIGHT_LIFT };
            glass = glass.lift(lift + self.value(GlassKnob::Brightness));
        }
        let shadow_knobs = [
            GlassKnob::ShadowStrength,
            GlassKnob::ShadowRadius,
            GlassKnob::ShadowOffset,
            GlassKnob::ShadowSpread,
        ];
        if shadow_knobs
            .into_iter()
            .any(|knob| self.moved(surface, knob))
        {
            glass = glass.shadow_style(self.shadow());
        }
        glass
    }

    fn shadow(&self) -> GlassShadow {
        let alpha = if self.is_dark {
            DARK_SHADOW
        } else {
            LIGHT_SHADOW
        };
        GlassShadow::new(
            Color(
                0.0,
                0.0,
                0.0,
                (alpha * self.value(GlassKnob::ShadowStrength)).min(1.0),
            ),
            self.value(GlassKnob::ShadowRadius),
            self.value(GlassKnob::ShadowOffset),
            self.value(GlassKnob::ShadowSpread),
        )
    }

    /// `tint`, no more opaque than the glass allows.
    pub(crate) fn tint(&self, tint: Color) -> Color {
        let most = self.value(if luma(tint) > 0.65 {
            GlassKnob::TintLight
        } else {
            GlassKnob::TintDark
        });
        Color(tint.0, tint.1, tint.2, tint.3.min(most))
    }

    /// Draws the border of the glass in `color`.
    pub(crate) fn border(
        &self,
        modifier: Modifier,
        color: Color,
        shape: RoundedCornerShape,
    ) -> Modifier {
        let width = self.value(GlassKnob::BorderWidth);
        let alpha = (color.3 * self.value(GlassKnob::BorderStrength)).min(1.0);
        if width <= 0.0 || alpha <= 0.0 {
            return modifier;
        }
        let brush = Brush::solid(Color(color.0, color.1, color.2, alpha));
        modifier.border(width, brush, shape)
    }
}

/// The border colour that fits a glass over `tint`.
pub(crate) fn border_colour(tint: Color) -> Color {
    if luma(tint) > 0.65 {
        Color::from_rgba_u8(255, 255, 255, 190)
    } else {
        Color::from_rgba_u8(152, 224, 255, 76)
    }
}

fn luma(color: Color) -> f32 {
    0.299 * color.0 + 0.587 * color.1 + 0.114 * color.2
}
