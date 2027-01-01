//! Client orchestration for invite link CRUD and pending join request review (`G06`).

use std::collections::{HashMap, HashSet};

use crangram_mtproto::RpcErrorInfo;
use crangram_tl::{
    TlDeserialize,
    api::{enums, functions, types},
};

use super::{PendingRpc, TelegramClient, format_rpc_error, sync, tracked_rpc};
use crate::{
    ChatId, ChatInviteLinkView, ChatInvitesState, CreateInviteLinkSpec, DirtySlices,
    EditInviteLinkSpec, JoinRequestDecision, PendingJoinRequestView, updates::peer_to_chat_id,
};

const INVITE_LINKS_LIMIT: i32 = 50;
const JOIN_REQUESTS_LIMIT: i32 = 50;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum InviteListKind {
    Active,
    Revoked,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum InvitePageMode {
    Replace,
    Append,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct EditInvitePending {
    pub(crate) chat: ChatId,
    pub(crate) revoking: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct DecideJoinRequestPending {
    review: crate::JoinRequestReview,
    pub(crate) chat: ChatId,
    pub(crate) user_id: i64,
    pub(crate) decision: JoinRequestDecision,
}

#[derive(Clone, Debug)]
pub(crate) struct DecideAllRequestsPending {
    review: crate::JoinRequestReview,
    pub(crate) chat: ChatId,
    link: Option<String>,
    pub(crate) decision: JoinRequestDecision,
}

pub(crate) fn handle_load_chat_invites(c: &mut TelegramClient, chat: ChatId) {
    if matches!(chat, ChatId::User(_) | ChatId::Secret(_)) {
        return;
    }
    cancel_request_pages(&mut c.pending_rpcs);
    let busy = has_pending_mutations(&c.pending_rpcs, chat);
    let ready = c.link.is_ready();
    let peer = c.input_peer_for(chat);
    let state = c
        .chat_invites
        .get_or_insert_with(|| ChatInvitesState::for_chat(chat));
    if state.chat != chat {
        *state = ChatInvitesState::for_chat(chat);
        c.invite_requester_cache.clear();
    }
    state.busy = busy;
    state.request_page = None;
    if !ready {
        state.loading = false;
        state.error = Some("Reconnect to load invite links".into());
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
        return;
    }
    let Some(peer) = peer else {
        state.loading = false;
        state.error = Some("Chat peer is unavailable for invite links".into());
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
        return;
    };
    state.loading = true;
    state.error = None;
    state.status_message = None;

    let mut first_error: Option<String> = None;
    for (revoked, kind) in [
        (false, InviteListKind::Active),
        (true, InviteListKind::Revoked),
    ] {
        let req = functions::messages::GetExportedChatInvites {
            revoked,
            peer: peer.clone(),
            admin_id: enums::InputUser::Self_(types::InputUserSelf),
            offset_date: None,
            offset_link: None,
            limit: INVITE_LINKS_LIMIT,
        };
        if let Err(reason) = tracked_rpc(
            &mut c.link,
            &mut c.pending_rpcs,
            &req,
            PendingRpc::GetExportedChatInvites {
                chat,
                kind,
                mode: InvitePageMode::Replace,
            },
        ) {
            first_error.get_or_insert(reason);
        }
    }

    if let Err(reason) = load_requests(c, chat, peer, None) {
        first_error.get_or_insert(reason);
    }

    if let Some(state) = c.chat_invites.as_mut()
        && state.chat == chat
    {
        state.loading = has_pending_loads(&c.pending_rpcs, chat);
        state.loading_more = false;
        state.error = first_error;
    }
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

pub(crate) fn handle_load_more_invite_links(
    c: &mut TelegramClient,
    chat: ChatId,
    kind: InviteListKind,
) {
    if !c.link.is_ready() {
        set_invites_error(c, chat, "Reconnect to load more invite links".into());
        return;
    }
    let Some(peer) = c.input_peer_for(chat) else {
        set_invites_error(c, chat, "Chat peer is unavailable for invite links".into());
        return;
    };
    let cursor = c
        .chat_invites
        .as_ref()
        .filter(|s| s.chat == chat)
        .and_then(|state| {
            let (has_more, list) = match kind {
                InviteListKind::Active => (state.has_more_active, &state.active_links),
                InviteListKind::Revoked => (state.has_more_revoked, &state.revoked_links),
            };
            if !has_more {
                return None;
            }
            list.last().map(|last| (last.date, last.link.clone()))
        });
    let Some((offset_date, offset_link)) = cursor else {
        return;
    };
    if has_pending_loads(&c.pending_rpcs, chat) {
        return;
    }

    let req = functions::messages::GetExportedChatInvites {
        revoked: kind == InviteListKind::Revoked,
        peer,
        admin_id: enums::InputUser::Self_(types::InputUserSelf),
        offset_date: Some(offset_date),
        offset_link: Some(offset_link),
        limit: INVITE_LINKS_LIMIT,
    };
    if let Some(state) = c.chat_invites.as_mut()
        && state.chat == chat
    {
        state.loading_more = true;
        state.error = None;
    }
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::GetExportedChatInvites {
            chat,
            kind,
            mode: InvitePageMode::Append,
        },
    ) {
        set_invites_error(c, chat, reason);
        return;
    }
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

pub(crate) fn handle_review_invite_requests(
    c: &mut TelegramClient,
    chat: ChatId,
    link: Option<String>,
) {
    let Some(state) = c
        .chat_invites
        .as_mut()
        .filter(|s| s.chat == chat && !s.busy)
    else {
        return;
    };
    if let Some(url) = &link
        && (url.is_empty()
            || !state
                .active_links
                .iter()
                .any(|invite| !invite.revoked && &invite.link == url))
    {
        return;
    }
    state.request_link = link;
    state.request_query.clear();
    state.status_message = None;
    replace_request_page(c, chat);
}

pub(crate) fn handle_search_join_requests(c: &mut TelegramClient, chat: ChatId, query: String) {
    let Some(state) = c.chat_invites.as_mut().filter(|s| s.chat == chat) else {
        return;
    };
    // A delayed name search from the previous tab must not replace an invite queue.
    if state.request_link.is_some() {
        return;
    }
    let term = query.trim();
    if state.request_query == term && (state.error.is_none() || state.loading) {
        return;
    }
    if term.len() == query.len() {
        state.request_query = query;
    } else {
        term.clone_into(&mut state.request_query);
    }
    state.status_message = None;
    replace_request_page(c, chat);
}

fn replace_request_page(c: &mut TelegramClient, chat: ChatId) {
    let Some(state) = c.chat_invites.as_mut().filter(|s| s.chat == chat) else {
        return;
    };
    state.request_page = None;
    state.pending_requests.clear();
    state.pending_requests_total = 0;
    state.has_more_requests = false;
    state.loading = true;
    state.loading_more = false;
    state.error = None;
    cancel_request_pages(&mut c.pending_rpcs);
    if !c.link.is_ready() {
        set_invites_error(c, chat, "Reconnect to search join requests".into());
        return;
    }
    let Some(peer) = c.input_peer_for(chat) else {
        set_invites_error(c, chat, "Chat peer is unavailable for join requests".into());
        return;
    };
    if let Err(reason) = load_requests(c, chat, peer, None) {
        set_invites_error(c, chat, reason);
        return;
    }
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

fn pending_request_page(pending: &HashMap<i64, PendingRpc>, chat: ChatId) -> Option<i64> {
    pending.iter().find_map(|(&id, rpc)| match rpc {
        PendingRpc::GetChatInviteImporters { chat: owner, .. } if *owner == chat => Some(id),
        _ => None,
    })
}

// Retire the old read even when an earlier query repeats.
fn cancel_request_pages(pending: &mut HashMap<i64, PendingRpc>) {
    pending.retain(|_, rpc| !matches!(rpc, PendingRpc::GetChatInviteImporters { .. }));
}

fn load_requests(
    c: &mut TelegramClient,
    chat: ChatId,
    peer: enums::InputPeer,
    cursor: Option<(i32, enums::InputUser)>,
) -> Result<(), String> {
    let (offset_date, offset_user, mode) = match cursor {
        Some((date, user)) => (date, user, InvitePageMode::Append),
        None => (
            0,
            enums::InputUser::Empty(types::InputUserEmpty),
            InvitePageMode::Replace,
        ),
    };
    let Some(queue) = c.chat_invites.as_ref().filter(|s| s.chat == chat) else {
        return Err("The request list has closed".into());
    };
    let req = functions::messages::GetChatInviteImporters {
        requested: true,
        subscription_expired: false,
        peer,
        link: queue.request_link.clone(),
        q: (queue.request_link.is_none() && !queue.request_query.is_empty())
            .then(|| queue.request_query.clone()),
        offset_date,
        offset_user,
        limit: JOIN_REQUESTS_LIMIT,
    };
    tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::GetChatInviteImporters { chat, mode },
    )
    .map(|_| ())
}

pub(crate) fn handle_load_more_join_requests(c: &mut TelegramClient, chat: ChatId) {
    if !c.link.is_ready() {
        set_invites_error(c, chat, "Reconnect to load more join requests".into());
        return;
    }
    let Some(peer) = c.input_peer_for(chat) else {
        set_invites_error(c, chat, "Chat peer is unavailable for join requests".into());
        return;
    };
    let cursor = c
        .chat_invites
        .as_ref()
        .filter(|s| s.chat == chat && s.has_more_requests && !s.busy)
        .and_then(|state| state.pending_requests.last().map(|r| (r.date, r.user_id)));
    let Some((offset_date, last_user_id)) = cursor else {
        return;
    };
    if has_pending_loads(&c.pending_rpcs, chat) {
        return;
    }
    let Some(offset_user) = resolve_requester_user(c, last_user_id) else {
        set_invites_error(
            c,
            chat,
            "Unable to resolve join-request cursor user — refresh the list".into(),
        );
        return;
    };

    if let Some(state) = c.chat_invites.as_mut() {
        state.loading_more = true;
        state.error = None;
    }
    if let Err(reason) = load_requests(c, chat, peer, Some((offset_date, offset_user))) {
        set_invites_error(c, chat, reason);
        return;
    }
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

// A member may invite people without the right to approve requests. Only a
// full chat or channel record can revoke an already open administration panel.
pub(super) fn refresh_approval(c: &mut TelegramClient, chat: ChatId, record: &enums::Chat) {
    if !c
        .chat_invites
        .as_ref()
        .is_some_and(|panel| panel.chat == chat)
    {
        return;
    }
    let allowed = match record {
        enums::Chat::Chat(g) => {
            !g.left
                && !g.deactivated
                && (g.creator || g.admin_rights.as_ref().is_some_and(|r| r.invite_users))
        }
        enums::Chat::Channel(g) if !g.min => {
            !g.left && (g.creator || g.admin_rights.as_ref().is_some_and(|r| r.invite_users))
        }
        enums::Chat::Forbidden(_)
        | enums::Chat::ChannelForbidden(_)
        | enums::Chat::CommunityForbidden(_) => false,
        _ => return,
    };
    if !allowed {
        handle_close_chat_invites(c);
    }
}

pub(crate) fn handle_close_chat_invites(c: &mut TelegramClient) {
    cancel_request_pages(&mut c.pending_rpcs);
    c.chat_invites = None;
    c.invite_requester_cache.clear();
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

pub(crate) fn on_exported_invites_result(
    c: &mut TelegramClient,
    chat: ChatId,
    kind: InviteListKind,
    mode: InvitePageMode,
    body: &[u8],
) {
    let Ok(data) = types::messages::ExportedChatInvites::from_bytes(body) else {
        set_invites_error(
            c,
            chat,
            "Unexpected invite links reply from Telegram".into(),
        );
        return;
    };
    sync::ingest_users_chats(c, &data.users, &[]);
    let links: Vec<ChatInviteLinkView> = data
        .invites
        .iter()
        .filter_map(decode_exported_invite)
        .collect();
    if let Some(state) = c.chat_invites.as_mut()
        && state.chat == chat
    {
        let page_non_empty = !links.is_empty();
        let (target_list, has_more_slot) = match kind {
            InviteListKind::Active => (&mut state.active_links, &mut state.has_more_active),
            InviteListKind::Revoked => (&mut state.revoked_links, &mut state.has_more_revoked),
        };
        let prev_len = target_list.len();
        match mode {
            InvitePageMode::Replace => {
                *target_list = links;
            }
            InvitePageMode::Append => {
                for link in links {
                    if !target_list
                        .iter()
                        .any(|existing| existing.link == link.link)
                    {
                        target_list.push(link);
                    }
                }
            }
        }
        let made_progress = mode == InvitePageMode::Replace || target_list.len() > prev_len;
        *has_more_slot = page_non_empty && made_progress && (target_list.len() as i32) < data.count;
        let still_loading = has_pending_loads(&c.pending_rpcs, chat);
        state.loading = still_loading && mode == InvitePageMode::Replace;
        state.loading_more = still_loading && mode == InvitePageMode::Append;
        state.error = None;
    }
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

pub(crate) fn on_invite_importers_result(
    c: &mut TelegramClient,
    chat: ChatId,
    mode: InvitePageMode,
    request_id: i64,
    body: &[u8],
) {
    let Ok(data) = types::messages::ChatInviteImporters::from_bytes(body) else {
        set_invites_error(
            c,
            chat,
            "Unexpected join requests reply from Telegram".into(),
        );
        return;
    };
    cache_requester_users(c, &data.users);
    sync::ingest_users_chats(c, &data.users, &[]);
    let requests: Vec<PendingJoinRequestView> = data
        .importers
        .iter()
        .filter(|imp| imp.requested)
        .map(|imp| {
            let (name, username) = requester_display(c, imp.user_id);
            PendingJoinRequestView {
                user_id: imp.user_id,
                name,
                username,
                about: imp.about.clone(),
                date: imp.date,
                via_chatlist: imp.via_chatlist,
            }
        })
        .collect();
    if let Some(state) = c.chat_invites.as_mut()
        && state.chat == chat
    {
        state.request_page = Some(request_id);
        let page_non_empty = !requests.is_empty();
        let prev_len = state.pending_requests.len();
        match mode {
            InvitePageMode::Replace => {
                state.pending_requests = requests;
            }
            InvitePageMode::Append => {
                let mut seen: HashSet<_> = state
                    .pending_requests
                    .iter()
                    .map(|row| row.user_id)
                    .collect();
                state
                    .pending_requests
                    .extend(requests.into_iter().filter(|row| seen.insert(row.user_id)));
            }
        }
        let made_progress =
            mode == InvitePageMode::Replace || state.pending_requests.len() > prev_len;
        state.pending_requests_total = data.count.max(state.pending_requests.len() as i32);
        if let Some(link) = &state.request_link
            && let Some(invite) = state
                .active_links
                .iter_mut()
                .find(|item| item.link == *link)
        {
            invite.requested = state.pending_requests_total;
        }
        state.has_more_requests =
            page_non_empty && made_progress && (state.pending_requests.len() as i32) < data.count;
        let still_loading = has_pending_loads(&c.pending_rpcs, chat);
        state.loading = still_loading && mode == InvitePageMode::Replace;
        state.loading_more = still_loading && mode == InvitePageMode::Append;
        state.error = None;
    }
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

pub(crate) fn handle_create_invite_link(c: &mut TelegramClient, spec: CreateInviteLinkSpec) {
    let chat = spec.chat;
    if let Err(msg) = validate_invite_params(spec.request_needed, spec.usage_limit) {
        set_invites_error(c, chat, msg);
        return;
    }
    if !c.link.is_ready() {
        set_invites_error(c, chat, "Reconnect to create an invite link".into());
        return;
    }
    let Some(peer) = c.input_peer_for(chat) else {
        set_invites_error(c, chat, "Chat peer is unavailable".into());
        return;
    };
    let state = c
        .chat_invites
        .get_or_insert_with(|| ChatInvitesState::for_chat(chat));
    state.busy = true;
    state.error = None;
    state.status_message = None;

    let title = spec
        .title
        .map(|t| t.trim().to_owned())
        .filter(|t| !t.is_empty());
    let req = functions::messages::ExportChatInvite {
        legacy_revoke_permanent: false,
        request_needed: spec.request_needed,
        peer,
        expire_date: spec.expire_date,
        usage_limit: if spec.request_needed {
            None
        } else {
            spec.usage_limit
        },
        title,
        subscription_pricing: None,
    };
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::ExportChatInvite { chat },
    ) {
        set_invites_error(c, chat, reason);
        return;
    }
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

pub(crate) fn on_export_invite_result(c: &mut TelegramClient, chat: ChatId, body: &[u8]) {
    let Ok(invite) = enums::ExportedChatInvite::from_bytes(body) else {
        set_invites_error(
            c,
            chat,
            "Unexpected create invite reply from Telegram".into(),
        );
        return;
    };
    let Some(view) = decode_exported_invite(&invite) else {
        set_invites_error(c, chat, "Telegram returned no invite URL".into());
        return;
    };
    if let Some(info) = c.chat_info.as_mut()
        && info.chat == chat
        && info.invite_link.is_none()
    {
        info.invite_link = Some(view.link.clone());
    }
    if let Some(state) = c.chat_invites.as_mut()
        && state.chat == chat
    {
        upsert_link(&mut state.active_links, view);
        state.busy = has_pending_mutations(&c.pending_rpcs, chat);
        state.error = None;
        state.status_message = Some("Invite link created".into());
    }
    c.status_banner = Some("Invite link created".into());
    c.mark_dirty_slices(DirtySlices::CHAT_INFO.union(DirtySlices::BANNER));
}

pub(crate) fn handle_edit_invite_link(c: &mut TelegramClient, spec: EditInviteLinkSpec) {
    let chat = spec.chat;
    if !spec.revoke
        && let Err(msg) = validate_invite_params(spec.request_needed, spec.usage_limit)
    {
        set_invites_error(c, chat, msg);
        return;
    }
    if !c.link.is_ready() {
        set_invites_error(c, chat, "Reconnect to update invite link".into());
        return;
    }
    let Some(peer) = c.input_peer_for(chat) else {
        set_invites_error(c, chat, "Chat peer is unavailable".into());
        return;
    };
    if let Some(state) = c.chat_invites.as_mut()
        && state.chat == chat
    {
        state.busy = true;
        state.error = None;
        state.status_message = None;
    }
    let title = spec
        .title
        .map(|t| t.trim().to_owned())
        .filter(|t| !t.is_empty());
    let req = functions::messages::EditExportedChatInvite {
        revoked: spec.revoke,
        peer,
        link: spec.link,
        expire_date: spec.expire_date,
        usage_limit: if spec.request_needed {
            None
        } else {
            spec.usage_limit
        },
        request_needed: (!spec.revoke).then_some(spec.request_needed),
        title,
    };
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::EditExportedChatInvite(EditInvitePending {
            chat,
            revoking: spec.revoke,
        }),
    ) {
        set_invites_error(c, chat, reason);
        return;
    }
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

pub(crate) fn on_edit_invite_result(
    c: &mut TelegramClient,
    pending: EditInvitePending,
    body: &[u8],
) {
    let EditInvitePending { chat, revoking } = pending;
    let Ok(resp) = enums::messages::ExportedChatInvite::from_bytes(body) else {
        set_invites_error(c, chat, "Unexpected edit invite reply from Telegram".into());
        return;
    };
    let (primary, replacement) = match resp {
        enums::messages::ExportedChatInvite::ExportedChatInvite(data) => {
            sync::ingest_users_chats(c, &data.users, &[]);
            (decode_exported_invite(&data.invite), None)
        }
        enums::messages::ExportedChatInvite::Replaced(data) => {
            sync::ingest_users_chats(c, &data.users, &[]);
            (
                decode_exported_invite(&data.invite),
                decode_exported_invite(&data.new_invite),
            )
        }
    };
    if let Some(state) = c.chat_invites.as_mut()
        && state.chat == chat
    {
        if let Some(updated) = primary {
            if updated.revoked {
                state.active_links.retain(|l| l.link != updated.link);
                upsert_link(&mut state.revoked_links, updated);
            } else {
                state.revoked_links.retain(|l| l.link != updated.link);
                upsert_link(&mut state.active_links, updated);
            }
        }
        if let Some(new_link) = replacement {
            if let Some(info) = c.chat_info.as_mut()
                && info.chat == chat
            {
                info.invite_link = Some(new_link.link.clone());
            }
            upsert_link(&mut state.active_links, new_link);
        }
        state.busy = has_pending_mutations(&c.pending_rpcs, chat);
        state.error = None;
        state.status_message = Some(if revoking {
            "Invite link revoked".into()
        } else {
            "Invite link updated".into()
        });
    }
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

pub(crate) fn handle_delete_revoked_link(c: &mut TelegramClient, chat: ChatId, link: String) {
    if !c.link.is_ready() {
        set_invites_error(c, chat, "Reconnect to delete invite link".into());
        return;
    }
    let Some(peer) = c.input_peer_for(chat) else {
        set_invites_error(c, chat, "Chat peer is unavailable".into());
        return;
    };
    if let Some(state) = c.chat_invites.as_mut()
        && state.chat == chat
    {
        state.busy = true;
        state.error = None;
        state.status_message = None;
    }
    let req = functions::messages::DeleteExportedChatInvite {
        peer,
        link: link.clone(),
    };
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::DeleteExportedChatInvite { chat, link },
    ) {
        set_invites_error(c, chat, reason);
        return;
    }
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

pub(crate) fn on_delete_invite_result(
    c: &mut TelegramClient,
    chat: ChatId,
    link: &str,
    body: &[u8],
) {
    if !matches!(bool::from_bytes(body), Ok(true)) {
        set_invites_error(c, chat, "Telegram declined deleting the invite link".into());
        return;
    }
    if let Some(state) = c.chat_invites.as_mut()
        && state.chat == chat
    {
        state.revoked_links.retain(|l| l.link != link);
        state.active_links.retain(|l| l.link != link);
        state.busy = has_pending_mutations(&c.pending_rpcs, chat);
        state.error = None;
        state.status_message = Some("Revoked link deleted".into());
    }
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

pub(crate) fn handle_decide_join_request(
    c: &mut TelegramClient,
    chat: ChatId,
    user_id: i64,
    decision: JoinRequestDecision,
) {
    if !c.link.is_ready() {
        set_invites_error(c, chat, "Reconnect to review join requests".into());
        return;
    }
    let Some(peer) = c.input_peer_for(chat) else {
        set_invites_error(c, chat, "Chat peer is unavailable".into());
        return;
    };
    let Some(state) = c.chat_invites.as_ref().filter(|s| {
        s.chat == chat
            && s.can_review_requests()
            && s.pending_requests.iter().any(|row| row.user_id == user_id)
    }) else {
        return;
    };
    let review = state.request_review();
    let Some(input_user) = resolve_requester_user(c, user_id) else {
        set_invites_error(
            c,
            chat,
            "Requester identity is unavailable — refresh join requests and retry".into(),
        );
        return;
    };
    if let Some(state) = c.chat_invites.as_mut()
        && state.chat == chat
    {
        state.busy = true;
        state.error = None;
        state.status_message = None;
    }
    let req = functions::messages::HideChatJoinRequest {
        approved: decision == JoinRequestDecision::Approve,
        peer,
        user_id: input_user,
    };
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::HideChatJoinRequest(Box::new(DecideJoinRequestPending {
            review,
            chat,
            user_id,
            decision,
        })),
    ) {
        set_invites_error(c, chat, reason);
        return;
    }
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

// Telegram can return a fresh queue in the same update batch as a decision.
// Never subtract a second time from a replacement page or clear a reopened list.
fn decision_queue<'a>(
    c: &'a mut TelegramClient,
    chat: ChatId,
    review: crate::JoinRequestReview,
    body: &[u8],
    now_ms: u64,
) -> Option<&'a mut crate::ChatInvitesState> {
    let Ok(updates) = enums::Updates::from_bytes(body) else {
        set_invites_error(c, chat, "Telegram did not confirm the decision".into());
        return None;
    };
    let previous_read = pending_request_page(&c.pending_rpcs, chat);
    sync::process_updates(c, updates, now_ms);
    let state = c.chat_invites.as_mut().filter(|s| s.chat == chat)?;
    state.busy = has_pending_mutations(&c.pending_rpcs, chat);
    if state.request_review() == review {
        return c.chat_invites.as_mut();
    }
    // A page requested before this receipt can predate the decision. A read
    // started by the receipt's own updates is already current.
    let next_read = pending_request_page(&c.pending_rpcs, chat);
    if next_read.is_some() && next_read != previous_read {
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
    } else {
        replace_request_page(c, chat);
    }
    None
}

pub(crate) fn on_decide_join_request_result(
    c: &mut TelegramClient,
    pending: DecideJoinRequestPending,
    body: &[u8],
    now_ms: u64,
) {
    if let Some(state) = decision_queue(c, pending.chat, pending.review, body, now_ms) {
        let before = state.pending_requests.len();
        state
            .pending_requests
            .retain(|r| r.user_id != pending.user_id);
        if state.pending_requests.len() < before {
            state.pending_requests_total = state.pending_requests_total.saturating_sub(1);
            if let Some(link) = &state.request_link
                && let Some(invite) = state
                    .active_links
                    .iter_mut()
                    .find(|item| item.link == *link)
            {
                invite.requested = state.pending_requests_total;
            }
        }
        state.error = None;
        state.status_message = Some(match pending.decision {
            JoinRequestDecision::Approve => "Join request approved".into(),
            JoinRequestDecision::Decline => "Join request declined".into(),
        });
        // A reviewed requester can no longer serve as the cursor for the remaining list.
        if before == 1
            && state.pending_requests.is_empty()
            && state.has_more_requests
            && !state.loading
            && !state.loading_more
        {
            replace_request_page(c, pending.chat);
            return;
        }
    }
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

pub(crate) fn handle_decide_all_join_requests(
    c: &mut TelegramClient,
    chat: ChatId,
    link: Option<String>,
    decision: JoinRequestDecision,
    review: crate::JoinRequestReview,
) {
    // Telegram cannot limit a bulk decision by name. Never broaden an invite decision.
    if !c.chat_invites.as_ref().is_some_and(|s| {
        s.chat == chat
            && s.request_query.is_empty()
            && s.request_link == link
            && s.request_review() == review
            && s.can_review_requests()
    }) {
        return;
    }
    if !c.link.is_ready() {
        set_invites_error(c, chat, "Reconnect to review join requests".into());
        return;
    }
    let Some(peer) = c.input_peer_for(chat) else {
        set_invites_error(c, chat, "Chat peer is unavailable".into());
        return;
    };
    if let Some(state) = c.chat_invites.as_mut()
        && state.chat == chat
    {
        state.busy = true;
        state.error = None;
        state.status_message = None;
    }
    let req = functions::messages::HideAllChatJoinRequests {
        approved: decision == JoinRequestDecision::Approve,
        peer,
        link,
    };
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::HideAllChatJoinRequests(Box::new(DecideAllRequestsPending {
            review,
            chat,
            decision,
            link: req.link.clone(),
        })),
    ) {
        set_invites_error(c, chat, reason);
        return;
    }
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

pub(crate) fn on_decide_all_requests_result(
    c: &mut TelegramClient,
    pending: DecideAllRequestsPending,
    body: &[u8],
    now_ms: u64,
) {
    if let Some(state) = decision_queue(c, pending.chat, pending.review, body, now_ms) {
        state.request_page = None;
        state.pending_requests.clear();
        state.pending_requests_total = 0;
        state.has_more_requests = false;
        for invite in &mut state.active_links {
            if pending
                .link
                .as_ref()
                .is_none_or(|link| invite.link == *link)
            {
                invite.requested = 0;
            }
        }
        state.error = None;
        state.status_message = Some(match (pending.decision, pending.link.is_some()) {
            (JoinRequestDecision::Approve, true) => "Approved requests for this invite".into(),
            (JoinRequestDecision::Decline, true) => "Declined requests for this invite".into(),
            (JoinRequestDecision::Approve, false) => "Approved all pending join requests".into(),
            (JoinRequestDecision::Decline, false) => "Declined all pending join requests".into(),
        });
    }
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

pub(crate) fn on_invite_rpc_error(c: &mut TelegramClient, chat: ChatId, err: &RpcErrorInfo) {
    if matches!(
        err.message.as_str(),
        "CHAT_ADMIN_REQUIRED" | "CHANNEL_PRIVATE" | "USER_BANNED_IN_CHANNEL"
    ) && c
        .chat_invites
        .as_ref()
        .is_some_and(|panel| panel.chat == chat)
    {
        // Telegram can reject a decision before the new rights arrive in a chat update.
        handle_close_chat_invites(c);
        return;
    }
    set_invites_error(c, chat, format_rpc_error(err));
}

pub(crate) fn on_update_pending_join_requests(
    c: &mut TelegramClient,
    update: &types::UpdatePendingJoinRequests,
) {
    let chat = peer_to_chat_id(&update.peer);
    if let Some(state) = c.chat_invites.as_mut()
        && state.chat == chat
    {
        if state.request_query.is_empty() && state.request_link.is_none() {
            state.pending_requests_total = update.requests_pending.max(0);
        }
        state.request_page = None;
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
        if c.link.is_ready() {
            replace_request_page(c, chat);
        }
    }
}

pub(crate) fn on_disconnect(c: &mut TelegramClient) {
    if let Some(state) = c.chat_invites.as_mut()
        && (state.request_page.is_some() || state.loading || state.loading_more || state.busy)
    {
        state.request_page = None;
        state.loading = false;
        state.loading_more = false;
        state.busy = false;
        state.error = Some("Disconnected from Telegram".into());
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
    }
}

pub(crate) fn clear_state(c: &mut TelegramClient) {
    cancel_request_pages(&mut c.pending_rpcs);
    c.chat_invites = None;
    c.invite_requester_cache.clear();
}

fn validate_invite_params(request_needed: bool, usage_limit: Option<i32>) -> Result<(), String> {
    if request_needed && usage_limit.is_some() {
        return Err("Telegram does not allow combining join approval with a usage limit".into());
    }
    if let Some(limit) = usage_limit
        && limit <= 0
    {
        return Err("Usage limit must be at least 1".into());
    }
    Ok(())
}

fn set_invites_error(c: &mut TelegramClient, chat: ChatId, message: String) {
    if let Some(state) = c.chat_invites.as_mut()
        && state.chat == chat
    {
        let still_loading = has_pending_loads(&c.pending_rpcs, chat);
        state.loading = still_loading;
        if !still_loading {
            state.loading_more = false;
        }
        state.busy = has_pending_mutations(&c.pending_rpcs, chat);
        state.error = Some(message);
    }
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

fn decode_exported_invite(invite: &enums::ExportedChatInvite) -> Option<ChatInviteLinkView> {
    match invite {
        enums::ExportedChatInvite::ChatInviteExported(data) => Some(ChatInviteLinkView {
            link: data.link.clone(),
            title: data.title.clone(),
            admin_id: data.admin_id,
            date: data.date,
            expire_date: data.expire_date,
            usage_limit: data.usage_limit,
            usage: data.usage.unwrap_or(0),
            requested: data.requested.unwrap_or(0),
            revoked: data.revoked,
            permanent: data.permanent,
            request_needed: data.request_needed,
        }),
        enums::ExportedChatInvite::ChatInvitePublicJoinRequests(_) => None,
    }
}

fn upsert_link(list: &mut Vec<ChatInviteLinkView>, item: ChatInviteLinkView) {
    if let Some(existing) = list.iter_mut().find(|l| l.link == item.link) {
        *existing = item;
    } else {
        list.insert(0, item);
    }
}

fn cache_requester_users(c: &mut TelegramClient, users: &[enums::User]) {
    for user in users {
        if let enums::User::User(u) = user
            && let Some(hash) = u.access_hash
            && hash != 0
        {
            c.invite_requester_cache.insert(
                u.id,
                enums::InputUser::InputUser(types::InputUser {
                    user_id: u.id,
                    access_hash: hash,
                }),
            );
        }
    }
}

fn resolve_requester_user(c: &TelegramClient, user_id: i64) -> Option<enums::InputUser> {
    if let Some(cached) = c.invite_requester_cache.get(&user_id) {
        return Some(cached.clone());
    }
    let hash = c
        .users
        .get(&user_id)
        .map(|u| u.access_hash)
        .filter(|&h| h != 0)?;
    Some(enums::InputUser::InputUser(types::InputUser {
        user_id,
        access_hash: hash,
    }))
}

fn requester_display(c: &TelegramClient, user_id: i64) -> (String, Option<String>) {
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

fn has_pending_loads(pending_rpcs: &HashMap<i64, PendingRpc>, chat: ChatId) -> bool {
    pending_rpcs.values().any(|p| {
        matches!(
            p,
            PendingRpc::GetExportedChatInvites { chat: target, .. }
                | PendingRpc::GetChatInviteImporters { chat: target, .. }
                if *target == chat
        )
    })
}

fn has_pending_mutations(pending_rpcs: &HashMap<i64, PendingRpc>, chat: ChatId) -> bool {
    pending_rpcs.values().any(|p| {
        matches!(
            p,
            PendingRpc::ExportChatInvite { chat: target }
                | PendingRpc::DeleteExportedChatInvite { chat: target, .. }
                if *target == chat
        ) || matches!(
            p,
            PendingRpc::EditExportedChatInvite(pending) if pending.chat == chat
        ) || matches!(
            p,
            PendingRpc::HideChatJoinRequest(pending) if pending.chat == chat
        ) || matches!(
            p,
            PendingRpc::HideAllChatJoinRequests(pending) if pending.chat == chat
        )
    })
}
