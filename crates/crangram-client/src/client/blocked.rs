//! Telegram's block list uses positional pages. Only confirmed edits can move the cursor.

use std::{collections::HashSet, sync::Arc};

use crangram_tl::{
    TlDeserialize, TlFunction,
    api::{
        enums::{Peer, contacts::Blocked},
        functions::contacts::{Block, GetBlocked, Unblock},
        types::{PeerUser, UpdatePeerBlocked},
    },
};

use super::{PendingRpc, TelegramClient, sync, tracked_rpc};
use crate::{
    ChatId, DirtySlices,
    model::{BlockAction, BlockStatus, BlockedPeer},
    updates::{peer_display_name, peer_to_chat_id},
};

const PAGE_SIZE: i32 = 50;

#[derive(Clone, Copy)]
pub(crate) enum Request {
    Page(Option<i32>),
    Change(ChatId, BlockAction),
}

impl Request {
    fn send(self, c: &mut TelegramClient, rpc: &impl TlFunction) {
        if c.blocked.status.busy() {
            return;
        }
        if !c.link.is_ready()
            || tracked_rpc(
                &mut c.link,
                &mut c.pending_rpcs,
                rpc,
                PendingRpc::AccountBlock(self),
            )
            .is_err()
        {
            self.fail(c);
            return;
        }
        let status = match self {
            Self::Page(_) => BlockStatus::Loading,
            Self::Change(chat, _) => BlockStatus::Updating(chat),
        };
        publish(c, status);
    }

    pub(super) fn on_result(self, c: &mut TelegramClient, body: &[u8]) {
        match self {
            Self::Page(offset) => {
                let Ok(page) = Blocked::from_bytes(body) else {
                    self.fail(c);
                    return;
                };
                append(c, offset, page);
            }
            Self::Change(chat, action) => {
                if !matches!(bool::from_bytes(body), Ok(true)) {
                    self.fail(c);
                    return;
                }
                let added = if let ChatId::User(user_id) = chat {
                    (action == BlockAction::Block).then_some(Peer::User(PeerUser { user_id }))
                } else {
                    None
                };
                apply(c, chat, added.as_ref());
            }
        }
        publish(c, BlockStatus::Ready);
    }

    pub(super) fn fail(self, c: &mut TelegramClient) {
        let status = match self {
            Self::Page(None) => BlockStatus::LoadFailed,
            Self::Page(Some(_)) => BlockStatus::NextFailed,
            Self::Change(..) => {
                c.status_banner =
                    Some("Telegram could not confirm the block list change. Try again.".into());
                c.mark_dirty_slices(DirtySlices::BANNER);
                BlockStatus::ChangeFailed
            }
        };
        publish(c, status);
    }
}

fn publish(c: &mut TelegramClient, status: BlockStatus) {
    Arc::make_mut(&mut c.blocked).status = status;
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(super) fn disconnected(c: &mut TelegramClient) {
    if let Some(request) = c.pending_rpcs.values().find_map(|p| match p {
        PendingRpc::AccountBlock(r) => Some(*r),
        _ => None,
    }) {
        request.fail(c);
    }
}

pub(super) fn load(c: &mut TelegramClient, offset: Option<i32>) {
    Request::Page(offset).send(
        c,
        &GetBlocked {
            my_stories_from: false,
            offset: offset.unwrap_or_default(),
            limit: PAGE_SIZE,
        },
    );
}

fn append(c: &mut TelegramClient, offset: Option<i32>, page: Blocked) {
    let (rows, users, chats, count) = match page {
        Blocked::Blocked(p) => (p.blocked, p.users, p.chats, None),
        Blocked::Slice(p) => (p.blocked, p.users, p.chats, Some(p.count)),
    };
    sync::ingest_users_chats(c, &users, &chats);
    let list = Arc::make_mut(&mut c.blocked);
    if offset.is_none() {
        list.peers.clear();
    }
    let start = offset.unwrap_or_default();
    list.next = i32::try_from(rows.len())
        .ok()
        .and_then(|len| start.checked_add(len))
        .filter(|&end| end > start && count.is_some_and(|n| end < n));
    let mut seen: HashSet<_> = list.peers.iter().map(|r| r.chat).collect();
    for row in rows {
        let chat = peer_to_chat_id(&row.peer_id);
        if seen.insert(chat) {
            let name = peer_display_name(&c.users, &c.chats, &row.peer_id);
            list.peers.push(BlockedPeer { chat, name });
        }
    }
}

pub(super) fn change(c: &mut TelegramClient, chat: ChatId, action: BlockAction) {
    if !matches!(chat, ChatId::User(_))
        && !(action == BlockAction::Unblock && c.blocked.peers.iter().any(|p| p.chat == chat))
    {
        return;
    }
    let Some(id) = c.input_peer_for(chat) else {
        return;
    };
    let request = Request::Change(chat, action);
    match action {
        BlockAction::Block => request.send(
            c,
            &Block {
                my_stories_from: false,
                id,
            },
        ),
        BlockAction::Unblock => request.send(
            c,
            &Unblock {
                my_stories_from: false,
                id,
            },
        ),
    }
}

pub(super) fn on_update(c: &mut TelegramClient, update: &UpdatePeerBlocked) {
    let chat = peer_to_chat_id(&update.peer_id);
    let loading = c.blocked.status == BlockStatus::Loading;
    apply(c, chat, update.blocked.then_some(&update.peer_id));
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
    if loading {
        // A concurrent insertion or deletion shifts all server offsets.
        c.pending_rpcs
            .retain(|_, req| !matches!(req, PendingRpc::AccountBlock(Request::Page(_))));
        publish(c, BlockStatus::Ready);
        load(c, None);
    }
}

fn apply(c: &mut TelegramClient, chat: ChatId, added: Option<&Peer>) {
    let blocked = added.is_some();
    if let Some(info) = c.chat_info.as_mut().filter(|i| i.chat == chat) {
        info.blocked = blocked;
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
    }
    let list = Arc::make_mut(&mut c.blocked);
    if let Some(index) = list.peers.iter().position(|r| r.chat == chat) {
        if !blocked {
            list.peers.remove(index);
            list.next = list.next.map(|n| n.saturating_sub(1));
        }
    } else if let Some(peer) = added {
        let name = peer_display_name(&c.users, &c.chats, peer);
        list.peers.insert(0, BlockedPeer { chat, name });
        list.next = list.next.and_then(|n| n.checked_add(1));
    }
}
