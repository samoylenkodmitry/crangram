//! Telegram Layer 237 posting-identity handlers (`channels.getSendAs` & `messages.saveDefaultSendAs`).

use crangram_mtproto::RpcErrorInfo;
use crangram_tl::{
    TlDeserialize,
    api::{enums, functions, types},
};

use super::{messaging, sync};
use crate::{
    client::{PendingRpc, TelegramClient},
    model::{ChatId, DirtySlices},
    send_as::{SendAsOption, SendAsState},
    storage::{clear_send_as_defaults, save_send_as_defaults_for_session},
    updates::{format_chat_subtitle, peer_to_chat_id},
};

#[derive(Clone, Debug, Default)]
pub(crate) struct SendAsChatState {
    pub(crate) peers: Vec<SendAsOption>,
    pub(crate) selected: Option<ChatId>,
    pub(crate) loaded: bool,
    pub(crate) loading: bool,
    pub(crate) saving: bool,
    pub(crate) error: Option<String>,
}

pub(crate) fn ensure_loaded(c: &mut TelegramClient, chat: ChatId) {
    if !is_eligible_chat(c, chat) || !c.link.is_ready() {
        return;
    }
    let key = chat.stable_key();
    if let Some(entry) = c.send_as_peers.get(&key)
        && (entry.loaded || entry.loading)
    {
        return;
    }
    request_send_as(c, chat);
}

pub(crate) fn handle_refresh_send_as(c: &mut TelegramClient, chat: ChatId) {
    if !is_eligible_chat(c, chat) || !c.link.is_ready() {
        return;
    }
    request_send_as(c, chat);
}

fn request_send_as(c: &mut TelegramClient, chat: ChatId) {
    let Some(peer) = c.input_peer_for(chat) else {
        return;
    };
    let key = chat.stable_key();
    let persisted = c.send_as_defaults.get(&key).copied();
    let entry = c.send_as_peers.entry(key).or_default();
    if entry.selected.is_none() {
        entry.selected = persisted;
    }
    entry.loading = true;
    entry.error = None;
    c.mark_dirty_slices(DirtySlices::MESSAGES);

    let req = functions::channels::GetSendAs {
        for_paid_reactions: false,
        for_live_stories: false,
        peer,
    };
    c.send_rpc_tracked(&req, PendingRpc::GetSendAs { chat });
}

pub(crate) fn on_send_as_peers(c: &mut TelegramClient, chat: ChatId, body: &[u8]) {
    let Ok(resp) = types::channels::SendAsPeers::from_bytes(body) else {
        on_get_send_as_error_text(c, chat, "Failed to decode posting identities");
        return;
    };
    sync::ingest_users_chats(c, &resp.users, &resp.chats);

    let options: Vec<SendAsOption> = resp
        .peers
        .iter()
        .map(|entry| {
            let peer_chat = peer_to_chat_id(&entry.peer);
            let title = messaging::dialog_title_for(c, peer_chat);
            let (username, subtitle) = match peer_chat {
                ChatId::User(uid) => (
                    c.users.get(&uid).and_then(|u| u.username.clone()),
                    "Personal account".to_owned(),
                ),
                ChatId::Channel(cid) | ChatId::Group(cid) => {
                    let rec = c.chats.get(&cid);
                    (
                        rec.and_then(|r| r.username.clone()),
                        rec.map_or_else(|| "Channel".to_owned(), format_chat_subtitle),
                    )
                }
                ChatId::Secret(_) => (None, String::new()),
            };
            SendAsOption {
                peer: peer_chat,
                title,
                username,
                subtitle,
                premium_required: entry.premium_required,
                avatar_color: (peer_chat.stable_key().unsigned_abs() % 8) as u8,
                avatar_bytes: c.avatar_cache.get(&peer_chat.stable_key()).cloned(),
            }
        })
        .collect();

    let key = chat.stable_key();
    let persisted = c.send_as_defaults.get(&key).copied();
    let state = c.send_as_peers.entry(key).or_default();
    let desired = state.selected.or(persisted);
    let resolved = desired
        .filter(|target| {
            options
                .iter()
                .any(|opt| opt.peer == *target && !opt.premium_required)
        })
        .or_else(|| {
            options
                .iter()
                .find(|opt| !opt.premium_required)
                .map(|opt| opt.peer)
        });
    state.peers = options;
    state.selected = resolved;
    state.loaded = true;
    state.loading = false;
    state.error = None;
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

pub(crate) fn on_get_send_as_error(c: &mut TelegramClient, chat: ChatId, err: &RpcErrorInfo) {
    on_get_send_as_error_text(c, chat, &err.message);
}

fn on_get_send_as_error_text(c: &mut TelegramClient, chat: ChatId, message: &str) {
    if let Some(state) = c.send_as_peers.get_mut(&chat.stable_key()) {
        state.loading = false;
        state.error = Some(message.to_owned());
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
}

pub(crate) fn apply_default_send_as(c: &mut TelegramClient, chat: ChatId, peer: &enums::Peer) {
    let identity = peer_to_chat_id(peer);
    let key = chat.stable_key();
    c.send_as_defaults.insert(key, identity);
    persist_defaults(c);
    let state = c.send_as_peers.entry(key).or_default();
    if state.peers.is_empty()
        || state
            .peers
            .iter()
            .any(|opt| opt.peer == identity && !opt.premium_required)
    {
        state.selected = Some(identity);
    }
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

pub(crate) fn handle_select_send_as(c: &mut TelegramClient, chat: ChatId, send_as_peer: ChatId) {
    if !is_eligible_chat(c, chat) {
        return;
    }
    let key = chat.stable_key();
    if let Some(state) = c.send_as_peers.get(&key) {
        let Some(opt) = state.peers.iter().find(|o| o.peer == send_as_peer) else {
            c.status_banner =
                Some("Selected posting identity is not available for this chat".into());
            c.mark_dirty();
            return;
        };
        if opt.premium_required {
            c.status_banner = Some("Telegram Premium is required to post as this identity".into());
            c.mark_dirty();
            return;
        }
    }
    let (Some(peer), Some(send_as)) = (c.input_peer_for(chat), c.input_peer_for(send_as_peer))
    else {
        c.status_banner = Some("Unable to resolve posting identity".into());
        c.mark_dirty();
        return;
    };

    let previous = c
        .send_as_peers
        .get(&key)
        .and_then(|s| s.selected)
        .or_else(|| c.send_as_defaults.get(&key).copied());
    let state = c.send_as_peers.entry(key).or_default();
    state.selected = Some(send_as_peer);
    state.saving = true;
    state.error = None;
    c.mark_dirty_slices(DirtySlices::MESSAGES);

    let req = functions::messages::SaveDefaultSendAs { peer, send_as };
    c.send_rpc_tracked(
        &req,
        PendingRpc::SaveDefaultSendAs {
            chat,
            send_as: send_as_peer,
            previous,
        },
    );
}

pub(crate) fn on_save_default_result(
    c: &mut TelegramClient,
    chat: ChatId,
    send_as: ChatId,
    previous: Option<ChatId>,
    body: &[u8],
) {
    let confirmed = matches!(bool::from_bytes(body), Ok(true));
    let key = chat.stable_key();
    if confirmed {
        c.send_as_defaults.insert(key, send_as);
        persist_defaults(c);
        if let Some(state) = c.send_as_peers.get_mut(&key) {
            state.selected = Some(send_as);
            state.saving = false;
            state.error = None;
        }
    } else {
        rollback_selection(
            c,
            chat,
            previous,
            "Telegram declined the default posting identity",
        );
    }
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

pub(crate) fn on_save_default_error(
    c: &mut TelegramClient,
    chat: ChatId,
    previous: Option<ChatId>,
    err: &RpcErrorInfo,
) {
    rollback_selection(c, chat, previous, &err.message);
}

fn rollback_selection(
    c: &mut TelegramClient,
    chat: ChatId,
    previous: Option<ChatId>,
    message: &str,
) {
    let key = chat.stable_key();
    if let Some(state) = c.send_as_peers.get_mut(&key) {
        state.selected = previous;
        state.saving = false;
        state.error = Some(message.to_owned());
    }
    c.status_banner = Some(format!("Posting identity not saved: {message}"));
    c.mark_dirty();
}

pub(crate) fn input_peer_for(c: &TelegramClient, chat: ChatId) -> Option<enums::InputPeer> {
    if !is_eligible_chat(c, chat) {
        return None;
    }
    let key = chat.stable_key();
    let selected = c
        .send_as_peers
        .get(&key)
        .and_then(|state| {
            let id = state.selected?;
            if !state.peers.is_empty()
                && !state
                    .peers
                    .iter()
                    .any(|opt| opt.peer == id && !opt.premium_required)
            {
                return None;
            }
            Some(id)
        })
        .or_else(|| c.send_as_defaults.get(&key).copied())?;
    c.input_peer_for(selected)
}

pub(crate) fn snapshot_for_active(c: &TelegramClient) -> Option<SendAsState> {
    let chat = c.active_chat?;
    let state = c.send_as_peers.get(&chat.stable_key())?;
    if state.peers.is_empty() && !state.loading && state.error.is_none() {
        return None;
    }
    Some(SendAsState {
        chat,
        peers: state.peers.clone(),
        selected: state.selected,
        loading: state.loading,
        saving: state.saving,
        error: state.error.clone(),
    })
}

pub(crate) fn on_disconnect(c: &mut TelegramClient) {
    for state in c.send_as_peers.values_mut() {
        state.loading = false;
        state.saving = false;
    }
}

pub(crate) fn reset_memory(c: &mut TelegramClient) {
    c.send_as_peers.clear();
    c.send_as_defaults.clear();
}

pub(crate) fn clear_state(c: &mut TelegramClient) {
    reset_memory(c);
    if let Err(err) = clear_send_as_defaults() {
        log::warn!("failed to clear send_as defaults: {err}");
    }
}

fn is_eligible_chat(c: &TelegramClient, chat: ChatId) -> bool {
    match chat {
        ChatId::Channel(cid) => c
            .chats
            .get(&cid)
            .is_some_and(|rec| (rec.is_megagroup || !rec.is_broadcast) && rec.can_post),
        _ => false,
    }
}

fn persist_defaults(c: &TelegramClient) {
    if let Err(err) = save_send_as_defaults_for_session(&c.session, &c.send_as_defaults) {
        log::warn!("failed to persist send_as defaults: {err}");
    }
}
