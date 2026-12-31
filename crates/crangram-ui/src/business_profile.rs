//! Business contact details and the published schedule in the business's time zone.
use crangram_client::{
    BusinessProfile, BusinessZone, ChatId, ClockFormat, LocalizationState, OpeningInterval,
};
use cranpose::{
    clipboard_session::clipboard_write_text,
    prelude::{Modifier, Text, composable, key, rememberMutableStateOf},
    text::FontWeight,
};
use cranpose_coroflow::{Handle, StateFlowCollect, viewModel};
use cranpose_services::{format_utc_offset, local_utc_offset_secs_now};

use crate::{
    data::AppServices,
    presentation::ExtendedProfileViewModel,
    theme::{CrangramPalette, text_style},
    widgets::{PillButton, PillButtonEnabled},
};

pub(crate) const WEEKDAYS: [&str; 7] = [
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
    "Sunday",
];

fn day_text(periods: &[OpeningInterval], locale: &LocalizationState) -> String {
    use std::fmt::Write;

    if periods.is_empty() {
        return "Closed".into();
    }
    if matches!(periods,[part] if part.start==0 && part.end>=24*60-1) {
        return "Open 24 hours".into();
    }
    let mut label = String::new();
    for part in periods {
        if !label.is_empty() {
            label.push_str(", ");
        }
        let start = locale.format_time_of_day(i64::from(part.start) * 60);
        let end = if part.end == 24 * 60 && locale.clock_format == ClockFormat::Hour24 {
            "24:00".to_owned()
        } else {
            locale.format_time_of_day(i64::from(part.end) * 60)
        };
        let _ = write!(label, "{start}–{end}");
    }
    label
}

#[composable]
pub(crate) fn BusinessDetails(
    chat: ChatId,
    details: &BusinessProfile,
    services: Handle<AppServices>,
    palette: CrangramPalette,
) {
    if let Some(address) = &details.address {
        Text(
            address.clone(),
            Modifier::empty().test_tag("business-address"),
            text_style(14.0, FontWeight::MEDIUM, palette.text_primary),
        );
        let value = address.clone();
        PillButton(
            "Copy address".into(),
            palette.surface_elevated,
            palette.accent_text,
            Modifier::empty().test_tag("business-copy-address"),
            move || clipboard_write_text(&value),
        );
    }
    if let Some(pin) = details.location {
        let (lat, lon) = pin.degrees();
        crate::media_cards::GeoPointAttachment(lat, lon, palette);
    }
    if let Some(hours) = &details.hours {
        let expanded = key(chat, || rememberMutableStateOf(|| false));
        let locale = services
            .get()
            .telegram
            .localization()
            .collectAsStateWithLifecycle()
            .get();
        let message = if hours.open_at_load {
            "Open at last refresh"
        } else {
            "Closed at last refresh"
        };
        Text(
            format!("{message} · {}", hours.timezone),
            Modifier::empty().test_tag("business-zone"),
            text_style(13.0, FontWeight::MEDIUM, palette.text_secondary),
        );
        PillButton(
            if expanded.get() {
                "Hide hours"
            } else {
                "Opening hours"
            }
            .into(),
            palette.surface_elevated,
            palette.accent_text,
            Modifier::empty().test_tag("business-hours"),
            move || expanded.set(!expanded.get()),
        );
        if expanded.get() {
            let vm = viewModel((), move |scope| {
                ExtendedProfileViewModel::new(scope, services.get().as_ref())
            });
            let local = key((chat, hours.timezone.clone()), || {
                rememberMutableStateOf(|| false)
            });
            let offset = local_utc_offset_secs_now();
            let converted = if local.get() {
                hours.in_offset(offset)
            } else {
                None
            };
            let label = match hours.zone {
                BusinessZone::Loading => "Checking time zone…",
                BusinessZone::Unavailable => "Retry local time",
                _ if converted.is_some() => "Show business time",
                _ => "Show my local time",
            };
            let showing_local = converted.is_some();
            PillButtonEnabled(
                label.into(),
                palette.surface_elevated,
                palette.accent_text,
                hours.zone != BusinessZone::Loading,
                Modifier::empty().test_tag("business-local"),
                move || {
                    local.set(!showing_local);
                    if !showing_local {
                        vm.get().on_business_zone(chat);
                    }
                },
            );
            if showing_local {
                Text(
                    format!(
                        "Your time · {} (current offsets)",
                        format_utc_offset(offset)
                    ),
                    Modifier::empty().test_tag("business-local-active"),
                    text_style(13.0, FontWeight::MEDIUM, palette.accent_text),
                );
            } else if hours.zone == BusinessZone::Unavailable {
                Text(
                    "Local time unavailable. Showing business hours.",
                    Modifier::empty().test_tag("business-zone-error"),
                    text_style(13.0, FontWeight::MEDIUM, palette.text_secondary),
                );
            }
            for (name, periods) in WEEKDAYS
                .iter()
                .zip(converted.as_ref().unwrap_or(&hours.days))
            {
                let day = locale.resolve_text(name, name);
                Text(
                    format!("{day} · {}", day_text(periods, &locale)),
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag(format!("business-day-{name}")),
                    text_style(13.0, FontWeight::NORMAL, palette.text_primary),
                );
            }
        }
    }
}
