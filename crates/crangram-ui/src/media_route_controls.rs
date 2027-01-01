// Remote screen / output route picker backed by `cranpose_services::media_route` (`L645`).

use cranpose::{
    prelude::{
        Alignment, Box, BoxSpec, Color, Column, ColumnSpec, LinearArrangement, Modifier, Point,
        Row, RowSpec, Text, TextWithOptions, VerticalAlignment, composable, key,
        rememberMutableStateOf,
    },
    text::FontWeight,
    widgets::DialogSpec,
};
use cranpose_services::{
    MediaRoute, MediaRouteError, MediaRouteKind, MediaRouteState, rememberMediaRouteState,
    select_media_route, show_media_route_picker,
};

use crate::{
    icons::{IconButtonSpec, IconKind, VectorIcon, VectorIconButtonWithModifier},
    quiet_tap::QuietTap as _,
    theme::{CrangramPalette, text_style},
    widgets::{Callback, PillButton, glass_modal_modifier, single_line_options},
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum RouteControlSurface {
    VideoOverlay,
    AudioBar,
    Call,
}

#[derive(Clone, PartialEq, Eq)]
enum RouteFeedback {
    None,
    Notice(String),
    Error(String),
}

fn route_kind_label(kind: MediaRouteKind) -> &'static str {
    match kind {
        MediaRouteKind::LocalSpeaker => "Device Speaker",
        MediaRouteKind::Headphones => "Headphones",
        MediaRouteKind::Bluetooth => "Bluetooth",
        MediaRouteKind::AirPlay => "AirPlay",
        MediaRouteKind::Cast => "Cast",
        MediaRouteKind::ExternalDisplay => "External Display",
        MediaRouteKind::Other => "Output",
    }
}

#[composable]
pub(crate) fn MediaRouteControl(surface: RouteControlSurface, palette: CrangramPalette) {
    let mut state = rememberMediaRouteState().value();
    if surface == RouteControlSurface::Call {
        state.routes.retain(|r| !r.kind.is_remote());
        if !state.picker_supported && state.routes.is_empty() {
            return;
        }
    }
    let sheet_open = rememberMutableStateOf(|| false);
    let is_remote = state
        .active
        .as_ref()
        .is_some_and(|route| route.kind.is_remote());

    match surface {
        RouteControlSurface::Call => {
            let label = state.active.as_ref().map_or_else(
                || "Choose audio output".to_owned(),
                |device| format!("Output · {}", device.name),
            );
            PillButton(
                label,
                palette.surface_elevated,
                palette.accent_text,
                Modifier::empty().test_tag("call-output-picker"),
                move || sheet_open.set(true),
            );
        }
        RouteControlSurface::VideoOverlay => {
            let dark_pill = Color::from_rgba_u8(255, 255, 255, 28);
            let light_fg = Color::from_rgb_u8(245, 248, 252);
            let label = match state.active.as_ref() {
                Some(active) if active.kind.is_remote() => format!("Output: {}", active.name),
                _ => "Output".to_owned(),
            };
            PillButton(
                label,
                if is_remote { palette.accent } else { dark_pill },
                light_fg,
                Modifier::empty().test_tag("video-route-btn"),
                move || sheet_open.set(true),
            );
        }
        RouteControlSurface::AudioBar => {
            let fg = if is_remote {
                palette.accent
            } else {
                palette.text_secondary
            };
            let desc = match state.active.as_ref() {
                Some(active) => format!("Output route: {}", active.name),
                None => "Choose playback output route".to_owned(),
            };
            VectorIconButtonWithModifier(
                IconKind::Speaker,
                IconButtonSpec::compact(Color::TRANSPARENT, fg, 30.0),
                Modifier::empty()
                    .test_tag("audio-bar-route-btn")
                    .content_description(desc),
                move || sheet_open.set(true),
            );
        }
    }

    if sheet_open.get() {
        MediaRoutePickerSheet(state, palette, Callback::new(move || sheet_open.set(false)));
    }
}

#[composable]
fn MediaRoutePickerSheet(state: MediaRouteState, palette: CrangramPalette, on_dismiss: Callback) {
    let feedback = rememberMutableStateOf(|| RouteFeedback::None);
    let dismiss_bg = on_dismiss.clone();

    crate::glass::GlassDialog(
        DialogSpec::default().with_alignment(Alignment::CENTER),
        move |_| dismiss_bg.call(),
        move || {
            let state = state.clone();
            let close = on_dismiss.clone();
            Box(
                glass_modal_modifier(
                    Modifier::empty()
                        .padding_symmetric(8.0, 0.0)
                        .test_tag("media-route-sheet")
                        .width_in(280.0, 400.0),
                    20.0,
                    palette,
                )
                .keep_taps()
                .clip_to_bounds(),
                BoxSpec::new(),
                move || {
                    let active_text = match state.active.as_ref() {
                        Some(route) => {
                            format!("Active: {} ({})", route.name, route_kind_label(route.kind))
                        }
                        None => "Active: This Device".to_owned(),
                    };
                    let routes = state.routes.clone();
                    let picker_supported = state.picker_supported;
                    let close_hdr = close.clone();
                    Column(
                        Modifier::empty().fill_max_width().padding(18.0),
                        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
                        move || {
                            let close_btn = close_hdr.clone();
                            Row(
                                Modifier::empty().fill_max_width(),
                                RowSpec::new()
                                    .horizontal_arrangement(LinearArrangement::SpaceBetween)
                                    .vertical_alignment(VerticalAlignment::CenterVertically),
                                move || {
                                    Text(
                                        "Playback Output",
                                        Modifier::empty(),
                                        text_style(16.0, FontWeight::BOLD, palette.text_primary),
                                    );
                                    let close_btn = close_btn.clone();
                                    VectorIconButtonWithModifier(
                                        IconKind::Close,
                                        IconButtonSpec::round(
                                            palette.surface,
                                            palette.text_secondary,
                                            30.0,
                                        ),
                                        Modifier::empty().test_tag("media-route-close-btn"),
                                        move || close_btn.call(),
                                    );
                                },
                            );

                            Text(
                                active_text.clone(),
                                Modifier::empty().test_tag("media-route-active-label"),
                                text_style(12.5, FontWeight::SEMI_BOLD, palette.accent_text),
                            );

                            if routes.is_empty() && !picker_supported {
                                Text(
                                    "No remote playback routes are available on this platform.",
                                    Modifier::empty().test_tag("media-route-unsupported-note"),
                                    text_style(12.0, FontWeight::NORMAL, palette.text_secondary),
                                );
                            }

                            for (idx, route) in routes.iter().cloned().enumerate() {
                                let key_id = route.id.clone();
                                key(key_id, move || {
                                    MediaRouteRow(idx, route.clone(), feedback, palette);
                                });
                            }

                            if picker_supported {
                                PillButton(
                                    "Open System Output Picker".to_owned(),
                                    palette.accent,
                                    palette.text_on_accent,
                                    Modifier::empty()
                                        .fill_max_width()
                                        .test_tag("media-route-system-picker-btn"),
                                    move || match show_media_route_picker() {
                                        Ok(()) => feedback.set(RouteFeedback::Notice(
                                            "Opened system output route picker.".to_owned(),
                                        )),
                                        Err(MediaRouteError::Unsupported) => {
                                            feedback.set(RouteFeedback::Error(
                                                "System output picker is unavailable on this platform."
                                                    .to_owned(),
                                            ));
                                        }
                                        Err(err) => {
                                            feedback.set(RouteFeedback::Error(err.to_string()));
                                        }
                                    },
                                );
                            }

                            match feedback.get() {
                                RouteFeedback::None => {}
                                RouteFeedback::Notice(msg) => {
                                    Text(
                                        msg,
                                        Modifier::empty().test_tag("media-route-feedback"),
                                        text_style(11.5, FontWeight::MEDIUM, palette.accent_text),
                                    );
                                }
                                RouteFeedback::Error(err) => {
                                    Text(
                                        err,
                                        Modifier::empty().test_tag("media-route-error"),
                                        text_style(11.5, FontWeight::MEDIUM, palette.danger_red),
                                    );
                                }
                            }
                        },
                    );
                },
            );
        },
    );
}

#[composable]
fn MediaRouteRow(
    index: usize,
    route: MediaRoute,
    feedback: cranpose::prelude::MutableState<RouteFeedback>,
    palette: CrangramPalette,
) {
    let route_id = route.id.clone();
    let route_name = route.name.clone();
    let active = route.active;
    let subtitle = if route.supports_video {
        format!("{} · Audio & Video", route_kind_label(route.kind))
    } else {
        format!("{} · Audio", route_kind_label(route.kind))
    };
    let bg = if active {
        palette.accent_soft
    } else {
        palette.surface
    };

    Row(
        Modifier::empty()
            .fill_max_width()
            .background(bg)
            .rounded_corners(12.0)
            .clickable(move |_: Point| match select_media_route(&route_id) {
                Ok(()) => feedback.set(RouteFeedback::Notice(format!(
                    "Routed playback to {route_name}."
                ))),
                Err(err) => feedback.set(RouteFeedback::Error(err.to_string())),
            })
            .semantics(move |cfg| cfg.selected = Some(active))
            .padding_symmetric(12.0, 9.0)
            .test_tag(format!("media-route-item-{index}")),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            let name = route.name.clone();
            let sub = subtitle.clone();
            Column(
                Modifier::empty().weight(1.0),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(2.0)),
                move || {
                    TextWithOptions(
                        name.clone(),
                        Modifier::empty(),
                        text_style(13.0, FontWeight::SEMI_BOLD, palette.text_primary),
                        single_line_options(),
                    );
                    Text(
                        sub.clone(),
                        Modifier::empty(),
                        text_style(11.0, FontWeight::NORMAL, palette.text_secondary),
                    );
                },
            );
            if active {
                VectorIcon(IconKind::Check, palette.accent_text, 15.0);
            }
        },
    );
}
