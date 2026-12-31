// Auto day/night switching (`L1038`) and Cranpose-power-driven Power Saving Mode (`L1036`)
// sections inside Appearance & Accessibility.

use cranpose::{
    prelude::{
        Column, ColumnSpec, LinearArrangement, Modifier, Row, RowSpec, Text, VerticalAlignment,
        composable, key,
    },
    text::FontWeight,
};
use cranpose_coroflow::{Handle, StateFlowCollect};
use cranpose_services::{PowerReading, PowerState, ThermalState, rememberPowerState};

use crate::{
    data::{AppServices, Appearance, AutoNightMode, PowerSavingThreshold},
    theme::{CrangramPalette, text_style},
    widgets::PillButton,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum SwitchState {
    On,
    Off,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PowerSavingStatus {
    Active,
    Standby,
}

#[composable]
pub(super) fn AutoNightModeSection(services: Handle<AppServices>, palette: CrangramPalette) {
    let look = services
        .get()
        .appearance
        .look()
        .collectAsStateWithLifecycle()
        .get();
    let mode = look.night_mode;
    let start_hour = look.night_start_hour % 24;
    let end_hour = look.night_end_hour % 24;
    let active_desc = if palette.is_dark {
        "Active: Night palette"
    } else {
        "Active: Day palette"
    };

    Column(
        Modifier::empty()
            .fill_max_width()
            .test_tag("auto-night-mode-section"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpaceBetween)
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    Text(
                        "Day & Night Theme",
                        Modifier::empty(),
                        text_style(13.0, FontWeight::SEMI_BOLD, palette.text_primary),
                    );
                    Text(
                        active_desc,
                        Modifier::empty().test_tag("auto-night-active-label"),
                        text_style(11.5, FontWeight::MEDIUM, palette.accent_text),
                    );
                },
            );
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(6.0)),
                move || {
                    for option in AutoNightMode::ALL {
                        key(option.key(), move || {
                            let selected = option == mode;
                            PillButton(
                                option.label().to_owned(),
                                if selected {
                                    palette.accent
                                } else {
                                    palette.surface
                                },
                                if selected {
                                    palette.text_on_accent
                                } else {
                                    palette.text_primary
                                },
                                Modifier::empty()
                                    .weight(1.0)
                                    .semantics(move |cfg| cfg.selected = Some(selected))
                                    .test_tag(format!("night-mode-{}", option.key())),
                                move || {
                                    let mut next = look;
                                    next.night_mode = option;
                                    services.get().appearance.choose(next);
                                },
                            );
                        });
                    }
                },
            );
            if mode == AutoNightMode::Scheduled {
                ScheduledHoursRow(services, look, start_hour, end_hour, palette);
            }
        },
    );
}

#[composable]
fn ScheduledHoursRow(
    services: Handle<AppServices>,
    look: Appearance,
    start_hour: u8,
    end_hour: u8,
    palette: CrangramPalette,
) {
    Row(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface)
            .rounded_corners(12.0)
            .padding(10.0)
            .test_tag("night-schedule-row"),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpaceBetween)
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            HourStepper(
                "Night from",
                start_hour,
                "night-start",
                palette,
                move |delta| {
                    let mut next = look;
                    next.night_start_hour = (start_hour as i16 + delta).rem_euclid(24) as u8;
                    services.get().appearance.choose(next);
                },
            );
            HourStepper("Until", end_hour, "night-end", palette, move |delta| {
                let mut next = look;
                next.night_end_hour = (end_hour as i16 + delta).rem_euclid(24) as u8;
                services.get().appearance.choose(next);
            });
        },
    );
}

#[composable]
fn HourStepper(
    label: &'static str,
    hour: u8,
    tag_prefix: &'static str,
    palette: CrangramPalette,
    on_step: impl Fn(i16) + Copy + 'static,
) {
    Row(
        Modifier::empty(),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            Text(
                format!("{label} {hour:02}:00"),
                Modifier::empty().test_tag(format!("{tag_prefix}-label")),
                text_style(12.0, FontWeight::MEDIUM, palette.text_primary),
            );
            PillButton(
                "-".to_owned(),
                palette.surface_elevated,
                palette.text_primary,
                Modifier::empty().test_tag(format!("{tag_prefix}-minus")),
                move || on_step(-1),
            );
            PillButton(
                "+".to_owned(),
                palette.surface_elevated,
                palette.text_primary,
                Modifier::empty().test_tag(format!("{tag_prefix}-plus")),
                move || on_step(1),
            );
        },
    );
}

#[composable]
pub(super) fn PowerSavingSection(services: Handle<AppServices>, palette: CrangramPalette) {
    let look = services
        .get()
        .appearance
        .look()
        .collectAsStateWithLifecycle()
        .get();
    let power = rememberPowerState().value();
    let prefs = look.power_saving;
    let status = if prefs.is_active(power) {
        PowerSavingStatus::Active
    } else {
        PowerSavingStatus::Standby
    };
    let active = status == PowerSavingStatus::Active;
    let status_text = format_power_status(status, power);

    Column(
        Modifier::empty()
            .fill_max_width()
            .test_tag("power-saving-section"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            let status_row = status_text.clone();
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpaceBetween)
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    Text(
                        "Power Saving Mode",
                        Modifier::empty(),
                        text_style(13.0, FontWeight::SEMI_BOLD, palette.text_primary),
                    );
                    Text(
                        status_row.clone(),
                        Modifier::empty().test_tag("power-saving-status"),
                        text_style(
                            11.5,
                            FontWeight::SEMI_BOLD,
                            if active {
                                palette.warning_amber
                            } else {
                                palette.text_secondary
                            },
                        ),
                    );
                },
            );
            Text(
                "Enable automatically when unplugging below battery threshold or under high heat:",
                Modifier::empty(),
                text_style(11.5, FontWeight::NORMAL, palette.text_secondary),
            );
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(6.0)),
                move || {
                    for threshold in PowerSavingThreshold::ALL {
                        key(threshold.key(), move || {
                            let selected = threshold == prefs.threshold;
                            PillButton(
                                threshold.label().to_owned(),
                                if selected {
                                    palette.accent
                                } else {
                                    palette.surface
                                },
                                if selected {
                                    palette.text_on_accent
                                } else {
                                    palette.text_primary
                                },
                                Modifier::empty()
                                    .weight(1.0)
                                    .semantics(move |cfg| cfg.selected = Some(selected))
                                    .test_tag(format!("power-threshold-{}", threshold.key())),
                                move || {
                                    let mut next = look;
                                    next.power_saving.threshold = threshold;
                                    services.get().appearance.choose(next);
                                },
                            );
                        });
                    }
                },
            );
            PowerRuleRow(
                "Disable UI & sticker animations",
                if prefs.disable_animations {
                    SwitchState::On
                } else {
                    SwitchState::Off
                },
                "power-toggle-animations",
                palette,
                move || {
                    let mut next = look;
                    next.power_saving.disable_animations = !next.power_saving.disable_animations;
                    services.get().appearance.choose(next);
                },
            );
            PowerRuleRow(
                "Pause inline GIF autoplay",
                if prefs.disable_autoplay_gifs {
                    SwitchState::On
                } else {
                    SwitchState::Off
                },
                "power-toggle-autoplay-gifs",
                palette,
                move || {
                    let mut next = look;
                    next.power_saving.disable_autoplay_gifs =
                        !next.power_saving.disable_autoplay_gifs;
                    services.get().appearance.choose(next);
                },
            );
            PowerRuleRow(
                "Pause animated video stickers",
                if prefs.disable_autoplay_videos {
                    SwitchState::On
                } else {
                    SwitchState::Off
                },
                "power-toggle-autoplay-videos",
                palette,
                move || {
                    let mut next = look;
                    next.power_saving.disable_autoplay_videos =
                        !next.power_saving.disable_autoplay_videos;
                    services.get().appearance.choose(next);
                },
            );
        },
    );
}

#[composable]
fn PowerRuleRow(
    label: &'static str,
    state: SwitchState,
    tag: &'static str,
    palette: CrangramPalette,
    on_toggle: impl Fn() + Copy + 'static,
) {
    let enabled = state == SwitchState::On;
    Row(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface)
            .rounded_corners(10.0)
            .padding_symmetric(12.0, 8.0),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpaceBetween)
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            Text(
                label,
                Modifier::empty().weight(1.0),
                text_style(12.5, FontWeight::MEDIUM, palette.text_primary),
            );
            PillButton(
                if enabled { "On" } else { "Off" }.to_owned(),
                if enabled {
                    palette.accent
                } else {
                    palette.surface_elevated
                },
                if enabled {
                    palette.text_on_accent
                } else {
                    palette.text_primary
                },
                Modifier::empty()
                    .semantics(move |cfg| cfg.selected = Some(enabled))
                    .test_tag(tag),
                move || on_toggle(),
            );
        },
    );
}

fn format_power_status(status: PowerSavingStatus, power: PowerState) -> String {
    let state_word = match status {
        PowerSavingStatus::Active => "Active",
        PowerSavingStatus::Standby => "Standby",
    };
    match (power.battery, power.thermal) {
        (PowerReading::Known(b), PowerReading::Known(t)) if t >= ThermalState::Severe => {
            format!("{state_word} · {}% · High heat", b.percent)
        }
        (PowerReading::Known(b), _) => {
            let suffix = if b.charging { " charging" } else { "" };
            format!("{state_word} · {}%{suffix}", b.percent)
        }
        (_, PowerReading::Known(t)) if t >= ThermalState::Severe => {
            format!("{state_word} · High heat")
        }
        _ => state_word.to_owned(),
    }
}
