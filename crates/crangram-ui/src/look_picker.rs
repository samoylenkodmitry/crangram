//! The part of the settings page that chooses the material behind the glass and the colour of the
//! glass.

use cranpose::{
    prelude::{
        Box, BoxSpec, Brush, Color, Column, ColumnSpec, LinearArrangement, Modifier, Point,
        RoundedCornerShape, Row, RowSpec, Size, Text, composable, key,
    },
    text::FontWeight,
};
use cranpose_animation::animateColorAsState;
use cranpose_coroflow::{Handle, StateFlowCollect};

use crate::{
    data::{Backdrop, GlassStyle, GlassTint},
    motion::{colour_shift, rememberTouch},
    presentation::{GlassViewModel, SettingsViewModel},
    tab_lens::SegmentedChoice,
    theme::{CrangramPalette, centered_text_style, text_style},
    wallpaper::MaterialPicture,
};

const TILES_IN_ROW: usize = 4;
const TILE_RADIUS: f32 = 14.0;
const TILE_HEIGHT: f32 = 92.0;
const SWATCH: f32 = 30.0;
const RING: f32 = 2.5;

/// Chooses the look of the app. Every choice shows at once.
#[composable]
pub(crate) fn LookPicker(
    vm: Handle<SettingsViewModel>,
    glass_vm: Handle<GlassViewModel>,
    palette: CrangramPalette,
) {
    let look = vm.get().appearance().collectAsState().get();
    let style = glass_vm.get().state().collectAsState().get().choice.style;
    Column(
        Modifier::empty().fill_max_width(),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            Caption("Background", palette);
            for row in Backdrop::ALL.chunks(TILES_IN_ROW) {
                key(row[0] as usize, move || {
                    Row(
                        Modifier::empty().fill_max_width().selectable_group(),
                        RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(8.0)),
                        move || {
                            for &backdrop in row {
                                key(backdrop as usize, move || {
                                    MaterialTile(vm, backdrop, look.backdrop, palette);
                                });
                            }
                            // The tiles of a short row keep their width.
                            for _ in row.len()..TILES_IN_ROW {
                                Box(Modifier::empty().weight(1.0), BoxSpec::new(), || {});
                            }
                        },
                    );
                });
            }
            Caption("Glass", palette);
            SegmentedChoice(
                GlassStyle::ALL.map(|style| style.label().into()).to_vec(),
                GlassStyle::ALL.iter().position(|&known| known == style),
                palette,
                move |at| glass_vm.get().on_style(GlassStyle::ALL[at]),
            );
            Caption("Glass colour", palette);
            Row(
                Modifier::empty().fill_max_width().selectable_group(),
                RowSpec::new().horizontal_arrangement(LinearArrangement::SpaceBetween),
                move || {
                    for tint in GlassTint::ALL {
                        key(tint as usize, move || {
                            TintSwatch(vm, tint, look.tint, palette);
                        });
                    }
                },
            );
        },
    );
}

#[composable]
fn Caption(text: &'static str, palette: CrangramPalette) {
    Text(
        text,
        Modifier::empty(),
        text_style(12.5, FontWeight::MEDIUM, palette.text_secondary),
    );
}

// The ring around the chosen one.
#[composable]
fn ring(modifier: Modifier, colour: Color, radius: f32) -> Modifier {
    let colour = animateColorAsState(colour, colour_shift(), "choice ring").get();
    modifier.border(
        RING,
        Brush::solid(colour),
        RoundedCornerShape::uniform(radius),
    )
}

#[composable]
fn MaterialTile(
    vm: Handle<SettingsViewModel>,
    backdrop: Backdrop,
    chosen: Backdrop,
    palette: CrangramPalette,
) {
    let touch = rememberTouch();
    let is_chosen = backdrop == chosen;
    let (edge, ink) = if is_chosen {
        (palette.accent, palette.text_primary)
    } else {
        (palette.divider.with_alpha(0.0), palette.text_secondary)
    };
    let tile = touch
        .lift(Modifier::empty(), 0.05)
        .weight(1.0)
        .merge_descendants()
        .semantics(move |config| config.selected = Some(is_chosen))
        .test_tag(format!("backdrop-{}", backdrop.key()));
    Column(
        touch.clickable(tile, move |_: Point| vm.get().on_backdrop(backdrop)),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(4.0)),
        move || {
            let frame = Modifier::empty().fill_max_width().height(TILE_HEIGHT);
            Box(
                ring(frame, edge, TILE_RADIUS + RING).padding(RING + 1.0),
                BoxSpec::new(),
                move || {
                    MaterialPicture(
                        backdrop,
                        palette,
                        Modifier::empty()
                            .fill_max_size()
                            .rounded_corners(TILE_RADIUS)
                            .clip_to_bounds(),
                    );
                },
            );
            Text(
                backdrop.label(),
                Modifier::empty().fill_max_width(),
                centered_text_style(11.5, FontWeight::MEDIUM, ink),
            );
        },
    );
}

#[composable]
fn TintSwatch(
    vm: Handle<SettingsViewModel>,
    tint: GlassTint,
    chosen: GlassTint,
    palette: CrangramPalette,
) {
    let touch = rememberTouch();
    let is_chosen = tint == chosen;
    let edge = if is_chosen {
        palette.text_primary
    } else {
        palette.divider.with_alpha(0.0)
    };
    let swatch = touch
        .lift(Modifier::empty(), 0.12)
        .size_points(SWATCH, SWATCH)
        .content_description(tint.label())
        .semantics(move |config| config.selected = Some(is_chosen))
        .test_tag(format!("glass-tint-{}", tint.key()));
    let [light, deep] = CrangramPalette::swatch(tint);
    Box(
        ring(
            touch.clickable(swatch, move |_: Point| vm.get().on_tint(tint)),
            edge,
            SWATCH * 0.5,
        )
        .padding(RING + 1.5),
        BoxSpec::new(),
        move || {
            Box(
                Modifier::empty().fill_max_size().draw_behind(move |scope| {
                    let Size { width, height } = scope.size();
                    scope.draw_circle(
                        Brush::vertical_gradient(vec![light, deep], 0.0, height),
                        Point::new(width * 0.5, height * 0.5),
                        width.min(height) * 0.5,
                    );
                }),
                BoxSpec::new(),
                || {},
            );
        },
    );
}
