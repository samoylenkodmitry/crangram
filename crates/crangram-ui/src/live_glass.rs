// The glass numbers in use, and the materials made of them.

use std::{
    cell::OnceCell,
    f32::consts::{FRAC_PI_2, PI},
};

use cranpose::{
    liquid::{
        Glass, GlassContourHighlight, GlassKeyFill, GlassShadow, GlassSpecularHighlight,
        LiquidShape,
    },
    prelude::*,
};

use crate::data::{GlassKnob, GlassLook, GlassSurface, GlassTuning};

const OUTLINE_DP: f32 = 0.34;

// The light on the edge of a pressed glass.
const PRESS_LIGHT: GlassKeyFill = GlassKeyFill {
    height_dp: 9.0,
    curvature: 1.0,
    angle_radians: FRAC_PI_2,
    saturation: 1.3,
    luma_gain: 1.1,
    offset: 0.22,
    scale_with_surface: true,
};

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

    /// The glass of `surface` over `tint`.
    ///
    /// Its edge bends the backdrop inwards, so what lies near the edge shows mirrored there. Two
    /// lights from above and below draw a thin line on the rim in the colour of the glass.
    pub(crate) fn glass(&self, shape: LiquidShape, tint: Color) -> Glass {
        let mut glass = Glass::regular()
            .shape(shape)
            .no_clip()
            .tint(self.tint(tint))
            .surface_refraction(self.value(GlassKnob::Bend))
            .refraction_depth_dp(self.value(GlassKnob::Depth))
            .transmission_refraction(1.0)
            .dispersion(self.value(GlassKnob::Dispersion))
            .optical_zoom(self.value(GlassKnob::Zoom))
            .fold_depth(self.value(GlassKnob::Fold))
            .blur_radius(self.value(GlassKnob::Blur))
            .saturation(self.value(GlassKnob::Saturation))
            .contrast(self.value(GlassKnob::Contrast))
            .lift(self.value(GlassKnob::Brightness))
            .key_fill(PRESS_LIGHT)
            .highlight(0.0)
            .shadow_style(self.shadow());
        glass.adaptive_frost = self.value(GlassKnob::Frost);
        glass.specular_highlight = Some(self.rim());
        glass.contour_highlight = Some(GlassContourHighlight {
            height_dp: OUTLINE_DP,
            offset_dp: -OUTLINE_DP,
            amount: self.value(GlassKnob::Outline),
            color_bias: -1.0,
            angle_radians: FRAC_PI_2,
            spread_radians: PI,
        });
        glass
    }

    fn rim(&self) -> GlassSpecularHighlight {
        let depth = self.value(GlassKnob::GlowDepth);
        GlassSpecularHighlight {
            height_dp: self.value(GlassKnob::RimWidth),
            angle_radians: FRAC_PI_2,
            spread_radians: self.value(GlassKnob::RimSpread),
            curvature: 1.0,
            diffuse_amount: self.value(GlassKnob::Glow),
            diffuse_height_dp: depth,
            diffuse_spread_radians: self.value(GlassKnob::RimSpread),
            saturation: self.value(GlassKnob::RimColour),
            luma_gain: 1.0,
            color_bias: self.value(GlassKnob::RimLight),
        }
    }

    fn shadow(&self) -> GlassShadow {
        GlassShadow::new(
            Color(0.0, 0.0, 0.0, self.value(GlassKnob::ShadowStrength)),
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
}

fn luma(color: Color) -> f32 {
    0.299 * color.0 + 0.587 * color.1 + 0.114 * color.2
}
