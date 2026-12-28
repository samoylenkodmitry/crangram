//! Shared Liquid Glass wallpaper, materials, and fullscreen scroll-edge treatments.

use std::sync::{Arc, Once, OnceLock};

use cranpose::{
    liquid::{
        Glass, LiquidModifierExt, LiquidScrollEdge, LiquidScrollEdgeEffect,
        LiquidScrollEdgeEffectStyle, LiquidShape,
    },
    prelude::*,
};
use cranpose_ui_graphics::{RUNTIME_SHADER_PRELUDE_WGSL, request_shader_warm_ups};

use crate::theme::CrangramPalette;

pub(crate) fn ocean() -> Arc<str> {
    static SOURCE: OnceLock<Arc<str>> = OnceLock::new();
    Arc::clone(SOURCE.get_or_init(|| {
        Arc::from(format!(
            "{RUNTIME_SHADER_PRELUDE_WGSL}{}",
            include_str!("ocean.wgsl")
        ))
    }))
}

pub(crate) fn warm_up_wallpaper_shader() {
    static WARMED: Once = Once::new();
    WARMED.call_once(|| {
        let mut shader = RuntimeShader::from_shared_source(ocean());
        shader.set_position_independent(true);
        request_shader_warm_ups([shader]);
    });
}

#[composable]
pub(crate) fn Wallpaper(palette: CrangramPalette) {
    warm_up_wallpaper_shader();
    Box(
        Modifier::empty()
            .fill_max_size()
            .background(palette.window_bg)
            .graphics_layer(move || {
                let mut shader = RuntimeShader::from_shared_source(ocean());
                shader.set_position_independent(true);
                shader.set_float(0, if palette.is_dark { 0.0 } else { 1.0 });
                GraphicsLayer {
                    render_effect: Some(RenderEffect::runtime_shader(shader)),
                    ..Default::default()
                }
            }),
        BoxSpec::new(),
        || {},
    );
}

#[composable]
pub(crate) fn ScrollEdgeOverlay(edge: LiquidScrollEdge, height: f32) {
    let alignment = match edge {
        LiquidScrollEdge::Top => Alignment::TOP_CENTER,
        LiquidScrollEdge::Bottom => Alignment::BOTTOM_CENTER,
    };
    LiquidScrollEdgeEffect(
        Modifier::empty()
            .fill_max_width()
            .height(height)
            .align(alignment),
        edge,
        LiquidScrollEdgeEffectStyle::Soft,
    );
}

pub(crate) fn material() -> Glass {
    Glass::lens()
        .edge_refraction(9.5)
        .blur_radius(10.0)
        .saturation(1.32)
        .highlight(0.76)
        .rim_reflection(0.68)
        .dispersion(0.12)
}

fn rim_border(tint: Color) -> Color {
    let luma = 0.299 * tint.0 + 0.587 * tint.1 + 0.114 * tint.2;
    if luma > 0.65 {
        Color::from_rgba_u8(255, 255, 255, 190)
    } else {
        Color::from_rgba_u8(152, 224, 255, 76)
    }
}

pub(crate) fn panel(modifier: Modifier, radius: f32, tint: Color) -> Modifier {
    let max_alpha = if 0.299 * tint.0 + 0.587 * tint.1 + 0.114 * tint.2 > 0.65 {
        0.52
    } else {
        0.42
    };
    let tint = Color(tint.0, tint.1, tint.2, tint.3.min(max_alpha));
    let shape = LiquidShape::RoundedRect(radius);
    modifier
        .glass_effect(material().shape(shape).tint(tint))
        .border(
            0.75,
            Brush::solid(rim_border(tint)),
            RoundedCornerShape::uniform(radius),
        )
}

pub(crate) fn accent_capsule(modifier: Modifier, palette: CrangramPalette) -> Modifier {
    let tint = Color(palette.accent.0, palette.accent.1, palette.accent.2, 0.84);
    let rim = Color::from_rgba_u8(186, 238, 255, 145);
    modifier
        .glass_effect(
            material()
                .shape(LiquidShape::Capsule)
                .tint(tint)
                .highlight(0.90)
                .rim_reflection(0.84),
        )
        .border(1.0, Brush::solid(rim), RoundedCornerShape::uniform(999.0))
}

pub(crate) fn accent_circle(modifier: Modifier, size: f32, palette: CrangramPalette) -> Modifier {
    let tint = Color(palette.accent.0, palette.accent.1, palette.accent.2, 0.86);
    let rim = Color::from_rgba_u8(190, 240, 255, 155);
    modifier
        .size_points(size, size)
        .glass_effect(
            material()
                .shape(LiquidShape::Circle)
                .tint(tint)
                .highlight(0.92)
                .rim_reflection(0.86),
        )
        .border(
            1.0,
            Brush::solid(rim),
            RoundedCornerShape::uniform(size * 0.5),
        )
}
