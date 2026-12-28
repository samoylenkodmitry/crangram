//! Shared Liquid Glass wallpaper, materials, and fullscreen scroll-edge treatments.

use std::{
    rc::Rc,
    sync::{Arc, Once, OnceLock},
};

use cranpose::{
    liquid::{
        Glass, LiquidModifierExt, LiquidScrollEdge, LiquidScrollEdgeEffect,
        LiquidScrollEdgeEffectStyle, LiquidShape,
    },
    prelude::*,
    widgets::{DialogSpec, DialogWithFadingScrim, DismissReason},
};
use cranpose_animation::{Easing, animate_float_as_state_with_initial, animateFloatAsState, tween};
use cranpose_ui_graphics::{RUNTIME_SHADER_PRELUDE_WGSL, request_shader_warm_ups};

use crate::{
    motion::{Entrance, Touch, colour_shift, entering},
    theme::CrangramPalette,
    tide::local_tide,
};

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
    let tide = local_tide();
    let day = animateFloatAsState(
        if palette.is_dark { 0.0 } else { 1.0 },
        tween(520, Easing::FastOutSlowInEasing),
        "wallpaper day",
    );
    Box(
        Modifier::empty()
            .fill_max_size()
            .background(palette.window_bg)
            .graphics_layer(move || {
                let mut shader = RuntimeShader::from_shared_source(ocean());
                shader.set_position_independent(true);
                shader.set_float(0, day.get());
                if let Some(tide) = &tide {
                    tide.frame().write(&mut shader);
                }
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

// A bubble lies on the wallpaper alone, which is smooth already. A clear lens shows the crests
// bend at its rim and saves two blur passes for each bubble.
pub(crate) fn bubble(modifier: Modifier, shape: RoundedCornerShape, tint: Color) -> Modifier {
    let tint = panel_tint(tint);
    modifier
        .glass_effect(
            material()
                .blur_radius(0.0)
                .edge_refraction(13.0)
                .dispersion(0.26)
                .shape(LiquidShape::RoundedRect(18.0))
                .tint(tint),
        )
        .rounded_corner_shape(shape)
        .border(0.75, Brush::solid(rim_border(tint)), shape)
}

fn panel_tint(tint: Color) -> Color {
    let max_alpha = if luma(tint) > 0.65 { 0.52 } else { 0.42 };
    Color(tint.0, tint.1, tint.2, tint.3.min(max_alpha))
}

fn luma(color: Color) -> f32 {
    0.299 * color.0 + 0.587 * color.1 + 0.114 * color.2
}

fn rim_border(tint: Color) -> Color {
    if luma(tint) > 0.65 {
        Color::from_rgba_u8(255, 255, 255, 190)
    } else {
        Color::from_rgba_u8(152, 224, 255, 76)
    }
}

fn panel_glass(radius: f32, tint: Color) -> Glass {
    material()
        .shape(LiquidShape::RoundedRect(radius))
        .tint(panel_tint(tint))
}

fn rim(modifier: Modifier, width: f32, color: Color, radius: f32) -> Modifier {
    modifier.border(
        width,
        Brush::solid(color),
        RoundedCornerShape::uniform(radius),
    )
}

pub(crate) fn panel(modifier: Modifier, radius: f32, tint: Color) -> Modifier {
    rim(
        modifier.glass_effect(panel_glass(radius, tint)),
        0.75,
        rim_border(tint),
        radius,
    )
}

/// A bar that floats over the chat, as wide as the pane.
pub(crate) fn floating_bar(modifier: Modifier, palette: CrangramPalette) -> Modifier {
    panel(
        modifier.fill_max_width().padding_symmetric(8.0, 3.0),
        24.0,
        palette.sidebar_bg,
    )
}

/// A panel that answers `touch` with light.
pub(crate) fn touch_panel(
    touch: Touch,
    modifier: Modifier,
    radius: f32,
    tint: Color,
    centre: Option<(f32, f32)>,
) -> Modifier {
    rim(
        touch.glass(modifier, panel_glass(radius, tint), centre),
        0.75,
        rim_border(tint),
        radius,
    )
}

fn accent_glass(fill: Color) -> Glass {
    material()
        .tint(Color(fill.0, fill.1, fill.2, fill.3.min(0.84)))
        .highlight(0.92)
        .rim_reflection(0.86)
}

/// The bright edge of an accent surface.
pub(crate) const ACCENT_RIM: Color = Color::from_rgba_u8(188, 239, 255, 150);

pub(crate) fn accent_capsule(modifier: Modifier, palette: CrangramPalette) -> Modifier {
    rim(
        modifier.glass_effect(accent_glass(palette.accent).shape(LiquidShape::Capsule)),
        1.0,
        ACCENT_RIM,
        999.0,
    )
}

/// A round button filled with colour. It answers `touch` with light.
pub(crate) fn accent_circle(touch: Touch, modifier: Modifier, size: f32, fill: Color) -> Modifier {
    rim(
        touch.glass(
            modifier.size_points(size, size),
            accent_glass(fill).shape(LiquidShape::Circle),
            Some((size * 0.5, size * 0.5)),
        ),
        1.0,
        ACCENT_RIM,
        size * 0.5,
    )
}

/// The hover and press light of a control that has no glass of its own.
pub(crate) fn soft_indication(palette: CrangramPalette) -> Indication {
    if palette.is_dark {
        Indication::overlay(
            Color::from_rgba_u8(150, 214, 255, 15),
            Color::from_rgba_u8(150, 214, 255, 38),
        )
    } else {
        Indication::overlay(
            Color::from_rgba_u8(0, 96, 176, 13),
            Color::from_rgba_u8(0, 96, 176, 32),
        )
    }
}

/// A modal dialog. The scrim fades in and the glass springs up. A dialog that ignores the window
/// insets is a page of its own and slides in as one.
#[composable]
pub(crate) fn GlassDialog<C>(
    spec: DialogSpec,
    on_dismiss: impl Fn(DismissReason) + 'static,
    content: C,
) where
    C: Fn() + 'static,
{
    let entrance = if spec.apply_window_insets {
        Entrance::Panel
    } else {
        Entrance::Page
    };
    let scrim = animate_float_as_state_with_initial(0.0, 1.0, colour_shift(), "scrim");
    let content = Rc::new(content);
    DialogWithFadingScrim(
        spec,
        Color::from_rgba_u8(0, 10, 28, 150),
        move || scrim.get(),
        on_dismiss,
        move || {
            let content = Rc::clone(&content);
            Box(
                entering(Modifier::empty(), entrance),
                BoxSpec::new(),
                move || content(),
            );
        },
    );
}

/// A small raised pill on top of a glass panel. It draws its own gloss and needs no lens.
pub(crate) fn pebble(modifier: Modifier, radius: f32, tint: Color, rim_color: Color) -> Modifier {
    let lit = lighter(tint, 0.22);
    let modifier = modifier.draw_behind(move |scope| {
        let height = scope.size().height;
        scope.draw_round_rect(
            Brush::vertical_gradient(vec![lit, tint], 0.0, height),
            CornerRadii::uniform(radius),
        );
    });
    rim(modifier, 1.0, rim_color, radius)
}

/// The raised pill of the selected row. `presence` runs from 0 to 1 and needs no recomposition.
pub(crate) fn selection(
    modifier: Modifier,
    radius: f32,
    tint: Color,
    presence: State<f32>,
) -> Modifier {
    let lit = lighter(tint, 0.16);
    modifier.draw_behind(move |scope| {
        let presence = presence.get();
        if presence < 0.004 {
            return;
        }
        let shown = |color: Color, alpha: f32| Color(color.0, color.1, color.2, alpha * presence);
        let size = scope.size();
        let radii = CornerRadii::uniform(radius);
        scope.draw_round_rect(
            Brush::vertical_gradient(
                vec![shown(lit, tint.3), shown(tint, tint.3)],
                0.0,
                size.height,
            ),
            radii,
        );
        scope.draw_round_rect_stroked(
            Brush::vertical_gradient(
                vec![shown(Color::WHITE, 0.46), shown(Color::WHITE, 0.10)],
                0.0,
                size.height,
            ),
            radii,
            Stroke::new(1.0),
        );
    })
}

/// `color` moved towards white by `amount`.
pub(crate) fn lighter(color: Color, amount: f32) -> Color {
    mix(color, Color(1.0, 1.0, 1.0, color.3), amount)
}

/// The colour that lies `amount` of the way from one colour to another.
pub(crate) fn mix(from: Color, to: Color, amount: f32) -> Color {
    let channel = |from: f32, to: f32| from + (to - from) * amount;
    Color(
        channel(from.0, to.0),
        channel(from.1, to.1),
        channel(from.2, to.2),
        channel(from.3, to.3),
    )
}
