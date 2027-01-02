//! The material behind the glass of the app.

use std::{
    cell::OnceCell,
    sync::{Arc, OnceLock},
};

use crangram_client::ChatWallpaperOverride;
use cranpose::{
    prelude::*,
    widgets::{AnimatedVisibility, fade_in, fade_out},
};
use cranpose_animation::{Easing, animateFloatAsState, tween};
use cranpose_services::{ImageLoadState, ImageRequest, rememberAsyncImage};
use cranpose_ui_graphics::{RUNTIME_SHADER_PRELUDE_WGSL, request_shader_warm_ups};

use crate::{
    data::{Appearance, Backdrop},
    dye,
    motion::colour_shift,
    theme::CrangramPalette,
    tide::{TideFrame, local_tide},
    wake,
};

// The slot of the dye, after the numbers of the tide.
const DYE: usize = 20;
// A small picture of a material stands still at this turn of the drift.
const POSE: f32 = 0.6;
const NOISE: &str = include_str!("wallpaper/noise.wgsl");

fn source(backdrop: Backdrop) -> Arc<str> {
    static SOURCES: [OnceLock<Arc<str>>; Backdrop::ALL.len()] =
        [const { OnceLock::new() }; Backdrop::ALL.len()];
    let source = SOURCES[backdrop as usize].get_or_init(|| {
        let surface = match backdrop {
            Backdrop::Water => include_str!("wallpaper/water.wgsl"),
            Backdrop::Silk => include_str!("wallpaper/silk.wgsl"),
            Backdrop::Marble => include_str!("wallpaper/marble.wgsl"),
            Backdrop::Mercury => include_str!("wallpaper/mercury.wgsl"),
            Backdrop::Pearl => include_str!("wallpaper/pearl.wgsl"),
            Backdrop::Walnut => include_str!("wallpaper/walnut.wgsl"),
            Backdrop::Leather => include_str!("wallpaper/leather.wgsl"),
            Backdrop::Sand => include_str!("wallpaper/sand.wgsl"),
            Backdrop::Amethyst => include_str!("wallpaper/amethyst.wgsl"),
            Backdrop::Ice => include_str!("wallpaper/ice.wgsl"),
            Backdrop::Lava => include_str!("wallpaper/lava.wgsl"),
            Backdrop::Rain => include_str!("wallpaper/rain.wgsl"),
            Backdrop::Tiles => include_str!("wallpaper/tiles.wgsl"),
            Backdrop::Mosaic => include_str!("wallpaper/mosaic.wgsl"),
            Backdrop::Snow => include_str!("wallpaper/snow.wgsl"),
            Backdrop::Christmas => include_str!("wallpaper/christmas.wgsl"),
            Backdrop::Lake => concat!(
                include_str!("wallpaper/lake_view.wgsl"),
                include_str!("wallpaper/lake.wgsl")
            ),
        };
        let tide = include_str!("wallpaper/tide.wgsl");
        Arc::from(format!(
            "{RUNTIME_SHADER_PRELUDE_WGSL}{NOISE}{tide}{surface}"
        ))
    });
    Arc::clone(source)
}

// The land around the lake and the stones on its bed. They stand still and take long to draw, so a
// shader of their own draws them once for the shader that moves the water.
fn still_lake(palette: CrangramPalette) -> RuntimeShader {
    static SOURCE: OnceLock<Arc<str>> = OnceLock::new();
    let source = SOURCE.get_or_init(|| {
        let view = include_str!("wallpaper/lake_view.wgsl");
        let still = include_str!("wallpaper/lake_still.wgsl");
        Arc::from(format!("{RUNTIME_SHADER_PRELUDE_WGSL}{NOISE}{view}{still}"))
    });
    let mut shader = RuntimeShader::from_shared_source(Arc::clone(source));
    shader.set_float(0, if palette.is_dark { 0.0 } else { 1.0 });
    shader
}

fn shader(backdrop: Backdrop) -> RuntimeShader {
    let mut shader = RuntimeShader::from_shared_source(source(backdrop));
    shader.set_position_independent(true);
    shader
}

/// `backdrop` as one frame of `tide` leaves it, at the light `day` between night and noon.
fn painted(backdrop: Backdrop, dye: Color, day: f32, tide: TideFrame) -> GraphicsLayer {
    let mut shader = shader(backdrop);
    shader.set_float(0, day);
    tide.write(&mut shader);
    for (offset, value) in dye::light(dye).into_iter().enumerate() {
        shader.set_float(DYE + offset, value);
    }
    GraphicsLayer {
        render_effect: Some(RenderEffect::runtime_shader(shader)),
        ..Default::default()
    }
}

/// The look of the app at this part of the UI.
pub(crate) fn local_appearance() -> CompositionLocal<Appearance> {
    thread_local! {
        static LOOK: OnceCell<CompositionLocal<Appearance>> = const { OnceCell::new() };
    }
    LOOK.with(|slot| {
        slot.get_or_init(|| compositionLocalOf(Appearance::default))
            .clone()
    })
}

/// Fills its place with the chosen material, which follows the tide.
#[composable]
pub(crate) fn Wallpaper(palette: CrangramPalette) {
    let chosen = local_appearance().current().backdrop;
    Box(
        Modifier::empty()
            .fill_max_size()
            .background(palette.window_bg),
        BoxSpec::new(),
        move || {
            for backdrop in Backdrop::ALL {
                key(backdrop as usize, move || {
                    AnimatedVisibility(
                        backdrop == chosen,
                        fade_in().with_animation(colour_shift()),
                        fade_out().with_animation(colour_shift()),
                        move || LiveMaterial(backdrop, palette),
                    );
                });
            }
        },
    );
}

#[composable]
fn LiveMaterial(backdrop: Backdrop, palette: CrangramPalette) {
    remember(move || {
        let still = (backdrop == Backdrop::Lake).then(|| still_lake(palette));
        request_shader_warm_ups([shader(backdrop), wake::shader()].into_iter().chain(still));
    });
    let tide = local_tide();
    let day = animateFloatAsState(
        if palette.is_dark { 0.0 } else { 1.0 },
        tween(520, Easing::FastOutSlowInEasing),
        "wallpaper day",
    );
    let reduced = crate::motion::local_reduced_motion().current();
    let waves = tide.clone();
    let material = move || {
        let tide = tide.clone();
        Box(
            Modifier::empty().fill_max_size().graphics_layer(move || {
                let frame = if reduced {
                    TideFrame::still(POSE)
                } else {
                    tide.as_ref().map(|tide| tide.frame()).unwrap_or_default()
                };
                painted(backdrop, palette.silk, day.get(), frame)
            }),
            BoxSpec::new(),
            move || Sheet(backdrop, palette),
        );
    };
    // The waves bend the picture of the material, which costs little next to the material itself.
    Box(
        Modifier::empty()
            .fill_max_size()
            .graphics_layer(move || GraphicsLayer {
                render_effect: waves
                    .as_ref()
                    .filter(|_| !reduced)
                    .and_then(|tide| tide.wake().effect(softness(backdrop), shore(backdrop))),
                ..Default::default()
            }),
        BoxSpec::new(),
        material,
    );
}

// How much a material gives way to a finger.
fn softness(backdrop: Backdrop) -> f32 {
    match backdrop {
        Backdrop::Lake | Backdrop::Water | Backdrop::Rain | Backdrop::Mercury => 1.0,
        Backdrop::Silk | Backdrop::Pearl | Backdrop::Lava | Backdrop::Sand => 0.6,
        Backdrop::Marble
        | Backdrop::Walnut
        | Backdrop::Leather
        | Backdrop::Amethyst
        | Backdrop::Ice
        | Backdrop::Tiles
        | Backdrop::Mosaic
        | Backdrop::Snow
        | Backdrop::Christmas => 0.3,
    }
}

// Where the water of a material begins, as a part of the height.
fn shore(backdrop: Backdrop) -> Option<f32> {
    (backdrop == Backdrop::Lake).then_some(0.30)
}

#[composable]
pub(crate) fn ChatWallpaperBackdrop(
    override_entry: &ChatWallpaperOverride,
    palette: CrangramPalette,
) {
    if let Some(backdrop_key) = override_entry.local_backdrop.as_deref()
        && let Some(backdrop) = Backdrop::ALL
            .into_iter()
            .find(|known| known.key() == backdrop_key)
    {
        let current = local_appearance().current();
        let chat_look = Appearance {
            backdrop,
            ..current
        };
        CompositionLocalProvider([local_appearance().provides(chat_look)], move || {
            Wallpaper(palette);
        });
        return;
    }
    if let Some(wp) = &override_entry.telegram_wallpaper {
        let top = crate::settings_view::appearance_prefs::rgb24_to_color(
            wp.background_color.unwrap_or(0x102840),
        );
        let bottom = crate::settings_view::appearance_prefs::rgb24_to_color(
            wp.second_background_color
                .or(wp.background_color)
                .unwrap_or(0x0A1828),
        );
        let scrim = if palette.is_dark {
            Color(0.0, 0.0, 0.0, 0.22)
        } else {
            Color(1.0, 1.0, 1.0, 0.12)
        };
        Canvas(
            Modifier::empty()
                .fill_max_size()
                .test_tag("chat-custom-wallpaper"),
            move |scope| {
                let Size { height, .. } = scope.size();
                scope.draw_rect(Brush::vertical_gradient(vec![top, bottom], 0.0, height));
                scope.draw_rect(Brush::solid(scrim));
            },
        );
    }
}

/// What the shader of a material reads. Most of them need nothing.
#[composable]
fn Sheet(backdrop: Backdrop, palette: CrangramPalette) {
    match backdrop {
        Backdrop::Tiles => TilePictures(),
        Backdrop::Lake => {
            Box(
                Modifier::empty()
                    .fill_max_size()
                    .graphics_layer(move || GraphicsLayer {
                        render_effect: Some(RenderEffect::runtime_shader(still_lake(palette))),
                        ..Default::default()
                    }),
                BoxSpec::new(),
                || {},
            );
        }
        _ => {}
    }
}

#[composable]
fn TilePictures() {
    static PICTURES: &[u8] = include_bytes!("wallpaper/tiles.jpg");
    let request = remember(|| ImageRequest::bytes("wallpaper-tiles", PICTURES));
    let sheet = rememberAsyncImage(request.with(ImageRequest::clone)).get();
    if let ImageLoadState::Ready(sheet) = sheet {
        Image(
            BitmapPainter(sheet),
            None,
            Modifier::empty().fill_max_size(),
            Alignment::CENTER,
            ContentScale::FillBounds,
            1.0,
            None,
        );
    }
}

/// A small picture of a material that stands still.
#[composable]
pub(crate) fn MaterialPicture(backdrop: Backdrop, palette: CrangramPalette, modifier: Modifier) {
    let day = if palette.is_dark { 0.0 } else { 1.0 };
    Box(
        modifier
            .graphics_layer(move || painted(backdrop, palette.silk, day, TideFrame::still(POSE))),
        BoxSpec::new(),
        move || Sheet(backdrop, palette),
    );
}
