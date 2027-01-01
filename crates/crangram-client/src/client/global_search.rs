//! Global message search keeps local matches while each remote page loads.
pub(super) mod promotions;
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
    updates::{message_date, message_preview},
};

const PAGE_SIZE: i32 = 20;

pub(super) fn start(c: &mut TelegramClient, query: String, filters: GlobalFilters) {
    if let Some(crate::ReportTarget::Sponsored(key)) =
        c.report_flow.as_ref().map(|flow| &flow.target)
        && promotions::current(c, key)
    {
        super::reporting::close(c);
    }
    c.placements = promotions::Placements::default();
    c.pending_rpcs.retain(|_, rpc| {
        !matches!(
            rpc,
            PendingRpc::SearchGlobal
                | PendingRpc::SearchDirectory
                | PendingRpc::SearchPlacements
                | PendingRpc::CheckPublicPostSearch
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
    let saved = saved_match(c, &lower, filters);
    let saved_id = saved.as_ref().map(|row| row.id);
    c.search_results.extend(saved);
    c.search_results.extend(
        c.dialogs
            .values()
            .filter(|d| {
                Some(d.id) != saved_id && filters.includes_dialog(d) && d.matches_search(&lower)
            })
            .cloned(),
    );
    c.search_results.sort_by_key(|d| {
        (
            Some(d.id) != saved_id,
            core::cmp::Reverse(d.pinned),
            core::cmp::Reverse(d.last_date),
            d.id.stable_key(),
        )
    });

    // contacts.search excludes the account's own contacts, even without dialog history.
    let peers = directory_query(&c.dialog_search).is_some();
    if peers && matches!(filters.peers, SearchPeers::All | SearchPeers::People) {
        for contact in &c.contacts {
            let id = ChatId::User(contact.user_id);
            if Some(id) != saved_id
                && !c.dialogs.contains_key(&id.stable_key())
                && (contact.name.to_lowercase().contains(&lower)
                    || contact.username.as_deref().is_some_and(|name| {
                        name.to_lowercase().contains(lower.trim_start_matches('@'))
                    }))
                && c.input_peer_for(id).is_some()
            {
                let mut row = directory_row(c, id);
                row.online = contact.online;
                c.search_results.push(row);
            }
        }
    }

    request(c);
    if c.dialog_search.phase == SearchPhase::Loading
        && let Some(q) = directory_query(&c.dialog_search)
    {
        let request = functions::contacts::Search {
            q: q.to_owned(),
            limit: PAGE_SIZE,
            broadcasts: filters.peers == SearchPeers::Channels,
            bots: false,
        };
        c.dialog_search.directory = Some(sync::send_directory_search(
            c,
            &request,
            PendingRpc::SearchDirectory,
        ));
        if c.dialog_search.directory == Some(SearchPhase::Loading) {
            let ad_request = functions::contacts::GetSponsoredPeers { q: request.q };
            let _ = sync::send_directory_search(c, &ad_request, PendingRpc::SearchPlacements);
        }
    }
}

// Telegram does not return the account itself from contacts.search. Its
// chat can also be outside the loaded dialog pages, especially after sign-in.
fn saved_match(c: &TelegramClient, term: &str, filters: GlobalFilters) -> Option<DialogSummary> {
    if !DialogSummary::SAVED
        .get(..term.len())
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(term))
    {
        return None;
    }
    let chat = ChatId::User(c.session.user_id?);
    let mut row = match c.dialogs.get(&chat.stable_key()) {
        Some(dialog) => dialog.clone(),
        // The account's archive membership is unknown until its dialog arrives.
        None if filters.folder_id().is_some() => return None,
        None => summary(c, chat),
    };
    if !filters.includes_dialog(&row) {
        return None;
    }
    row.title = DialogSummary::SAVED.to_owned();
    row.status_subtitle = DialogSummary::SAVED.to_owned();
    row.supports_calls = false;
    row.online = false;
    Some(row)
}

fn directory_query(search: &GlobalSearch) -> Option<&str> {
    let q = search.query.trim_start_matches('@');
    if q.is_empty()
        || search.filters.kind != crate::SearchKind::All
        || search.filters.folder_id().is_some()
        || !search.filters.dates.is_empty()
        || crate::TelegramDeepLink::is_telegram_url(q)
        || q.starts_with('#')
    {
        return None;
    }
    Some(q)
}

fn directory_row(c: &TelegramClient, chat: ChatId) -> DialogSummary {
    let mut row = summary(c, chat);
    row.preview = row
        .username
        .as_ref()
        .map_or_else(|| row.status_subtitle.clone(), |name| format!("@{name}"));
    row
}

pub(super) fn directory_result(c: &mut TelegramClient, body: &[u8]) {
    let Ok(found) = types::contacts::Found::from_bytes(body) else {
        sync::directory_error(c, &PendingRpc::SearchDirectory);
        return;
    };
    c.dialog_search.directory = Some(SearchPhase::Ready);
    sync::ingest_users_chats(c, &found.users, &found.chats);
    let mut known: HashSet<_> = c.search_results.iter().map(|row| row.id).collect();
    append(c, &found.my_results, &mut known);
    let personal = c.search_results.len();
    append(c, &found.results, &mut known);
    promotions::directory_ready(c, personal);
    c.mark_dirty_slices(DirtySlices::DIALOGS);
}

fn append(c: &mut TelegramClient, peers: &[enums::Peer], known: &mut HashSet<ChatId>) {
    for peer in peers {
        let chat = crate::updates::peer_to_chat_id(peer);
        if !known.insert(chat) {
            continue;
        }
        if !known_peer(c, chat) {
            continue;
        }
        let dialog = if let Some(existing) = c.dialogs.get(&chat.stable_key()) {
            existing.clone()
        } else {
            directory_row(c, chat)
        };
        if c.dialog_search.filters.includes_dialog(&dialog) {
            c.search_results.push(dialog);
        }
    }
}

fn known_peer(c: &TelegramClient, chat: ChatId) -> bool {
    let present = match chat {
        ChatId::Channel(id) | ChatId::Group(id) => c
            .chats
            .get(&id)
            .is_some_and(|p| p.is_channel == matches!(chat, ChatId::Channel(_))),
        ChatId::User(id) => c.users.contains_key(&id),
        ChatId::Secret(_) => false,
    };
    present && c.input_peer_for(chat).is_some()
}

fn summary(c: &TelegramClient, chat_id: ChatId) -> DialogSummary {
    let source = c.dialogs.get(&chat_id.stable_key());
    let title = source.map_or_else(
        || messaging::chat_title_for(c, chat_id),
        |d| d.title.clone(),
    );
    DialogSummary {
        id: chat_id,
        title,
        username: match chat_id {
            ChatId::User(id) => c.users.get(&id).and_then(|u| u.username.clone()),
            ChatId::Channel(id) | ChatId::Group(id) => {
                c.chats.get(&id).and_then(|p| p.username.clone())
            }
            ChatId::Secret(_) => None,
        },
        preview: String::new(),
        preview_thumb_bytes: None,
        time_label: String::new(),
        last_date: 0,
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
        supports_calls: matches!(chat_id, ChatId::User(uid) if c.users.get(&uid).is_some_and(|u| !u.is_bot && !u.is_replies())),
        access_hash: c.access_hash_for(chat_id),
        is_channel: matches!(chat_id, ChatId::Channel(cid) if c.chats.get(&cid).is_some_and(|r| r.is_broadcast)),
        can_post: match chat_id {
            ChatId::User(uid) => !c.users.get(&uid).is_some_and(|u| u.is_replies()),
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
    }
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
        if let Some(extracted) = crate::client::sync::visible_message(c, msg, now_secs)
            && extracted.message.id > 0
            && known.insert((extracted.chat, extracted.message.id))
        {
            let chat_id = extracted.chat;
            let chat_msg = extracted.message;
            let mut dialog = summary(c, chat_id);
            dialog.preview = crate::rich_text::preview_text(&chat_msg.text, &chat_msg.entities)
                .lines()
                .map(str::trim)
                .find(|line| line.to_lowercase().contains(&needle))
                .map_or_else(|| message_preview(&chat_msg), crate::updates::preview_line);
            dialog.preview_thumb_bytes = crate::updates::message_preview_thumb(&chat_msg);
            dialog.time_label = chat_msg.time_label;
            dialog.last_date = chat_msg.date;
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
