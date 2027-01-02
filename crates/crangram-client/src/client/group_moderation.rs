//! Client orchestration for group/channel administration, granular default permissions,
//! member restrictions/bans, slow mode, member tags, and custom titles (`G05`).

use std::collections::HashMap;

use crangram_mtproto::RpcErrorInfo;
use crangram_tl::{
    TlDeserialize,
    api::{enums, functions, types},
};

use super::{PendingRpc, TelegramClient, format_rpc_error, sync, tracked_rpc};
use crate::{
    AdminMemberEntry, AdminPermissions, ChatId, DirtySlices, GroupModerationState,
    MemberRestrictions, ModerationParticipantKind, OwnershipTransferDeparture,
    RestrictedMemberEntry, validate_custom_title, validate_slow_mode_seconds,
};

const PARTICIPANTS_PAGE_LIMIT: i32 = 50;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ParticipantPageMode {
    Replace,
    Append,
}

#[derive(Clone, Debug)]
pub(crate) struct EditAdminPending {
    pub(crate) chat: ChatId,
    pub(crate) user_id: i64,
    pub(crate) rights: AdminPermissions,
    pub(crate) rank: String,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct EditBannedPending {
    pub(crate) chat: ChatId,
    pub(crate) user_id: i64,
    pub(crate) restrictions: MemberRestrictions,
}

#[derive(Clone, Debug)]
pub(crate) struct TransferOwnershipPending {
    pub(crate) chat: ChatId,
    pub(crate) user_id: i64,
    pub(crate) password: Option<String>,
    pub(crate) departure: OwnershipTransferDeparture,
}

/// Apply the latest chat rights to the open panel without resetting its lists or active requests.
pub(super) fn refresh_rights(c: &mut TelegramClient, chat: ChatId) {
    let state = &mut c.group_moderation;
    if state.chat != Some(chat) {
        return;
    }
    let (ChatId::Group(id) | ChatId::Channel(id)) = chat else {
        return;
    };
    let Some(record) = c
        .chats
        .get(&id)
        .filter(|r| r.is_channel == matches!(chat, ChatId::Channel(_)))
    else {
        return;
    };
    state.is_broadcast = record.is_broadcast;
    state.can_ban_users = record.can_ban_users;
    state.can_add_admins = record.can_add_admins;
    state.can_manage_ranks = record.can_manage_ranks;
    state.is_creator = record.is_creator;
    state.default_restrictions = record.default_banned_rights.unwrap_or_default();
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

pub(crate) fn handle_open_moderation(c: &mut TelegramClient, chat: ChatId) {
    if matches!(chat, ChatId::User(_) | ChatId::Secret(_)) {
        return;
    }
    c.moderation_antispam_generation = c.moderation_antispam_generation.wrapping_add(1);
    c.moderation_user_cache.clear();
    c.group_moderation = GroupModerationState {
        chat: Some(chat),
        loading: true,
        busy: has_pending_mutations(&c.pending_rpcs, chat),
        self_user_id: c.session.user_id,
        ..GroupModerationState::default()
    };
    refresh_rights(c, chat);
    let is_broadcast = c.group_moderation.is_broadcast;

    if !c.link.is_ready() {
        c.group_moderation.loading = false;
        c.group_moderation.error = Some("Reconnect to load moderation settings".into());
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
        return;
    }

    let mut first_error: Option<String> = None;
    match chat {
        ChatId::Group(cid) => {
            if let Err(err) = tracked_rpc(
                &mut c.link,
                &mut c.pending_rpcs,
                &functions::messages::GetFullChat { chat_id: cid },
                PendingRpc::GetModerationFull { chat },
            ) {
                first_error.get_or_insert(err);
            }
        }
        ChatId::Channel(cid) => match c.input_channel_for(cid) {
            Some(channel) => {
                if let Err(err) = tracked_rpc(
                    &mut c.link,
                    &mut c.pending_rpcs,
                    &functions::channels::GetFullChannel {
                        channel: channel.clone(),
                    },
                    PendingRpc::GetModerationFull { chat },
                ) {
                    first_error.get_or_insert(err);
                }
                let kinds: &[ModerationParticipantKind] = if is_broadcast {
                    &[
                        ModerationParticipantKind::Admins,
                        ModerationParticipantKind::Banned,
                    ]
                } else {
                    &[
                        ModerationParticipantKind::Admins,
                        ModerationParticipantKind::Restricted,
                        ModerationParticipantKind::Banned,
                    ]
                };
                for &kind in kinds {
                    let req = functions::channels::GetParticipants {
                        channel: channel.clone(),
                        filter: participant_filter(kind),
                        offset: 0,
                        limit: PARTICIPANTS_PAGE_LIMIT,
                        hash: 0,
                    };
                    if let Err(err) = tracked_rpc(
                        &mut c.link,
                        &mut c.pending_rpcs,
                        &req,
                        PendingRpc::GetModerationParticipants {
                            chat,
                            kind,
                            mode: ParticipantPageMode::Replace,
                        },
                    ) {
                        first_error.get_or_insert(err);
                    }
                }
            }
            None => {
                first_error = Some(crate::updates::CHANNEL_UNAVAILABLE.into());
            }
        },
        _ => return,
    }

    c.group_moderation.loading = has_pending_loads(&c.pending_rpcs, chat);
    c.group_moderation.error = first_error;
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

pub(crate) fn handle_close_moderation(c: &mut TelegramClient) {
    if c.group_moderation.chat.is_some() {
        c.group_moderation = GroupModerationState::default();
        c.moderation_user_cache.clear();
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
    }
}

pub(crate) fn handle_load_more_participants(
    c: &mut TelegramClient,
    chat: ChatId,
    kind: ModerationParticipantKind,
) {
    if !require_loaded_target(c, chat) {
        return;
    }
    let ChatId::Channel(cid) = chat else {
        return;
    };
    if !c.link.is_ready() {
        set_error(c, "Reconnect to load more members");
        return;
    }
    if has_pending_loads(&c.pending_rpcs, chat) {
        return;
    }
    let (has_more, offset) = match kind {
        ModerationParticipantKind::Admins => (
            c.group_moderation.has_more_admins,
            c.group_moderation.admins.len(),
        ),
        ModerationParticipantKind::Restricted => (
            c.group_moderation.has_more_restricted,
            c.group_moderation.restricted.len(),
        ),
        ModerationParticipantKind::Banned => (
            c.group_moderation.has_more_banned,
            c.group_moderation.banned.len(),
        ),
    };
    if !has_more {
        return;
    }
    let Some(channel) = c.input_channel_for(cid) else {
        set_error(c, crate::updates::CHANNEL_UNAVAILABLE);
        return;
    };
    let req = functions::channels::GetParticipants {
        channel,
        filter: participant_filter(kind),
        offset: i32::try_from(offset).unwrap_or(i32::MAX),
        limit: PARTICIPANTS_PAGE_LIMIT,
        hash: 0,
    };
    c.group_moderation.loading_more = true;
    c.group_moderation.error = None;
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::GetModerationParticipants {
            chat,
            kind,
            mode: ParticipantPageMode::Append,
        },
    ) {
        c.group_moderation.loading_more = false;
        c.group_moderation.error = Some(reason);
    }
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

pub(crate) fn on_moderation_full_result(c: &mut TelegramClient, chat: ChatId, body: &[u8]) {
    if c.group_moderation.chat != Some(chat) {
        return;
    }
    let Ok(resp) = types::messages::ChatFull::from_bytes(body) else {
        c.group_moderation.loading = has_pending_loads(&c.pending_rpcs, chat);
        c.group_moderation.error =
            Some("Unexpected moderation metadata reply from Telegram".into());
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
        return;
    };
    cache_users(c, &resp.users);
    sync::ingest_users_chats(c, &resp.users, &resp.chats);

    match resp.full_chat {
        enums::ChatFull::ChannelFull(full) => {
            super::slow_mode::observe(c, chat, &full);
            super::antispam::observe(c, chat, full.antispam.into());
            c.group_moderation.slow_mode_seconds = full.slowmode_seconds.unwrap_or(0).max(0);
            c.group_moderation.guard_bot_id = full.guard_bot_id;
            c.group_moderation.guard_bot_name = full
                .guard_bot_id
                .map(|id| super::bot_management::resolve_bot_label(c, id));
            c.group_moderation.guard_policy = if full.guard_bot_id.is_some() {
                crate::GuardJoinPolicy::RequireApproval
            } else {
                crate::GuardJoinPolicy::Disabled
            };
        }
        enums::ChatFull::ChatFull(full) => {
            c.group_moderation.slow_mode_seconds = 0;
            if let enums::ChatParticipants::ChatParticipants(p) = full.participants {
                c.group_moderation.admins = p
                    .participants
                    .iter()
                    .filter_map(|part| match part {
                        enums::ChatParticipant::Creator(cr) => {
                            let (name, username) = user_display(c, cr.user_id);
                            Some(AdminMemberEntry {
                                user_id: cr.user_id,
                                name,
                                username,
                                is_creator: true,
                                can_edit: false,
                                rank: String::new(),
                                rights: AdminPermissions::default(),
                            })
                        }
                        enums::ChatParticipant::Admin(ad) => {
                            let (name, username) = user_display(c, ad.user_id);
                            Some(AdminMemberEntry {
                                user_id: ad.user_id,
                                name,
                                username,
                                is_creator: false,
                                can_edit: true,
                                rank: String::new(),
                                rights: AdminPermissions::default(),
                            })
                        }
                        enums::ChatParticipant::ChatParticipant(_) => None,
                    })
                    .collect();
            }
        }
        enums::ChatFull::CommunityFull(_) => {}
    }

    sync_self_moderation_fields(c);
    let still_loading = has_pending_loads(&c.pending_rpcs, chat);
    c.group_moderation.loading = still_loading;
    if !still_loading {
        c.group_moderation.loaded = true;
    }
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

pub(crate) fn on_moderation_participants_result(
    c: &mut TelegramClient,
    chat: ChatId,
    kind: ModerationParticipantKind,
    mode: ParticipantPageMode,
    body: &[u8],
) {
    if c.group_moderation.chat != Some(chat) {
        return;
    }
    let Ok(resp) = enums::channels::ChannelParticipants::from_bytes(body) else {
        finish_load_error(
            c,
            chat,
            "Unexpected participants reply from Telegram".into(),
        );
        return;
    };
    let enums::channels::ChannelParticipants::ChannelParticipants(data) = resp else {
        finish_load_success(c, chat, mode);
        return;
    };
    cache_users(c, &data.users);
    sync::ingest_users_chats(c, &data.users, &data.chats);

    let page_non_empty = !data.participants.is_empty();
    match kind {
        ModerationParticipantKind::Admins => {
            let parsed: Vec<AdminMemberEntry> = data
                .participants
                .iter()
                .filter_map(|p| decode_admin_entry(c, p))
                .collect();
            let prev_len = c.group_moderation.admins.len();
            match mode {
                ParticipantPageMode::Replace => c.group_moderation.admins = parsed,
                ParticipantPageMode::Append => {
                    for entry in parsed {
                        if !c
                            .group_moderation
                            .admins
                            .iter()
                            .any(|e| e.user_id == entry.user_id)
                        {
                            c.group_moderation.admins.push(entry);
                        }
                    }
                }
            }
            sync_self_moderation_fields(c);
            let progressed =
                mode == ParticipantPageMode::Replace || c.group_moderation.admins.len() > prev_len;
            c.group_moderation.has_more_admins = page_non_empty
                && progressed
                && (c.group_moderation.admins.len() as i32) < data.count;
        }
        ModerationParticipantKind::Restricted | ModerationParticipantKind::Banned => {
            let parsed: Vec<RestrictedMemberEntry> = data
                .participants
                .iter()
                .filter_map(|p| decode_restricted_entry(c, p))
                .collect();
            let (target, has_more) = if kind == ModerationParticipantKind::Restricted {
                (
                    &mut c.group_moderation.restricted,
                    &mut c.group_moderation.has_more_restricted,
                )
            } else {
                (
                    &mut c.group_moderation.banned,
                    &mut c.group_moderation.has_more_banned,
                )
            };
            let prev_len = target.len();
            match mode {
                ParticipantPageMode::Replace => *target = parsed,
                ParticipantPageMode::Append => {
                    for entry in parsed {
                        if !target.iter().any(|e| e.user_id == entry.user_id) {
                            target.push(entry);
                        }
                    }
                }
            }
            let progressed = mode == ParticipantPageMode::Replace || target.len() > prev_len;
            *has_more = page_non_empty && progressed && (target.len() as i32) < data.count;
        }
    }

    finish_load_success(c, chat, mode);
}

pub(crate) fn on_moderation_load_error(c: &mut TelegramClient, chat: ChatId, err: &RpcErrorInfo) {
    if c.group_moderation.chat != Some(chat) {
        return;
    }
    finish_load_error(c, chat, format_rpc_error(err));
}

pub(crate) fn handle_update_default_permissions(
    c: &mut TelegramClient,
    chat: ChatId,
    restrictions: MemberRestrictions,
) {
    if !require_ban_permission(c, chat) {
        return;
    }
    if c.group_moderation.is_broadcast {
        set_error(
            c,
            "Default member permissions do not apply to broadcast channels",
        );
        return;
    }
    if !c.link.is_ready() {
        set_error(c, "Reconnect to update default permissions");
        return;
    }
    let Some(peer) = c.input_peer_for(chat) else {
        set_error(c, "Chat peer is unavailable");
        return;
    };

    c.group_moderation.busy = true;
    c.group_moderation.error = None;
    c.group_moderation.status_message = None;
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &functions::messages::EditChatDefaultBannedRights {
            peer,
            banned_rights: restrictions.to_tl(),
        },
        PendingRpc::EditDefaultBannedRights { chat, restrictions },
    ) {
        c.group_moderation.busy = has_pending_mutations(&c.pending_rpcs, chat);
        c.group_moderation.error = Some(reason);
    }
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

pub(crate) fn on_default_permissions_result(
    c: &mut TelegramClient,
    chat: ChatId,
    restrictions: MemberRestrictions,
    body: &[u8],
    now_ms: u64,
) {
    if enums::Updates::from_bytes(body).is_err() {
        fail_mutation(
            c,
            chat,
            "Unexpected default permissions reply from Telegram".into(),
        );
        return;
    }
    sync::handle_updates_bytes(c, body, now_ms);
    if let ChatId::Group(cid) | ChatId::Channel(cid) = chat
        && let Some(rec) = c.chats.get_mut(&cid)
    {
        rec.default_banned_rights = Some(restrictions);
    }
    if c.group_moderation.chat == Some(chat) {
        c.group_moderation.default_restrictions = restrictions;
        c.group_moderation.error = None;
        c.group_moderation.status_message = Some("Default permissions updated".into());
        c.group_moderation.busy = has_pending_mutations(&c.pending_rpcs, chat);
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
    }
}

pub(crate) fn handle_set_slow_mode(c: &mut TelegramClient, chat: ChatId, seconds: i32) {
    if !require_ban_permission(c, chat) {
        return;
    }
    if c.group_moderation.is_broadcast {
        set_error(c, "Slow mode applies only to supergroups");
        return;
    }
    let ChatId::Channel(cid) = chat else {
        set_error(c, "Slow mode requires a supergroup");
        return;
    };
    let valid_secs = match validate_slow_mode_seconds(seconds) {
        Ok(s) => s,
        Err(reason) => {
            set_error(c, &reason);
            return;
        }
    };
    if !c.link.is_ready() {
        set_error(c, "Reconnect to change slow mode");
        return;
    }
    let Some(channel) = c.input_channel_for(cid) else {
        set_error(c, crate::updates::CHANNEL_UNAVAILABLE);
        return;
    };

    c.group_moderation.busy = true;
    c.group_moderation.error = None;
    c.group_moderation.status_message = None;
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &functions::channels::ToggleSlowMode {
            channel,
            seconds: valid_secs,
        },
        PendingRpc::ToggleSlowMode {
            chat,
            seconds: valid_secs,
        },
    ) {
        c.group_moderation.busy = has_pending_mutations(&c.pending_rpcs, chat);
        c.group_moderation.error = Some(reason);
    }
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

pub(crate) fn on_toggle_slow_mode_result(
    c: &mut TelegramClient,
    chat: ChatId,
    seconds: i32,
    body: &[u8],
    now_ms: u64,
) {
    if enums::Updates::from_bytes(body).is_err() {
        fail_mutation(c, chat, "Unexpected slow mode reply from Telegram".into());
        return;
    }
    sync::handle_updates_bytes(c, body, now_ms);
    super::slow_mode::changed(c, chat, seconds);
    if c.group_moderation.chat == Some(chat) {
        c.group_moderation.slow_mode_seconds = seconds;
        c.group_moderation.error = None;
        c.group_moderation.status_message = Some(if seconds == 0 {
            "Slow mode turned off".into()
        } else {
            format!("Slow mode set to {seconds}s")
        });
        c.group_moderation.busy = has_pending_mutations(&c.pending_rpcs, chat);
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
    }
}

pub(crate) fn handle_edit_admin_role(
    c: &mut TelegramClient,
    chat: ChatId,
    user_id: i64,
    rights: AdminPermissions,
    raw_rank: String,
) {
    if !require_admin_permission(c, chat) || !require_mutable_admin(c, user_id) {
        return;
    }
    if c.session.user_id == Some(user_id) {
        set_error(c, "You cannot change your own administrator role");
        return;
    }
    if let Some(existing) = c
        .group_moderation
        .admins
        .iter()
        .find(|a| a.user_id == user_id)
        && (existing.is_creator || !existing.can_edit)
    {
        set_error(
            c,
            if existing.is_creator {
                "The group owner's administrator role cannot be modified"
            } else {
                "You do not have permission to edit this administrator"
            },
        );
        return;
    }
    let clean_rank = match validate_custom_title(&raw_rank) {
        Ok(r) => r,
        Err(reason) => {
            set_error(c, &reason);
            return;
        }
    };
    if !c.link.is_ready() {
        set_error(c, "Reconnect to edit administrator permissions");
        return;
    }
    let Some(user_input) = resolve_input_user(c, user_id) else {
        set_error(
            c,
            "Administrator identity is unavailable — reload participants first",
        );
        return;
    };

    c.group_moderation.busy = true;
    c.group_moderation.error = None;
    c.group_moderation.status_message = None;
    let pending = EditAdminPending {
        chat,
        user_id,
        rights,
        rank: clean_rank.clone(),
    };

    let res = match chat {
        ChatId::Channel(cid) => match c.input_channel_for(cid) {
            Some(channel) => tracked_rpc(
                &mut c.link,
                &mut c.pending_rpcs,
                &functions::channels::EditAdmin {
                    channel,
                    user_id: user_input,
                    admin_rights: rights.to_tl(),
                    rank: (!clean_rank.is_empty()).then_some(clean_rank),
                },
                PendingRpc::EditAdminRole(Box::new(pending)),
            ),
            None => Err(crate::updates::CHANNEL_UNAVAILABLE.into()),
        },
        ChatId::Group(cid) => tracked_rpc(
            &mut c.link,
            &mut c.pending_rpcs,
            &functions::messages::EditChatAdmin {
                chat_id: cid,
                user_id: user_input,
                is_admin: !rights.is_empty(),
            },
            PendingRpc::EditBasicGroupAdmin(Box::new(pending)),
        ),
        _ => return,
    };
    if let Err(reason) = res {
        c.group_moderation.busy = has_pending_mutations(&c.pending_rpcs, chat);
        c.group_moderation.error = Some(reason);
    }
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

pub(crate) fn on_edit_admin_result(
    c: &mut TelegramClient,
    pending: EditAdminPending,
    body: &[u8],
    now_ms: u64,
) {
    if enums::Updates::from_bytes(body).is_err() {
        fail_mutation(
            c,
            pending.chat,
            "Unexpected administrator update reply from Telegram".into(),
        );
        return;
    }
    sync::handle_updates_bytes(c, body, now_ms);
    apply_admin_change(c, pending);
}

pub(crate) fn on_edit_basic_admin_result(
    c: &mut TelegramClient,
    pending: EditAdminPending,
    body: &[u8],
) {
    if !matches!(bool::from_bytes(body), Ok(true)) {
        fail_mutation(
            c,
            pending.chat,
            "Telegram declined updating group administrator".into(),
        );
        return;
    }
    apply_admin_change(c, pending);
}

pub(crate) fn handle_edit_member_restriction(
    c: &mut TelegramClient,
    chat: ChatId,
    user_id: i64,
    restrictions: MemberRestrictions,
) {
    if !require_ban_permission(c, chat) {
        return;
    }
    if !c.group_moderation.can_target_member(user_id) {
        set_error(c, "You cannot restrict this member");
        return;
    }
    let ChatId::Channel(cid) = chat else {
        set_error(
            c,
            "Granular member restrictions require a supergroup or channel",
        );
        return;
    };
    if !c.link.is_ready() {
        set_error(c, "Reconnect to update member restrictions");
        return;
    }
    let Some(channel) = c.input_channel_for(cid) else {
        set_error(c, crate::updates::CHANNEL_UNAVAILABLE);
        return;
    };
    let Some(participant) = resolve_input_peer_user(c, user_id) else {
        set_error(
            c,
            "Member identity is unavailable — reload participants first",
        );
        return;
    };

    c.group_moderation.busy = true;
    c.group_moderation.error = None;
    c.group_moderation.status_message = None;
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &functions::channels::EditBanned {
            channel,
            participant,
            banned_rights: restrictions.to_tl(),
        },
        PendingRpc::EditMemberBanned(EditBannedPending {
            chat,
            user_id,
            restrictions,
        }),
    ) {
        c.group_moderation.busy = has_pending_mutations(&c.pending_rpcs, chat);
        c.group_moderation.error = Some(reason);
    }
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

pub(crate) fn on_edit_member_banned_result(
    c: &mut TelegramClient,
    pending: EditBannedPending,
    body: &[u8],
    now_ms: u64,
) {
    if enums::Updates::from_bytes(body).is_err() {
        fail_mutation(
            c,
            pending.chat,
            "Unexpected member restriction reply from Telegram".into(),
        );
        return;
    }
    sync::handle_updates_bytes(c, body, now_ms);
    if c.group_moderation.chat == Some(pending.chat) {
        c.group_moderation
            .restricted
            .retain(|e| e.user_id != pending.user_id);
        c.group_moderation
            .banned
            .retain(|e| e.user_id != pending.user_id);
        if !pending.restrictions.is_unrestricted() {
            let (name, username) = user_display(c, pending.user_id);
            let entry = RestrictedMemberEntry {
                user_id: pending.user_id,
                name,
                username,
                banned: pending.restrictions.view_messages,
                rank: String::new(),
                restrictions: pending.restrictions,
            };
            if pending.restrictions.view_messages {
                c.group_moderation.banned.insert(0, entry);
            } else {
                c.group_moderation.restricted.insert(0, entry);
            }
        }
        c.group_moderation.error = None;
        c.group_moderation.status_message = Some(if pending.restrictions.is_unrestricted() {
            "Member restrictions lifted".into()
        } else if pending.restrictions.view_messages {
            "Member banned from chat".into()
        } else {
            "Member restrictions updated".into()
        });
        c.group_moderation.busy = has_pending_mutations(&c.pending_rpcs, pending.chat);
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
    }
}

pub(crate) fn handle_edit_member_rank(
    c: &mut TelegramClient,
    chat: ChatId,
    user_id: i64,
    raw_rank: String,
) {
    if !require_rank_permission_for(c, chat, user_id) {
        return;
    }
    let clean_rank = match validate_custom_title(&raw_rank) {
        Ok(r) => r,
        Err(reason) => {
            set_error(c, &reason);
            return;
        }
    };
    if !c.link.is_ready() {
        set_error(c, "Reconnect to edit member tag");
        return;
    }
    let Some(peer) = c.input_peer_for(chat) else {
        set_error(c, "Chat peer is unavailable");
        return;
    };
    let Some(participant) = resolve_input_peer_user(c, user_id) else {
        set_error(
            c,
            "Member identity is unavailable — reload participants first",
        );
        return;
    };

    c.group_moderation.busy = true;
    c.group_moderation.error = None;
    c.group_moderation.status_message = None;
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &functions::messages::EditChatParticipantRank {
            peer,
            participant,
            rank: clean_rank.clone(),
        },
        PendingRpc::EditMemberRank {
            chat,
            user_id,
            rank: clean_rank,
        },
    ) {
        c.group_moderation.busy = has_pending_mutations(&c.pending_rpcs, chat);
        c.group_moderation.error = Some(reason);
    }
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

pub(crate) fn on_edit_member_rank_result(
    c: &mut TelegramClient,
    chat: ChatId,
    user_id: i64,
    rank: String,
    body: &[u8],
    now_ms: u64,
) {
    if enums::Updates::from_bytes(body).is_err() {
        fail_mutation(c, chat, "Unexpected member tag reply from Telegram".into());
        return;
    }
    sync::handle_updates_bytes(c, body, now_ms);
    if c.group_moderation.chat == Some(chat) {
        for admin in &mut c.group_moderation.admins {
            if admin.user_id == user_id {
                admin.rank.clone_from(&rank);
            }
        }
        for entry in &mut c.group_moderation.restricted {
            if entry.user_id == user_id {
                entry.rank.clone_from(&rank);
            }
        }
        if c.session.user_id == Some(user_id) {
            c.group_moderation.self_rank.clone_from(&rank);
        }
        c.group_moderation.error = None;
        c.group_moderation.status_message = Some(if rank.is_empty() {
            "Member tag cleared".into()
        } else {
            format!("Member tag set to \"{rank}\"")
        });
        c.group_moderation.busy = has_pending_mutations(&c.pending_rpcs, chat);
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
    }
}

pub(crate) fn on_mutation_error(c: &mut TelegramClient, chat: ChatId, err: &RpcErrorInfo) {
    fail_mutation(c, chat, format_rpc_error(err));
}

pub(crate) fn on_disconnect(c: &mut TelegramClient) {
    if c.group_moderation.loading || c.group_moderation.loading_more || c.group_moderation.busy {
        c.group_moderation.loading = false;
        c.group_moderation.loading_more = false;
        c.group_moderation.busy = false;
        c.group_moderation.error = Some("Disconnected from Telegram".into());
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
    }
}

pub(crate) fn clear_state(c: &mut TelegramClient) {
    c.group_moderation = GroupModerationState::default();
    c.moderation_user_cache.clear();
}

fn apply_admin_change(c: &mut TelegramClient, pending: EditAdminPending) {
    if c.group_moderation.chat == Some(pending.chat) {
        if pending.rights.is_empty() {
            c.group_moderation
                .admins
                .retain(|a| a.user_id != pending.user_id);
            c.group_moderation.status_message = Some("Administrator demoted".into());
        } else if let Some(existing) = c
            .group_moderation
            .admins
            .iter_mut()
            .find(|a| a.user_id == pending.user_id)
        {
            existing.rights = pending.rights;
            existing.rank = pending.rank;
            c.group_moderation.status_message = Some("Administrator updated".into());
        } else {
            let (name, username) = user_display(c, pending.user_id);
            c.group_moderation.admins.push(AdminMemberEntry {
                user_id: pending.user_id,
                name,
                username,
                is_creator: false,
                can_edit: true,
                rank: pending.rank,
                rights: pending.rights,
            });
            c.group_moderation.status_message = Some("Administrator promoted".into());
        }
        c.group_moderation.error = None;
        c.group_moderation.busy = has_pending_mutations(&c.pending_rpcs, pending.chat);
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
    }
}

fn finish_load_success(c: &mut TelegramClient, chat: ChatId, mode: ParticipantPageMode) {
    let still_loading = has_pending_loads(&c.pending_rpcs, chat);
    c.group_moderation.loading = still_loading && mode == ParticipantPageMode::Replace;
    c.group_moderation.loading_more = still_loading && mode == ParticipantPageMode::Append;
    if !still_loading {
        c.group_moderation.loaded = true;
    }
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

fn finish_load_error(c: &mut TelegramClient, chat: ChatId, message: String) {
    let still_loading = has_pending_loads(&c.pending_rpcs, chat);
    c.group_moderation.loading = still_loading;
    if !still_loading {
        c.group_moderation.loading_more = false;
    }
    c.group_moderation.error = Some(message);
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

fn fail_mutation(c: &mut TelegramClient, chat: ChatId, message: String) {
    if c.group_moderation.chat == Some(chat) {
        c.group_moderation.busy = has_pending_mutations(&c.pending_rpcs, chat);
        c.group_moderation.error = Some(message);
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
    }
}

fn require_loaded_target(c: &mut TelegramClient, chat: ChatId) -> bool {
    if c.group_moderation.chat != Some(chat) || !c.group_moderation.loaded {
        set_error(c, "Wait for moderation settings to finish loading");
        return false;
    }
    true
}

fn require_mutation_target(c: &mut TelegramClient, chat: ChatId) -> bool {
    if !require_loaded_target(c, chat) {
        return false;
    }
    if c.group_moderation.busy || has_pending_mutations(&c.pending_rpcs, chat) {
        set_error(c, "Wait for the previous moderation change to finish");
        return false;
    }
    true
}

fn require_ban_permission(c: &mut TelegramClient, chat: ChatId) -> bool {
    if !require_mutation_target(c, chat) {
        return false;
    }
    if !c.group_moderation.can_ban_users {
        set_error(
            c,
            "You do not have permission to edit group permissions or restrictions",
        );
        return false;
    }
    true
}

fn require_mutable_admin(c: &mut TelegramClient, user_id: i64) -> bool {
    if c.group_moderation.antispam_user_id == Some(user_id) {
        set_error(c, "Telegram manages the anti-spam bot");
        return false;
    }
    true
}

fn require_admin_permission(c: &mut TelegramClient, chat: ChatId) -> bool {
    if !require_mutation_target(c, chat) {
        return false;
    }
    if !c.group_moderation.can_add_admins {
        set_error(c, "You do not have permission to manage administrators");
        return false;
    }
    true
}

fn require_rank_permission_for(c: &mut TelegramClient, chat: ChatId, user_id: i64) -> bool {
    if !require_mutation_target(c, chat) {
        return false;
    }
    let self_allowed =
        c.session.user_id == Some(user_id) && c.group_moderation.can_edit_self_rank();
    if !self_allowed
        && (!c.group_moderation.can_manage_ranks || !c.group_moderation.can_target_member(user_id))
    {
        set_error(c, "You do not have permission to edit member tags");
        return false;
    }
    true
}

fn sync_self_moderation_fields(c: &mut TelegramClient) {
    let Some(me) = c.session.user_id else {
        return;
    };
    c.group_moderation.self_user_id = Some(me);
    if let Some(admin) = c.group_moderation.admins.iter().find(|a| a.user_id == me) {
        // An older participant page must not restore rights revoked by a chat update.
        c.group_moderation.self_rank.clone_from(&admin.rank);
    }
}

pub(crate) fn handle_transfer_ownership(
    c: &mut TelegramClient,
    chat: ChatId,
    user_id: i64,
    password: Option<String>,
    departure: OwnershipTransferDeparture,
) {
    if !require_mutation_target(c, chat) {
        return;
    }
    if !require_mutable_admin(c, user_id) {
        return;
    }
    if !c.group_moderation.is_creator {
        set_error(c, "Only the group creator can transfer ownership");
        return;
    }
    if c.session.user_id == Some(user_id) {
        set_error(c, "Choose another administrator to receive ownership");
        return;
    }
    if !c.link.is_ready() {
        set_error(c, "Reconnect to transfer ownership");
        return;
    }
    if c.input_peer_for(chat).is_none() {
        set_error(c, "Chat peer is unavailable");
        return;
    }
    if resolve_input_user(c, user_id).is_none() {
        set_error(
            c,
            "Administrator identity is unavailable — reload participants first",
        );
        return;
    }

    c.group_moderation.busy = true;
    c.group_moderation.error = None;
    c.group_moderation.status_message = None;
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &functions::account::GetPassword,
        PendingRpc::TransferOwnershipPassword(Box::new(TransferOwnershipPending {
            chat,
            user_id,
            password,
            departure,
        })),
    ) {
        c.group_moderation.busy = has_pending_mutations(&c.pending_rpcs, chat);
        c.group_moderation.error = Some(reason);
    }
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

pub(crate) fn on_transfer_password_result(
    c: &mut TelegramClient,
    pending: TransferOwnershipPending,
    body: &[u8],
) {
    // The bot identity or a change of owner can arrive during the password request.
    if c.group_moderation.chat != Some(pending.chat)
        || !c.group_moderation.loaded
        || !c.group_moderation.is_creator
        || c.group_moderation.antispam_user_id == Some(pending.user_id)
    {
        fail_mutation(
            c,
            pending.chat,
            "Review the group and administrator before transferring ownership".into(),
        );
        return;
    }
    let Ok(pwd) = types::account::Password::from_bytes(body) else {
        fail_mutation(
            c,
            pending.chat,
            "Unexpected 2FA password state from Telegram".into(),
        );
        return;
    };
    let srp = match super::two_step::build_current_password_check(&pwd, pending.password.as_deref())
    {
        Ok(check) => check,
        Err(reason) => {
            fail_mutation(c, pending.chat, reason);
            return;
        }
    };
    let Some(peer) = c.input_peer_for(pending.chat) else {
        fail_mutation(c, pending.chat, "Chat peer is unavailable".into());
        return;
    };
    let Some(target_user) = resolve_input_user(c, pending.user_id) else {
        fail_mutation(
            c,
            pending.chat,
            "Administrator identity is unavailable".into(),
        );
        return;
    };
    let req = functions::messages::EditChatCreator {
        peer,
        user_id: target_user,
        password: srp,
    };
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::TransferOwnershipCommit {
            chat: pending.chat,
            user_id: pending.user_id,
            departure: pending.departure,
        },
    ) {
        fail_mutation(c, pending.chat, reason);
    }
}

pub(crate) fn on_transfer_ownership_result(
    c: &mut TelegramClient,
    chat: ChatId,
    user_id: i64,
    departure: OwnershipTransferDeparture,
    body: &[u8],
    now_ms: u64,
) {
    if enums::Updates::from_bytes(body).is_err() {
        fail_mutation(
            c,
            chat,
            "Unexpected ownership transfer reply from Telegram".into(),
        );
        return;
    }
    sync::handle_updates_bytes(c, body, now_ms);
    if let ChatId::Group(cid) | ChatId::Channel(cid) = chat
        && let Some(rec) = c.chats.get_mut(&cid)
    {
        rec.is_creator = false;
    }
    let leaving = departure == OwnershipTransferDeparture::LeaveGroup;
    if c.group_moderation.chat == Some(chat) {
        c.group_moderation.is_creator = false;
        for admin in &mut c.group_moderation.admins {
            admin.is_creator = admin.user_id == user_id;
            if admin.is_creator {
                admin.can_edit = false;
            }
        }
        c.group_moderation.error = None;
        c.group_moderation.status_message = Some(if leaving {
            "Ownership transferred — leaving group…".into()
        } else {
            "Ownership transferred".into()
        });
        c.group_moderation.busy = has_pending_mutations(&c.pending_rpcs, chat);
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
    }
    if leaving {
        leave_chat_after_transfer(c, chat);
    }
}

fn leave_chat_after_transfer(c: &mut TelegramClient, chat: ChatId) {
    match chat {
        ChatId::Channel(cid) => {
            if let Some(channel) = c.input_channel_for(cid) {
                let req = functions::channels::LeaveChannel { channel };
                c.send_rpc_tracked(
                    &req,
                    PendingRpc::UpdateChannelMembership {
                        chat,
                        action: crate::ChannelMembershipAction::Leave,
                    },
                );
            }
        }
        ChatId::Group(cid) => {
            let req = functions::messages::DeleteChatUser {
                revoke_history: false,
                chat_id: cid,
                user_id: enums::InputUser::Self_(types::InputUserSelf),
            };
            c.send_rpc_tracked(
                &req,
                PendingRpc::UpdateChannelMembership {
                    chat,
                    action: crate::ChannelMembershipAction::Leave,
                },
            );
        }
        _ => {}
    }
}

fn set_error(c: &mut TelegramClient, message: &str) {
    c.group_moderation.error = Some(message.to_owned());
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

fn participant_filter(kind: ModerationParticipantKind) -> enums::ChannelParticipantsFilter {
    match kind {
        ModerationParticipantKind::Admins => {
            enums::ChannelParticipantsFilter::ChannelParticipantsAdmins(
                types::ChannelParticipantsAdmins,
            )
        }
        ModerationParticipantKind::Restricted => {
            enums::ChannelParticipantsFilter::ChannelParticipantsBanned(
                types::ChannelParticipantsBanned { q: String::new() },
            )
        }
        ModerationParticipantKind::Banned => {
            enums::ChannelParticipantsFilter::ChannelParticipantsKicked(
                types::ChannelParticipantsKicked { q: String::new() },
            )
        }
    }
}

fn decode_admin_entry(
    c: &TelegramClient,
    part: &enums::ChannelParticipant,
) -> Option<AdminMemberEntry> {
    match part {
        enums::ChannelParticipant::Creator(cr) => {
            let (name, username) = user_display(c, cr.user_id);
            Some(AdminMemberEntry {
                user_id: cr.user_id,
                name,
                username,
                is_creator: true,
                can_edit: false,
                rank: cr.rank.clone().unwrap_or_default(),
                rights: AdminPermissions::from_tl(&cr.admin_rights),
            })
        }
        enums::ChannelParticipant::Admin(ad) => {
            let (name, username) = user_display(c, ad.user_id);
            Some(AdminMemberEntry {
                user_id: ad.user_id,
                name,
                username,
                is_creator: false,
                can_edit: ad.can_edit,
                rank: ad.rank.clone().unwrap_or_default(),
                rights: AdminPermissions::from_tl(&ad.admin_rights),
            })
        }
        _ => None,
    }
}

fn decode_restricted_entry(
    c: &TelegramClient,
    part: &enums::ChannelParticipant,
) -> Option<RestrictedMemberEntry> {
    let enums::ChannelParticipant::Banned(b) = part else {
        return None;
    };
    let enums::Peer::User(u) = &b.peer else {
        return None;
    };
    let (name, username) = user_display(c, u.user_id);
    let restrictions = MemberRestrictions::from_tl(&b.banned_rights);
    Some(RestrictedMemberEntry {
        user_id: u.user_id,
        name,
        username,
        banned: b.left || restrictions.view_messages,
        rank: b.rank.clone().unwrap_or_default(),
        restrictions,
    })
}

fn cache_users(c: &mut TelegramClient, users: &[enums::User]) {
    for user in users {
        if let enums::User::User(u) = user
            && let Some(hash) = u.access_hash
            && hash != 0
        {
            c.moderation_user_cache.insert(u.id, hash);
        }
    }
}

fn resolve_user_hash(c: &TelegramClient, user_id: i64) -> Option<i64> {
    c.moderation_user_cache
        .get(&user_id)
        .copied()
        .filter(|&h| h != 0)
        .or_else(|| {
            c.users
                .get(&user_id)
                .map(|u| u.access_hash)
                .filter(|&h| h != 0)
        })
}

fn resolve_input_user(c: &TelegramClient, user_id: i64) -> Option<enums::InputUser> {
    if c.session.user_id == Some(user_id) {
        return Some(enums::InputUser::Self_(types::InputUserSelf));
    }
    let access_hash = resolve_user_hash(c, user_id)?;
    Some(enums::InputUser::InputUser(types::InputUser {
        user_id,
        access_hash,
    }))
}

fn resolve_input_peer_user(c: &TelegramClient, user_id: i64) -> Option<enums::InputPeer> {
    if c.session.user_id == Some(user_id) {
        return Some(enums::InputPeer::Self_(types::InputPeerSelf));
    }
    let access_hash = resolve_user_hash(c, user_id)?;
    Some(enums::InputPeer::User(types::InputPeerUser {
        user_id,
        access_hash,
    }))
}

fn user_display(c: &TelegramClient, user_id: i64) -> (String, Option<String>) {
    c.users.get(&user_id).map_or_else(
        || (format!("User {user_id}"), None),
        |u| {
            let full = format!("{} {}", u.first_name, u.last_name)
                .trim()
                .to_owned();
            let name = if full.is_empty() {
                u.username
                    .as_deref()
                    .map_or_else(|| format!("User {user_id}"), |n| format!("@{n}"))
            } else {
                full
            };
            (name, u.username.clone())
        },
    )
}

fn has_pending_loads(pending: &HashMap<i64, PendingRpc>, chat: ChatId) -> bool {
    pending.values().any(|p| {
        matches!(
            p,
            PendingRpc::GetModerationFull { chat: target }
                | PendingRpc::GetModerationParticipants { chat: target, .. }
                if *target == chat
        )
    })
}

fn has_pending_mutations(pending: &HashMap<i64, PendingRpc>, chat: ChatId) -> bool {
    pending.values().any(|p| {
        matches!(
            p,
            PendingRpc::EditDefaultBannedRights { chat: target, .. }
                | PendingRpc::ToggleSlowMode { chat: target, .. }
                | PendingRpc::EditMemberRank { chat: target, .. }
                | PendingRpc::TransferOwnershipCommit { chat: target, .. }
                if *target == chat
        ) || matches!(
            p,
            PendingRpc::TransferOwnershipPassword(p) if p.chat == chat
        ) || matches!(
            p,
            PendingRpc::EditAdminRole(p) | PendingRpc::EditBasicGroupAdmin(p) if p.chat == chat
        ) || matches!(
            p,
            PendingRpc::EditMemberBanned(p) if p.chat == chat
        )
    })
}
