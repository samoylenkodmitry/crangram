//! Server-backed source list for the signed-in user's Saved Messages.
use std::{
    collections::{HashMap, HashSet},
    num::NonZeroI32,
    sync::Arc,
};

use crangram_tl::{
    TlDeserialize, TlFunction,
    api::{enums, functions::messages, types},
};
use cranpose_services::unix_time_secs;

use super::{PendingRpc, TelegramClient, chat_tools, messaging, sync, tracked_rpc};
use crate::{
    AuthStage, ChatId, ChatSearchHit, DirtySlices, SavedAction, SavedBrowser, SavedHistory,
    SavedOffset, SavedSource, SearchPhase,
    updates::{extract_chat_message, message_date, message_preview, peer_to_chat_id},
};

mod tag_change;
mod tags;
pub(crate) use tag_change::{toggle_tag, update_tag};

use crate::SavedFilter;

const PAGE_SIZE: i32 = 50;

#[derive(Clone, Copy)]
pub(crate) enum Request {
    Sources,
    History(Option<ChatId>),
    Tags,
    Rename,
    Pin(ChatId, bool),
}

fn account(c: &TelegramClient) -> Option<ChatId> {
    let me = ChatId::User(c.session.user_id?);
    (matches!(c.auth_stage, AuthStage::Authorized) && c.active_chat == Some(me)).then_some(me)
}

fn phase(c: &mut TelegramClient, next: SearchPhase) {
    if let Some(browser) = &mut c.saved_browser {
        browser.phase = next;
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
}

fn cancel(c: &mut TelegramClient) {
    c.pending_rpcs
        .retain(|_, rpc| !matches!(rpc, PendingRpc::Saved(_)));
}

pub(super) fn close(c: &mut TelegramClient) {
    if c.saved_browser.take().is_some() {
        cancel(c);
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
}

pub(super) fn disconnect(c: &mut TelegramClient) {
    if c.saved_browser
        .as_ref()
        .is_some_and(|b| b.phase == SearchPhase::Loading)
    {
        phase(c, SearchPhase::Offline);
    }
}

pub(super) fn failed(c: &mut TelegramClient, job: Request) {
    if let Request::Pin(..) = job
        && let Some(b) = &mut c.saved_browser
    {
        b.pin_failed = true;
        phase(c, SearchPhase::Ready);
    } else {
        phase(c, SearchPhase::Failed);
    }
}

fn send(c: &mut TelegramClient, rpc: &impl TlFunction, job: Request) {
    if !c.link.is_ready() {
        if matches!(job, Request::Pin(..)) {
            failed(c, job);
            return;
        }
        phase(c, SearchPhase::Offline);
    } else if tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        rpc,
        PendingRpc::Saved(job),
    )
    .is_err()
    {
        failed(c, job);
    } else {
        phase(c, SearchPhase::Loading);
    }
}

fn source_peer(c: &TelegramClient, peer: ChatId) -> Option<enums::InputPeer> {
    let row = c
        .saved_browser
        .as_ref()?
        .sources
        .iter()
        .find(|d| d.peer == peer)?;
    let own = enums::InputPeer::Self_(types::InputPeerSelf);
    if Some(peer) == account(c) {
        return Some(own);
    }
    if matches!(peer, ChatId::Group(_)) || c.access_hash_for(peer) != 0 {
        c.input_peer_for(peer)
    } else {
        chat_tools::peer_from_message(own, row.top_message, peer)
    }
}

pub(super) fn perform(c: &mut TelegramClient, action: SavedAction) {
    let Some(me) = account(c) else {
        return;
    };
    if action == SavedAction::Browse && c.saved_browser.is_none() {
        c.saved_browser = Some(SavedBrowser::default());
        page(c);
        return;
    }
    let Some(b) = &mut c.saved_browser else {
        return;
    };
    match action {
        SavedAction::Close => close(c),
        SavedAction::Back if b.history.is_some() => {
            b.history = None;
            cancel(c);
            phase(c, SearchPhase::Ready);
        }
        SavedAction::Back if b.tags.is_some() => {
            b.tags = None;
            cancel(c);
            phase(c, SearchPhase::Ready);
        }
        SavedAction::Jump(id)
            if b.history
                .as_ref()
                .is_some_and(|h| h.rows.iter().any(|r| r.message_id == id)) =>
        {
            close(c);
            chat_tools::handle_jump_to_message(c, me, id);
        }
        _ if b.phase == SearchPhase::Loading => {}
        SavedAction::Tags if b.history.is_none() && b.tags.is_none() => {
            b.pin_failed = false;
            b.tags = Some(Arc::default());
            page(c);
        }
        SavedAction::Rename { reaction, name }
            if b.history.is_none()
                && b.tags
                    .as_ref()
                    .is_some_and(|tags| tags.iter().any(|tag| tag.reaction == reaction)) =>
        {
            let label = name.trim();
            if label.chars().count() <= crate::SavedTag::NAME_LIMIT {
                let req = messages::UpdateSavedReactionTag {
                    reaction: tags::reaction(&reaction),
                    title: (!label.is_empty()).then(|| label.to_owned()),
                };
                send(c, &req, Request::Rename);
            }
        }
        SavedAction::ViewTag(tag)
            if b.history.is_none()
                && b.tags
                    .as_ref()
                    .is_some_and(|list| list.iter().any(|item| item.reaction == tag)) =>
        {
            b.history = Some(SavedHistory {
                filter: SavedFilter::Tag(tag),
                rows: Arc::default(),
                next: None,
            });
            page(c);
        }
        SavedAction::Select(peer)
            if b.tags.is_none()
                && b.history.is_none()
                && b.sources.iter().any(|s| s.peer == peer) =>
        {
            b.pin_failed = false;
            b.history = Some(SavedHistory {
                filter: SavedFilter::Source(peer),
                rows: Arc::default(),
                next: None,
            });
            page(c);
        }
        SavedAction::More
            if b.phase != SearchPhase::Ready
                || b.history.as_ref().map_or_else(
                    || b.tags.is_none() && b.next.is_some(),
                    |h| h.next.is_some(),
                ) =>
        {
            page(c);
        }
        SavedAction::Pin { peer, pinned }
            if b.tags.is_none()
                && b.history.is_none()
                && b.sources
                    .iter()
                    .any(|s| s.peer == peer && s.pinned != pinned) =>
        {
            b.pin_failed = false;
            let Some(input) = source_peer(c, peer) else {
                return;
            };
            let req = messages::ToggleSavedDialogPin {
                pinned,
                peer: enums::InputDialogPeer::InputDialogPeer(types::InputDialogPeer {
                    peer: input,
                }),
            };
            send(c, &req, Request::Pin(peer, pinned));
        }
        _ => {}
    }
}

pub(super) fn refresh_tags(c: &mut TelegramClient) {
    if c.saved_browser
        .as_ref()
        .is_some_and(|b| b.tags.is_some() && b.history.is_none() && b.phase != SearchPhase::Loading)
    {
        page(c);
    }
}

fn page(c: &mut TelegramClient) {
    let Some(browser) = &c.saved_browser else {
        return;
    };
    if let Some(history) = &browser.history {
        let source = match &history.filter {
            SavedFilter::Source(peer) => *peer,
            SavedFilter::Tag(tag) => {
                let request = tags::search(tag, history.next);
                send(c, &request, Request::History(None));
                return;
            }
        };
        let Some(peer) = source_peer(c, source) else {
            phase(c, SearchPhase::Failed);
            return;
        };
        let req = messages::GetSavedHistory {
            parent_peer: None,
            peer,
            offset_id: history.next.map_or(0, NonZeroI32::get),
            offset_date: 0,
            add_offset: 0,
            limit: PAGE_SIZE,
            max_id: 0,
            min_id: 0,
            hash: 0,
        };
        send(c, &req, Request::History(Some(source)));
    } else if browser.tags.is_some() {
        send(
            c,
            &messages::GetSavedReactionTags {
                peer: None,
                hash: 0,
            },
            Request::Tags,
        );
    } else {
        let (offset_peer, offset_id, offset_date) = if let Some(cursor) = browser.next {
            let Some(peer) = source_peer(c, cursor.peer) else {
                phase(c, SearchPhase::Failed);
                return;
            };
            (peer, cursor.id, cursor.date)
        } else {
            (enums::InputPeer::Empty(types::InputPeerEmpty), 0, 0)
        };
        let req = messages::GetSavedDialogs {
            exclude_pinned: browser.next.is_some(),
            parent_peer: None,
            offset_date,
            offset_id,
            offset_peer,
            limit: PAGE_SIZE,
            hash: 0,
        };
        send(c, &req, Request::Sources);
    }
}

pub(super) fn receive(c: &mut TelegramClient, job: Request, body: &[u8]) {
    let Some(me) = account(c) else {
        return;
    };
    let result = match job {
        Request::Sources => sources(c, me, body),
        Request::Tags => tags::receive(c, body),
        Request::Rename if matches!(bool::from_bytes(body), Ok(true)) => {
            page(c);
            return;
        }
        Request::Rename => None,
        Request::History(peer) => history(c, me, peer, body),
        Request::Pin(peer, pinned) => apply_pin(c, peer, pinned, body),
    };
    if result.is_some() {
        phase(c, SearchPhase::Ready);
    } else {
        failed(c, job);
    }
}

fn apply_pin(c: &mut TelegramClient, peer: ChatId, pinned: bool, body: &[u8]) -> Option<()> {
    if !bool::from_bytes(body).ok()? {
        return None;
    }
    let sources = Arc::make_mut(&mut c.saved_browser.as_mut()?.sources);
    let i = sources.iter().position(|s| s.peer == peer)?;
    let mut source = sources.remove(i);
    source.pinned = pinned;
    let index = if pinned {
        0
    } else {
        sources.partition_point(|s| s.pinned || s.top_message > source.top_message)
    };
    sources.insert(index, source);
    Some(())
}

fn hit(c: &TelegramClient, me: ChatId, raw: &enums::Message, now: i32) -> Option<ChatSearchHit> {
    let item = extract_chat_message(raw, &c.users, &c.chats, now)?;
    if item.chat != me || item.message.id <= 0 {
        return None;
    }
    let m = item.message;
    Some(ChatSearchHit {
        message_id: m.id,
        preview: message_preview(&m),
        sender_name: m.sender_name,
        time_label: m.time_label,
    })
}

fn sources(c: &mut TelegramClient, me: ChatId, body: &[u8]) -> Option<()> {
    use enums::messages::SavedDialogs;
    let (dialogs, messages, users, chats, count) = match SavedDialogs::from_bytes(body).ok()? {
        SavedDialogs::SavedDialogs(r) => (r.dialogs, r.messages, r.users, r.chats, None),
        SavedDialogs::Slice(r) => (
            r.dialogs,
            r.messages,
            r.users,
            r.chats,
            Some(r.count.max(0) as usize),
        ),
        SavedDialogs::NotModified(_) => return None,
    };
    sync::ingest_users_chats(c, &users, &chats);
    let now = unix_time_secs() as i32;
    let mut latest: HashMap<_, _> = messages
        .iter()
        .filter_map(|msg| {
            let (chat, id, date) = message_date(msg)?;
            (chat == me).then(|| (id, (date, hit(c, me, msg, now))))
        })
        .collect();
    let mut known: HashSet<_> = c
        .saved_browser
        .as_ref()?
        .sources
        .iter()
        .map(|d| d.peer)
        .collect();
    let mut rows = Vec::with_capacity(dialogs.len());
    let mut cursor = None;
    for d in dialogs {
        let enums::SavedDialog::SavedDialog(d) = d else {
            continue;
        };
        let peer = peer_to_chat_id(&d.peer);
        let id = d.top_message;
        if id <= 0 || !known.insert(peer) {
            continue;
        }
        let (date, latest) = latest.remove(&id).unwrap_or_default();
        cursor = Some(SavedOffset { peer, id, date });
        let name = if peer == me {
            "My Notes".to_owned()
        } else {
            messaging::dialog_title_for(c, peer)
        };
        rows.push(SavedSource {
            peer,
            name,
            pinned: d.pinned,
            top_message: id,
            latest,
        });
    }
    let b = c.saved_browser.as_mut()?;
    let more = b.next.is_some();
    let sources = Arc::make_mut(&mut b.sources);
    sources.extend(rows);
    let loaded = if more {
        sources.iter().filter(|s| !s.pinned).count()
    } else {
        sources.len()
    };
    b.next = cursor.filter(|v| Some(*v) != b.next && count.is_some_and(|n| loaded < n));
    Some(())
}

fn history(c: &mut TelegramClient, me: ChatId, peer: Option<ChatId>, body: &[u8]) -> Option<()> {
    use enums::messages::Messages;
    let (messages, users, chats, count) = match Messages::from_bytes(body).ok()? {
        Messages::Messages(r) => (r.messages, r.users, r.chats, None),
        Messages::Slice(r) => (r.messages, r.users, r.chats, Some(r.count.max(0) as usize)),
        _ => return None,
    };
    sync::ingest_users_chats(c, &users, &chats);
    let now = unix_time_secs() as i32;
    let rows = messages
        .iter()
        .filter_map(|msg| {
            if let Some(peer) = peer
                && let enums::Message::Message(raw) = msg
                && let Some(source) = &raw.saved_peer_id
                && peer_to_chat_id(source) != peer
            {
                return None;
            }
            hit(c, me, msg, now)
        })
        .collect::<Vec<_>>();
    let history = c
        .saved_browser
        .as_mut()?
        .history
        .as_mut()
        .filter(|h| match h.filter {
            SavedFilter::Source(source) => Some(source) == peer,
            SavedFilter::Tag(_) => peer.is_none(),
        })?;
    let all = Arc::make_mut(&mut history.rows);
    let mut ids: HashSet<_> = all.iter().map(|r| r.message_id).collect();
    let before = all.len();
    all.extend(rows.into_iter().filter(|r| ids.insert(r.message_id)));
    history.next = all
        .last()
        .and_then(|row| NonZeroI32::new(i32::try_from(row.message_id).ok()?))
        .filter(|id| {
            all.len() > before
                && count.is_some_and(|n| all.len() < n)
                && history.next.is_none_or(|prev| *id < prev)
        });
    Some(())
}
