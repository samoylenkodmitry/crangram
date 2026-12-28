//! Shared wallpaper and edge treatments for the window and full-screen overlays.

use std::sync::{Arc, OnceLock};

use cranpose::{
    liquid::{Glass, LiquidModifierExt, LiquidShape},
    prelude::*,
};
use cranpose_ui_graphics::{
    GradientBlurDirection, GradientBlurProfile, RUNTIME_SHADER_PRELUDE_WGSL,
};

use crate::theme::CrangramPalette;

fn ocean() -> Arc<str> {
    static SOURCE: OnceLock<Arc<str>> = OnceLock::new();
    Arc::clone(SOURCE.get_or_init(|| {
        Arc::from(format!(
            "{RUNTIME_SHADER_PRELUDE_WGSL}{}",
            include_str!("ocean.wgsl")
        ))
    }))
}

#[composable]
pub(crate) fn Wallpaper(palette: CrangramPalette) {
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

pub(crate) fn edge_blur(modifier: Modifier) -> Modifier {
    modifier.backdrop_gradient_blur(
        18.0.into(),
        0.0.into(),
        GradientBlurDirection::TopToBottom,
        GradientBlurProfile::GAUSSIAN,
    )
}

pub(crate) fn material() -> Glass {
    Glass::lens()
        .edge_refraction(9.0)
        .blur_radius(8.0)
        .saturation(1.28)
        .highlight(0.72)
        .rim_reflection(0.64)
        .dispersion(0.12)
}

pub(crate) fn panel(modifier: Modifier, radius: f32, tint: Color) -> Modifier {
    let tint = Color(tint.0, tint.1, tint.2, tint.3.min(0.39));
    let shape = LiquidShape::RoundedRect(radius);
    modifier
        .glass_effect(material().shape(shape).tint(tint))
        .border(
            0.75,
            Brush::solid(Color::from_rgba_u8(140, 222, 255, 83)),
            RoundedCornerShape::uniform(radius),
        )
}
