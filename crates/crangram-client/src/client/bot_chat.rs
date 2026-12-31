//! A profile revision invalidates confirmations after a refresh, chat change or successful action.
use crangram_tl::{
    TlDeserialize,
    api::{functions::account, types},
};

use super::{PendingRpc, TelegramClient, business_bots, tracked_rpc};
use crate::{
    AuthStage, BotChatAccess, BotChatAction as Action, BotChatStatus as Status, ChatId, DirtySlices,
};

#[derive(Clone, Copy)]
pub(crate) struct Request {
    pub(super) revision: u64,
    action: Action,
}

fn next(c: &mut TelegramClient) -> u64 {
    c.bot_chat_seq = c.bot_chat_seq.wrapping_add(1);
    c.bot_chat_seq
}

pub(super) fn read(
    c: &mut TelegramClient,
    chat: ChatId,
    settings: &types::PeerSettings,
) -> Option<BotChatAccess> {
    if !c.chat_info.as_ref().is_some_and(|i| i.chat == chat) {
        return None;
    }
    let bot = settings.business_bot_id.filter(|id| *id > 0)?;
    Some(BotChatAccess {
        revision: next(c),
        name: business_bots::label(c, bot),
        can_reply: settings.business_bot_can_reply,
        status: if settings.business_bot_paused {
            Status::Paused
        } else {
            Status::Active
        },
    })
}

fn pending(c: &mut TelegramClient, revision: u64) -> Option<&mut BotChatAccess> {
    c.chat_info
        .as_mut()?
        .extended
        .bot_chat
        .as_mut()
        .filter(|a| a.revision == revision && a.status == Status::Changing)
}

pub(super) fn change(c: &mut TelegramClient, chat: ChatId, revision: u64, action: Action) {
    if !matches!(c.auth_stage, AuthStage::Authorized)
        || !c.app_lock.admits_content()
        || !matches!(chat, ChatId::User(_))
    {
        return;
    }
    let Some(peer) = c.input_peer_for(chat) else {
        return;
    };
    let Some(grant) = c
        .chat_info
        .as_mut()
        .filter(|i| i.chat == chat && !i.loading)
        .and_then(|i| i.extended.bot_chat.as_mut())
        .filter(|a| a.revision == revision)
    else {
        return;
    };
    if !matches!(
        (grant.status, action),
        (Status::Active, Action::Pause | Action::Exclude)
            | (Status::Paused, Action::Resume | Action::Exclude)
    ) {
        return;
    }
    grant.status = Status::Changing;
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
    let rpc = PendingRpc::BotChat(Request { revision, action });
    if !c.link.is_ready() {
        return failed(c, revision);
    }
    let result = match action {
        Action::Pause | Action::Resume => tracked_rpc(
            &mut c.link,
            &mut c.pending_rpcs,
            &account::ToggleConnectedBotPaused {
                peer,
                paused: action == Action::Pause,
            },
            rpc,
        ),
        Action::Exclude => tracked_rpc(
            &mut c.link,
            &mut c.pending_rpcs,
            &account::DisablePeerConnectedBot { peer },
            rpc,
        ),
    };
    if result.is_err() {
        failed(c, revision);
    }
}

pub(super) fn failed(c: &mut TelegramClient, revision: u64) {
    if let Some(grant) = pending(c, revision) {
        grant.status = Status::RefreshRequired;
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
    }
}

pub(super) fn receive(c: &mut TelegramClient, request: Request, body: &[u8]) {
    if !matches!(bool::from_bytes(body), Ok(true)) {
        return failed(c, request.revision);
    }
    if pending(c, request.revision).is_none() {
        return;
    }
    let revision = next(c);
    if let Some(info) = c.chat_info.as_mut() {
        let slot = &mut info.extended.bot_chat;
        if request.action == Action::Exclude {
            *slot = None;
        } else if let Some(grant) = slot {
            grant.revision = revision;
            grant.status = if request.action == Action::Pause {
                Status::Paused
            } else {
                Status::Active
            };
        }
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
    }
}
