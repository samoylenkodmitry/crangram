//! One requested fix populates the pair of fields without publishing or sending.
use cranpose::{
    prelude::{LaunchedEffect, Modifier, Text, TextFieldState, composable, rememberMutableStateOf},
    text::FontWeight,
};
use cranpose_services::{
    LocationAccuracy, LocationStatus, rememberLocation, request_location_permission,
};

use crate::{
    theme::{CrangramPalette, text_style},
    widgets::PillButton,
};

#[composable]
pub(crate) fn FillCurrentLocation(
    lat_field: TextFieldState,
    lon_field: TextFieldState,
    palette: CrangramPalette,
) {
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
                && let Some(fix) = gps_reading.live_fix()
            {
                lat_field.set_text(format!("{:.6}", fix.latitude));
                lon_field.set_text(format!("{:.6}", fix.longitude));
                requesting_gps.set(false);
            }
        },
    );

    let active = requesting_gps.get();
    let status = gps_reading.status;
    let label = match (active, status) {
        (true, _) => "Cancel location request",
        (_, LocationStatus::NeedsPermission) => "Allow Location Access",
        _ => "Use My Location",
    };
    PillButton(
        label.into(),
        palette.accent_soft,
        palette.accent_text,
        Modifier::empty().test_tag("location-use-current-btn"),
        move || {
            if !active && status == LocationStatus::NeedsPermission {
                request_location_permission();
            }
            requesting_gps.set(!active);
        },
    );
    let note = match status {
        LocationStatus::Denied => Some("Location access denied. Check system settings."),
        LocationStatus::Unavailable if active => Some("Location is unavailable on this device."),
        LocationStatus::Acquiring if active => Some("Locating…"),
        _ => None,
    };
    if let Some(message) = note {
        Text(
            message,
            Modifier::empty(),
            text_style(13., FontWeight::NORMAL, palette.text_secondary),
        );
    }
}
