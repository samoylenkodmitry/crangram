//! Chat and topic actions share the same gestures and glass menu.
use std::rc::Rc;

use cranpose::{
    prelude::{
        Alignment, Box, BoxSpec, Color, Column, ColumnSpec, GraphicsLayer, Modifier, Point,
        PointerButton, PointerEventKind, RenderEffect, Row, RowSpec, ScrollState, Text,
        TextWithOptions, VerticalAlignment, composable, local_density, remember,
    },
    text::FontWeight,
    widgets::{DialogSpec, DialogWithFadingScrim},
};
use cranpose_animation::animate_float_as_state_with_initial;

use crate::{
    icons::{IconKind, VectorIcon},
    motion::{colour_shift, rememberTouch},
    quiet_tap::QuietTap as _,
    swipe_out::{FollowsBackSwipe, rememberSwipeOut},
    theme::{CrangramPalette, text_style},
    widgets::{Callback, GlassHairline, glass_modal_modifier, single_line_options},
};

pub(crate) fn context_actions(
    place: Modifier,
    key: impl std::hash::Hash + 'static,
    label: &'static str,
    on_menu: impl Fn() + 'static,
) -> Modifier {
    let menu_cb = Rc::new(on_menu);
    let menu_secondary = Rc::clone(&menu_cb);
    place
        .on_long_press(label, move || menu_cb())
        .pointer_input(key, move |scope| {
            let menu = Rc::clone(&menu_secondary);
            async move {
                scope
                    .await_pointer_event_scope(|await_scope| async move {
                        loop {
                            let ev = await_scope.await_pointer_event().await;
                            if ev.kind == PointerEventKind::Down
                                && ev.buttons.contains(PointerButton::Secondary)
                            {
                                menu();
                            }
                        }
                    })
                    .await;
            }
        })
}

#[composable]
pub(crate) fn QuickMenu(
    title: String,
    palette: CrangramPalette,
    on_dismiss: Callback,
    items: impl Fn() + Clone + 'static,
) {
    let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);
    ActionDialog(on_dismiss, move |place| {
        let title = title.clone();
        let items = items.clone();
        Column(
            glass_modal_modifier(
                place
                    .padding(12.0)
                    .width_in(0.0, 270.0)
                    .test_tag("row-action-menu"),
                22.0,
                palette,
            )
            .padding_symmetric(6.0, 5.0)
            .vertical_scroll(scroll, false),
            ColumnSpec::new(),
            move || {
                TextWithOptions(
                    title.clone(),
                    Modifier::empty()
                        .fill_max_width()
                        .padding_symmetric(10.0, 10.0),
                    text_style(15.0, FontWeight::BOLD, palette.text_primary),
                    single_line_options(),
                );
                items();
            },
        );
    });
}

const BACKDROP_BLUR: f32 = 10.0;

/// Full bleed blur behind the menu. Only the panel avoids the keyboard and system bars.
#[composable]
pub(crate) fn ActionDialog(on_dismiss: Callback, content: impl Fn(Modifier) + Clone + 'static) {
    let insets = cranpose::prelude::window_insets();
    let safe = insets.safe_area;
    let back = on_dismiss.clone();
    let out = rememberSwipeOut(move || back.call());
    let (leaving, dimmed) = (out.clone(), out.clone());
    let dismiss = on_dismiss.clone();
    let shown = animate_float_as_state_with_initial(0.0, 1.0, colour_shift(), "row actions");
    DialogWithFadingScrim(
        DialogSpec::default().with_window_insets(false),
        Color::from_rgba_u8(0, 10, 28, 110),
        move || shown.get() * dimmed.left(),
        move |reason| {
            if !leaving.answers(reason) {
                dismiss.call();
            }
        },
        move || {
            let outside = on_dismiss.clone();
            let content = content.clone();
            let carried = out.clone();
            let density = local_density().current();
            FollowsBackSwipe(out.clone(), move || {
                let (outside, content) = (outside.clone(), content.clone());
                let (carried, leaving) = (carried.clone(), carried.clone());
                let blur = density.to_px(BACKDROP_BLUR);
                // The page beneath gets sharp while a finger carries the dialog away.
                let backdrop = Modifier::empty().fill_max_size().graphics_layer(move || {
                    let radius = blur * leaving.left();
                    GraphicsLayer {
                        backdrop_effect: (radius > 0.0).then(|| RenderEffect::blur(radius)),
                        clip: true,
                        ..Default::default()
                    }
                });
                Box(backdrop, BoxSpec::new(), move || {
                    let close = outside.clone();
                    Box(
                        Modifier::empty()
                            .fill_max_size()
                            .quiet_tap(move |_| close.call()),
                        BoxSpec::new(),
                        || {},
                    );
                    let content = content.clone();
                    Box(
                        carried.carried(Modifier::empty().fill_max_size()),
                        BoxSpec::new().content_alignment(Alignment::CENTER),
                        move || {
                            content(Modifier::empty().padding_each(
                                safe.left,
                                safe.top,
                                safe.right,
                                safe.bottom.max(insets.ime.bottom),
                            ));
                        },
                    );
                });
            });
        },
    );
}

pub(crate) fn action_backdrop() -> Modifier {
    Modifier::empty()
        .fill_max_size()
        .backdrop_blur(BACKDROP_BLUR.into())
}

#[composable]
pub(crate) fn QuickMenuItem(
    icon: IconKind,
    label: impl Into<String> + Clone + 'static,
    palette: CrangramPalette,
    on_click: impl Fn() + 'static,
) {
    GlassHairline(palette, 10.0, 10.0);
    ActionChip(icon, label, palette.text_primary, on_click);
}

#[composable]
pub(crate) fn ActionChip(
    icon: IconKind,
    label: impl Into<String> + Clone + 'static,
    fg: Color,
    on_click: impl Fn() + 'static,
) {
    let touch = rememberTouch();
    let row = touch.wash(
        Modifier::empty()
            .fill_max_width()
            .height_in(44.0, f32::INFINITY),
        14.0,
        Color(fg.0, fg.1, fg.2, 0.15),
    );
    Row(
        touch
            .clickable(row, move |_: Point| on_click())
            .padding_symmetric(10.0, 6.0),
        RowSpec::new().vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            let title: String = label.clone().into();
            Text(
                title,
                Modifier::empty().weight(1.0),
                text_style(15.0, FontWeight::MEDIUM, fg),
            );
            Box(
                touch.lift(Modifier::empty(), 0.22),
                BoxSpec::new(),
                move || VectorIcon(icon, fg, 18.0),
            );
        },
    );
}
