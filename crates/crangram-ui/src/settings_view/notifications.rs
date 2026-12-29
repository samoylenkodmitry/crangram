//! Notification category defaults (Private Chats, Groups, Channels, Stories),
//! custom notification exceptions, and 2-step reset inside Settings (`C09`).

use crangram_client::{
    NotifyCategory, NotifyMutePreset, NotifySettingsPatch, NotifySettingsSlot, NotifySound,
    NotifyTarget,
};
use cranpose::{
    prelude::{
        Column, ColumnSpec, LinearArrangement, Modifier, Row, RowSpec, Text, TextWithOptions,
        VerticalAlignment, composable, rememberMutableStateOf,
    },
    text::FontWeight,
};
use cranpose_coroflow::{Handle, StateFlowCollect, viewModel};

use crate::{
    data::AppServices,
    icons::{IconKind, VectorIcon},
    presentation::NotifySettingsViewModel,
    theme::{CrangramPalette, text_style},
    widgets::{Callback, PillButton, PillButtonEnabled, single_line_options},
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum NotifyEditMode {
    Interactive,
    Busy,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct NotifyToggleSpec {
    label: &'static str,
    enabled: bool,
    interactive: bool,
    tag: &'static str,
}

#[composable]
pub(super) fn NotificationDefaultsSection(services: Handle<AppServices>, palette: CrangramPalette) {
    let vm = viewModel((), move |scope| {
        NotifySettingsViewModel::new(scope, services.get().telegram.clone())
    });
    let state = vm.get().state().collectAsStateWithLifecycle().get();
    let selected_cat = rememberMutableStateOf(|| NotifyCategory::Users);
    let confirm_reset = rememberMutableStateOf(|| false);
    let active_cat = selected_cat.get();
    let slot = state.category(active_cat).clone();

    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface)
            .rounded_corners(14.0)
            .padding(12.0)
            .test_tag("settings-notify-section"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            let state = state.clone();
            let slot = slot.clone();
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpaceBetween)
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    Row(
                        Modifier::empty(),
                        RowSpec::new()
                            .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
                            .vertical_alignment(VerticalAlignment::CenterVertically),
                        move || {
                            VectorIcon(IconKind::Speaker, palette.accent_text, 16.0);
                            Text(
                                "Notifications & Sounds",
                                Modifier::empty(),
                                text_style(14.0, FontWeight::SEMI_BOLD, palette.text_primary),
                            );
                        },
                    );
                    PillButtonEnabled(
                        if slot.loading {
                            "Loading…"
                        } else if slot.loaded {
                            "Refresh"
                        } else {
                            "Load"
                        }
                        .to_owned(),
                        palette.surface_elevated,
                        palette.accent_text,
                        !slot.loading && !slot.busy && !state.resetting,
                        Modifier::empty().test_tag(if slot.loaded {
                            "settings-notify-refresh"
                        } else {
                            "settings-notify-load"
                        }),
                        move || {
                            if slot.loaded {
                                vm.get().on_load_category(active_cat);
                            } else {
                                vm.get().on_load_all();
                            }
                        },
                    );
                },
            );

            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    for cat in NotifyCategory::ALL {
                        let is_active = cat == active_cat;
                        PillButton(
                            cat.label().to_owned(),
                            if is_active {
                                palette.accent
                            } else {
                                palette.surface_elevated
                            },
                            if is_active {
                                palette.text_on_accent
                            } else {
                                palette.text_primary
                            },
                            Modifier::empty()
                                .test_tag(format!("settings-notify-tab-{}", cat.slug())),
                            move || selected_cat.set(cat),
                        );
                    }
                },
            );

            if let Some(err) = state.error.clone() {
                Text(
                    err,
                    Modifier::empty().test_tag("settings-notify-error"),
                    text_style(12.0, FontWeight::MEDIUM, palette.danger_red),
                );
            }
            if let Some(msg) = state.status_message.clone() {
                Text(
                    msg,
                    Modifier::empty().test_tag("settings-notify-status"),
                    text_style(12.0, FontWeight::MEDIUM, palette.accent_text),
                );
            }

            if !slot.loaded {
                Row(
                    Modifier::empty()
                        .fill_max_width()
                        .padding_vertical(4.0)
                        .test_tag("settings-notify-loading"),
                    RowSpec::new()
                        .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                        .vertical_alignment(VerticalAlignment::CenterVertically),
                    move || {
                        if slot.loading {
                            VectorIcon(IconKind::Refresh, palette.accent_text, 14.0);
                        }
                        Text(
                            if slot.loading {
                                "Loading category defaults from Telegram…"
                            } else {
                                "Load notification defaults before editing."
                            },
                            Modifier::empty(),
                            text_style(12.0, FontWeight::NORMAL, palette.text_secondary),
                        );
                    },
                );
            } else {
                CategoryControls(
                    NotifyTarget::Category(active_cat),
                    &slot,
                    if !slot.busy && !state.resetting {
                        NotifyEditMode::Interactive
                    } else {
                        NotifyEditMode::Busy
                    },
                    vm,
                    palette,
                );
            }

            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpaceBetween)
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    PillButtonEnabled(
                        if state.exceptions_loading {
                            "Loading exceptions…"
                        } else {
                            "View Exceptions"
                        }
                        .to_owned(),
                        palette.surface_elevated,
                        palette.accent_text,
                        !state.exceptions_loading && !state.resetting,
                        Modifier::empty().test_tag("settings-notify-exceptions-load"),
                        move || vm.get().on_load_exceptions(active_cat),
                    );
                },
            );

            if state.exceptions_category == Some(active_cat) && !state.exceptions.is_empty() {
                let entries = state.exceptions.clone();
                Column(
                    Modifier::empty()
                        .fill_max_width()
                        .background(palette.surface_elevated)
                        .rounded_corners(10.0)
                        .padding(8.0)
                        .test_tag("settings-notify-exceptions-list"),
                    ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(4.0)),
                    move || {
                        for item in entries.iter().cloned() {
                            let status = if item.config.mute_until > 0 {
                                "Muted"
                            } else if item.config.silent {
                                "Silent"
                            } else {
                                "Custom"
                            };
                            Row(
                                Modifier::empty().fill_max_width().test_tag(format!(
                                    "settings-notify-exception-{}",
                                    item.chat.stable_key()
                                )),
                                RowSpec::new()
                                    .horizontal_arrangement(LinearArrangement::SpaceBetween)
                                    .vertical_alignment(VerticalAlignment::CenterVertically),
                                move || {
                                    TextWithOptions(
                                        item.title.clone(),
                                        Modifier::empty().weight(1.0),
                                        text_style(12.5, FontWeight::MEDIUM, palette.text_primary),
                                        single_line_options(),
                                    );
                                    Text(
                                        format!("{} · {status}", item.config.sound.label()),
                                        Modifier::empty(),
                                        text_style(
                                            11.5,
                                            FontWeight::NORMAL,
                                            palette.text_secondary,
                                        ),
                                    );
                                },
                            );
                        }
                    },
                );
            }

            if confirm_reset.get() {
                Row(
                    Modifier::empty().fill_max_width(),
                    RowSpec::new()
                        .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                        .vertical_alignment(VerticalAlignment::CenterVertically),
                    move || {
                        PillButtonEnabled(
                            "Confirm Reset".to_owned(),
                            palette.danger_red,
                            palette.text_on_accent,
                            !state.resetting,
                            Modifier::empty().test_tag("settings-notify-reset-confirm"),
                            move || {
                                confirm_reset.set(false);
                                vm.get().on_reset_all();
                            },
                        );
                        PillButton(
                            "Cancel".to_owned(),
                            palette.surface_elevated,
                            palette.text_secondary,
                            Modifier::empty().test_tag("settings-notify-reset-cancel"),
                            move || confirm_reset.set(false),
                        );
                    },
                );
            } else {
                PillButtonEnabled(
                    if state.resetting {
                        "Resetting…"
                    } else {
                        "Reset All Notifications"
                    }
                    .to_owned(),
                    palette.surface_elevated,
                    palette.danger_red,
                    !state.resetting,
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag("settings-notify-reset"),
                    move || confirm_reset.set(true),
                );
            }
        },
    );
}

#[composable]
pub(crate) fn CategoryControls(
    target: NotifyTarget,
    slot: &NotifySettingsSlot,
    edit_mode: NotifyEditMode,
    vm: Handle<NotifySettingsViewModel>,
    palette: CrangramPalette,
) {
    let interactive = edit_mode == NotifyEditMode::Interactive;
    let cfg = slot.config.clone();
    let previews = cfg.show_previews;
    let silent = cfg.silent;
    let sound_is_default = cfg.sound != NotifySound::None;
    let stories_muted = cfg.stories_muted;
    let stories_hide_sender = cfg.stories_hide_sender;
    let stories_sound_default = cfg.stories_sound != NotifySound::None;
    let is_muted = cfg.mute_until > 0;

    NotifyToggleRow(
        NotifyToggleSpec {
            label: "Show message previews",
            enabled: previews,
            interactive,
            tag: "notify-toggle-previews",
        },
        palette,
        Callback::new(move || {
            vm.get().on_update(
                target,
                NotifySettingsPatch {
                    show_previews: Some(!previews),
                    ..NotifySettingsPatch::default()
                },
            );
        }),
    );

    NotifyToggleRow(
        NotifyToggleSpec {
            label: "Silent notifications",
            enabled: silent,
            interactive,
            tag: "notify-toggle-silent",
        },
        palette,
        Callback::new(move || {
            vm.get().on_update(
                target,
                NotifySettingsPatch {
                    silent: Some(!silent),
                    ..NotifySettingsPatch::default()
                },
            );
        }),
    );

    NotifyToggleRow(
        NotifyToggleSpec {
            label: "Message sound",
            enabled: sound_is_default,
            interactive,
            tag: "notify-toggle-sound",
        },
        palette,
        Callback::new(move || {
            let next_sound = if sound_is_default {
                NotifySound::None
            } else {
                NotifySound::Default
            };
            vm.get().on_update(
                target,
                NotifySettingsPatch {
                    sound: Some(next_sound),
                    ..NotifySettingsPatch::default()
                },
            );
        }),
    );

    Text(
        if is_muted {
            "Mute schedule (Muted)"
        } else {
            "Mute schedule (Active)"
        },
        Modifier::empty(),
        text_style(12.0, FontWeight::MEDIUM, palette.text_secondary),
    );
    Row(
        Modifier::empty().fill_max_width(),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            let presets = [
                ("Unmute", NotifyMutePreset::Unmuted, "notify-mute-off"),
                ("1h", NotifyMutePreset::OneHour, "notify-mute-1h"),
                ("8h", NotifyMutePreset::EightHours, "notify-mute-8h"),
            ];
            for (label, preset, tag) in presets {
                PillButtonEnabled(
                    label.to_owned(),
                    palette.surface_elevated,
                    palette.accent_text,
                    interactive,
                    Modifier::empty().test_tag(tag),
                    move || {
                        vm.get().on_update(
                            target,
                            NotifySettingsPatch {
                                mute_preset: Some(preset),
                                ..NotifySettingsPatch::default()
                            },
                        );
                    },
                );
            }
        },
    );
    Row(
        Modifier::empty().fill_max_width(),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            let presets = [
                ("2d", NotifyMutePreset::TwoDays, "notify-mute-2d"),
                ("Mute", NotifyMutePreset::Forever, "notify-mute-forever"),
            ];
            for (label, preset, tag) in presets {
                PillButtonEnabled(
                    label.to_owned(),
                    palette.surface_elevated,
                    palette.accent_text,
                    interactive,
                    Modifier::empty().test_tag(tag),
                    move || {
                        vm.get().on_update(
                            target,
                            NotifySettingsPatch {
                                mute_preset: Some(preset),
                                ..NotifySettingsPatch::default()
                            },
                        );
                    },
                );
            }
        },
    );

    NotifyToggleRow(
        NotifyToggleSpec {
            label: "Mute story alerts",
            enabled: stories_muted,
            interactive,
            tag: "notify-toggle-stories-muted",
        },
        palette,
        Callback::new(move || {
            vm.get().on_update(
                target,
                NotifySettingsPatch {
                    stories_muted: Some(!stories_muted),
                    ..NotifySettingsPatch::default()
                },
            );
        }),
    );

    NotifyToggleRow(
        NotifyToggleSpec {
            label: "Hide story sender",
            enabled: stories_hide_sender,
            interactive,
            tag: "notify-toggle-stories-hide-sender",
        },
        palette,
        Callback::new(move || {
            vm.get().on_update(
                target,
                NotifySettingsPatch {
                    stories_hide_sender: Some(!stories_hide_sender),
                    ..NotifySettingsPatch::default()
                },
            );
        }),
    );

    NotifyToggleRow(
        NotifyToggleSpec {
            label: "Story sound",
            enabled: stories_sound_default,
            interactive,
            tag: "notify-toggle-stories-sound",
        },
        palette,
        Callback::new(move || {
            let next_sound = if stories_sound_default {
                NotifySound::None
            } else {
                NotifySound::Default
            };
            vm.get().on_update(
                target,
                NotifySettingsPatch {
                    stories_sound: Some(next_sound),
                    ..NotifySettingsPatch::default()
                },
            );
        }),
    );
}

#[composable]
fn NotifyToggleRow(spec: NotifyToggleSpec, palette: CrangramPalette, on_toggle: Callback) {
    Row(
        Modifier::empty().fill_max_width(),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpaceBetween)
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            Text(
                spec.label,
                Modifier::empty().weight(1.0),
                text_style(12.5, FontWeight::MEDIUM, palette.text_primary),
            );
            let toggle = on_toggle.clone();
            PillButtonEnabled(
                if spec.enabled { "On" } else { "Off" }.to_owned(),
                if spec.enabled {
                    palette.accent
                } else {
                    palette.surface_elevated
                },
                if spec.enabled {
                    palette.text_on_accent
                } else {
                    palette.text_secondary
                },
                spec.interactive,
                Modifier::empty().test_tag(spec.tag),
                move || toggle.call(),
            );
        },
    );
}
