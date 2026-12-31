//! Global message search keeps local matches while each remote page loads.
mod public_posts;
use std::{collections::HashSet, sync::Arc};

use crangram_tl::{
    TlDeserialize,
    api::{enums, functions, types},
};
use cranpose_services::unix_time_secs;
pub(super) use public_posts::{allowance, confirm, failed};

use super::{PendingRpc, TelegramClient, chat_tools, expressions, messaging, sync};
use crate::{
    AuthStage, ChatId, DialogSummary, DirtySlices, GlobalCursor, GlobalFilters, GlobalHit,
    GlobalSearch, SearchPeers, SearchPhase,
    updates::{extract_chat_message, message_date, message_preview},
};

const PAGE_SIZE: i32 = 20;

pub(super) fn start(c: &mut TelegramClient, query: String, filters: GlobalFilters) {
    c.pending_rpcs.retain(|_, rpc| {
        !matches!(
            rpc,
            PendingRpc::SearchGlobal | PendingRpc::CheckPublicPostSearch
        )
    });
    c.dialog_search = GlobalSearch {
        query: query.trim().to_owned(),
        filters,
        ..GlobalSearch::default()
    };
    c.search_results.clear();
    c.mark_dirty_slices(DirtySlices::DIALOGS);
    if c.dialog_search.query.is_empty() {
        return;
    }
    if filters.peers == SearchPeers::PublicPosts {
        if filters != GlobalFilters::public_posts()
            || crate::TelegramDeepLink::is_telegram_url(&c.dialog_search.query)
        {
            c.dialog_search.phase = SearchPhase::Failed;
            return;
        }
        if public_posts::hashtag(&c.dialog_search.query).is_some() {
            request(c);
        } else if online(c) {
            public_posts::check(c);
        }
        return;
    }
    if !filters.dates.valid() {
        c.dialog_search.phase = SearchPhase::Failed;
        return;
    }
    let lower = c.dialog_search.query.to_lowercase();
    c.search_results.extend(
        c.dialogs
            .values()
            .filter(|d| filters.includes_dialog(d) && d.matches_search(&lower))
            .cloned(),
    );
    c.search_results.sort_by_key(|d| {
        (
            core::cmp::Reverse(d.pinned),
            core::cmp::Reverse(d.last_date),
            d.id.stable_key(),
        )
    });

    request(c);
}

pub(super) fn more(c: &mut TelegramClient, cursor: GlobalCursor) {
    if c.dialog_search.next == Some(cursor) && c.dialog_search.phase != SearchPhase::Loading {
        request(c);
    }
}

fn online(c: &mut TelegramClient) -> bool {
    c.mark_dirty_slices(DirtySlices::DIALOGS);
    if !c.link.is_ready() || !matches!(c.auth_stage, AuthStage::Authorized) {
        c.dialog_search.phase = SearchPhase::Offline;
        return false;
    }
    true
}

fn request(c: &mut TelegramClient) {
    if !online(c) {
        return;
    }
    let filters = c.dialog_search.filters;
    let (offset_rate, offset_peer, offset_id) = if let Some(cursor) = c.dialog_search.next {
        let Some(peer) = c.input_peer_for(cursor.chat) else {
            c.dialog_search.phase = SearchPhase::Failed;
            return;
        };
        (cursor.rate, peer, cursor.message_id)
    } else {
        (0, enums::InputPeer::Empty(types::InputPeerEmpty), 0)
    };
    if filters.peers == SearchPeers::PublicPosts {
        public_posts::request_page(c, offset_rate, offset_peer, offset_id);
        return;
    }
    let req = functions::messages::SearchGlobal {
        broadcasts_only: filters.peers == SearchPeers::Channels,
        groups_only: filters.peers == SearchPeers::Groups,
        users_only: filters.peers == SearchPeers::People,
        folder_id: filters.folder_id(),
        community: None,
        q: c.dialog_search.query.clone(),
        filter: filters.kind.telegram(),
        min_date: filters.dates.min_date(),
        max_date: filters.dates.max_date(),
        offset_rate,
        offset_peer,
        offset_id,
        limit: PAGE_SIZE,
    };
    c.dialog_search.phase = sync::send_directory_search(c, &req, PendingRpc::SearchGlobal);
}

pub(super) fn receive(c: &mut TelegramClient, body: &[u8]) {
    let Ok(resp) = enums::messages::Messages::from_bytes(body) else {
        sync::directory_error(c, &PendingRpc::SearchGlobal);
        return;
    };
    c.dialog_search.phase = SearchPhase::Ready;
    c.mark_dirty_slices(DirtySlices::DIALOGS);
    let previous = c.dialog_search.next.take();
    let (messages, chats, users, span) = match resp {
        enums::messages::Messages::Messages(m) => (m.messages, m.chats, m.users, None),
        enums::messages::Messages::Slice(m) => (
            m.messages,
            m.chats,
            m.users,
            Some((m.count, m.inexact, m.next_rate)),
        ),
        enums::messages::Messages::ChannelMessages(m) => (
            m.messages,
            m.chats,
            m.users,
            Some((m.count, m.inexact, None)),
        ),
        enums::messages::Messages::NotModified(_) => return,
    };
    sync::ingest_users_chats(c, &users, &chats);
    let old_count = c.dialog_search.hits.len();
    let mut known: HashSet<_> = c
        .dialog_search
        .hits
        .iter()
        .map(|h| (h.dialog.id, h.message_id))
        .collect();
    let needle = c.dialog_search.query.to_lowercase();
    let now_secs = unix_time_secs() as i32;
    for msg in &messages {
        if let Some(extracted) = extract_chat_message(msg, &c.users, &c.chats, now_secs)
            && extracted.message.id > 0
            && known.insert((extracted.chat, extracted.message.id))
        {
            let chat_id = extracted.chat;
            let chat_msg = extracted.message;
            let source = c.dialogs.get(&chat_id.stable_key());
            let title = source.map_or_else(
                || messaging::chat_title_for(c, chat_id),
                |d| d.title.clone(),
            );
            let dialog = DialogSummary {
                id: chat_id,
                title,
                username: None,
                preview: chat_msg
                    .text
                    .lines()
                    .map(str::trim)
                    .find(|line| line.to_lowercase().contains(&needle))
                    .map_or_else(|| message_preview(&chat_msg), crate::updates::preview_line),
                preview_thumb_bytes: crate::updates::message_preview_thumb(&chat_msg),
                time_label: chat_msg.time_label,
                last_date: chat_msg.date,
                unread_count: 0,
                unread_mark: false,
                unread_mentions_count: 0,
                unread_reactions_count: 0,
                pinned: false,
                muted: false,
                online: false,
                activity_label: None,
                is_secret: false,
                secret_status: None,
                pending_secret_request: false,
                draft: None,
                avatar_color: (chat_id.stable_key().unsigned_abs() % 8) as u8,
                avatar_bytes: c.avatar_cache.get(&chat_id.stable_key()).cloned(),
                folder_id: source.map_or_else(
                    || c.dialog_search.filters.folder_id().unwrap_or_default(),
                    |d| d.folder_id,
                ),
                supports_calls: matches!(chat_id, ChatId::User(_)),
                access_hash: c.access_hash_for(chat_id),
                is_channel: matches!(chat_id, ChatId::Channel(cid) if c.chats.get(&cid).is_some_and(|r| r.is_broadcast)),
                can_post: match chat_id {
                    ChatId::Channel(cid) => c.chats.get(&cid).is_some_and(|r| r.can_post),
                    _ => true,
                },
                verified: match chat_id {
                    ChatId::User(uid) => c.users.get(&uid).is_some_and(|u| u.verified),
                    ChatId::Channel(cid) | ChatId::Group(cid) => {
                        c.chats.get(&cid).is_some_and(|r| r.verified)
                    }
                    ChatId::Secret(_) => false,
                },
                status_subtitle: match chat_id {
                    ChatId::User(uid) => c.users.get(&uid).map_or_else(
                        || "cloud chat".to_owned(),
                        crate::updates::UserRecord::chat_subtitle,
                    ),
                    ChatId::Channel(cid) | ChatId::Group(cid) => c.chats.get(&cid).map_or_else(
                        || "channel".to_owned(),
                        crate::updates::format_chat_subtitle,
                    ),
                    ChatId::Secret(_) => "End-to-end encrypted".to_owned(),
                },
            };
            Arc::make_mut(&mut c.dialog_search.hits).push(GlobalHit {
                dialog,
                message_id: chat_msg.id,
            });
        }
    }
    // The cursor belongs to the wire page, including any overlap with earlier pages.
    let count = c.dialog_search.hits.len();
    if let Some((total, inexact, rate)) = span
        && count > old_count
        && (inexact || count < total.max(0) as usize)
        && let Some((chat, message_id, date)) = messages
            .iter()
            .rev()
            .filter_map(message_date)
            .find(|(_, id, _)| *id > 0)
    {
        let next = GlobalCursor {
            chat,
            message_id,
            rate: rate.unwrap_or(date),
        };
        c.dialog_search.next = (previous != Some(next)).then_some(next);
    }
}

pub(super) fn open(c: &mut TelegramClient, chat: ChatId, message_id: i64) {
    let Some(hit) = c
        .dialog_search
        .hits
        .iter()
        .find(|h| h.dialog.id == chat && h.message_id == message_id)
    else {
        return;
    };
    let peer = crate::RecentPeer::from(&hit.dialog);
    super::search_history::record(c, peer);
    c.pending_notification = None;
    if c.active_chat == Some(chat) && c.active_topic.is_some() {
        expressions::show_topic(c, chat, None);
    } else {
        sync::handle_open_chat(c, Some(chat));
    }
    chat_tools::handle_jump_to_message(c, chat, message_id);
}
