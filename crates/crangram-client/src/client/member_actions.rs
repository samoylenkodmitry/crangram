//! Client orchestration for paginated member/administrator search, member invites,
//! invite privacy restrictions (`MissingInvitee` / `USER_PRIVACY_RESTRICTED`), and removals (`G04`).

use std::collections::HashMap;

use crangram_mtproto::RpcErrorInfo;
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{enums, functions, types},
};

use super::{PendingRpc, TelegramClient, format_rpc_error, sync, tracked_rpc};
use crate::{
    ChatId, DirtySlices, GroupMemberEntry, GroupMemberRole, InvitePrivacyRestriction,
    MemberActionsState, MemberSearchFilter,
};

const MEMBERS_PAGE_LIMIT: i32 = 50;
const BASIC_GROUP_INVITE_FWD_LIMIT: i32 = 50;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MemberPageMode {
    Replace,
    Append,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RemoveHistoryMode {
    KeepHistory,
    RevokeHistory,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct MemberRights {
    can_invite: bool,
    can_remove: bool,
    is_creator: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct MemberQueryPending {
    pub(crate) seq: u64,
    pub(crate) chat: ChatId,
    pub(crate) filter: MemberSearchFilter,
    pub(crate) query: String,
    pub(crate) mode: MemberPageMode,
}

pub(crate) fn handle_open_or_search(
    c: &mut TelegramClient,
    chat: ChatId,
    filter: MemberSearchFilter,
    raw_query: String,
) {
    if matches!(chat, ChatId::User(_) | ChatId::Secret(_)) {
        return;
    }
    let query = raw_query.trim().to_owned();
    let switching_chat = c.member_actions.chat != Some(chat);
    if switching_chat {
        c.member_actions_user_cache.clear();
        c.member_actions_creator_id = None;
    }
    c.member_actions_search_seq = c.member_actions_search_seq.wrapping_add(1);
    let seq = c.member_actions_search_seq;
    let rights = member_rights(c, chat);
    c.member_actions = MemberActionsState {
        chat: Some(chat),
        filter,
        query: query.clone(),
        loaded: false,
        loading: true,
        loading_more: false,
        busy: false,
        can_invite_members: rights.can_invite,
        can_remove_members: rights.can_remove,
        error: None,
        status_message: None,
        total_count: 0,
        members: Vec::new(),
        has_more: false,
        privacy_restrictions: Vec::new(),
    };

    if !c.link.is_ready() {
        c.member_actions.loading = false;
        c.member_actions.error = Some("Reconnect to search members".into());
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
        return;
    }

    let pending = MemberQueryPending {
        seq,
        chat,
        filter,
        query: query.clone(),
        mode: MemberPageMode::Replace,
    };
    let send_res = match chat {
        ChatId::Group(cid) => tracked_rpc(
            &mut c.link,
            &mut c.pending_rpcs,
            &functions::messages::GetFullChat { chat_id: cid },
            PendingRpc::SearchGroupMembers(Box::new(pending)),
        ),
        ChatId::Channel(cid) => match input_channel(c, cid) {
            Some(channel) => {
                let tl_filter = match filter {
                    MemberSearchFilter::AllMembers => {
                        enums::ChannelParticipantsFilter::ChannelParticipantsSearch(
                            types::ChannelParticipantsSearch { q: query },
                        )
                    }
                    MemberSearchFilter::Administrators => {
                        enums::ChannelParticipantsFilter::ChannelParticipantsAdmins(
                            types::ChannelParticipantsAdmins,
                        )
                    }
                };
                tracked_rpc(
                    &mut c.link,
                    &mut c.pending_rpcs,
                    &functions::channels::GetParticipants {
                        channel,
                        filter: tl_filter,
                        offset: 0,
                        limit: MEMBERS_PAGE_LIMIT,
                        hash: 0,
                    },
                    PendingRpc::SearchGroupMembers(Box::new(pending)),
                )
            }
            None => Err("Channel access hash is unavailable".into()),
        },
        _ => return,
    };
    if let Err(reason) = send_res {
        c.member_actions.loading = false;
        c.member_actions.error = Some(reason);
    }
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

pub(crate) fn handle_close(c: &mut TelegramClient) {
    if c.member_actions.chat.is_some() {
        c.member_actions_search_seq = c.member_actions_search_seq.wrapping_add(1);
        c.member_actions = MemberActionsState::default();
        c.member_actions_user_cache.clear();
        c.member_actions_creator_id = None;
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
    }
}

pub(crate) fn handle_load_more(c: &mut TelegramClient, chat: ChatId) {
    if !require_loaded_target(c, chat) {
        return;
    }
    let ChatId::Channel(cid) = chat else {
        return;
    };
    let seq = c.member_actions_search_seq;
    if !c.member_actions.has_more || has_pending_loads(&c.pending_rpcs, chat, seq) {
        return;
    }
    if !c.link.is_ready() {
        set_error(c, "Reconnect to load more members");
        return;
    }
    let Some(channel) = input_channel(c, cid) else {
        set_error(c, "Channel access hash is unavailable");
        return;
    };
    let filter = c.member_actions.filter;
    let query = c.member_actions.query.clone();
    let offset = i32::try_from(c.member_actions.members.len()).unwrap_or(i32::MAX);
    let tl_filter = match filter {
        MemberSearchFilter::AllMembers => {
            enums::ChannelParticipantsFilter::ChannelParticipantsSearch(
                types::ChannelParticipantsSearch { q: query.clone() },
            )
        }
        MemberSearchFilter::Administrators => {
            enums::ChannelParticipantsFilter::ChannelParticipantsAdmins(
                types::ChannelParticipantsAdmins,
            )
        }
    };

    c.member_actions.loading_more = true;
    c.member_actions.error = None;
    let pending = MemberQueryPending {
        seq,
        chat,
        filter,
        query,
        mode: MemberPageMode::Append,
    };
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &functions::channels::GetParticipants {
            channel,
            filter: tl_filter,
            offset,
            limit: MEMBERS_PAGE_LIMIT,
            hash: 0,
        },
        PendingRpc::SearchGroupMembers(Box::new(pending)),
    ) {
        c.member_actions.loading_more = false;
        c.member_actions.error = Some(reason);
    }
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

pub(crate) fn on_search_result(c: &mut TelegramClient, pending: MemberQueryPending, body: &[u8]) {
    if pending.seq != c.member_actions_search_seq
        || c.member_actions.chat != Some(pending.chat)
        || c.member_actions.filter != pending.filter
        || c.member_actions.query != pending.query
    {
        return;
    }

    match pending.chat {
        ChatId::Group(_) => {
            let Ok(resp) = types::messages::ChatFull::from_bytes(body) else {
                finish_load_error(c, "Unexpected group members reply from Telegram".into());
                return;
            };
            cache_users(c, &resp.users);
            sync::ingest_users_chats(c, &resp.users, &resp.chats);
            let rights = member_rights(c, pending.chat);
            c.member_actions.can_invite_members = rights.can_invite;
            c.member_actions.can_remove_members = rights.can_remove;
            let mut entries = Vec::new();
            if let enums::ChatFull::ChatFull(full) = resp.full_chat
                && let enums::ChatParticipants::ChatParticipants(p) = full.participants
            {
                for part in &p.participants {
                    let (uid, role) = match part {
                        enums::ChatParticipant::Creator(cr) => {
                            c.member_actions_creator_id = Some(cr.user_id);
                            (cr.user_id, GroupMemberRole::Creator)
                        }
                        enums::ChatParticipant::Admin(ad) => (ad.user_id, GroupMemberRole::Admin),
                        enums::ChatParticipant::ChatParticipant(m) => {
                            (m.user_id, GroupMemberRole::Member)
                        }
                    };
                    if pending.filter == MemberSearchFilter::Administrators
                        && role == GroupMemberRole::Member
                    {
                        continue;
                    }
                    let (name, username) = user_display(c, uid);
                    if !matches_query(&pending.query, &name, username.as_deref()) {
                        continue;
                    }
                    let removable = rights.can_remove
                        && c.session.user_id != Some(uid)
                        && match role {
                            GroupMemberRole::Creator => false,
                            GroupMemberRole::Admin => rights.is_creator,
                            GroupMemberRole::Member => true,
                        };
                    entries.push(GroupMemberEntry {
                        user_id: uid,
                        name,
                        username,
                        role,
                        rank: String::new(),
                        removable,
                    });
                }
            }
            c.member_actions.total_count = entries.len() as i32;
            c.member_actions.members = entries;
            c.member_actions.has_more = false;
            c.member_actions.loaded = true;
            c.member_actions.loading = false;
            c.member_actions.loading_more = false;
            c.member_actions.error = None;
        }
        ChatId::Channel(_) => {
            let Ok(resp) = enums::channels::ChannelParticipants::from_bytes(body) else {
                finish_load_error(c, "Unexpected participants reply from Telegram".into());
                return;
            };
            let enums::channels::ChannelParticipants::ChannelParticipants(data) = resp else {
                c.member_actions.loaded = true;
                c.member_actions.loading = false;
                c.member_actions.loading_more = false;
                c.mark_dirty_slices(DirtySlices::CHAT_INFO);
                return;
            };
            cache_users(c, &data.users);
            sync::ingest_users_chats(c, &data.users, &data.chats);
            let rights = member_rights(c, pending.chat);
            c.member_actions.can_invite_members = rights.can_invite;
            c.member_actions.can_remove_members = rights.can_remove;

            let page_raw_count = data.participants.len();
            let mut parsed = Vec::with_capacity(page_raw_count);
            for part in &data.participants {
                if let enums::ChannelParticipant::Creator(cr) = part {
                    c.member_actions_creator_id = Some(cr.user_id);
                }
                if let Some(entry) = decode_channel_participant(c, part, rights) {
                    if pending.filter == MemberSearchFilter::Administrators
                        && !matches_query(&pending.query, &entry.name, entry.username.as_deref())
                    {
                        continue;
                    }
                    parsed.push(entry);
                }
            }

            let prev_len = c.member_actions.members.len();
            match pending.mode {
                MemberPageMode::Replace => {
                    c.member_actions.members = parsed;
                }
                MemberPageMode::Append => {
                    for entry in parsed {
                        if !c
                            .member_actions
                            .members
                            .iter()
                            .any(|e| e.user_id == entry.user_id)
                        {
                            c.member_actions.members.push(entry);
                        }
                    }
                }
            }
            let progressed = pending.mode == MemberPageMode::Replace
                || c.member_actions.members.len() > prev_len;
            c.member_actions.total_count = data.count.max(c.member_actions.members.len() as i32);
            c.member_actions.has_more = page_raw_count > 0
                && progressed
                && (c.member_actions.members.len() as i32) < data.count;
            c.member_actions.loaded = true;
            c.member_actions.loading = false;
            c.member_actions.loading_more = false;
            c.member_actions.error = None;
        }
        _ => {}
    }
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

pub(crate) fn on_search_error(
    c: &mut TelegramClient,
    pending: MemberQueryPending,
    err: &RpcErrorInfo,
) {
    if pending.seq != c.member_actions_search_seq || c.member_actions.chat != Some(pending.chat) {
        return;
    }
    finish_load_error(c, format_rpc_error(err));
}

pub(crate) fn handle_invite_members(c: &mut TelegramClient, chat: ChatId, user_ids: Vec<i64>) {
    if !require_mutation_target(c, chat) {
        return;
    }
    if !member_rights(c, chat).can_invite {
        set_error(c, "You do not have permission to invite members");
        return;
    }
    if user_ids.is_empty() {
        set_error(c, "Select at least one person to invite");
        return;
    }
    if !c.link.is_ready() {
        set_error(c, "Reconnect to invite members");
        return;
    }

    let mut resolved = Vec::with_capacity(user_ids.len());
    let mut resolved_ids = Vec::with_capacity(user_ids.len());
    for uid in user_ids {
        let Some(input_user) = resolve_input_user(c, uid) else {
            set_error(
                c,
                "Selected user identity is unavailable — open their profile or contacts first",
            );
            return;
        };
        if !resolved_ids.contains(&uid) {
            resolved_ids.push(uid);
            resolved.push(input_user);
        }
    }

    c.member_actions.busy = true;
    c.member_actions.error = None;
    c.member_actions.status_message = None;
    c.member_actions.privacy_restrictions.clear();

    match chat {
        ChatId::Channel(cid) => match input_channel(c, cid) {
            Some(channel) => {
                if let Err(reason) = tracked_rpc(
                    &mut c.link,
                    &mut c.pending_rpcs,
                    &functions::channels::InviteToChannel {
                        channel,
                        users: resolved,
                    },
                    PendingRpc::InviteMembers {
                        chat,
                        user_ids: resolved_ids,
                    },
                ) {
                    c.member_actions.busy = has_pending_mutations(&c.pending_rpcs, chat);
                    c.member_actions.error = Some(reason);
                }
            }
            None => {
                c.member_actions.busy = false;
                c.member_actions.error = Some("Channel access hash is unavailable".into());
            }
        },
        ChatId::Group(cid) => {
            let mut first_error: Option<String> = None;
            for (uid, input_user) in resolved_ids.into_iter().zip(resolved) {
                if let Err(reason) = tracked_rpc(
                    &mut c.link,
                    &mut c.pending_rpcs,
                    &functions::messages::AddChatUser {
                        chat_id: cid,
                        user_id: input_user,
                        fwd_limit: BASIC_GROUP_INVITE_FWD_LIMIT,
                    },
                    PendingRpc::InviteMembers {
                        chat,
                        user_ids: vec![uid],
                    },
                ) {
                    first_error.get_or_insert(reason);
                }
            }
            c.member_actions.busy = has_pending_mutations(&c.pending_rpcs, chat);
            c.member_actions.error = first_error;
        }
        _ => {}
    }
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

pub(crate) fn on_invite_members_result(
    c: &mut TelegramClient,
    chat: ChatId,
    requested_ids: Vec<i64>,
    body: &[u8],
    now_ms: u64,
) {
    let Ok(invited) = types::messages::InvitedUsers::from_bytes(body) else {
        fail_mutation(c, chat, "Unexpected invite reply from Telegram".into());
        return;
    };
    let updates_bytes = invited.updates.to_bytes();
    sync::handle_updates_bytes(c, &updates_bytes, now_ms);

    if c.member_actions.chat == Some(chat) {
        let mut restricted_ids = Vec::with_capacity(invited.missing_invitees.len());
        for missing in &invited.missing_invitees {
            restricted_ids.push(missing.user_id);
            let (name, _) = user_display(c, missing.user_id);
            let reason = if missing.premium_would_allow_invite {
                "Privacy settings restrict direct invites (Telegram Premium or an invite link required)."
            } else {
                "Privacy settings prevent direct invites — send an invite link instead."
            }
            .to_owned();
            if !c
                .member_actions
                .privacy_restrictions
                .iter()
                .any(|r| r.user_id == missing.user_id)
            {
                c.member_actions
                    .privacy_restrictions
                    .push(InvitePrivacyRestriction {
                        user_id: missing.user_id,
                        name,
                        premium_would_allow_invite: missing.premium_would_allow_invite,
                        premium_required_for_pm: missing.premium_required_for_pm,
                        reason,
                    });
            }
        }

        let mut added_count = 0usize;
        for uid in &requested_ids {
            if restricted_ids.contains(uid) {
                continue;
            }
            added_count += 1;
            if !c.member_actions.members.iter().any(|m| m.user_id == *uid) {
                let (name, username) = user_display(c, *uid);
                let removable =
                    c.member_actions.can_remove_members && c.session.user_id != Some(*uid);
                c.member_actions.members.push(GroupMemberEntry {
                    user_id: *uid,
                    name,
                    username,
                    role: GroupMemberRole::Member,
                    rank: String::new(),
                    removable,
                });
                c.member_actions.total_count += 1;
            }
        }

        let missing_count = restricted_ids.len();
        if added_count == 0 && missing_count > 0 {
            c.member_actions.error = Some(format!(
                "{missing_count} user{} could not be invited due to privacy settings — share an invite link instead",
                if missing_count == 1 { "" } else { "s" }
            ));
            c.member_actions.status_message = None;
        } else if missing_count > 0 {
            c.member_actions.error = None;
            c.member_actions.status_message = Some(format!(
                "Invited {added_count}; {missing_count} restricted by privacy settings"
            ));
        } else {
            c.member_actions.error = None;
            c.member_actions.status_message = Some(format!(
                "Invited {added_count} member{}",
                if added_count == 1 { "" } else { "s" }
            ));
        }
        c.member_actions.busy = has_pending_mutations(&c.pending_rpcs, chat);
    }
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

pub(crate) fn on_invite_members_error(
    c: &mut TelegramClient,
    chat: ChatId,
    requested_ids: Vec<i64>,
    err: &RpcErrorInfo,
) {
    if c.member_actions.chat == Some(chat) {
        c.member_actions.busy = has_pending_mutations(&c.pending_rpcs, chat);
        let code = err.message.as_str();
        if code.contains("USER_PRIVACY_RESTRICTED") || code.contains("USER_NOT_MUTUAL_CONTACT") {
            let reason = if code.contains("USER_NOT_MUTUAL_CONTACT") {
                "Only mutual contacts can invite this user — share an invite link instead."
            } else {
                "User's privacy settings prevent direct invites — share an invite link instead."
            }
            .to_owned();
            for uid in requested_ids {
                let (name, _) = user_display(c, uid);
                if !c
                    .member_actions
                    .privacy_restrictions
                    .iter()
                    .any(|r| r.user_id == uid)
                {
                    c.member_actions
                        .privacy_restrictions
                        .push(InvitePrivacyRestriction {
                            user_id: uid,
                            name,
                            premium_would_allow_invite: false,
                            premium_required_for_pm: false,
                            reason: reason.clone(),
                        });
                }
            }
            c.member_actions.error = Some(reason);
        } else {
            c.member_actions.error = Some(format_rpc_error(err));
        }
    }
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

pub(crate) fn handle_remove_member(
    c: &mut TelegramClient,
    chat: ChatId,
    user_id: i64,
    history_mode: RemoveHistoryMode,
) {
    if !require_mutation_target(c, chat) {
        return;
    }
    if !member_rights(c, chat).can_remove {
        set_error(c, "You do not have permission to remove members");
        return;
    }
    if c.session.user_id == Some(user_id) {
        set_error(c, "You cannot remove yourself from the member list");
        return;
    }
    if c.member_actions_creator_id == Some(user_id)
        || c.member_actions
            .members
            .iter()
            .any(|m| m.user_id == user_id && m.role == GroupMemberRole::Creator)
    {
        set_error(c, "The group owner cannot be removed");
        return;
    }
    if c.member_actions
        .members
        .iter()
        .any(|m| m.user_id == user_id && m.role == GroupMemberRole::Admin && !m.removable)
    {
        set_error(c, "You do not have permission to remove this administrator");
        return;
    }
    if !c.link.is_ready() {
        set_error(c, "Reconnect to remove a member");
        return;
    }

    c.member_actions.busy = true;
    c.member_actions.error = None;
    c.member_actions.status_message = None;

    let res = match chat {
        ChatId::Group(cid) => match resolve_input_user(c, user_id) {
            Some(user_input) => tracked_rpc(
                &mut c.link,
                &mut c.pending_rpcs,
                &functions::messages::DeleteChatUser {
                    revoke_history: history_mode == RemoveHistoryMode::RevokeHistory,
                    chat_id: cid,
                    user_id: user_input,
                },
                PendingRpc::RemoveGroupMember { chat, user_id },
            ),
            None => Err("Member identity is unavailable — reload members first".into()),
        },
        ChatId::Channel(cid) => {
            match (input_channel(c, cid), resolve_input_peer_user(c, user_id)) {
                (Some(channel), Some(participant)) => tracked_rpc(
                    &mut c.link,
                    &mut c.pending_rpcs,
                    &functions::channels::EditBanned {
                        channel,
                        participant,
                        banned_rights: types::ChatBannedRights {
                            view_messages: true,
                            send_messages: false,
                            send_media: false,
                            send_stickers: false,
                            send_gifs: false,
                            send_games: false,
                            send_inline: false,
                            embed_links: false,
                            send_polls: false,
                            change_info: false,
                            invite_users: false,
                            pin_messages: false,
                            manage_topics: false,
                            send_photos: false,
                            send_videos: false,
                            send_roundvideos: false,
                            send_audios: false,
                            send_voices: false,
                            send_docs: false,
                            send_plain: false,
                            edit_rank: false,
                            send_reactions: false,
                            manage_linked_peers: false,
                            until_date: 0,
                        },
                    },
                    PendingRpc::RemoveGroupMember { chat, user_id },
                ),
                (None, _) => Err("Channel access hash is unavailable".into()),
                (_, None) => Err("Member identity is unavailable — reload members first".into()),
            }
        }
        _ => return,
    };

    if let Err(reason) = res {
        c.member_actions.busy = has_pending_mutations(&c.pending_rpcs, chat);
        c.member_actions.error = Some(reason);
    }
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

pub(crate) fn on_remove_member_result(
    c: &mut TelegramClient,
    chat: ChatId,
    user_id: i64,
    body: &[u8],
    now_ms: u64,
) {
    if enums::Updates::from_bytes(body).is_err() {
        fail_mutation(
            c,
            chat,
            "Unexpected member removal reply from Telegram".into(),
        );
        return;
    }
    sync::handle_updates_bytes(c, body, now_ms);
    if c.member_actions.chat == Some(chat) {
        let before = c.member_actions.members.len();
        c.member_actions.members.retain(|m| m.user_id != user_id);
        if c.member_actions.members.len() < before {
            c.member_actions.total_count = (c.member_actions.total_count - 1).max(0);
        }
        c.member_actions.error = None;
        c.member_actions.status_message = Some("Member removed from chat".into());
        c.member_actions.busy = has_pending_mutations(&c.pending_rpcs, chat);
    }
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

pub(crate) fn on_remove_member_error(c: &mut TelegramClient, chat: ChatId, err: &RpcErrorInfo) {
    fail_mutation(c, chat, format_rpc_error(err));
}

pub(crate) fn on_disconnect(c: &mut TelegramClient) {
    if c.member_actions.loading || c.member_actions.loading_more || c.member_actions.busy {
        c.member_actions.loading = false;
        c.member_actions.loading_more = false;
        c.member_actions.busy = false;
        c.member_actions.error = Some("Disconnected from Telegram".into());
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
    }
}

pub(crate) fn clear_state(c: &mut TelegramClient) {
    c.member_actions_search_seq = c.member_actions_search_seq.wrapping_add(1);
    c.member_actions = MemberActionsState::default();
    c.member_actions_user_cache.clear();
    c.member_actions_creator_id = None;
}

fn finish_load_error(c: &mut TelegramClient, message: String) {
    c.member_actions.loading = false;
    c.member_actions.loading_more = false;
    c.member_actions.error = Some(message);
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

fn fail_mutation(c: &mut TelegramClient, chat: ChatId, message: String) {
    if c.member_actions.chat == Some(chat) {
        c.member_actions.busy = has_pending_mutations(&c.pending_rpcs, chat);
        c.member_actions.error = Some(message);
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
    }
}

fn require_loaded_target(c: &mut TelegramClient, chat: ChatId) -> bool {
    if c.member_actions.chat != Some(chat) || !c.member_actions.loaded {
        set_error(c, "Wait for members to finish loading");
        return false;
    }
    true
}

fn require_mutation_target(c: &mut TelegramClient, chat: ChatId) -> bool {
    if !require_loaded_target(c, chat) {
        return false;
    }
    if c.member_actions.busy || has_pending_mutations(&c.pending_rpcs, chat) {
        set_error(c, "Wait for the previous member action to finish");
        return false;
    }
    true
}

fn set_error(c: &mut TelegramClient, message: &str) {
    c.member_actions.error = Some(message.to_owned());
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

fn member_rights(c: &TelegramClient, chat: ChatId) -> MemberRights {
    let (ChatId::Group(cid) | ChatId::Channel(cid)) = chat else {
        return MemberRights {
            can_invite: false,
            can_remove: false,
            is_creator: false,
        };
    };
    c.chats.get(&cid).map_or(
        MemberRights {
            can_invite: false,
            can_remove: false,
            is_creator: false,
        },
        |r| MemberRights {
            can_invite: r.can_invite_users,
            can_remove: r.can_remove_members,
            is_creator: r.is_creator,
        },
    )
}

fn decode_channel_participant(
    c: &TelegramClient,
    part: &enums::ChannelParticipant,
    rights: MemberRights,
) -> Option<GroupMemberEntry> {
    let (uid, role, rank, admin_can_edit) = match part {
        enums::ChannelParticipant::Creator(cr) => {
            (cr.user_id, GroupMemberRole::Creator, cr.rank.clone(), false)
        }
        enums::ChannelParticipant::Admin(ad) => (
            ad.user_id,
            GroupMemberRole::Admin,
            ad.rank.clone(),
            ad.can_edit,
        ),
        enums::ChannelParticipant::ChannelParticipant(m) => {
            (m.user_id, GroupMemberRole::Member, m.rank.clone(), false)
        }
        enums::ChannelParticipant::Self_(s) => {
            (s.user_id, GroupMemberRole::Member, s.rank.clone(), false)
        }
        _ => return None,
    };
    let (name, username) = user_display(c, uid);
    let removable = rights.can_remove
        && c.session.user_id != Some(uid)
        && match role {
            GroupMemberRole::Creator => false,
            GroupMemberRole::Admin => rights.is_creator || admin_can_edit,
            GroupMemberRole::Member => true,
        };
    Some(GroupMemberEntry {
        user_id: uid,
        name,
        username,
        role,
        rank: rank.unwrap_or_default(),
        removable,
    })
}

fn matches_query(query: &str, name: &str, username: Option<&str>) -> bool {
    if query.is_empty() {
        return true;
    }
    let needle = query.trim_start_matches('@').to_lowercase();
    name.to_lowercase().contains(&needle)
        || username.is_some_and(|u| u.to_lowercase().contains(&needle))
}

fn input_channel(c: &TelegramClient, channel_id: i64) -> Option<enums::InputChannel> {
    let rec = c.chats.get(&channel_id)?;
    if rec.access_hash == 0 {
        return None;
    }
    Some(enums::InputChannel::InputChannel(types::InputChannel {
        channel_id,
        access_hash: rec.access_hash,
    }))
}

fn cache_users(c: &mut TelegramClient, users: &[enums::User]) {
    for user in users {
        if let enums::User::User(u) = user
            && let Some(hash) = u.access_hash
            && hash != 0
        {
            c.member_actions_user_cache.insert(u.id, hash);
        }
    }
}

fn resolve_user_hash(c: &TelegramClient, user_id: i64) -> Option<i64> {
    c.member_actions_user_cache
        .get(&user_id)
        .copied()
        .filter(|&h| h != 0)
        .or_else(|| {
            c.users
                .get(&user_id)
                .map(|u| u.access_hash)
                .filter(|&h| h != 0)
        })
        .or_else(|| {
            c.contacts
                .iter()
                .find(|ct| ct.user_id == user_id)
                .map(|ct| ct.access_hash)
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
    if let Some(u) = c.users.get(&user_id) {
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
        return (name, u.username.clone());
    }
    if let Some(ct) = c.contacts.iter().find(|ct| ct.user_id == user_id) {
        return (ct.name.clone(), ct.username.clone());
    }
    (format!("User {user_id}"), None)
}

fn has_pending_loads(pending: &HashMap<i64, PendingRpc>, chat: ChatId, seq: u64) -> bool {
    pending
        .values()
        .any(|p| matches!(p, PendingRpc::SearchGroupMembers(q) if q.chat == chat && q.seq == seq))
}

fn has_pending_mutations(pending: &HashMap<i64, PendingRpc>, chat: ChatId) -> bool {
    pending.values().any(|p| {
        matches!(
            p,
            PendingRpc::InviteMembers { chat: target, .. }
                | PendingRpc::RemoveGroupMember { chat: target, .. }
                if *target == chat
        )
    })
}
