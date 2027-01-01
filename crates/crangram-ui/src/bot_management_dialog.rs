// Liquid Glass Delegated Bot Management dialog covering ownership, profile editing,
// token reveal/revocation, guest-chat capability, bot-to-bot communication permissions,
// and automated group guard-bot toggles (L1128, L1129, L1130).

use std::sync::Arc;

use crangram_client::{
    BotManagementState, BotSettingToggle, BotTokenAction, CreateDelegatedBotRequest,
    ManagedBotItem, UpdateBotPermissionsRequest, UpdateBotProfileRequest,
};
use cranpose::{
    liquid::LiquidTheme,
    prelude::{
        Alignment, Box, BoxSpec, Column, ColumnSpec, LinearArrangement, Modifier, Row, RowSpec,
        ScrollState, Text, TextFieldState, VerticalAlignment, composable, key, remember,
        rememberMutableStateOf,
    },
    text::FontWeight,
    widgets::{FlowRow, FlowSpec},
};
use cranpose_coroflow::{Handle, StateFlowCollect, ViewModelStoreOwner, viewModel};

use crate::{
    data::AppServices,
    icons::{IconButtonSpec, IconKind, VectorIcon, VectorIconButtonWithModifier},
    presentation::BotManagementViewModel,
    quiet_tap::QuietTap as _,
    theme::{CrangramPalette, text_style},
    widgets::{
        Callback, CrangramVerticalScrollbar, GlassHairline, InputFieldSpec, PillButton,
        PillButtonEnabled, StyledTextField, glass_modal_modifier,
    },
};

#[composable]
pub(crate) fn BotManagementSlot(services: Handle<AppServices>, palette: CrangramPalette) {
    let state = services
        .get()
        .telegram
        .bot_management()
        .collectAsStateWithLifecycle()
        .get();
    if !state.open {
        return;
    }
    ViewModelStoreOwner(move || {
        let vm = viewModel("bot-management-root", move |scope| {
            BotManagementViewModel::new(scope, services.get().telegram.clone())
        });
        let st = vm.get().state().collectAsStateWithLifecycle().get();
        BotManagementDialog(st, vm, palette);
    });
}

#[composable]
fn BotManagementDialog(
    state: Arc<BotManagementState>,
    vm: Handle<BotManagementViewModel>,
    palette: CrangramPalette,
) {
    let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);
    let create_name = remember(|| TextFieldState::new("")).with(|s| *s);
    let create_username = remember(|| TextFieldState::new("")).with(|s| *s);
    let editing_bot_id = rememberMutableStateOf(|| Option::<i64>::None);
    let on_close = Callback::new(move || vm.get().on_close());

    crate::list_actions::ActionDialog(on_close.clone(), move |place| {
        let state = Arc::clone(&state);
        let on_close = on_close.clone();
        LiquidTheme(palette.liquid_theme(), move || {
            let state = Arc::clone(&state);
            let close_hdr = on_close.clone();

            Box(
                glass_modal_modifier(
                    place
                        .padding(10.0)
                        .width_in(320.0, 540.0)
                        .height_in(260.0, 680.0)
                        .fill_max_width(),
                    22.0,
                    palette,
                )
                .clip_to_bounds()
                .keep_taps()
                .test_tag("bot-management-dialog"),
                BoxSpec::new(),
                move || {
                    let state = Arc::clone(&state);
                    let close_col = close_hdr.clone();
                    Column(
                        Modifier::empty()
                            .fill_max_width()
                            .vertical_scroll(scroll, false)
                            .padding(16.0),
                        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
                        move || {
                            let close_btn = close_col.clone();
                            Row(
                                Modifier::empty().fill_max_width(),
                                RowSpec::new()
                                    .horizontal_arrangement(LinearArrangement::SpaceBetween)
                                    .vertical_alignment(VerticalAlignment::CenterVertically),
                                move || {
                                    Row(
                                        Modifier::empty(),
                                        RowSpec::new()
                                            .horizontal_arrangement(LinearArrangement::SpacedBy(
                                                8.0,
                                            ))
                                            .vertical_alignment(
                                                VerticalAlignment::CenterVertically,
                                            ),
                                        move || {
                                            VectorIcon(IconKind::Shield, palette.accent_text, 18.0);
                                            Text(
                                                "Delegated Bots & Permissions",
                                                Modifier::empty().test_tag("bot-management-title"),
                                                text_style(
                                                    16.0,
                                                    FontWeight::BOLD,
                                                    palette.text_primary,
                                                ),
                                            );
                                        },
                                    );
                                    let close_row = close_btn.clone();
                                    Row(
                                        Modifier::empty(),
                                        RowSpec::new().horizontal_arrangement(
                                            LinearArrangement::SpacedBy(6.0),
                                        ),
                                        move || {
                                            PillButton(
                                                "Refresh".to_owned(),
                                                palette.surface,
                                                palette.accent_text,
                                                Modifier::empty()
                                                    .test_tag("bot-management-refresh"),
                                                move || vm.get().on_refresh(),
                                            );
                                            let c = close_row.clone();
                                            VectorIconButtonWithModifier(
                                                IconKind::Close,
                                                IconButtonSpec::round(
                                                    palette.surface,
                                                    palette.text_secondary,
                                                    32.0,
                                                ),
                                                Modifier::empty().test_tag("bot-management-close"),
                                                move || c.call(),
                                            );
                                        },
                                    );
                                },
                            );

                            if let Some(err) = state.error.clone() {
                                Text(
                                    err,
                                    Modifier::empty().test_tag("bot-management-error"),
                                    text_style(12.0, FontWeight::MEDIUM, palette.danger_red),
                                );
                            }
                            if let Some(msg) = state.status_message.clone() {
                                Text(
                                    msg,
                                    Modifier::empty().test_tag("bot-management-status"),
                                    text_style(12.0, FontWeight::MEDIUM, palette.accent_text),
                                );
                            }

                            // Create Delegated Bot section (L1130)
                            let name_val = create_name.text();
                            let uname_val = create_username.text();
                            let busy = state.busy;
                            Column(
                                Modifier::empty()
                                    .fill_max_width()
                                    .background(palette.surface)
                                    .rounded_corners(12.0)
                                    .padding(10.0)
                                    .test_tag("bot-create-card"),
                                ColumnSpec::new()
                                    .vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
                                move || {
                                    Text(
                                        "Create Delegated Bot",
                                        Modifier::empty(),
                                        text_style(
                                            13.0,
                                            FontWeight::SEMI_BOLD,
                                            palette.text_primary,
                                        ),
                                    );
                                    StyledTextField(
                                        create_name,
                                        InputFieldSpec::single_line("Bot display name"),
                                        Modifier::empty()
                                            .fill_max_width()
                                            .test_tag("bot-create-name-input"),
                                        palette,
                                    );
                                    StyledTextField(
                                        create_username,
                                        InputFieldSpec::single_line("Username ending in 'bot'"),
                                        Modifier::empty()
                                            .fill_max_width()
                                            .test_tag("bot-create-username-input"),
                                        palette,
                                    );
                                    let n = name_val.clone();
                                    let u = uname_val.clone();
                                    PillButtonEnabled(
                                        "Create Delegated Bot".to_owned(),
                                        palette.accent,
                                        palette.text_on_accent,
                                        !busy,
                                        Modifier::empty()
                                            .fill_max_width()
                                            .test_tag("bot-create-submit"),
                                        move || {
                                            vm.get().on_create(CreateDelegatedBotRequest {
                                                name: n.clone(),
                                                username: u.clone(),
                                                manager_user_id: None,
                                            });
                                        },
                                    );
                                },
                            );

                            GlassHairline(palette, 2.0, 2.0);

                            if state.loading {
                                Text(
                                    "Loading your managed bots…",
                                    Modifier::empty().test_tag("bot-management-loading"),
                                    text_style(12.5, FontWeight::NORMAL, palette.text_secondary),
                                );
                            } else if state.bots.is_empty() {
                                Text(
                                    "No owned or delegated bots yet. Create one above to manage permissions and tokens.",
                                    Modifier::empty().test_tag("bot-management-empty"),
                                    text_style(12.5, FontWeight::NORMAL, palette.text_secondary),
                                );
                            } else {
                                for bot in &state.bots {
                                    let bot_clone = bot.clone();
                                    let bid = bot.bot_id;
                                    key(bid, move || {
                                        ManagedBotCard(
                                            bot_clone.clone(),
                                            busy,
                                            editing_bot_id,
                                            vm,
                                            palette,
                                        );
                                    });
                                }
                            }
                        },
                    );
                    CrangramVerticalScrollbar(
                        scroll,
                        palette,
                        Modifier::empty().align(Alignment::CENTER_END),
                    );
                },
            );
        });
    });
}

#[composable]
fn ManagedBotCard(
    bot: ManagedBotItem,
    busy: bool,
    editing_bot_id: cranpose::MutableState<Option<i64>>,
    vm: Handle<BotManagementViewModel>,
    palette: CrangramPalette,
) {
    let bot_id = bot.bot_id;
    let is_editing = editing_bot_id.get() == Some(bot_id);
    let init_name = bot.name.clone();
    let init_about = bot.about.clone();
    let init_desc = bot.description.clone();
    let edit_name = remember(move || TextFieldState::new(init_name)).with(|s| *s);
    let edit_about = remember(move || TextFieldState::new(init_about)).with(|s| *s);
    let edit_desc = remember(move || TextFieldState::new(init_desc)).with(|s| *s);

    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface)
            .rounded_corners(12.0)
            .padding(10.0)
            .test_tag(format!("managed-bot-card-{bot_id}")),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            let handle = bot
                .username
                .as_deref()
                .map_or_else(String::new, |u| format!("@{u}"));
            Text(
                format!("{} {handle} · {}", bot.name, bot.ownership_label),
                Modifier::empty().test_tag(format!("managed-bot-header-{bot_id}")),
                text_style(13.0, FontWeight::BOLD, palette.text_primary),
            );
            Text(
                "Bot-to-bot exchanges remain visible in shared chats/topics where both bots are members.",
                Modifier::empty().test_tag(format!("managed-bot-b2b-notice-{bot_id}")),
                text_style(11.0, FontWeight::NORMAL, palette.text_secondary),
            );

            let guest_on = bot.guest_chat_enabled;
            let b2b_on = bot.bot_to_bot_enabled;
            let manage_on = bot.can_manage_bots;
            let guard_on = bot.guard_enabled;
            FlowRow(
                Modifier::empty().fill_max_width(),
                FlowSpec::new()
                    .main_axis_spacing(6.0)
                    .cross_axis_spacing(6.0),
                move || {
                    PillButtonEnabled(
                        if guest_on {
                            "Guest Mentions: ON"
                        } else {
                            "Guest Mentions: OFF"
                        }
                        .to_owned(),
                        if guest_on {
                            palette.accent_soft
                        } else {
                            palette.surface_elevated
                        },
                        palette.accent_text,
                        !busy,
                        Modifier::empty().test_tag(format!("bot-toggle-guestchat-{bot_id}")),
                        move || {
                            vm.get().on_update_permissions(UpdateBotPermissionsRequest {
                                bot_id,
                                guest_chat: Some(if guest_on {
                                    BotSettingToggle::Deny
                                } else {
                                    BotSettingToggle::Allow
                                }),
                                bot_to_bot: None,
                                can_manage_bots: None,
                                guard: None,
                            });
                        },
                    );
                    PillButtonEnabled(
                        if b2b_on {
                            "Bot-to-Bot: ON"
                        } else {
                            "Bot-to-Bot: OFF"
                        }
                        .to_owned(),
                        if b2b_on {
                            palette.accent_soft
                        } else {
                            palette.surface_elevated
                        },
                        palette.accent_text,
                        !busy,
                        Modifier::empty().test_tag(format!("bot-toggle-b2b-{bot_id}")),
                        move || {
                            vm.get().on_update_permissions(UpdateBotPermissionsRequest {
                                bot_id,
                                guest_chat: None,
                                bot_to_bot: Some(if b2b_on {
                                    BotSettingToggle::Deny
                                } else {
                                    BotSettingToggle::Allow
                                }),
                                can_manage_bots: None,
                                guard: None,
                            });
                        },
                    );
                    PillButtonEnabled(
                        if manage_on {
                            "Delegate Sub-bots: ON"
                        } else {
                            "Delegate Sub-bots: OFF"
                        }
                        .to_owned(),
                        if manage_on {
                            palette.accent_soft
                        } else {
                            palette.surface_elevated
                        },
                        palette.accent_text,
                        !busy,
                        Modifier::empty().test_tag(format!("bot-toggle-manage-{bot_id}")),
                        move || {
                            vm.get().on_update_permissions(UpdateBotPermissionsRequest {
                                bot_id,
                                guest_chat: None,
                                bot_to_bot: None,
                                can_manage_bots: Some(if manage_on {
                                    BotSettingToggle::Deny
                                } else {
                                    BotSettingToggle::Allow
                                }),
                                guard: None,
                            });
                        },
                    );
                    PillButtonEnabled(
                        if guard_on {
                            "Group Guard: ON"
                        } else {
                            "Group Guard: OFF"
                        }
                        .to_owned(),
                        if guard_on {
                            palette.accent_soft
                        } else {
                            palette.surface_elevated
                        },
                        palette.accent_text,
                        !busy,
                        Modifier::empty().test_tag(format!("bot-toggle-guard-{bot_id}")),
                        move || {
                            vm.get().on_update_permissions(UpdateBotPermissionsRequest {
                                bot_id,
                                guest_chat: None,
                                bot_to_bot: None,
                                can_manage_bots: None,
                                guard: Some(if guard_on {
                                    BotSettingToggle::Deny
                                } else {
                                    BotSettingToggle::Allow
                                }),
                            });
                        },
                    );
                },
            );

            // Masked API Token & Revocation controls (L1130)
            Text(
                format!("API Token: {}", bot.display_token()),
                Modifier::empty().test_tag(format!("bot-token-display-{bot_id}")),
                text_style(11.5, FontWeight::MEDIUM, palette.text_secondary),
            );
            let revealed = bot.token_revealed;
            FlowRow(
                Modifier::empty().fill_max_width(),
                FlowSpec::new()
                    .main_axis_spacing(6.0)
                    .cross_axis_spacing(6.0),
                move || {
                    PillButtonEnabled(
                        if revealed {
                            "Hide Token"
                        } else {
                            "Reveal Token"
                        }
                        .to_owned(),
                        palette.surface_elevated,
                        palette.text_primary,
                        !busy,
                        Modifier::empty().test_tag(format!("bot-token-reveal-{bot_id}")),
                        move || {
                            if revealed {
                                vm.get().on_hide_token(bot_id);
                            } else {
                                vm.get().on_manage_token(bot_id, BotTokenAction::Reveal);
                            }
                        },
                    );
                    PillButtonEnabled(
                        "Revoke & Rotate Token".to_owned(),
                        palette.surface_elevated,
                        palette.danger_red,
                        !busy,
                        Modifier::empty().test_tag(format!("bot-token-revoke-{bot_id}")),
                        move || {
                            vm.get()
                                .on_manage_token(bot_id, BotTokenAction::RevokeAndRotate);
                        },
                    );
                    PillButton(
                        if is_editing {
                            "Close Edit"
                        } else {
                            "Edit Profile"
                        }
                        .to_owned(),
                        palette.surface_elevated,
                        palette.accent_text,
                        Modifier::empty().test_tag(format!("bot-edit-toggle-{bot_id}")),
                        move || {
                            editing_bot_id.set(if is_editing { None } else { Some(bot_id) });
                        },
                    );
                },
            );

            if is_editing {
                let n = edit_name.text();
                let a = edit_about.text();
                let d = edit_desc.text();
                Column(
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag(format!("bot-edit-form-{bot_id}")),
                    ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
                    move || {
                        StyledTextField(
                            edit_name,
                            InputFieldSpec::single_line("Bot name"),
                            Modifier::empty()
                                .fill_max_width()
                                .test_tag(format!("bot-edit-name-{bot_id}")),
                            palette,
                        );
                        StyledTextField(
                            edit_about,
                            InputFieldSpec::single_line("About text"),
                            Modifier::empty()
                                .fill_max_width()
                                .test_tag(format!("bot-edit-about-{bot_id}")),
                            palette,
                        );
                        StyledTextField(
                            edit_desc,
                            InputFieldSpec::single_line("Bot description"),
                            Modifier::empty()
                                .fill_max_width()
                                .test_tag(format!("bot-edit-desc-{bot_id}")),
                            palette,
                        );
                        let n_s = n.clone();
                        let a_s = a.clone();
                        let d_s = d.clone();
                        PillButtonEnabled(
                            "Save Bot Info".to_owned(),
                            palette.accent,
                            palette.text_on_accent,
                            !busy,
                            Modifier::empty()
                                .fill_max_width()
                                .test_tag(format!("bot-edit-save-{bot_id}")),
                            move || {
                                vm.get().on_update_profile(UpdateBotProfileRequest {
                                    bot_id,
                                    name: n_s.clone(),
                                    about: a_s.clone(),
                                    description: d_s.clone(),
                                });
                            },
                        );
                    },
                );
            }
        },
    );
}
