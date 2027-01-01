//! Shared Liquid Glass materials.

use std::{rc::Rc, time::Duration};

use cranpose::{
    LaunchedEffect, ModalBackProgress, delay,
    liquid::LiquidShape,
    prelude::*,
    widgets::{DialogSpec, DialogWithFadingScrim, DismissReason},
};
use cranpose_animation::animate_float_as_state_with_initial;
use cranpose_navigation::SwipeBackArea;

use crate::{
    bubble_look::BubbleLook,
    cover::CoverBeneath,
    data::GlassSurface,
    drop_seed::DropSeed,
    live_glass::{Ground, current_ground, is_clear, material, provide_ground},
    motion::{Entrance, colour_shift, entering},
    swipe_out::rememberSwipeOut,
    theme::CrangramPalette,
    tide::MovesWater,
};

const SHEET_BLUR: f32 = 22.0;

/// Layout and outline shared by individual messages and albums.
#[derive(Clone, Copy)]
pub(crate) struct BubbleLayout {
    pub(crate) outgoing: bool,
    pub(crate) grouped_with_prev: bool,
    pub(crate) seed: DropSeed,
}

impl BubbleLayout {
    pub(crate) fn arrangement(self) -> LinearArrangement {
        if self.outgoing {
            LinearArrangement::End
        } else {
            LinearArrangement::Start
        }
    }

    pub(crate) fn alignment(self) -> HorizontalAlignment {
        if self.outgoing {
            HorizontalAlignment::End
        } else {
            HorizontalAlignment::Start
        }
    }

    pub(crate) fn surface(self, tint: Color, ring: Color) -> Modifier {
        let BubbleLook { corner, join, .. } = BubbleLook::current();
        let top = if self.grouped_with_prev { join } else { corner };
        let shape = if self.outgoing {
            RoundedCornerShape::new(corner, top, join, corner)
        } else {
            RoundedCornerShape::new(top, corner, corner, join)
        };
        let surface = material(GlassSurface::Bubbles)
            .seeded(self.seed)
            .lay(Modifier::empty(), LiquidShape::Corners(shape), tint)
            .rounded_corner_shape(shape);
        if ring.3 > 0.01 {
            surface.border(2.0, Brush::solid(ring), shape)
        } else {
            surface
        }
    }
}

/// The glass of a surface over its tint.
#[derive(Clone, Copy)]
struct Pane {
    surface: GlassSurface,
    shape: LiquidShape,
    tint: Color,
}

impl Pane {
    fn lay(self, modifier: Modifier) -> Modifier {
        material(self.surface)
            .grounded()
            .lay(modifier, self.shape, self.tint)
    }

    fn panel(radius: f32, tint: Color) -> Self {
        Self {
            surface: GlassSurface::Bars,
            shape: LiquidShape::RoundedRect(radius),
            tint,
        }
    }
}

pub(crate) fn panel(modifier: Modifier, radius: f32, tint: Color) -> Modifier {
    Pane::panel(radius, tint).lay(modifier)
}

/// The ground of a text field. Words that pass under it stay sharp.
pub(crate) fn input(modifier: Modifier, radius: f32, palette: CrangramPalette) -> Modifier {
    panel(modifier, radius, palette.sidebar_bg)
}

/// The glass of a search field.
pub(crate) fn field(modifier: Modifier, tint: Color) -> Modifier {
    Pane {
        shape: LiquidShape::Capsule,
        ..Pane::panel(999.0, tint)
    }
    .lay(modifier)
}

/// The glass of a card. A card on another glass is bare, so no rectangle lies in a rectangle.
pub(crate) fn card(modifier: Modifier, radius: f32, palette: CrangramPalette) -> Modifier {
    if current_ground() != Ground::Page {
        return modifier;
    }
    Pane {
        surface: GlassSurface::Cards,
        shape: LiquidShape::RoundedRect(radius),
        tint: card_tint(palette),
    }
    .lay(modifier)
}

/// The glass of a sheet over a page. It blurs the words behind it, so they stay out of its own.
pub(crate) fn sheet(modifier: Modifier, radius: f32, palette: CrangramPalette) -> Modifier {
    let shape = LiquidShape::RoundedRect(radius);
    material(GlassSurface::Cards)
        .blurred(SHEET_BLUR)
        .lay(modifier, shape, card_tint(palette))
}

/// The glass of a dialog or a menu over a page, whatever lies around it. Clear glass has no colour
/// that hides the words behind it, so it blurs them.
pub(crate) fn raised(modifier: Modifier, radius: f32, palette: CrangramPalette) -> Modifier {
    if is_clear() {
        // The edge of the water lies this far inside, so nothing that scrolls shows past it.
        const EDGE_ROOM: f32 = 7.0;
        sheet(modifier, radius, palette).padding_symmetric(0.0, EDGE_ROOM)
    } else {
        let shape = LiquidShape::RoundedRect(radius);
        material(GlassSurface::Cards).lay(modifier, shape, card_tint(palette))
    }
}

fn card_tint(palette: CrangramPalette) -> Color {
    if palette.is_dark {
        palette.sidebar_bg
    } else {
        Color::WHITE
    }
}

/// A drop of clear glass over a round picture of `size`. It bends the edge of the picture and wears
/// a bright rim. The other glass leaves the picture alone.
#[composable]
pub(crate) fn Bubble(size: f32, palette: CrangramPalette) {
    if !is_clear() {
        return;
    }
    // A picture is much brighter than the water, so the rim over it needs less light.
    const SHINE: f32 = 0.4;
    let drop = material(GlassSurface::Bubbles).over_picture(SHINE).lay(
        Modifier::empty().size_points(size, size),
        LiquidShape::Circle,
        palette.surface.with_alpha(0.0),
    );
    Box(drop.hide_from_accessibility(), BoxSpec::new(), || {});
}

/// The glass of a button with a label.
pub(crate) fn pill(modifier: Modifier, tint: Color) -> Modifier {
    Pane {
        surface: GlassSurface::Pills,
        shape: LiquidShape::Capsule,
        tint,
    }
    .lay(modifier)
}

/// The glass of a row that acts as a button.
pub(crate) fn row(modifier: Modifier, radius: f32, tint: Color) -> Modifier {
    Pane {
        surface: GlassSurface::Pills,
        shape: LiquidShape::RoundedRect(radius),
        tint,
    }
    .lay(modifier)
}

fn rim(modifier: Modifier, width: f32, color: Color, radius: f32) -> Modifier {
    modifier.border(
        width,
        Brush::solid(color),
        RoundedCornerShape::uniform(radius),
    )
}

/// A veil over the wallpaper, from edge to edge, that keeps the rows of a list readable. Clear
/// glass only takes the glare off it.
pub(crate) fn list_veil(modifier: Modifier, palette: CrangramPalette) -> Modifier {
    let strength = if is_clear() {
        if palette.is_dark { 0.30 } else { 0.22 }
    } else if crate::live_glass::is_transparency_reduced() {
        if palette.is_dark { 0.92 } else { 0.90 }
    } else if palette.is_dark {
        0.42
    } else {
        0.26
    };
    modifier.background(palette.sidebar_bg.with_alpha(strength))
}

/// A bar that floats over the chat, as wide as the pane.
pub(crate) fn floating_bar(modifier: Modifier, palette: CrangramPalette) -> Modifier {
    panel(
        modifier.fill_max_width().padding_symmetric(8.0, 3.0),
        24.0,
        palette.sidebar_bg,
    )
}

/// A floating bar of one or more lines. Its buttons and its field have no glass of their own.
#[composable]
pub(crate) fn FloatingBar<C>(
    modifier: Modifier,
    tag: &'static str,
    palette: CrangramPalette,
    content: C,
) where
    C: Fn() + 'static,
{
    Column(
        floating_bar(modifier, palette).test_tag(tag),
        ColumnSpec::new(),
        move || provide_ground(Ground::Bar, || content()),
    );
}

/// What a bubble holds. Whatever lies in the bubble is flat.
#[composable]
pub(crate) fn BubbleColumn<C>(modifier: Modifier, spec: ColumnSpec, content: C)
where
    C: Fn() + 'static,
{
    Column(modifier, spec, move || {
        provide_ground(Ground::Glass, || content())
    });
}

/// The bright edge of an accent surface.
pub(crate) const ACCENT_RIM: Color = Color::from_rgba_u8(188, 239, 255, 150);

pub(crate) fn accent_capsule(modifier: Modifier, palette: CrangramPalette) -> Modifier {
    Pane {
        surface: GlassSurface::Accents,
        shape: LiquidShape::Capsule,
        tint: palette.accent,
    }
    .lay(modifier)
}

/// A round button filled with colour.
pub(crate) fn accent_circle(modifier: Modifier, size: f32, fill: Color) -> Modifier {
    Pane {
        surface: GlassSurface::Accents,
        shape: LiquidShape::Circle,
        tint: fill,
    }
    .lay(modifier.size_points(size, size))
}

/// The hover and press light of a control that has no glass of its own. A control without a shape
/// lights up with round corners.
pub(crate) fn soft_indication(palette: CrangramPalette) -> Indication {
    let (hovered, pressed) = if palette.is_dark {
        (
            Color::from_rgba_u8(150, 214, 255, 15),
            Color::from_rgba_u8(150, 214, 255, 38),
        )
    } else {
        (
            Color::from_rgba_u8(0, 96, 176, 13),
            Color::from_rgba_u8(0, 96, 176, 32),
        )
    };
    Indication::overlay(hovered, pressed).rounded(12.0)
}

// The least room between a panel and the edges of the window.
const PANEL_MARGIN: f32 = 14.0;
// The spring that brings a page in has settled by then.
const PAGE_ARRIVES: Duration = Duration::from_millis(700);

/// A modal dialog. The scrim fades in and the glass springs up. A dialog that ignores the window
/// insets is a page of its own and slides in as one. A dialog that closes on the back gesture follows
/// a finger that drags it to the right.
#[composable]
pub(crate) fn GlassDialog<C>(
    spec: DialogSpec,
    on_dismiss: impl Fn(DismissReason) + 'static,
    content: C,
) where
    C: Fn() + 'static,
{
    let is_page = !spec.apply_window_insets;
    let entrance = if is_page {
        Entrance::Page
    } else {
        Entrance::Panel
    };
    let on_dismiss = Rc::new(on_dismiss);
    let close = Rc::clone(&on_dismiss);
    let out = rememberSwipeOut(move || close(DismissReason::BackRequested));
    let scrim = animate_float_as_state_with_initial(0.0, 1.0, colour_shift(), "scrim");
    if is_page {
        let page = out.clone();
        let has_arrived = rememberMutableStateOf(|| false);
        LaunchedEffect((), async move |_| {
            delay(PAGE_ARRIVES).await;
            has_arrived.set(true);
        });
        let is_at_rest = derivedStateOf(move || has_arrived.get() && page.left() >= 1.0);
        CoverBeneath(is_at_rest.get());
    }
    let content = Rc::new(content);
    let (dimmed, leaving) = (out.clone(), out.clone());
    DialogWithFadingScrim(
        spec,
        Color::from_rgba_u8(0, 10, 28, 150),
        move || scrim.get() * dimmed.left(),
        move |reason| {
            if reason == DismissReason::BackRequested && leaving.has_moved() {
                leaving.leave();
            } else {
                on_dismiss(reason);
            }
        },
        move || {
            let content = Rc::clone(&content);
            // A panel never touches the edges of a narrow window.
            let room = if is_page { 0.0 } else { PANEL_MARGIN };
            let carried = out.clone();
            let surface = move || {
                let content = Rc::clone(&content);
                Box(
                    entering(carried.carried(Modifier::empty()).padding(room), entrance),
                    BoxSpec::new(),
                    move || {
                        if is_page {
                            content();
                        } else {
                            provide_ground(Ground::Glass, || content());
                        }
                    },
                );
            };
            let follows_swipe = spec.dismiss_on_back;
            if follows_swipe {
                let followed = out.clone();
                ModalBackProgress(move |progress| followed.follow(progress));
            }
            let swiped = move || {
                let surface = surface.clone();
                if follows_swipe {
                    SwipeBackArea(Modifier::empty(), surface);
                } else {
                    surface();
                }
            };
            if is_page {
                MovesWater(swiped);
            } else {
                swiped();
            }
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
