//! Liquid Glass group/channel settings modal (`G03`): identity, public username,
//! pre-join history visibility, channel signatures, content protection, and basic-group migration.

mod discussion;

use crangram_client::{
    ChatId, ChatSettingsState, EditableChatKind, UsernameCheckState, validate_public_username,
};
use cranpose::{
    liquid::LiquidTheme,
    prelude::{
        Alignment, Box, BoxSpec, Column, ColumnSpec, LinearArrangement, Modifier, Point, Row,
        RowSpec, ScrollState, Text, TextFieldState, VerticalAlignment, composable, key, remember,
        rememberMutableStateOf,
    },
    text::FontWeight,
};
use cranpose_coroflow::{Handle, StateFlowCollect};

use crate::{
    icons::{IconButtonSpec, IconKind, VectorIcon, VectorIconButtonWithModifier},
    presentation::{
        ChannelSignatureSetting, ChatSettingsViewModel, ContentProtectionSetting, PreHistorySetting,
    },
    quiet_tap::QuietTap as _,
    theme::{CrangramPalette, text_style},
    widgets::{
        Callback, InputFieldSpec, PillButton, PillButtonEnabled, StyledTextField,
        glass_modal_modifier,
    },
};

#[composable]
pub(crate) fn ChatSettingsDialog(vm: Handle<ChatSettingsViewModel>, palette: CrangramPalette) {
    let state = vm.get().state().collectAsStateWithLifecycle().get();
    let Some(chat) = state.chat else {
        return;
    };
    let link = state.discussion.clone();
    let on_close = Callback::new(move || vm.get().on_close());
    let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);
    let confirm_migrate = rememberMutableStateOf(|| Option::<ChatId>::None);

    crate::list_actions::ActionDialog(on_close.clone(), move |place| {
        let state = state.clone();
        let on_close = on_close.clone();
        LiquidTheme(palette.liquid_theme(), move || {
            let state = state.clone();
            let close_outer = on_close.clone();
            let title_label = match state.kind {
                EditableChatKind::BasicGroup => "Edit Group",
                EditableChatKind::Supergroup => "Edit Supergroup",
                EditableChatKind::Channel => "Edit Channel",
            };

            Column(
                glass_modal_modifier(
                    place.padding(10.0).width_in(320.0, 480.0).fill_max_width(),
                    22.0,
                    palette,
                )
                .keep_taps()
                .height_in(280.0, 620.0)
                .padding(16.0)
                .test_tag("chat-settings-dialog"),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(12.0)),
                move || {
                    let close_hdr = close_outer.clone();
                    Row(
                        Modifier::empty().fill_max_width(),
                        RowSpec::new()
                            .horizontal_arrangement(LinearArrangement::SpaceBetween)
                            .vertical_alignment(VerticalAlignment::CenterVertically),
                        move || {
                            Row(
                                Modifier::empty(),
                                RowSpec::new()
                                    .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                                    .vertical_alignment(VerticalAlignment::CenterVertically),
                                move || {
                                    VectorIcon(IconKind::Edit, palette.accent_text, 18.0);
                                    Text(
                                        title_label,
                                        Modifier::empty(),
                                        text_style(16.0, FontWeight::BOLD, palette.text_primary),
                                    );
                                },
                            );
                            let close_btn = close_hdr.clone();
                            VectorIconButtonWithModifier(
                                IconKind::Close,
                                IconButtonSpec::round(
                                    palette.surface,
                                    palette.text_secondary,
                                    32.0,
                                ),
                                Modifier::empty().test_tag("chat-settings-close"),
                                move || close_btn.call(),
                            );
                        },
                    );

                    if let Some(err) = state.error.clone() {
                        Text(
                            err,
                            Modifier::empty().test_tag("chat-settings-error"),
                            text_style(12.0, FontWeight::MEDIUM, palette.danger_red),
                        );
                    }
                    if let Some(msg) = state.status_message.clone() {
                        Text(
                            msg,
                            Modifier::empty().test_tag("chat-settings-status"),
                            text_style(12.0, FontWeight::MEDIUM, palette.accent_text),
                        );
                    }

                    if !state.loaded {
                        Row(
                            Modifier::empty()
                                .fill_max_width()
                                .padding_vertical(20.0)
                                .test_tag("chat-settings-loading"),
                            RowSpec::new()
                                .horizontal_arrangement(LinearArrangement::SpacedBy(10.0))
                                .vertical_alignment(VerticalAlignment::CenterVertically),
                            move || {
                                if state.loading {
                                    VectorIcon(IconKind::Refresh, palette.accent_text, 16.0);
                                }
                                Text(
                                    if state.loading {
                                        "Loading group settings…"
                                    } else {
                                        "Settings unavailable — retry after reconnecting."
                                    },
                                    Modifier::empty(),
                                    text_style(13.0, FontWeight::NORMAL, palette.text_secondary),
                                );
                            },
                        );
                    } else {
                        let loaded_state = state.clone();
                        key((chat, loaded_state.loaded), move || {
                            LoadedSettingsBody(
                                chat,
                                loaded_state.clone(),
                                scroll,
                                confirm_migrate,
                                vm,
                                palette,
                            );
                        });
                    }
                },
            );
        });
    });
    if let Some(link) = link {
        discussion::DiscussionDialog(chat, link.panel, vm, palette);
    }
}

#[composable]
fn LoadedSettingsBody(
    chat: ChatId,
    state: ChatSettingsState,
    scroll: ScrollState,
    confirm_migrate: cranpose::prelude::MutableState<Option<ChatId>>,
    vm: Handle<ChatSettingsViewModel>,
    palette: CrangramPalette,
) {
    let initial_title = state.title.clone();
    let initial_about = state.about.clone();
    let initial_username = state.username.clone().unwrap_or_default();
    let title_field = remember(|| TextFieldState::new(initial_title)).with(|s| *s);
    let about_field = remember(|| TextFieldState::new(initial_about)).with(|s| *s);
    let username_field = remember(|| TextFieldState::new(initial_username)).with(|s| *s);

    let title_text = title_field.text();
    let about_text = about_field.text();
    let username_text = username_field.text();
    let can_edit_info = state.can_change_info && !state.busy;
    let can_edit_username = state.can_set_username && !state.busy;
    let can_save_identity = can_edit_info && !title_text.trim().is_empty();
    let username_valid = validate_public_username(&username_text);
    let confirming_migration = confirm_migrate.get() == Some(chat);

    Column(
        Modifier::empty()
            .fill_max_width()
            .weight(1.0)
            .vertical_scroll(scroll, false),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(12.0)),
        move || {
            let state = state.clone();
            let title_now = title_text.clone();
            let about_now = about_text.clone();
            let user_now = username_text.clone();
            let user_valid = username_valid.clone();

            if let Some(link) = &state.discussion {
                discussion::DiscussionEntry(
                    chat,
                    state.kind,
                    link.linked.as_ref(),
                    !state.busy,
                    vm,
                    palette,
                );
            }
            if !state.can_change_info && !state.can_set_username && state.discussion.is_none() {
                Text(
                    "Read-only: you do not have permission to edit settings.",
                    Modifier::empty().test_tag("chat-settings-readonly"),
                    text_style(12.0, FontWeight::MEDIUM, palette.text_muted),
                );
            }

            Text(
                "Identity",
                Modifier::empty(),
                text_style(12.5, FontWeight::SEMI_BOLD, palette.text_muted),
            );
            StyledTextField(
                title_field,
                InputFieldSpec::single_line("Group or channel title"),
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("chat-settings-title-input"),
                palette,
            );
            StyledTextField(
                about_field,
                InputFieldSpec::single_line("Description (about)"),
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("chat-settings-about-input"),
                palette,
            );
            PillButtonEnabled(
                "Save Identity".to_owned(),
                palette.accent,
                palette.text_on_accent,
                can_save_identity,
                Modifier::empty().test_tag("chat-settings-save-identity"),
                move || {
                    vm.get()
                        .on_save_identity(chat, title_now.clone(), about_now.clone());
                },
            );

            if state.kind != EditableChatKind::BasicGroup {
                Text(
                    "Public Username",
                    Modifier::empty(),
                    text_style(12.5, FontWeight::SEMI_BOLD, palette.text_muted),
                );
                StyledTextField(
                    username_field,
                    InputFieldSpec::single_line("username (without @, empty = private)"),
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag("chat-settings-username-input"),
                    palette,
                );
                UsernameStatusLine(&state.username_check, palette);
                let user_for_check = user_now.clone();
                let user_for_save = user_now.clone();
                let has_public = state.username.is_some();
                let check_enabled = can_edit_username && !user_now.trim().is_empty();
                let save_user_enabled = can_edit_username && user_valid.is_ok();
                Row(
                    Modifier::empty().fill_max_width(),
                    RowSpec::new()
                        .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                        .vertical_alignment(VerticalAlignment::CenterVertically),
                    move || {
                        let chk = user_for_check.clone();
                        let sav = user_for_save.clone();
                        PillButtonEnabled(
                            "Check".to_owned(),
                            palette.surface_elevated,
                            palette.text_primary,
                            check_enabled,
                            Modifier::empty().test_tag("chat-settings-username-check"),
                            move || vm.get().on_check_username(chat, chk.clone()),
                        );
                        PillButtonEnabled(
                            "Save Username".to_owned(),
                            palette.accent,
                            palette.text_on_accent,
                            save_user_enabled,
                            Modifier::empty().test_tag("chat-settings-username-save"),
                            move || vm.get().on_update_username(chat, sav.clone()),
                        );
                        if has_public {
                            PillButtonEnabled(
                                "Make Private".to_owned(),
                                palette.surface,
                                palette.danger_red,
                                can_edit_username,
                                Modifier::empty().test_tag("chat-settings-username-clear"),
                                move || {
                                    username_field.set_text(String::new());
                                    vm.get().on_update_username(chat, String::new());
                                },
                            );
                        }
                    },
                );
            }

            Text(
                "Visibility & Protection",
                Modifier::empty(),
                text_style(12.5, FontWeight::SEMI_BOLD, palette.text_muted),
            );

            if state.kind == EditableChatKind::Supergroup {
                let next_setting = if state.pre_history_hidden {
                    PreHistorySetting::Visible
                } else {
                    PreHistorySetting::Hidden
                };
                SettingToggleRow(
                    "History for New Members",
                    if state.pre_history_hidden {
                        "Hidden"
                    } else {
                        "Visible"
                    },
                    "chat-settings-prehistory-toggle",
                    can_edit_info,
                    palette,
                    Callback::new(move || vm.get().on_set_pre_history(chat, next_setting)),
                );
            }

            if state.kind == EditableChatKind::Channel {
                let next_sig = !state.signatures_enabled;
                let cur_prof = state.signature_profiles_enabled;
                SettingToggleRow(
                    "Sign Channel Messages",
                    if state.signatures_enabled {
                        "On"
                    } else {
                        "Off"
                    },
                    "chat-settings-signatures-toggle",
                    can_edit_info,
                    palette,
                    Callback::new(move || {
                        vm.get().on_set_signatures(
                            chat,
                            ChannelSignatureSetting {
                                signatures_enabled: next_sig,
                                profiles_enabled: next_sig && cur_prof,
                            },
                        );
                    }),
                );
                if state.signatures_enabled {
                    let next_prof = !state.signature_profiles_enabled;
                    SettingToggleRow(
                        "Show Author Profiles",
                        if state.signature_profiles_enabled {
                            "On"
                        } else {
                            "Off"
                        },
                        "chat-settings-profiles-toggle",
                        can_edit_info,
                        palette,
                        Callback::new(move || {
                            vm.get().on_set_signatures(
                                chat,
                                ChannelSignatureSetting {
                                    signatures_enabled: true,
                                    profiles_enabled: next_prof,
                                },
                            );
                        }),
                    );
                }
            }

            let next_protect = if state.no_forwards {
                ContentProtectionSetting::Allowed
            } else {
                ContentProtectionSetting::Protected
            };
            SettingToggleRow(
                "Protect Content (No Forwards)",
                if state.no_forwards { "On" } else { "Off" },
                "chat-settings-noforwards-toggle",
                can_edit_info,
                palette,
                Callback::new(move || vm.get().on_set_content_protection(chat, next_protect)),
            );

            if state.kind == EditableChatKind::BasicGroup && state.can_migrate {
                Text(
                    "Supergroup Migration",
                    Modifier::empty(),
                    text_style(12.5, FontWeight::SEMI_BOLD, palette.text_muted),
                );
                if confirming_migration {
                    Row(
                        Modifier::empty().fill_max_width(),
                        RowSpec::new()
                            .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                            .vertical_alignment(VerticalAlignment::CenterVertically),
                        move || {
                            PillButton(
                                "Confirm Upgrade".to_owned(),
                                palette.danger_red,
                                palette.text_on_accent,
                                Modifier::empty().test_tag("chat-settings-migrate-confirm"),
                                move || {
                                    confirm_migrate.set(None);
                                    vm.get().on_migrate_to_supergroup(chat);
                                },
                            );
                            PillButton(
                                "Cancel".to_owned(),
                                palette.surface,
                                palette.text_secondary,
                                Modifier::empty().test_tag("chat-settings-migrate-cancel"),
                                move || confirm_migrate.set(None),
                            );
                        },
                    );
                } else {
                    PillButtonEnabled(
                        "Upgrade to Supergroup".to_owned(),
                        palette.surface_elevated,
                        palette.accent_text,
                        can_edit_info,
                        Modifier::empty().test_tag("chat-settings-migrate-btn"),
                        move || confirm_migrate.set(Some(chat)),
                    );
                }
            }
        },
    );
}

#[composable]
fn UsernameStatusLine(status: &UsernameCheckState, palette: CrangramPalette) {
    match status {
        UsernameCheckState::Idle => {}
        UsernameCheckState::Checking(name) => {
            Text(
                format!("Checking @{name}…"),
                Modifier::empty().test_tag("chat-settings-username-status"),
                text_style(12.0, FontWeight::NORMAL, palette.text_muted),
            );
        }
        UsernameCheckState::Available(name) => {
            Text(
                format!("@{name} is available"),
                Modifier::empty().test_tag("chat-settings-username-status"),
                text_style(12.0, FontWeight::SEMI_BOLD, palette.secret_text),
            );
        }
        UsernameCheckState::Unavailable { reason, .. } => {
            Text(
                reason.clone(),
                Modifier::empty().test_tag("chat-settings-username-status"),
                text_style(12.0, FontWeight::MEDIUM, palette.danger_red),
            );
        }
    }
}

#[composable]
fn SettingToggleRow(
    label: &str,
    value: &str,
    tag: &'static str,
    enabled: bool,
    palette: CrangramPalette,
    on_click: Callback,
) {
    let label_owned = label.to_owned();
    let value_owned = value.to_owned();
    Row(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface_elevated)
            .rounded_corners(10.0)
            .padding_symmetric(12.0, 10.0),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpaceBetween)
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            Text(
                label_owned.clone(),
                Modifier::empty().weight(1.0),
                text_style(13.0, FontWeight::MEDIUM, palette.text_primary),
            );
            let click_cb = on_click.clone();
            let val_text = value_owned.clone();
            let pill_bg = if enabled {
                palette.accent_soft
            } else {
                palette.surface
            };
            let pill_fg = if enabled {
                palette.accent_text
            } else {
                palette.text_muted
            };
            Box(
                crate::glass::pill(
                    Modifier::empty()
                        .test_tag(tag)
                        .clickable(move |_: Point| {
                            if enabled {
                                click_cb.call();
                            }
                        })
                        .padding_symmetric(12.0, 5.0),
                    pill_bg,
                ),
                BoxSpec::new().content_alignment(Alignment::CENTER),
                move || {
                    Text(
                        val_text.clone(),
                        Modifier::empty(),
                        text_style(12.0, FontWeight::SEMI_BOLD, pill_fg),
                    );
                },
            );
        },
    );
}
