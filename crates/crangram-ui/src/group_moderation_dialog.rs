//! Liquid Glass group/channel moderation modal (`G05`):
//! granular default permissions, slow mode, administrators & custom titles, restricted & banned members.

use crangram_client::{
    AdminMemberEntry, AdminPermissions, ChatId, GroupModerationState, MemberRestrictions,
    ModerationParticipantKind, RestrictedMemberEntry, SLOW_MODE_PRESETS,
};
use cranpose::{
    liquid::LiquidTheme,
    prelude::{
        Alignment, Box, BoxSpec, Column, ColumnSpec, LinearArrangement, Modifier, Point, Row,
        RowSpec, ScrollState, Text, TextFieldState, TextWithOptions, VerticalAlignment, composable,
        key, mutableStateOf, remember, rememberKeyed, rememberMutableStateOf,
    },
    text::FontWeight,
    widgets::{FlowRow, FlowSpec},
};
use cranpose_coroflow::{CollectFlow, Handle, StateFlowCollect};

use crate::{
    icons::{IconButtonSpec, IconKind, VectorIcon, VectorIconButtonWithModifier},
    presentation::GroupModerationViewModel,
    quiet_tap::QuietTap as _,
    theme::{CrangramPalette, text_style},
    widgets::{
        Callback, InputFieldSpec, PillButton, PillButtonEnabled, StyledTextField,
        glass_modal_modifier, single_line_options,
    },
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum ModerationTab {
    Permissions,
    Admins,
    Restricted,
    Banned,
}

#[composable]
pub(crate) fn GroupModerationDialog(
    vm: Handle<GroupModerationViewModel>,
    palette: CrangramPalette,
) {
    let state = vm.get().state().collectAsStateWithLifecycle().get();
    let Some(chat) = state.chat else {
        return;
    };
    let on_close = Callback::new(move || vm.get().on_close());
    let active_tab = rememberMutableStateOf(|| ModerationTab::Permissions);
    let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);
    let confirm_demote = rememberKeyed(chat, |_| mutableStateOf(None::<i64>));
    let confirm_transfer = rememberKeyed(chat, |_| mutableStateOf(None::<i64>));
    let confirm_ban = rememberKeyed(chat, |_| mutableStateOf(None::<i64>));
    // A later promotion must start a new confirmation, even for the same target.
    CollectFlow(chat, vm.get().state(), move |current| {
        if let Some(id) = confirm_demote.get()
            && (!current.can_add_admins
                || !current.can_target_member(id)
                || !current.admins.iter().any(|entry| entry.user_id == id))
        {
            confirm_demote.set(None);
        }
        if let Some(id) = confirm_transfer.get()
            && (!current.is_creator
                || current.antispam_user_id == Some(id)
                || !current
                    .admins
                    .iter()
                    .any(|entry| entry.user_id == id && !entry.is_creator))
        {
            confirm_transfer.set(None);
        }
        if let Some(id) = confirm_ban.get()
            && (!current.can_ban_users
                || !current.can_target_member(id)
                || !current.restricted.iter().any(|entry| entry.user_id == id))
        {
            confirm_ban.set(None);
        }
    });

    crate::list_actions::ActionDialog(on_close.clone(), move |place| {
        let state = state.clone();
        let on_close = on_close.clone();
        LiquidTheme(palette.liquid_theme(), move || {
            let state = state.clone();
            let close_outer = on_close.clone();
            let tab = active_tab.get();

            Column(
                glass_modal_modifier(
                    place.padding(10.0).width_in(320.0, 500.0).fill_max_width(),
                    22.0,
                    palette,
                )
                .keep_taps()
                .height_in(300.0, 640.0)
                .padding(16.0)
                .test_tag("group-moderation-dialog"),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(12.0)),
                move || {
                    let close_hdr = close_outer.clone();
                    Row(
                        Modifier::empty().fill_max_width(),
                        RowSpec::new()
                            .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                            .vertical_alignment(VerticalAlignment::CenterVertically),
                        move || {
                            VectorIcon(IconKind::Shield, palette.accent_text, 18.0);
                            Text(
                                "Moderation & Permissions",
                                Modifier::empty().weight(1.0),
                                text_style(16.0, FontWeight::BOLD, palette.text_primary),
                            );
                            let close_btn = close_hdr.clone();
                            VectorIconButtonWithModifier(
                                IconKind::Close,
                                IconButtonSpec::round(
                                    palette.surface,
                                    palette.text_secondary,
                                    32.0,
                                ),
                                Modifier::empty().test_tag("group-moderation-close"),
                                move || close_btn.call(),
                            );
                        },
                    );

                    if let Some(err) = state.error.clone() {
                        Text(
                            err,
                            Modifier::empty().test_tag("group-moderation-error"),
                            text_style(12.0, FontWeight::MEDIUM, palette.danger_red),
                        );
                    }
                    if let Some(msg) = state.status_message.clone() {
                        Text(
                            msg,
                            Modifier::empty().test_tag("group-moderation-status"),
                            text_style(12.0, FontWeight::MEDIUM, palette.accent_text),
                        );
                    }

                    if !state.loaded {
                        Row(
                            Modifier::empty()
                                .fill_max_width()
                                .padding_vertical(20.0)
                                .test_tag("group-moderation-loading"),
                            RowSpec::new()
                                .horizontal_arrangement(LinearArrangement::SpacedBy(10.0))
                                .vertical_alignment(VerticalAlignment::CenterVertically),
                            move || {
                                if state.loading {
                                    VectorIcon(IconKind::Refresh, palette.accent_text, 16.0);
                                }
                                Text(
                                    if state.loading {
                                        "Loading moderation permissions…"
                                    } else {
                                        "Moderation settings unavailable."
                                    },
                                    Modifier::empty(),
                                    text_style(13.0, FontWeight::NORMAL, palette.text_secondary),
                                );
                            },
                        );
                        return;
                    }

                    let admin_cnt = state.admins.len();
                    let restricted_cnt = state.restricted.len();
                    let banned_cnt = state.banned.len();
                    let is_broadcast = state.is_broadcast;
                    FlowRow(
                        Modifier::empty().fill_max_width(),
                        FlowSpec::new()
                            .main_axis_spacing(6.0)
                            .cross_axis_spacing(6.0),
                        move || {
                            if !is_broadcast {
                                TabChip(
                                    "Permissions",
                                    tab == ModerationTab::Permissions,
                                    "mod-tab-permissions",
                                    palette,
                                    Callback::new(move || {
                                        active_tab.set(ModerationTab::Permissions);
                                    }),
                                );
                            }
                            TabChip(
                                &format!("Admins ({admin_cnt})"),
                                tab == ModerationTab::Admins
                                    || (is_broadcast && tab == ModerationTab::Permissions),
                                "mod-tab-admins",
                                palette,
                                Callback::new(move || active_tab.set(ModerationTab::Admins)),
                            );
                            if !is_broadcast {
                                TabChip(
                                    &format!("Restricted ({restricted_cnt})"),
                                    tab == ModerationTab::Restricted,
                                    "mod-tab-restricted",
                                    palette,
                                    Callback::new(move || {
                                        active_tab.set(ModerationTab::Restricted);
                                    }),
                                );
                            }
                            TabChip(
                                &format!("Banned ({banned_cnt})"),
                                tab == ModerationTab::Banned,
                                "mod-tab-banned",
                                palette,
                                Callback::new(move || active_tab.set(ModerationTab::Banned)),
                            );
                        },
                    );

                    let effective_tab = if is_broadcast && tab == ModerationTab::Permissions {
                        ModerationTab::Admins
                    } else {
                        tab
                    };
                    let body_state = state.clone();
                    Column(
                        Modifier::empty()
                            .fill_max_width()
                            .weight(1.0)
                            .vertical_scroll(scroll, false),
                        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
                        move || {
                            let s = body_state.clone();
                            match effective_tab {
                                ModerationTab::Permissions => {
                                    PermissionsAndSlowModeSection(chat, &s, vm, palette);
                                }
                                ModerationTab::Admins => {
                                    AdminsSection(
                                        chat,
                                        &s,
                                        confirm_demote,
                                        confirm_transfer,
                                        vm,
                                        palette,
                                    );
                                }
                                ModerationTab::Restricted => {
                                    RestrictedSection(chat, &s, confirm_ban, vm, palette);
                                }
                                ModerationTab::Banned => {
                                    BannedSection(chat, &s, vm, palette);
                                }
                            }
                        },
                    );
                },
            );
        });
    });
}

#[composable]
fn PermissionsAndSlowModeSection(
    chat: ChatId,
    state: &GroupModerationState,
    vm: Handle<GroupModerationViewModel>,
    palette: CrangramPalette,
) {
    let defaults = state.default_restrictions;
    let can_edit_defaults = state.can_ban_users && !state.busy;
    let slow_secs = state.slow_mode_seconds;

    if !state.can_ban_users {
        Text(
            "Read-only: you do not have permission to edit member permissions or slow mode.",
            Modifier::empty().test_tag("mod-readonly-notice"),
            text_style(12.0, FontWeight::MEDIUM, palette.text_muted),
        );
    }
    crate::group_moderation_extras::SelfCustomTagCard(chat, state, vm, palette);

    Text(
        "Default Member Permissions",
        Modifier::empty(),
        text_style(12.5, FontWeight::SEMI_BOLD, palette.text_muted),
    );

    type DefaultPermToggle = (
        &'static str,
        &'static str,
        bool,
        fn(MemberRestrictions) -> MemberRestrictions,
    );
    let toggles: [DefaultPermToggle; 8] = [
        (
            "Send Messages",
            "mod-default-send-messages",
            !defaults.send_messages,
            |mut r| {
                r.send_messages = !r.send_messages;
                r
            },
        ),
        (
            "Send Photos",
            "mod-default-send-photos",
            !defaults.send_photos,
            |mut r| {
                r.send_photos = !r.send_photos;
                r
            },
        ),
        (
            "Send Videos",
            "mod-default-send-videos",
            !defaults.send_videos,
            |mut r| {
                r.send_videos = !r.send_videos;
                r
            },
        ),
        (
            "Send Polls",
            "mod-default-send-polls",
            !defaults.send_polls,
            |mut r| {
                r.send_polls = !r.send_polls;
                r
            },
        ),
        (
            "Embed Links",
            "mod-default-embed-links",
            !defaults.embed_links,
            |mut r| {
                r.embed_links = !r.embed_links;
                r
            },
        ),
        (
            "Invite Users",
            "mod-default-invite-users",
            !defaults.invite_users,
            |mut r| {
                r.invite_users = !r.invite_users;
                r
            },
        ),
        (
            "Pin Messages",
            "mod-default-pin-messages",
            !defaults.pin_messages,
            |mut r| {
                r.pin_messages = !r.pin_messages;
                r
            },
        ),
        (
            "Change Info",
            "mod-default-change-info",
            !defaults.change_info,
            |mut r| {
                r.change_info = !r.change_info;
                r
            },
        ),
    ];

    FlowRow(
        Modifier::empty().fill_max_width(),
        FlowSpec::new()
            .main_axis_spacing(8.0)
            .cross_axis_spacing(6.0),
        move || {
            for (label, tag, allowed, toggle_fn) in toggles {
                TabChip(
                    label,
                    allowed,
                    tag,
                    palette,
                    Callback::new(move || {
                        if can_edit_defaults {
                            vm.get().on_update_defaults(chat, toggle_fn(defaults));
                        }
                    }),
                );
            }
        },
    );

    if matches!(chat, ChatId::Channel(_)) {
        Text(
            "Slow Mode",
            Modifier::empty(),
            text_style(12.5, FontWeight::SEMI_BOLD, palette.text_muted),
        );
        FlowRow(
            Modifier::empty().fill_max_width(),
            FlowSpec::new()
                .main_axis_spacing(8.0)
                .cross_axis_spacing(6.0),
            move || {
                for secs in SLOW_MODE_PRESETS {
                    let label = slow_mode_label(secs);
                    let tag = slow_mode_tag(secs);
                    TabChip(
                        label,
                        slow_secs == secs,
                        tag,
                        palette,
                        Callback::new(move || {
                            if can_edit_defaults {
                                vm.get().on_set_slow_mode(chat, secs);
                            }
                        }),
                    );
                }
            },
        );
    }
    crate::group_moderation_extras::AutomatedModeratorCard(chat, state, vm, palette);
}

#[composable]
fn AdminsSection(
    chat: ChatId,
    state: &GroupModerationState,
    confirm_demote: cranpose::prelude::MutableState<Option<i64>>,
    confirm_transfer: cranpose::prelude::MutableState<Option<i64>>,
    vm: Handle<GroupModerationViewModel>,
    palette: CrangramPalette,
) {
    let bot = state.antispam_user_id;
    if let Some(id) = bot {
        Column(
            Modifier::empty()
                .fill_max_width()
                .background(palette.surface_elevated)
                .rounded_corners(12.0)
                .padding(10.0)
                .test_tag(format!("mod-native-antispam-{id}")),
            ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
            move || {
                Text(
                    "Telegram Anti-Spam",
                    Modifier::empty(),
                    text_style(13.5, FontWeight::SEMI_BOLD, palette.text_primary),
                );
                Text(
                    "Telegram automatically removes suspected spam. You can review deletions in the admin log.",
                    Modifier::empty(),
                    text_style(12.0, FontWeight::NORMAL, palette.text_muted),
                );
            },
        );
    } else if state.admins.is_empty() {
        Text(
            "No administrators loaded.",
            Modifier::empty(),
            text_style(13.0, FontWeight::NORMAL, palette.text_muted),
        );
        return;
    }
    let can_transfer = state.is_creator && !state.busy;
    for entry in state
        .admins
        .iter()
        .filter(|admin| Some(admin.user_id) != bot)
        .cloned()
    {
        let can_edit_admins =
            state.can_add_admins && !state.busy && state.self_user_id != Some(entry.user_id);
        key(entry.user_id, move || {
            AdminRow(
                chat,
                entry.clone(),
                AdminRowCaps {
                    can_edit_admins,
                    can_transfer,
                },
                confirm_demote,
                confirm_transfer,
                vm,
                palette,
            );
        });
    }
    if state.has_more_admins {
        let loading_more = state.loading_more;
        PillButtonEnabled(
            if loading_more {
                "Loading more…"
            } else {
                "Load more admins"
            }
            .to_owned(),
            palette.surface,
            palette.accent_text,
            !loading_more,
            Modifier::empty()
                .fill_max_width()
                .test_tag("mod-load-more-admins"),
            move || {
                vm.get()
                    .on_load_more(chat, ModerationParticipantKind::Admins);
            },
        );
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct AdminRowCaps {
    can_edit_admins: bool,
    can_transfer: bool,
}

#[composable]
fn AdminRow(
    chat: ChatId,
    entry: AdminMemberEntry,
    caps: AdminRowCaps,
    confirm_demote: cranpose::prelude::MutableState<Option<i64>>,
    confirm_transfer: cranpose::prelude::MutableState<Option<i64>>,
    vm: Handle<GroupModerationViewModel>,
    palette: CrangramPalette,
) {
    let can_edit_admins = caps.can_edit_admins;
    let can_transfer = caps.can_transfer;
    let uid = entry.user_id;
    let initial_rank = entry.rank.clone();
    let rank_field = remember(|| TextFieldState::new(initial_rank)).with(|s| *s);
    let current_rank = rank_field.text();
    let confirming = confirm_demote.get() == Some(uid);
    let badge = if entry.is_creator {
        "Owner"
    } else if !entry.rank.is_empty() {
        entry.rank.as_str()
    } else {
        "Admin"
    }
    .to_owned();

    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface_elevated)
            .rounded_corners(12.0)
            .padding(10.0)
            .test_tag(format!("mod-admin-{uid}")),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            let name_hdr = entry.name.clone();
            let badge_hdr = badge.clone();
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpaceBetween)
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    TextWithOptions(
                        name_hdr.clone(),
                        Modifier::empty().weight(1.0),
                        text_style(13.5, FontWeight::SEMI_BOLD, palette.text_primary),
                        single_line_options(),
                    );
                    Text(
                        badge_hdr.clone(),
                        Modifier::empty(),
                        text_style(11.5, FontWeight::SEMI_BOLD, palette.accent_text),
                    );
                },
            );
            if can_edit_admins && entry.can_edit && !entry.is_creator {
                StyledTextField(
                    rank_field,
                    InputFieldSpec::single_line("Custom title (max 16 chars)"),
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag(format!("mod-admin-title-input-{uid}")),
                    palette,
                );
                let rank_save = current_rank.clone();
                let rights = entry.rights;
                FlowRow(
                    Modifier::empty().fill_max_width(),
                    FlowSpec::new()
                        .main_axis_spacing(8.0)
                        .cross_axis_spacing(8.0),
                    move || {
                        let r_val = rank_save.clone();
                        PillButtonEnabled(
                            "Save Title".to_owned(),
                            palette.accent,
                            palette.text_on_accent,
                            can_edit_admins,
                            Modifier::empty().test_tag(format!("mod-admin-save-title-{uid}")),
                            move || vm.get().on_edit_admin(chat, uid, rights, r_val.clone()),
                        );
                        if confirming {
                            PillButton(
                                "Confirm Demote".to_owned(),
                                palette.danger_red,
                                palette.text_on_accent,
                                Modifier::empty()
                                    .test_tag(format!("mod-admin-demote-confirm-{uid}")),
                                move || {
                                    confirm_demote.set(None);
                                    vm.get().on_edit_admin(
                                        chat,
                                        uid,
                                        AdminPermissions::default(),
                                        String::new(),
                                    );
                                },
                            );
                        } else {
                            PillButtonEnabled(
                                "Demote".to_owned(),
                                palette.surface,
                                palette.danger_red,
                                can_edit_admins,
                                Modifier::empty().test_tag(format!("mod-admin-demote-{uid}")),
                                move || confirm_demote.set(Some(uid)),
                            );
                        }
                    },
                );
            }
            crate::group_moderation_extras::OwnershipTransferControl(
                chat,
                &entry,
                if can_transfer {
                    crate::group_moderation_extras::OwnershipTransferPermission::Allowed
                } else {
                    crate::group_moderation_extras::OwnershipTransferPermission::Forbidden
                },
                confirm_transfer,
                vm,
                palette,
            );
        },
    );
}

#[composable]
fn RestrictedSection(
    chat: ChatId,
    state: &GroupModerationState,
    confirm_ban: cranpose::prelude::MutableState<Option<i64>>,
    vm: Handle<GroupModerationViewModel>,
    palette: CrangramPalette,
) {
    if state.restricted.is_empty() {
        Text(
            "No restricted members.",
            Modifier::empty(),
            text_style(13.0, FontWeight::NORMAL, palette.text_muted),
        );
        return;
    }
    for entry in state.restricted.iter().cloned() {
        let editable = !state.busy && state.can_target_member(entry.user_id);
        let can_ban = state.can_ban_users && editable;
        let can_rank = state.can_manage_ranks && editable;
        key(entry.user_id, move || {
            RestrictedRow(
                chat,
                entry.clone(),
                RowActions { can_ban, can_rank },
                confirm_ban,
                vm,
                palette,
            );
        });
    }
    if state.has_more_restricted {
        let loading_more = state.loading_more;
        PillButtonEnabled(
            if loading_more {
                "Loading more…"
            } else {
                "Load more restricted"
            }
            .to_owned(),
            palette.surface,
            palette.accent_text,
            !loading_more,
            Modifier::empty()
                .fill_max_width()
                .test_tag("mod-load-more-restricted"),
            move || {
                vm.get()
                    .on_load_more(chat, ModerationParticipantKind::Restricted);
            },
        );
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct RowActions {
    can_ban: bool,
    can_rank: bool,
}

#[composable]
fn RestrictedRow(
    chat: ChatId,
    entry: RestrictedMemberEntry,
    actions: RowActions,
    confirm_ban: cranpose::prelude::MutableState<Option<i64>>,
    vm: Handle<GroupModerationViewModel>,
    palette: CrangramPalette,
) {
    let uid = entry.user_id;
    let initial_rank = entry.rank.clone();
    let tag_field = remember(|| TextFieldState::new(initial_rank)).with(|s| *s);
    let tag_now = tag_field.text();
    let confirming = confirm_ban.get() == Some(uid);

    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface_elevated)
            .rounded_corners(12.0)
            .padding(10.0)
            .test_tag(format!("mod-restricted-{uid}")),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            TextWithOptions(
                entry.name.clone(),
                Modifier::empty(),
                text_style(13.5, FontWeight::SEMI_BOLD, palette.text_primary),
                single_line_options(),
            );
            if actions.can_rank {
                StyledTextField(
                    tag_field,
                    InputFieldSpec::single_line("Member tag (max 16 chars)"),
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag(format!("mod-member-tag-input-{uid}")),
                    palette,
                );
            }
            let tag_save = tag_now.clone();
            FlowRow(
                Modifier::empty().fill_max_width(),
                FlowSpec::new()
                    .main_axis_spacing(8.0)
                    .cross_axis_spacing(8.0),
                move || {
                    let t = tag_save.clone();
                    PillButtonEnabled(
                        "Save Tag".to_owned(),
                        palette.accent_soft,
                        palette.accent_text,
                        actions.can_rank,
                        Modifier::empty().test_tag(format!("mod-member-save-tag-{uid}")),
                        move || vm.get().on_edit_rank(chat, uid, t.clone()),
                    );
                    PillButtonEnabled(
                        "Unrestrict".to_owned(),
                        palette.surface,
                        palette.accent_text,
                        actions.can_ban,
                        Modifier::empty().test_tag(format!("mod-member-unrestrict-{uid}")),
                        move || {
                            vm.get()
                                .on_edit_restriction(chat, uid, MemberRestrictions::default());
                        },
                    );
                    if confirming {
                        PillButton(
                            "Confirm Ban".to_owned(),
                            palette.danger_red,
                            palette.text_on_accent,
                            Modifier::empty().test_tag(format!("mod-member-ban-confirm-{uid}")),
                            move || {
                                confirm_ban.set(None);
                                vm.get().on_edit_restriction(
                                    chat,
                                    uid,
                                    MemberRestrictions {
                                        view_messages: true,
                                        ..MemberRestrictions::default()
                                    },
                                );
                            },
                        );
                    } else {
                        PillButtonEnabled(
                            "Ban".to_owned(),
                            palette.surface,
                            palette.danger_red,
                            actions.can_ban,
                            Modifier::empty().test_tag(format!("mod-member-ban-{uid}")),
                            move || confirm_ban.set(Some(uid)),
                        );
                    }
                },
            );
        },
    );
}

#[composable]
fn BannedSection(
    chat: ChatId,
    state: &GroupModerationState,
    vm: Handle<GroupModerationViewModel>,
    palette: CrangramPalette,
) {
    if state.banned.is_empty() {
        Text(
            "No banned members.",
            Modifier::empty(),
            text_style(13.0, FontWeight::NORMAL, palette.text_muted),
        );
        return;
    }
    for entry in state.banned.iter().cloned() {
        let uid = entry.user_id;
        let can_unban = state.can_ban_users && !state.busy && state.can_target_member(uid);
        let name = entry.name;
        key(uid, move || {
            let n = name.clone();
            Row(
                Modifier::empty()
                    .fill_max_width()
                    .background(palette.surface_elevated)
                    .rounded_corners(12.0)
                    .padding(10.0)
                    .test_tag(format!("mod-banned-{uid}")),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpaceBetween)
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    TextWithOptions(
                        n.clone(),
                        Modifier::empty().weight(1.0),
                        text_style(13.5, FontWeight::SEMI_BOLD, palette.text_primary),
                        single_line_options(),
                    );
                    PillButtonEnabled(
                        "Unban".to_owned(),
                        palette.surface,
                        palette.accent_text,
                        can_unban,
                        Modifier::empty().test_tag(format!("mod-member-unban-{uid}")),
                        move || {
                            vm.get()
                                .on_edit_restriction(chat, uid, MemberRestrictions::default());
                        },
                    );
                },
            );
        });
    }
    if state.has_more_banned {
        let loading_more = state.loading_more;
        PillButtonEnabled(
            if loading_more {
                "Loading more…"
            } else {
                "Load more banned"
            }
            .to_owned(),
            palette.surface,
            palette.accent_text,
            !loading_more,
            Modifier::empty()
                .fill_max_width()
                .test_tag("mod-load-more-banned"),
            move || {
                vm.get()
                    .on_load_more(chat, ModerationParticipantKind::Banned);
            },
        );
    }
}

#[composable]
fn TabChip(
    label: &str,
    selected: bool,
    tag: &'static str,
    palette: CrangramPalette,
    on_click: Callback,
) {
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
        crate::glass::pill(Modifier::empty().test_tag(tag), bg)
            .clickable(move |_: Point| on_click.call())
            .padding_symmetric(10.0, 5.0),
        BoxSpec::new().content_alignment(Alignment::CENTER),
        move || {
            Text(
                text.clone(),
                Modifier::empty(),
                text_style(12.0, FontWeight::SEMI_BOLD, fg),
            );
        },
    );
}

const fn slow_mode_label(seconds: i32) -> &'static str {
    match seconds {
        0 => "Off",
        10 => "10s",
        30 => "30s",
        60 => "1m",
        300 => "5m",
        900 => "15m",
        _ => "1h",
    }
}

const fn slow_mode_tag(seconds: i32) -> &'static str {
    match seconds {
        0 => "mod-slowmode-0",
        10 => "mod-slowmode-10",
        30 => "mod-slowmode-30",
        60 => "mod-slowmode-60",
        300 => "mod-slowmode-300",
        900 => "mod-slowmode-900",
        _ => "mod-slowmode-3600",
    }
}
