// The glass numbers in use, and the materials made of them.

use std::{
    cell::OnceCell,
    f32::consts::{FRAC_PI_2, PI},
};

use cranpose::{
    liquid::{
        Glass, GlassContourHighlight, GlassDynamics, GlassLens, GlassShadow,
        GlassSpecularHighlight, GlassTouch, LiquidModifierExt, LiquidShape,
    },
    prelude::*,
};

use crate::{
    data::{GlassKnob, GlassLook, GlassStyle, GlassSurface, GlassTuning},
    drop_seed::DropSeed,
    tide::local_tide,
};

const OUTLINE_DP: f32 = 0.34;

/// The glass of the app under this part of the UI.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct LiveGlass {
    pub(crate) tuning: State<GlassTuning>,
    pub(crate) is_dark: bool,
    pub(crate) reduce_transparency: bool,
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

/// What a surface lies on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Ground {
    #[default]
    Page,
    /// Another glass. A bubble in a bubble looks heavy, so what lies there is flat.
    Glass,
}

fn local_ground() -> CompositionLocal<Ground> {
    thread_local! {
        static GROUND: OnceCell<CompositionLocal<Ground>> = const { OnceCell::new() };
    }
    GROUND.with(|slot| {
        slot.get_or_init(|| compositionLocalOf(Ground::default))
            .clone()
    })
}

/// Tells the surfaces of `content` that they lie on glass.
pub(crate) fn provide_glass_ground(content: impl FnOnce()) {
    CompositionLocalProvider([local_ground().provides(Ground::Glass)], content);
}

/// The numbers of one surface in one theme.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Material {
    look: GlassLook,
    // The least blur of the backdrop in dp.
    blur: f32,
    // The share of the light on the rim.
    shine: f32,
    // Whether bright places under it dim for the words on it.
    has_words: bool,
    // What sets its drop apart. A surface without one takes the seed of its place in the UI.
    seed: Option<DropSeed>,
    // How much of the motion of a list reaches the water in it.
    share: f32,
    // A flat surface has a soft fill in place of an edge, and still answers a finger.
    is_flat: bool,
    is_dark: bool,
    reduce_transparency: bool,
}

// A bubble rides on the list. A bar only feels it.
fn motion_share(surface: GlassSurface) -> f32 {
    match surface {
        GlassSurface::Bubbles => 1.0,
        GlassSurface::Bars | GlassSurface::Cards | GlassSurface::Pills | GlassSurface::Accents => {
            0.45
        }
    }
}

pub(crate) fn is_transparency_reduced() -> bool {
    local_live_glass()
        .current()
        .is_some_and(|live| live.reduce_transparency)
}

/// The colour of a label on a button. Clear glass lets the day through, where a light label is hard
/// to read, so it takes dark ink.
pub(crate) fn label_ink(label: Color) -> Color {
    const INK: Color = Color::from_rgb_u8(0x0B, 0x24, 0x30);
    let is_day = local_live_glass()
        .current()
        .is_some_and(|live| !live.is_dark);
    if is_day && is_clear() && luma(label) > 0.8 {
        INK.with_alpha(label.3)
    } else {
        label
    }
}

/// Whether the surfaces are clear glass.
pub(crate) fn is_clear() -> bool {
    local_live_glass().current().is_some_and(|live| {
        !live.reduce_transparency
            && live
                .tuning
                .with(|tuning| tuning.style() == GlassStyle::Clear)
    })
}

/// The material of `surface`. A part rendered alone gets the shipped one.
pub(crate) fn material(surface: GlassSurface) -> Material {
    match local_live_glass().current() {
        Some(live) => Material {
            look: live.tuning.with(|tuning| tuning.look(surface)),
            blur: 0.0,
            shine: 1.0,
            has_words: true,
            seed: None,
            share: motion_share(surface),
            is_flat: false,
            is_dark: live.is_dark,
            reduce_transparency: live.reduce_transparency,
        },
        None => Material {
            look: GlassLook::shipped(GlassStyle::default(), surface),
            blur: 0.0,
            shine: 1.0,
            has_words: true,
            seed: None,
            share: motion_share(surface),
            is_flat: false,
            is_dark: true,
            reduce_transparency: false,
        },
    }
}

impl Material {
    fn value(&self, knob: GlassKnob) -> f32 {
        use GlassKnob as Knob;
        match knob {
            Knob::Bend
            | Knob::Depth
            | Knob::Dispersion
            | Knob::RimWidth
            | Knob::RimLight
            | Knob::Glow
            | Knob::Outline
            | Knob::LensWidth
            | Knob::LensLight
            | Knob::Wave
            | Knob::ShadowStrength
                if self.is_flat =>
            {
                0.0
            }
            _ => self.look.value(knob),
        }
    }

    /// The same material for a surface that may lie on another glass. Clear glass is flat there.
    pub(crate) fn grounded(self) -> Self {
        Self {
            is_flat: is_clear() && local_ground().current() == Ground::Glass,
            ..self
        }
    }

    /// The same material with a blur of at least `radius` dp.
    pub(crate) fn blurred(self, radius: f32) -> Self {
        Self {
            blur: radius,
            ..self
        }
    }

    /// The same material over a picture, which stays as bright as it is and leaves `share` of the
    /// light to the rim.
    pub(crate) fn over_picture(self, share: f32) -> Self {
        Self {
            shine: share,
            has_words: false,
            // The picture under it stays round.
            share: 0.12,
            ..self
        }
    }

    /// The same material as the drop of `seed`.
    pub(crate) fn seeded(self, seed: DropSeed) -> Self {
        Self {
            seed: Some(seed),
            ..self
        }
    }

    /// Lays the glass on `modifier`. The water behind the app moves its edge.
    pub(crate) fn lay(&self, modifier: Modifier, shape: LiquidShape, tint: Color) -> Modifier {
        let glass = self.glass(shape, tint);
        let height = self.value(GlassKnob::Wave);
        let feels = height > 0.0 || glass.lens.is_some();
        let seed = self.seed.unwrap_or_else(DropSeed::here);
        let share = self.share;
        match local_tide().filter(|_| feels && !self.reduce_transparency) {
            Some(tide) => modifier.glass_effect_with(glass, move || {
                let frame = tide.glass();
                GlassDynamics {
                    ripple: Some(frame.ripple(height, seed, share)),
                    lean: Some(tide.lean(&frame)),
                    ..GlassDynamics::default()
                }
            }),
            None => modifier.glass_effect(glass),
        }
    }

    /// The glass of `surface` over `tint`.
    ///
    /// Its edge bends the backdrop inwards, so what lies near the edge shows mirrored there. Two
    /// lights from above and below draw a thin line on the rim in the colour of the glass. Under a
    /// finger it grows, lights up and leans after it.
    pub(crate) fn glass(&self, shape: LiquidShape, tint: Color) -> Glass {
        if self.reduce_transparency {
            let opaque_alpha = if self.is_dark { 0.94 } else { 0.96 };
            let solid = Color(tint.0, tint.1, tint.2, tint.3.max(opaque_alpha));
            let mut glass = Glass::regular()
                .shape(shape)
                .no_clip()
                .tint(solid)
                .surface_refraction(0.0)
                .refraction_depth_dp(0.0)
                .dispersion(0.0)
                .optical_zoom(1.0)
                .fold_depth(0.0)
                .blur_radius(0.0)
                .saturation(1.0)
                .contrast(1.0)
                .lift(0.0)
                .shadow_style(self.shadow())
                .touch(GlassTouch::Lift);
            glass.adaptive_frost = 0.0;
            glass.specular_highlight = None;
            glass.contour_highlight = Some(GlassContourHighlight {
                height_dp: OUTLINE_DP,
                offset_dp: -OUTLINE_DP,
                amount: self.value(GlassKnob::Outline),
                color_bias: -1.0,
                angle_radians: FRAC_PI_2,
                spread_radians: PI,
            });
            return glass;
        }
        let mut glass = Glass::regular()
            .shape(shape)
            .no_clip()
            .tint(self.tint(tint))
            .surface_refraction(self.value(GlassKnob::Bend))
            .refraction_depth_dp(self.value(GlassKnob::Depth))
            .dispersion(self.value(GlassKnob::Dispersion))
            .optical_zoom(self.value(GlassKnob::Zoom))
            .fold_depth(self.value(GlassKnob::Fold))
            .blur_radius(self.value(GlassKnob::Blur).max(self.blur))
            .saturation(self.value(GlassKnob::Saturation))
            .contrast(self.value(GlassKnob::Contrast))
            .lift(self.value(GlassKnob::Brightness))
            .shadow_style(self.shadow())
            .touch(GlassTouch::Lift);
        glass.adaptive_frost = self.value(GlassKnob::Frost);
        glass.specular_highlight = Some(self.rim());
        let width = self.value(GlassKnob::LensWidth);
        glass.lens = (width > 0.0).then(|| GlassLens {
            width_dp: width,
            thickness_dp: self.value(GlassKnob::LensDepth),
            bulge: self.value(GlassKnob::LensBulge),
            shine: self.value(GlassKnob::LensLight) * self.shine,
            // Dark words need the light of the day behind them.
            calm: if self.is_dark && self.has_words {
                self.value(GlassKnob::LensCalm)
            } else {
                0.0
            },
        });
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
            diffuse_amount: self.value(GlassKnob::Glow) * self.shine,
            diffuse_height_dp: depth,
            diffuse_spread_radians: self.value(GlassKnob::RimSpread),
            saturation: self.value(GlassKnob::RimColour),
            luma_gain: 1.0,
            color_bias: self.value(GlassKnob::RimLight) * self.shine,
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

    /// `tint`, no more opaque than the glass allows. A flat surface keeps the colour of a control
    /// and gives any other one a soft fill.
    pub(crate) fn tint(&self, tint: Color) -> Color {
        if self.is_flat {
            let [most, least] = [
                tint.0.max(tint.1).max(tint.2),
                tint.0.min(tint.1).min(tint.2),
            ];
            if tint.3 > 0.5 && most - least > 0.4 {
                return tint;
            }
            return if self.is_dark {
                Color::WHITE.with_alpha(0.075)
            } else {
                Color::WHITE.with_alpha(0.42)
            };
        }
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
