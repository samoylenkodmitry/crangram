//! Liquid Glass location picker (static & live) and contact card sharing dialogs (`M11`).

use std::sync::Arc;

use crangram_client::{
    ChatId, ContactShareDraft, LocationShareDraft, LocationShareMode, model::ContactSummary,
    validate_coordinates,
};
use cranpose::{
    liquid::LiquidTheme,
    prelude::{
        Alignment, Box, BoxSpec, Column, ColumnSpec, LaunchedEffect, LinearArrangement, Modifier,
        Point, Row, RowSpec, ScrollState, Text, TextFieldState, TextWithOptions, VerticalAlignment,
        composable, key, remember, rememberMutableStateOf,
    },
    text::FontWeight,
    widgets::{FlowRow, FlowSpec},
};
use cranpose_coroflow::{Handle, StateFlowCollect};
use cranpose_services::{
    LocationAccuracy, LocationStatus, rememberLocation, request_location_permission,
};

use crate::{
    icons::{IconButtonSpec, IconKind, VectorIcon, VectorIconButtonWithModifier},
    presentation::ChatViewModel,
    theme::{CrangramPalette, text_style},
    widgets::{
        Avatar, AvatarSpec, Callback, InputFieldSpec, PillButton, PillButtonEnabled,
        StyledTextField, glass_modal_modifier, single_line_options,
    },
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum ShareModeTab {
    Static,
    Live,
}

const LIVE_DURATION_PRESETS: [(&str, i32, &str); 3] = [
    ("15 min", 900, "location-period-900"),
    ("1 hour", 3_600, "location-period-3600"),
    ("8 hours", 28_800, "location-period-28800"),
];

const PROXIMITY_RADIUS_PRESETS: [(&str, Option<i32>, &str); 6] = [
    ("Off", None, "location-proximity-off"),
    ("100 m", Some(100), "location-proximity-100"),
    ("500 m", Some(500), "location-proximity-500"),
    ("1 km", Some(1_000), "location-proximity-1000"),
    ("2 km", Some(2_000), "location-proximity-2000"),
    ("5 km", Some(5_000), "location-proximity-5000"),
];

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum LocationTarget {
    Send {
        reply_to_id: Option<i64>,
        topic_id: Option<i32>,
    },
    Update {
        message_id: i64,
        lat: f64,
        lon: f64,
        proximity_radius: Option<i32>,
    },
}

#[composable]
pub(crate) fn LocationPickerDialog(
    chat: ChatId,
    target: LocationTarget,
    vm: Handle<ChatViewModel>,
    palette: CrangramPalette,
    on_close: Callback,
) {
    let keyboard = cranpose::prelude::window_insets().ime.bottom > 0.0;
    let (updating, current_coords, initial_proximity) = match target {
        LocationTarget::Send { .. } => (false, None, None),
        LocationTarget::Update {
            lat,
            lon,
            proximity_radius,
            ..
        } => (true, Some((lat, lon)), proximity_radius),
    };
    let lat_field = remember(|| TextFieldState::new("")).with(|s| *s);
    let lon_field = remember(|| TextFieldState::new("")).with(|s| *s);
    let venue_query_field = remember(|| TextFieldState::new("")).with(|s| *s);
    let mode_tab = rememberMutableStateOf(|| ShareModeTab::Static);
    let period_secs = rememberMutableStateOf(|| 3_600i32);
    let proximity_radius = rememberMutableStateOf(move || initial_proximity);
    let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);
    let requesting_gps = rememberMutableStateOf(|| false);
    let gps_reading = rememberLocation(if requesting_gps.get() {
        Some(LocationAccuracy::Fine)
    } else {
        None
    })
    .value();
    let gps_fix_key = gps_reading
        .fix
        .map(|f| (f.latitude.to_bits(), f.longitude.to_bits(), f.timestamp_ms));
    LaunchedEffect(
        (requesting_gps.get(), gps_reading.status, gps_fix_key),
        async move |_| {
            if requesting_gps.get_non_reactive()
                && gps_reading.status == LocationStatus::Live
                && let Some(fix) = gps_reading.fix
                && fix.is_valid()
            {
                lat_field.set_text(format!("{:.6}", fix.latitude));
                lon_field.set_text(format!("{:.6}", fix.longitude));
                requesting_gps.set(false);
            }
        },
    );
    let venue_state = vm.get().venue_search().collectAsStateWithLifecycle().get();
    let on_close = Callback::new(move || {
        vm.get().on_clear_venue_search();
        on_close.call();
    });

    crate::list_actions::ActionDialog(on_close.clone(), move |place| {
        let on_close = on_close.clone();
        let venue_state = Arc::clone(&venue_state);
        LiquidTheme(palette.liquid_theme(), move || {
            let lat_text = lat_field.text();
            let lon_text = lon_field.text();
            let fields_empty = lat_text.trim().is_empty() && lon_text.trim().is_empty();
            let parsed_coords = if fields_empty && let Some(existing) = current_coords {
                Ok(existing)
            } else {
                parse_coordinates(&lat_text, &lon_text)
            };
            let mode = mode_tab.get();
            let chosen_period = period_secs.get();
            let chosen_proximity = proximity_radius.get();
            let can_submit = parsed_coords.is_ok();
            let validation_error = if fields_empty {
                None
            } else {
                parsed_coords.as_ref().err().cloned()
            };
            let close_outer = on_close.clone();

            Column(
                glass_modal_modifier(
                    place.padding(10.0).width_in(300.0, 440.0).fill_max_width(),
                    22.0,
                    palette,
                )
                .clickable(|_: Point| {})
                .height_in(0.0, 560.0)
                .padding(if keyboard { 10.0 } else { 16.0 })
                .test_tag("location-picker-dialog"),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(if keyboard {
                    6.0
                } else {
                    12.0
                })),
                move || {
                    DialogHeader(
                        if updating {
                            "Update Live Location"
                        } else {
                            "Share Location"
                        },
                        IconKind::Location,
                        palette,
                        close_outer.clone(),
                    );

                    if !updating {
                        Row(
                            Modifier::empty().fill_max_width(),
                            RowSpec::new()
                                .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                                .vertical_alignment(VerticalAlignment::CenterVertically),
                            move || {
                                ModeChip(
                                    "Static Pin",
                                    mode == ShareModeTab::Static,
                                    "location-mode-static",
                                    palette,
                                    Callback::new(move || mode_tab.set(ShareModeTab::Static)),
                                );
                                ModeChip(
                                    "Live Location",
                                    mode == ShareModeTab::Live,
                                    "location-mode-live",
                                    palette,
                                    Callback::new(move || mode_tab.set(ShareModeTab::Live)),
                                );
                            },
                        );
                    }
                    let validation_err_col = validation_error.clone();
                    let pin_coords = parsed_coords.as_ref().ok().copied();
                    let venue_state_col = Arc::clone(&venue_state);
                    let close_venue = close_outer.clone();
                    Column(
                        Modifier::empty()
                            .fill_max_width()
                            .weight(1.0)
                            .clip_to_bounds()
                            .vertical_scroll(scroll, false),
                        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
                        move || {
                            if !keyboard {
                                crate::location_map_picker::InteractiveMapPinCanvas(
                                    pin_coords,
                                    mode == ShareModeTab::Live,
                                    Arc::from(venue_state_col.results.as_slice()),
                                    lat_field,
                                    lon_field,
                                    palette,
                                );
                                Text(
                                    if updating {
                                        "Tap the map or enter new coordinates. The sharing period stays the same."
                                    } else if mode == ShareModeTab::Live {
                                        "Drop a pin or use device GPS. Active live locations update automatically in the background."
                                    } else {
                                        "Tap or drag the map to place a pin, or use your current device location."
                                    },
                                    Modifier::empty().test_tag("location-manual-hint"),
                                    text_style(12.0, FontWeight::NORMAL, palette.text_muted),
                                );
                            }
                            let gps_status = gps_reading.status;
                            let gps_active = requesting_gps.get();
                            let gps_label = match gps_status {
                                LocationStatus::NeedsPermission => "Allow Location Access",
                                LocationStatus::Acquiring if gps_active => "Locating…",
                                _ => "Use My Location",
                            };
                            let gps_note = match gps_status {
                                LocationStatus::Denied => Some(
                                    "Location access denied — enable permission in system settings.",
                                ),
                                LocationStatus::Unavailable if gps_active => {
                                    Some("Device GPS is unavailable on this platform.")
                                }
                                _ => None,
                            };
                            Row(
                                Modifier::empty().fill_max_width(),
                                RowSpec::new()
                                    .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                                    .vertical_alignment(VerticalAlignment::CenterVertically),
                                move || {
                                    PillButton(
                                        gps_label.to_owned(),
                                        palette.accent_soft,
                                        palette.accent_text,
                                        Modifier::empty().test_tag("location-use-current-btn"),
                                        move || {
                                            if gps_status == LocationStatus::NeedsPermission {
                                                request_location_permission();
                                            }
                                            requesting_gps.set(true);
                                        },
                                    );
                                    if let Some(note) = gps_note {
                                        Text(
                                            note,
                                            Modifier::empty()
                                                .weight(1.0)
                                                .test_tag("location-gps-status"),
                                            text_style(
                                                11.5,
                                                FontWeight::NORMAL,
                                                palette.danger_red,
                                            ),
                                        );
                                    }
                                },
                            );
                            Row(
                                Modifier::empty().fill_max_width(),
                                RowSpec::new()
                                    .horizontal_arrangement(LinearArrangement::SpacedBy(8.0)),
                                move || {
                                    for (title, range, field, tag) in [
                                        ("Latitude", "-90 to 90", lat_field, "location-lat-input"),
                                        (
                                            "Longitude",
                                            "-180 to 180",
                                            lon_field,
                                            "location-lon-input",
                                        ),
                                    ] {
                                        Column(
                                            Modifier::empty().weight(1.0),
                                            ColumnSpec::new().vertical_arrangement(
                                                LinearArrangement::SpacedBy(4.0),
                                            ),
                                            move || {
                                                if !keyboard {
                                                    Text(
                                                        title,
                                                        Modifier::empty(),
                                                        text_style(
                                                            12.0,
                                                            FontWeight::SEMI_BOLD,
                                                            palette.text_secondary,
                                                        ),
                                                    );
                                                }
                                                StyledTextField(
                                                    field,
                                                    InputFieldSpec::single_line(if keyboard {
                                                        title
                                                    } else {
                                                        range
                                                    }),
                                                    Modifier::empty()
                                                        .fill_max_width()
                                                        .content_description(format!(
                                                            "{title} ({range})"
                                                        ))
                                                        .test_tag(tag),
                                                    palette,
                                                );
                                            },
                                        );
                                    }
                                },
                            );

                            if mode == ShareModeTab::Live && !updating {
                                Text(
                                    "Share Live Duration",
                                    Modifier::empty(),
                                    text_style(12.0, FontWeight::SEMI_BOLD, palette.text_secondary),
                                );
                                FlowRow(
                                    Modifier::empty().fill_max_width(),
                                    FlowSpec::new()
                                        .main_axis_spacing(8.0)
                                        .cross_axis_spacing(6.0),
                                    move || {
                                        for (label, secs, tag) in LIVE_DURATION_PRESETS {
                                            ModeChip(
                                                label,
                                                chosen_period == secs,
                                                tag,
                                                palette,
                                                Callback::new(move || period_secs.set(secs)),
                                            );
                                        }
                                    },
                                );
                            }

                            if updating || mode == ShareModeTab::Live {
                                Text(
                                    "Arrival / Proximity Alert",
                                    Modifier::empty(),
                                    text_style(12.0, FontWeight::SEMI_BOLD, palette.text_secondary),
                                );
                                FlowRow(
                                    Modifier::empty()
                                        .fill_max_width()
                                        .test_tag("location-proximity-presets"),
                                    FlowSpec::new()
                                        .main_axis_spacing(8.0)
                                        .cross_axis_spacing(6.0),
                                    move || {
                                        for (label, radius, tag) in PROXIMITY_RADIUS_PRESETS {
                                            ModeChip(
                                                label,
                                                chosen_proximity == radius,
                                                tag,
                                                palette,
                                                Callback::new(move || proximity_radius.set(radius)),
                                            );
                                        }
                                    },
                                );
                            }

                            if let Some(err) = validation_err_col.clone() {
                                Text(
                                    err,
                                    Modifier::empty().test_tag("location-validation-error"),
                                    text_style(12.0, FontWeight::MEDIUM, palette.danger_red),
                                );
                            }

                            if let LocationTarget::Send {
                                reply_to_id,
                                topic_id,
                            } = target
                                && mode == ShareModeTab::Static
                            {
                                crate::location_map_picker::NearbyVenuesSection(
                                    crate::location_map_picker::VenueSearchTarget {
                                        chat,
                                        coords: pin_coords,
                                        reply_to_id,
                                        topic_id,
                                    },
                                    venue_query_field,
                                    Arc::clone(&venue_state_col),
                                    vm,
                                    palette,
                                    close_venue.clone(),
                                );
                            }
                        },
                    );

                    let submit_label = if updating {
                        "Update Location"
                    } else if mode == ShareModeTab::Live {
                        "Share Live Location"
                    } else {
                        "Send Location"
                    };
                    let coords_row = parsed_coords.clone();
                    let close_submit = close_outer.clone();
                    Row(
                        Modifier::empty().fill_max_width(),
                        RowSpec::new()
                            .horizontal_arrangement(LinearArrangement::End)
                            .vertical_alignment(VerticalAlignment::CenterVertically),
                        move || {
                            let coords = coords_row.clone();
                            let close_click = close_submit.clone();
                            PillButtonEnabled(
                                submit_label.to_owned(),
                                palette.accent,
                                palette.text_on_accent,
                                can_submit,
                                Modifier::empty().test_tag("location-send-submit"),
                                move || {
                                    let Ok((lat, lon)) = coords else {
                                        return;
                                    };
                                    match target {
                                        LocationTarget::Update {
                                            message_id,
                                            proximity_radius: previous_radius,
                                            ..
                                        } => {
                                            let next_proximity =
                                                if chosen_proximity == previous_radius {
                                                    None
                                                } else {
                                                    Some(chosen_proximity.unwrap_or(0))
                                                };
                                            vm.get().on_update_live_location(
                                                chat,
                                                message_id,
                                                crangram_client::LiveLocationAction::Update {
                                                    lat,
                                                    lon,
                                                    heading: None,
                                                    proximity_radius: next_proximity,
                                                },
                                            );
                                        }
                                        LocationTarget::Send {
                                            reply_to_id,
                                            topic_id,
                                        } => {
                                            let share_mode = match mode {
                                                ShareModeTab::Static => LocationShareMode::Static,
                                                ShareModeTab::Live => LocationShareMode::Live {
                                                    period_secs: chosen_period,
                                                    heading: None,
                                                    proximity_radius: chosen_proximity,
                                                },
                                            };
                                            vm.get().on_send_location(LocationShareDraft {
                                                chat,
                                                lat,
                                                lon,
                                                mode: share_mode,
                                                reply_to_id,
                                                topic_id,
                                            });
                                        }
                                    }
                                    close_click.call();
                                },
                            );
                        },
                    );
                },
            );
        });
    });
}

#[composable]
pub(crate) fn ContactShareDialog(
    chat: ChatId,
    reply_to_id: Option<i64>,
    topic_id: Option<i32>,
    vm: Handle<ChatViewModel>,
    palette: CrangramPalette,
    on_close: Callback,
) {
    let first_name_field = remember(|| TextFieldState::new("")).with(|s| *s);
    let last_name_field = remember(|| TextFieldState::new("")).with(|s| *s);
    let phone_field = remember(|| TextFieldState::new("")).with(|s| *s);
    let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);
    let dialogs = vm.get().dialogs_slice().collectAsStateWithLifecycle().get();
    let contacts = dialogs.contacts;

    crate::list_actions::ActionDialog(on_close.clone(), move |place| {
        let on_close = on_close.clone();
        let contacts = Arc::clone(&contacts);
        LiquidTheme(palette.liquid_theme(), move || {
            let first = first_name_field.text();
            let last = last_name_field.text();
            let phone = phone_field.text();
            let can_submit = !first.trim().is_empty() && !phone.trim().is_empty();
            let contacts_col = Arc::clone(&contacts);
            let close_outer = on_close.clone();

            Column(
                glass_modal_modifier(
                    place.padding(10.0).width_in(300.0, 440.0).fill_max_width(),
                    22.0,
                    palette,
                )
                .clickable(|_: Point| {})
                .height_in(280.0, 560.0)
                .padding(16.0)
                .test_tag("contact-share-dialog"),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(12.0)),
                move || {
                    DialogHeader(
                        "Share Contact",
                        IconKind::Phone,
                        palette,
                        close_outer.clone(),
                    );

                    let contacts_list = Arc::clone(&contacts_col);
                    let close_list = close_outer.clone();
                    Column(
                        Modifier::empty()
                            .fill_max_width()
                            .weight(1.0)
                            .vertical_scroll(scroll, false),
                        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
                        move || {
                            if !contacts_list.is_empty() {
                                Text(
                                    "Pick a Saved Contact",
                                    Modifier::empty(),
                                    text_style(12.0, FontWeight::SEMI_BOLD, palette.text_muted),
                                );
                                for (idx, contact) in contacts_list.iter().take(12).enumerate() {
                                    let entry = contact.clone();
                                    let close_pick = close_list.clone();
                                    key(entry.user_id, move || {
                                        let pick_entry = entry.clone();
                                        let pick_close = close_pick.clone();
                                        ContactPickRow(
                                            idx,
                                            entry.clone(),
                                            palette,
                                            Callback::new(move || {
                                                let (first_pick, last_pick) =
                                                    split_display_name(&pick_entry.name);
                                                let phone_pick =
                                                    pick_entry.phone.clone().unwrap_or_default();
                                                if !phone_pick.trim().is_empty() {
                                                    vm.get().on_send_contact(ContactShareDraft {
                                                        chat,
                                                        phone: phone_pick,
                                                        first_name: first_pick,
                                                        last_name: last_pick,
                                                        vcard: String::new(),
                                                        reply_to_id,
                                                        topic_id,
                                                    });
                                                    pick_close.call();
                                                } else {
                                                    first_name_field.set_text(first_pick);
                                                    last_name_field.set_text(last_pick);
                                                }
                                            }),
                                        );
                                    });
                                }
                            }

                            Text(
                                "Or Enter Contact Details",
                                Modifier::empty(),
                                text_style(12.0, FontWeight::SEMI_BOLD, palette.text_muted),
                            );
                            StyledTextField(
                                first_name_field,
                                InputFieldSpec::single_line("First name"),
                                Modifier::empty()
                                    .fill_max_width()
                                    .test_tag("contact-share-first-name"),
                                palette,
                            );
                            StyledTextField(
                                last_name_field,
                                InputFieldSpec::single_line("Last name (optional)"),
                                Modifier::empty()
                                    .fill_max_width()
                                    .test_tag("contact-share-last-name"),
                                palette,
                            );
                            StyledTextField(
                                phone_field,
                                InputFieldSpec::single_line("Phone number (e.g. +15551234567)"),
                                Modifier::empty()
                                    .fill_max_width()
                                    .test_tag("contact-share-phone"),
                                palette,
                            );
                        },
                    );

                    let first_row = first.clone();
                    let last_row = last.clone();
                    let phone_row = phone.clone();
                    let close_submit = close_outer.clone();
                    Row(
                        Modifier::empty().fill_max_width(),
                        RowSpec::new()
                            .horizontal_arrangement(LinearArrangement::End)
                            .vertical_alignment(VerticalAlignment::CenterVertically),
                        move || {
                            let f = first_row.clone();
                            let l = last_row.clone();
                            let p = phone_row.clone();
                            let close_click = close_submit.clone();
                            PillButtonEnabled(
                                "Send Contact".to_owned(),
                                palette.accent,
                                palette.text_on_accent,
                                can_submit,
                                Modifier::empty().test_tag("contact-share-submit"),
                                move || {
                                    vm.get().on_send_contact(ContactShareDraft {
                                        chat,
                                        phone: p.clone(),
                                        first_name: f.clone(),
                                        last_name: l.clone(),
                                        vcard: String::new(),
                                        reply_to_id,
                                        topic_id,
                                    });
                                    close_click.call();
                                },
                            );
                        },
                    );
                },
            );
        });
    });
}

#[composable]
fn DialogHeader(title: &str, icon: IconKind, palette: CrangramPalette, on_close: Callback) {
    let title_owned = title.to_owned();
    Row(
        Modifier::empty().fill_max_width(),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpaceBetween)
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            let t = title_owned.clone();
            Row(
                Modifier::empty(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    VectorIcon(icon, palette.accent_text, 18.0);
                    Text(
                        t.clone(),
                        Modifier::empty(),
                        text_style(16.0, FontWeight::BOLD, palette.text_primary),
                    );
                },
            );
            let close_btn = on_close.clone();
            VectorIconButtonWithModifier(
                IconKind::Close,
                IconButtonSpec::round(palette.surface, palette.text_secondary, 32.0),
                Modifier::empty(),
                move || close_btn.call(),
            );
        },
    );
}

#[composable]
fn ModeChip(label: &str, selected: bool, tag: &str, palette: CrangramPalette, on_click: Callback) {
    let bg = if selected {
        palette.accent
    } else {
        palette.surface_elevated
    };
    let fg = if selected {
        palette.text_on_accent
    } else {
        palette.text_primary
    };
    let text = label.to_owned();
    Box(
        crate::glass::pill(
            Modifier::empty()
                .test_tag(tag)
                .clickable(move |_: Point| on_click.call())
                .padding_symmetric(12.0, 6.0),
            bg,
        ),
        BoxSpec::new().content_alignment(Alignment::CENTER),
        move || {
            Text(
                text.clone(),
                Modifier::empty(),
                text_style(12.5, FontWeight::SEMI_BOLD, fg),
            );
        },
    );
}

#[composable]
fn ContactPickRow(
    idx: usize,
    contact: ContactSummary,
    palette: CrangramPalette,
    on_pick: Callback,
) {
    let subtitle = contact
        .phone
        .clone()
        .or_else(|| contact.username.as_deref().map(|u| format!("@{u}")))
        .unwrap_or_else(|| "Tap to fill name".into());
    Row(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface_elevated)
            .rounded_corners(10.0)
            .test_tag(format!("contact-share-pick-{idx}"))
            .clickable(move |_: Point| on_pick.call())
            .padding_symmetric(10.0, 8.0),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(10.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            Avatar(
                contact.name.clone(),
                AvatarSpec {
                    color_index: (contact.user_id.unsigned_abs() % 8) as u8,
                    size: 32.0,
                    online: contact.online,
                    is_secret: false,
                    ring_color: palette.surface_elevated,
                    cache_key: None,
                    image_bytes: None,
                },
                palette,
            );
            let name_col = contact.name.clone();
            let sub_col = subtitle.clone();
            Column(
                Modifier::empty().weight(1.0),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(2.0)),
                move || {
                    TextWithOptions(
                        name_col.clone(),
                        Modifier::empty(),
                        text_style(13.5, FontWeight::SEMI_BOLD, palette.text_primary),
                        single_line_options(),
                    );
                    TextWithOptions(
                        sub_col.clone(),
                        Modifier::empty(),
                        text_style(11.5, FontWeight::NORMAL, palette.text_muted),
                        single_line_options(),
                    );
                },
            );
        },
    );
}

fn parse_coordinates(lat_raw: &str, lon_raw: &str) -> Result<(f64, f64), String> {
    let lat = lat_raw
        .trim()
        .parse::<f64>()
        .map_err(|_| "Enter a numeric latitude".to_owned())?;
    let lon = lon_raw
        .trim()
        .parse::<f64>()
        .map_err(|_| "Enter a numeric longitude".to_owned())?;
    validate_coordinates(lat, lon)?;
    Ok((lat, lon))
}

fn split_display_name(full: &str) -> (String, String) {
    let trimmed = full.trim();
    match trimmed.split_once(char::is_whitespace) {
        Some((first, rest)) => (first.to_owned(), rest.trim().to_owned()),
        None => (trimmed.to_owned(), String::new()),
    }
}
