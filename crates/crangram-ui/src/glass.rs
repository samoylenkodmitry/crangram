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
    data::GlassSurface,
    live_glass::{border_colour, material},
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

pub(crate) fn bubble(modifier: Modifier, shape: RoundedCornerShape, tint: Color) -> Modifier {
    let surface = GlassSurface::Bubbles;
    let material = material(surface);
    let glass = material.glass(surface, LiquidShape::RoundedRect(18.0), tint);
    let modifier = modifier.glass_effect(glass).rounded_corner_shape(shape);
    material.border(modifier, border_colour(tint), shape)
}

/// A glass with the border of its surface. `touch` lights it from `centre`.
#[derive(Clone, Copy)]
struct Pane {
    surface: GlassSurface,
    shape: LiquidShape,
    tint: Color,
    border: Color,
    /// The corner radius of the border.
    radius: f32,
}

impl Pane {
    fn draw(self, place: impl FnOnce(Glass) -> Modifier) -> Modifier {
        let material = material(self.surface);
        material.border(
            place(material.glass(self.surface, self.shape, self.tint)),
            self.border,
            RoundedCornerShape::uniform(self.radius),
        )
    }

    fn panel(radius: f32, tint: Color) -> Self {
        Self {
            surface: GlassSurface::Bars,
            shape: LiquidShape::RoundedRect(radius),
            tint,
            border: border_colour(tint),
            radius,
        }
    }
}

pub(crate) fn panel(modifier: Modifier, radius: f32, tint: Color) -> Modifier {
    Pane::panel(radius, tint).draw(|glass| modifier.glass_effect(glass))
}

/// The glass of a search field.
pub(crate) fn field(modifier: Modifier, tint: Color) -> Modifier {
    Pane {
        shape: LiquidShape::Capsule,
        border: Color::from_rgba_u8(178, 225, 255, 82),
        ..Pane::panel(999.0, tint)
    }
    .draw(|glass| modifier.glass_effect(glass))
}

/// The glass of the chat list and of dialogs.
pub(crate) fn card(modifier: Modifier, radius: f32, palette: CrangramPalette) -> Modifier {
    let (tint, border) = if palette.is_dark {
        (palette.sidebar_bg, Color::from_rgba_u8(155, 224, 255, 72))
    } else {
        (Color::WHITE, Color::from_rgba_u8(255, 255, 255, 210))
    };
    Pane {
        surface: GlassSurface::Cards,
        shape: LiquidShape::RoundedRect(radius),
        tint,
        border,
        radius,
    }
    .draw(|glass| modifier.glass_effect(glass))
}

/// The glass of a button with a label.
pub(crate) fn pill(touch: Touch, modifier: Modifier, tint: Color) -> Modifier {
    Pane {
        surface: GlassSurface::Pills,
        shape: LiquidShape::Capsule,
        tint,
        border: border_colour(tint),
        radius: 999.0,
    }
    .draw(|glass| touch.glass(modifier, glass, None))
}

/// The glass of a row that acts as a button.
pub(crate) fn row(modifier: Modifier, radius: f32, tint: Color) -> Modifier {
    Pane {
        surface: GlassSurface::Pills,
        shape: LiquidShape::RoundedRect(radius),
        tint,
        border: border_colour(tint),
        radius,
    }
    .draw(|glass| modifier.glass_effect(glass))
}

fn rim(modifier: Modifier, width: f32, color: Color, radius: f32) -> Modifier {
    modifier.border(
        width,
        Brush::solid(color),
        RoundedCornerShape::uniform(radius),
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
    Pane::panel(radius, tint).draw(|glass| touch.glass(modifier, glass, centre))
}

/// The bright edge of an accent surface.
pub(crate) const ACCENT_RIM: Color = Color::from_rgba_u8(188, 239, 255, 150);

pub(crate) fn accent_capsule(modifier: Modifier, palette: CrangramPalette) -> Modifier {
    Pane {
        surface: GlassSurface::Accents,
        shape: LiquidShape::Capsule,
        tint: palette.accent,
        border: ACCENT_RIM,
        radius: 999.0,
    }
    .draw(|glass| modifier.glass_effect(glass))
}

/// A round button filled with colour. It answers `touch` with light.
pub(crate) fn accent_circle(touch: Touch, modifier: Modifier, size: f32, fill: Color) -> Modifier {
    Pane {
        surface: GlassSurface::Accents,
        shape: LiquidShape::Circle,
        tint: fill,
        border: ACCENT_RIM,
        radius: size * 0.5,
    }
    .draw(|glass| {
        touch.glass(
            modifier.size_points(size, size),
            glass,
            Some((size * 0.5, size * 0.5)),
        )
    })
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
