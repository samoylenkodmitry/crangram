//! Notification category defaults (Private Chats, Groups, Channels, Stories),
//! per-chat notification exceptions, custom sounds (ringtones), and 2-step reset inside Settings (`C09`, `C10`).

use crangram_client::{
    ChatId, DialogSummary, NotifyCategory, NotifyMutePreset, NotifySettingsPatch,
    NotifySettingsSlot, NotifySound, NotifyTarget, RingtoneSaveAction, SavedRingtone,
};
use cranpose::{
    prelude::{
        Column, ColumnSpec, LinearArrangement, Modifier, Row, RowSpec, Text, TextWithOptions,
        VerticalAlignment, composable, rememberMutableStateOf,
    },
    text::FontWeight,
    widgets::{FlowRow, FlowSpec},
};
use cranpose_coroflow::{Handle, StateFlowCollect, viewModel};

use crate::{
    data::AppServices,
    icons::{IconKind, VectorIcon},
    presentation::{AppEvent, AppMessages, NotifySettingsViewModel},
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum SoundSlotKind {
    Message,
    Story,
}

#[composable]
pub(super) fn NotificationDefaultsSection(
    services: Handle<AppServices>,
    messages: Handle<AppMessages>,
    palette: CrangramPalette,
    initial: NotifyCategory,
) {
    let vm = viewModel((), move |scope| {
        NotifySettingsViewModel::new(scope, services.get().telegram.clone())
    });
    let state = vm.get().state().collectAsStateWithLifecycle().get();
    let dialogs = vm.get().dialogs().collectAsStateWithLifecycle().get();
    let selected_cat = rememberMutableStateOf(move || initial);
    let confirm_reset = rememberMutableStateOf(|| false);
    let show_add_exception = rememberMutableStateOf(|| false);
    let active_cat = selected_cat.get();
    let slot = state.category(active_cat).clone();

    Column(
        crate::row_group::group_part().test_tag("settings-notify-section"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            let state = state.clone();
            let slot = slot.clone();
            let dialogs = dialogs.clone();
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
                            move || {
                                selected_cat.set(cat);
                                show_add_exception.set(false);
                            },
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
                    &state.ringtones,
                    if !slot.busy && !state.resetting {
                        NotifyEditMode::Interactive
                    } else {
                        NotifyEditMode::Busy
                    },
                    vm,
                    palette,
                );
            }

            super::reaction_alerts::ReactionsNotifySubsection(&state, vm, palette);
            RingtonesSubsection(&state, vm, messages, palette);

            ExceptionsSubsection(
                &state,
                active_cat,
                &dialogs.dialogs,
                show_add_exception,
                vm,
                palette,
            );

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
fn RingtonesSubsection(
    state: &crangram_client::NotifySettingsState,
    vm: Handle<NotifySettingsViewModel>,
    messages: Handle<AppMessages>,
    palette: CrangramPalette,
) {
    let ringtones = state.ringtones.clone();
    let loading = state.ringtones_loading;
    let loaded = state.ringtones_loaded;
    let uploading = state.ringtones_uploading;
    let busy_id = state.ringtone_busy_id;
    let local = state.device_ringtones.clone();
    let limits = state.ringtone_limits;
    let resetting = state.resetting;

    Column(
        Modifier::empty()
            .fill_max_width()
            .test_tag("settings-ringtones-section"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            let ringtones = ringtones.clone();
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpaceBetween)
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    Text(
                        "Custom Notification Sounds",
                        Modifier::empty().weight(1.0),
                        text_style(12.5, FontWeight::SEMI_BOLD, palette.text_primary),
                    );
                    Row(
                        Modifier::empty(),
                        RowSpec::new()
                            .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
                            .vertical_alignment(VerticalAlignment::CenterVertically),
                        move || {
                            PillButtonEnabled(
                                if loading {
                                    "Loading…"
                                } else if loaded {
                                    "Refresh"
                                } else {
                                    "Load Sounds"
                                }
                                .to_owned(),
                                palette.surface,
                                palette.accent_text,
                                !loading && !resetting,
                                Modifier::empty().test_tag("settings-ringtones-load"),
                                move || vm.get().on_load_ringtones(),
                            );
                            PillButtonEnabled(
                                if uploading { "Uploading…" } else { "Upload" }.to_owned(),
                                palette.accent,
                                palette.text_on_accent,
                                !uploading && !resetting && busy_id.is_none(),
                                Modifier::empty().test_tag("settings-ringtones-upload"),
                                move || messages.get().send(AppEvent::PickRingtone),
                            );
                        },
                    );
                },
            );

            if let Some(limits) = limits {
                let mut notes = Vec::new();
                if let Some(count) = limits.count {
                    notes.push(format!("{} of {count} saved", ringtones.len()));
                }
                if let Some(seconds) = limits.seconds {
                    notes.push(format!("Up to {seconds} s"));
                }
                if let Some(bytes) = limits.bytes {
                    notes.push(format!("{} KB after conversion", bytes.div_ceil(1024)));
                }
                if !notes.is_empty() {
                    Text(
                        notes.join(" · "),
                        Modifier::empty().test_tag("settings-ringtone-limits"),
                        text_style(11.5, FontWeight::NORMAL, palette.text_secondary),
                    );
                }
            }
            if ringtones.is_empty() {
                Text(
                    if loaded {
                        "No custom notification sounds uploaded yet."
                    } else {
                        "Load or upload custom audio tones (.mp3, .ogg, .m4a, .wav)."
                    },
                    Modifier::empty(),
                    text_style(11.5, FontWeight::NORMAL, palette.text_secondary),
                );
            } else {
                for tone in ringtones.iter().cloned() {
                    use crangram_client::notify_settings::RingtoneDevice;
                    let (status, action) = match local.get(&tone.id) {
                        Some(RingtoneDevice::Ready(_)) => ("On this device", None),
                        Some(RingtoneDevice::Available) => ("Saved on Telegram", Some("Install")),
                        Some(RingtoneDevice::Checking) => ("Checking this device…", None),
                        Some(RingtoneDevice::Downloading) => ("Downloading…", None),
                        Some(RingtoneDevice::Installing) => ("Installing…", None),
                        Some(RingtoneDevice::Failed) => ("Installation failed", Some("Retry")),
                        Some(RingtoneDevice::Unsupported) => {
                            ("Custom sounds unavailable on this device", None)
                        }
                        None => ("Saved on Telegram", None),
                    };
                    let meta = format!("{} · {status}", format_ringtone_meta(&tone));
                    let row_busy = busy_id.is_some() || resetting || uploading;
                    let id = tone.id;
                    let access_hash = tone.access_hash;
                    let file_reference = tone.file_reference.clone();
                    Row(
                        Modifier::empty()
                            .fill_max_width()
                            .test_tag(format!("settings-ringtone-{id}")),
                        RowSpec::new()
                            .horizontal_arrangement(LinearArrangement::SpaceBetween)
                            .vertical_alignment(VerticalAlignment::CenterVertically),
                        move || {
                            let title = tone.title.clone();
                            let meta = meta.clone();
                            let file_ref = file_reference.clone();
                            Column(
                                Modifier::empty().weight(1.0),
                                ColumnSpec::new()
                                    .vertical_arrangement(LinearArrangement::SpacedBy(1.0)),
                                move || {
                                    TextWithOptions(
                                        title.clone(),
                                        Modifier::empty(),
                                        text_style(12.5, FontWeight::MEDIUM, palette.text_primary),
                                        single_line_options(),
                                    );
                                    Text(
                                        meta.clone(),
                                        Modifier::empty(),
                                        text_style(11.0, FontWeight::NORMAL, palette.text_muted),
                                    );
                                },
                            );
                            if let Some(label) = action {
                                PillButtonEnabled(
                                    label.into(),
                                    palette.surface,
                                    palette.accent_text,
                                    !row_busy,
                                    Modifier::empty()
                                        .test_tag(format!("settings-ringtone-install-{id}")),
                                    move || vm.get().on_install_ringtone(id),
                                );
                            }
                            PillButtonEnabled(
                                if busy_id == Some(id) {
                                    "Removing…"
                                } else {
                                    "Remove"
                                }
                                .to_owned(),
                                palette.surface,
                                palette.danger_red,
                                !row_busy,
                                Modifier::empty()
                                    .test_tag(format!("settings-ringtone-remove-{id}")),
                                move || {
                                    vm.get().on_save_ringtone(
                                        id,
                                        access_hash,
                                        file_ref.clone(),
                                        RingtoneSaveAction::Remove,
                                    );
                                },
                            );
                        },
                    );
                }
            }
        },
    );
}

#[composable]
fn ExceptionsSubsection(
    state: &crangram_client::NotifySettingsState,
    active_cat: NotifyCategory,
    dialogs: &[DialogSummary],
    show_add_exception: cranpose::prelude::MutableState<bool>,
    vm: Handle<NotifySettingsViewModel>,
    palette: CrangramPalette,
) {
    let entries = state.exceptions.clone();
    let ringtones = state.ringtones.clone();
    let exceptions_loading = state.exceptions_loading;
    let exceptions_for_cat = state.exceptions_category == Some(active_cat);
    let resetting = state.resetting;
    let reset_busy = state.exception_reset_busy;
    let candidates: Vec<(ChatId, String)> = dialogs
        .iter()
        .filter(|d| dialog_matches_category(d, active_cat))
        .filter(|d| !entries.iter().any(|e| e.chat == d.id))
        .take(8)
        .map(|d| (d.id, d.title.clone()))
        .collect();

    Row(
        Modifier::empty().fill_max_width(),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpaceBetween)
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            PillButtonEnabled(
                if exceptions_loading {
                    "Loading exceptions…"
                } else {
                    "View Exceptions"
                }
                .to_owned(),
                palette.surface_elevated,
                palette.accent_text,
                !exceptions_loading && !resetting,
                Modifier::empty().test_tag("settings-notify-exceptions-load"),
                move || vm.get().on_load_exceptions(active_cat),
            );
            PillButtonEnabled(
                if show_add_exception.get() {
                    "Done"
                } else {
                    "Add Exception"
                }
                .to_owned(),
                palette.surface_elevated,
                palette.accent_text,
                !resetting,
                Modifier::empty().test_tag("settings-notify-exception-add-toggle"),
                move || show_add_exception.set(!show_add_exception.get()),
            );
        },
    );

    if show_add_exception.get() {
        Column(
            Modifier::empty()
                .fill_max_width()
                .background(palette.surface_elevated)
                .rounded_corners(10.0)
                .padding(8.0)
                .test_tag("settings-notify-exception-picker"),
            ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(4.0)),
            move || {
                if candidates.is_empty() {
                    Text(
                        "No other chats in this category.",
                        Modifier::empty(),
                        text_style(11.5, FontWeight::NORMAL, palette.text_secondary),
                    );
                } else {
                    for (chat, title) in candidates.iter().cloned() {
                        Row(
                            Modifier::empty().fill_max_width(),
                            RowSpec::new()
                                .horizontal_arrangement(LinearArrangement::SpaceBetween)
                                .vertical_alignment(VerticalAlignment::CenterVertically),
                            move || {
                                TextWithOptions(
                                    title.clone(),
                                    Modifier::empty().weight(1.0),
                                    text_style(12.5, FontWeight::MEDIUM, palette.text_primary),
                                    single_line_options(),
                                );
                                PillButton(
                                    "Customize".to_owned(),
                                    palette.surface,
                                    palette.accent_text,
                                    Modifier::empty().test_tag(format!(
                                        "settings-notify-exception-pick-{}",
                                        chat.stable_key()
                                    )),
                                    move || {
                                        show_add_exception.set(false);
                                        vm.get().on_open_peer(chat);
                                    },
                                );
                            },
                        );
                    }
                }
            },
        );
    }

    if exceptions_for_cat && !entries.is_empty() {
        Column(
            Modifier::empty()
                .fill_max_width()
                .background(palette.surface_elevated)
                .rounded_corners(10.0)
                .padding(8.0)
                .test_tag("settings-notify-exceptions-list"),
            ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
            move || {
                for item in entries.iter().cloned() {
                    let sound_label = item.config.sound.label_with_ringtones(&ringtones);
                    let status = if item.config.mute_until > 0 {
                        "Muted"
                    } else if item.config.silent {
                        "Silent"
                    } else {
                        "Custom"
                    };
                    let chat = item.chat;
                    let key = chat.stable_key();
                    let row_resetting = reset_busy == Some(chat);
                    Row(
                        Modifier::empty()
                            .fill_max_width()
                            .test_tag(format!("settings-notify-exception-{key}")),
                        RowSpec::new()
                            .horizontal_arrangement(LinearArrangement::SpaceBetween)
                            .vertical_alignment(VerticalAlignment::CenterVertically),
                        move || {
                            let title = item.title.clone();
                            let detail = format!("{sound_label} · {status}");
                            Column(
                                Modifier::empty().weight(1.0),
                                ColumnSpec::new()
                                    .vertical_arrangement(LinearArrangement::SpacedBy(1.0)),
                                move || {
                                    TextWithOptions(
                                        title.clone(),
                                        Modifier::empty(),
                                        text_style(12.5, FontWeight::MEDIUM, palette.text_primary),
                                        single_line_options(),
                                    );
                                    Text(
                                        detail.clone(),
                                        Modifier::empty(),
                                        text_style(
                                            11.0,
                                            FontWeight::NORMAL,
                                            palette.text_secondary,
                                        ),
                                    );
                                },
                            );
                            Row(
                                Modifier::empty(),
                                RowSpec::new()
                                    .horizontal_arrangement(LinearArrangement::SpacedBy(4.0))
                                    .vertical_alignment(VerticalAlignment::CenterVertically),
                                move || {
                                    PillButtonEnabled(
                                        "Edit".to_owned(),
                                        palette.surface,
                                        palette.accent_text,
                                        !resetting && !row_resetting,
                                        Modifier::empty().test_tag(format!(
                                            "settings-notify-exception-edit-{key}"
                                        )),
                                        move || vm.get().on_open_peer(chat),
                                    );
                                    PillButtonEnabled(
                                        if row_resetting {
                                            "Clearing…"
                                        } else {
                                            "Reset"
                                        }
                                        .to_owned(),
                                        palette.surface,
                                        palette.danger_red,
                                        !resetting && reset_busy.is_none(),
                                        Modifier::empty().test_tag(format!(
                                            "settings-notify-exception-reset-{key}"
                                        )),
                                        move || vm.get().on_reset_peer_exception(chat),
                                    );
                                },
                            );
                        },
                    );
                }
            },
        );
    }
}

#[composable]
pub(crate) fn CategoryControls(
    target: NotifyTarget,
    slot: &NotifySettingsSlot,
    ringtones: &[SavedRingtone],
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

    if !ringtones.is_empty() || matches!(cfg.sound, NotifySound::Ringtone(_)) {
        SoundChoiceStrip(
            target,
            SoundSlotKind::Message,
            &cfg.sound,
            ringtones,
            edit_mode,
            vm,
            palette,
        );
    }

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

    if !ringtones.is_empty() || matches!(cfg.stories_sound, NotifySound::Ringtone(_)) {
        SoundChoiceStrip(
            target,
            SoundSlotKind::Story,
            &cfg.stories_sound,
            ringtones,
            edit_mode,
            vm,
            palette,
        );
    }
}

#[composable]
fn SoundChoiceStrip(
    target: NotifyTarget,
    kind: SoundSlotKind,
    current: &NotifySound,
    ringtones: &[SavedRingtone],
    edit_mode: NotifyEditMode,
    vm: Handle<NotifySettingsViewModel>,
    palette: CrangramPalette,
) {
    let interactive = edit_mode == NotifyEditMode::Interactive;
    let current = current.clone();
    let ringtones = ringtones.to_vec();
    let tag_prefix = match kind {
        SoundSlotKind::Message => "notify-sound",
        SoundSlotKind::Story => "notify-story-sound",
    };
    let current_label = current.label_with_ringtones(&ringtones);

    Text(
        format!(
            "{}: {current_label}",
            match kind {
                SoundSlotKind::Message => "Selected tone",
                SoundSlotKind::Story => "Selected story tone",
            }
        ),
        Modifier::empty().test_tag(format!("{tag_prefix}-current")),
        text_style(11.5, FontWeight::NORMAL, palette.text_secondary),
    );
    FlowRow(
        Modifier::empty().fill_max_width(),
        FlowSpec::new()
            .main_axis_spacing(6.0)
            .cross_axis_spacing(6.0),
        move || {
            let is_default = current == NotifySound::Default;
            PillButtonEnabled(
                "Default".to_owned(),
                if is_default {
                    palette.accent
                } else {
                    palette.surface_elevated
                },
                if is_default {
                    palette.text_on_accent
                } else {
                    palette.text_primary
                },
                interactive,
                Modifier::empty().test_tag(format!("{tag_prefix}-default")),
                move || {
                    vm.get()
                        .on_update(target, patch_for_sound(kind, NotifySound::Default));
                },
            );
            let is_silent = current == NotifySound::None;
            PillButtonEnabled(
                "Silent".to_owned(),
                if is_silent {
                    palette.accent
                } else {
                    palette.surface_elevated
                },
                if is_silent {
                    palette.text_on_accent
                } else {
                    palette.text_primary
                },
                interactive,
                Modifier::empty().test_tag(format!("{tag_prefix}-none")),
                move || {
                    vm.get()
                        .on_update(target, patch_for_sound(kind, NotifySound::None));
                },
            );
            for tone in ringtones.iter().cloned() {
                let id = tone.id;
                let selected = current == NotifySound::Ringtone(id);
                PillButtonEnabled(
                    tone.title,
                    if selected {
                        palette.accent
                    } else {
                        palette.surface_elevated
                    },
                    if selected {
                        palette.text_on_accent
                    } else {
                        palette.text_primary
                    },
                    interactive,
                    Modifier::empty().test_tag(format!("{tag_prefix}-ringtone-{id}")),
                    move || {
                        vm.get()
                            .on_update(target, patch_for_sound(kind, NotifySound::Ringtone(id)));
                    },
                );
            }
        },
    );
}

fn patch_for_sound(kind: SoundSlotKind, sound: NotifySound) -> NotifySettingsPatch {
    match kind {
        SoundSlotKind::Message => NotifySettingsPatch {
            sound: Some(sound),
            ..NotifySettingsPatch::default()
        },
        SoundSlotKind::Story => NotifySettingsPatch {
            stories_sound: Some(sound),
            ..NotifySettingsPatch::default()
        },
    }
}

fn dialog_matches_category(dialog: &DialogSummary, category: NotifyCategory) -> bool {
    match category {
        NotifyCategory::Users => matches!(dialog.id, ChatId::User(_)),
        NotifyCategory::Broadcasts => matches!(dialog.id, ChatId::Channel(_)) && dialog.is_channel,
        NotifyCategory::Chats => {
            matches!(dialog.id, ChatId::Group(_))
                || (matches!(dialog.id, ChatId::Channel(_)) && !dialog.is_channel)
        }
    }
}

fn format_ringtone_meta(tone: &SavedRingtone) -> String {
    let kb = (tone.size.max(0) + 1_023) / 1_024;
    if let Some(ms) = tone.duration_ms {
        let secs = ms / 1_000;
        let tenths = (ms % 1_000) / 100;
        format!("{secs}.{tenths}s · {kb} KB")
    } else {
        format!("{kb} KB · {}", tone.mime_type)
    }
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
