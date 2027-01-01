//! Resolve the recipient's public hint with Telegram's account-specific full user.
use crangram_tl::api::{enums, functions, types};

use super::{PendingRpc, TelegramClient, tracked_rpc};
use crate::{ChatId, ContactPolicy, DirtySlices};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct ContactHint {
    price: Option<i64>,
    premium_required: bool,
    contact: bool,
}

pub(super) fn hint(c: &TelegramClient, chat: ChatId) -> Option<ContactHint> {
    let ChatId::User(uid) = chat else { return None };
    let u = c.users.get(&uid)?;
    Some(ContactHint {
        price: u.contact_hint.0,
        premium_required: u.contact_hint.1,
        contact: u.is_contact,
    })
}

pub(super) fn policy(c: &TelegramClient, chat: ChatId) -> ContactPolicy {
    let ChatId::User(uid) = chat else {
        return ContactPolicy::Free;
    };
    let Some(user) = c.users.get(&uid) else {
        return ContactPolicy::Free;
    };
    if user.is_replies() {
        return ContactPolicy::Replies;
    }
    if user.is_self || user.is_bot || c.session.user_id == Some(uid) {
        return ContactPolicy::Free;
    }
    if let Some(resolved) = user.contact_policy {
        return resolved;
    }
    let (stars, premium) = user.contact_hint;
    if stars.is_some_and(|amount| amount > 0) || (premium && !c.is_premium()) {
        ContactPolicy::Checking
    } else {
        ContactPolicy::Free
    }
}

pub(super) fn ensure(c: &mut TelegramClient, chat: ChatId) {
    if policy(c, chat) == ContactPolicy::Checking {
        request(c, chat);
    }
}

pub(super) fn request(c: &mut TelegramClient, chat: ChatId) {
    let ChatId::User(uid) = chat else { return };
    if c.pending_rpcs
        .values()
        .any(|p| matches!(p, PendingRpc::GetFullUser { chat: pending, .. } if *pending == chat))
    {
        return;
    }
    let Some(id) = c.input_user_for(uid) else {
        failed(c, chat);
        return super::chat_info::finish_info_loading(c, chat);
    };
    let hint = hint(c, chat);
    if tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &functions::users::GetFullUser { id },
        PendingRpc::GetFullUser { chat, hint },
    )
    .is_err()
    {
        failed(c, chat);
        super::chat_info::finish_info_loading(c, chat);
    }
}

pub(super) fn refresh(c: &mut TelegramClient, chat: ChatId) {
    if c.active_chat == Some(chat) && !policy(c, chat).can_send() {
        set(c, chat, ContactPolicy::Checking);
        request(c, chat);
    }
}

fn set(c: &mut TelegramClient, chat: ChatId, policy: ContactPolicy) {
    if let ChatId::User(uid) = chat
        && let Some(user) = c.users.get_mut(&uid)
    {
        user.contact_policy = Some(policy);
        super::forward_payment::resolved(c, chat);
        if c.active_chat == Some(chat) {
            super::private_text::update(c);
            c.mark_dirty_slices(DirtySlices::MESSAGES);
        }
    }
}

pub(super) fn resolve(c: &mut TelegramClient, chat: ChatId, full: &types::UserFull) {
    let result = match full.send_paid_messages_stars {
        Some(stars) if stars > 0 => ContactPolicy::Stars(stars),
        Some(stars) if stars < 0 => ContactPolicy::Unavailable,
        _ if full.contact_require_premium => ContactPolicy::Premium,
        Some(_) => ContactPolicy::Exempt,
        None => ContactPolicy::Free,
    };
    set(c, chat, result);
}

pub(super) fn failed(c: &mut TelegramClient, chat: ChatId) {
    if policy(c, chat) == ContactPolicy::Checking {
        set(c, chat, ContactPolicy::Unavailable);
    }
}

pub(super) fn disconnect(c: &mut TelegramClient) {
    if c.private_text.sending {
        c.status_banner = Some("Connection lost. Check your chat before sending again.".into());
        c.mark_dirty_slices(DirtySlices::BANNER);
    }
    c.private_text = crate::PrivateTextState::default();
    for user in c.users.values_mut() {
        if matches!(
            user.contact_policy,
            Some(ContactPolicy::Checking | ContactPolicy::Stars(_))
        ) {
            user.contact_policy = None;
        }
    }
    if let Some(chat) = c.active_chat {
        failed(c, chat);
    }
}

// These paths can start in a picker or a second window without a visible composer.
// Text, uploads and forwards also have non-command entry points and check at their shared send sites.
pub(super) fn reject_extra_send(c: &mut TelegramClient, cmd: &crate::ClientCommand) -> bool {
    use crate::ClientCommand as Cmd;
    let chat = match cmd {
        Cmd::StopAndSendVoiceRecording { chat }
        | Cmd::StopAndSendEphemeralVoiceRecording { chat, .. }
        | Cmd::SendExistingDocument { chat, .. }
        | Cmd::SendInlineBotResult { chat, .. }
        | Cmd::SendInlineGif { chat, .. }
        | Cmd::SendChecklistItemReply { chat, .. }
        | Cmd::SendPopoutText { chat, .. }
        | Cmd::SendSharedText { chat, .. }
        | Cmd::ReplyToStory { peer: chat, .. }
        | Cmd::SendDice { chat, .. } => *chat,
        Cmd::SendVoiceRecording { target, .. }
        | Cmd::SendRoundVideo { target, .. }
        | Cmd::SendQuotedRoundVideo { target, .. }
        | Cmd::SendEditedMedia { target, .. }
        | Cmd::SendEditedGif { target, .. } => target.chat,
        Cmd::SendEphemeralMedia(draft) => draft.chat,
        Cmd::CreatePoll(draft) => draft.chat,
        Cmd::SendRichDocument(draft) => draft.chat,
        Cmd::SendContact(draft) => draft.chat,
        Cmd::SendVenue(draft) => draft.chat,
        Cmd::SendLocation(draft) => draft.chat,
        _ => return false,
    };
    reject(c, chat)
}

pub(super) fn reject(c: &mut TelegramClient, chat: ChatId) -> bool {
    let current = policy(c, chat);
    let Some(reason) = current.restriction() else {
        return false;
    };
    if current == ContactPolicy::Checking {
        request(c, chat);
    }
    c.status_banner = Some(reason);
    c.mark_dirty_slices(DirtySlices::BANNER);
    true
}

pub(super) fn send_error(error: &crangram_mtproto::RpcErrorInfo) -> (bool, String) {
    let changed = error.message.starts_with("ALLOW_PAYMENT_REQUIRED");
    let reason = if changed {
        "The price changed. Review the new price before sending.".into()
    } else if error.message == "BALANCE_TOO_LOW" {
        "You do not have enough Stars to send this message.".into()
    } else {
        crate::updates::format_rpc_error(error)
    };
    (changed, reason)
}

pub(super) fn confirmed(sent: &[i64], response: &enums::Updates) -> bool {
    match response {
        enums::Updates::UpdateShortSentMessage(v) => sent.len() == 1 && v.out && v.id > 0,
        _ => receipt_ids(sent, response).is_some(),
    }
}

pub(super) fn receipt_ids(sent: &[i64], response: &enums::Updates) -> Option<Vec<i32>> {
    let updates = match response {
        enums::Updates::Updates(v) => &v.updates,
        enums::Updates::Combined(v) => &v.updates,
        _ => return None,
    };
    let mut ids = Vec::with_capacity(sent.len());
    for random_id in sent {
        let mut matches = updates.iter().filter_map(|update| match update {
            enums::Update::MessageId(v) if v.random_id == *random_id => Some(v.id),
            _ => None,
        });
        let id = matches.next()?;
        if id <= 0 || ids.contains(&id) || matches.next().is_some() {
            return None;
        }
        ids.push(id);
    }
    (!ids.is_empty()).then_some(ids)
}

pub(super) fn recheck_price(c: &mut TelegramClient, chat: ChatId) {
    if matches!(policy(c, chat), ContactPolicy::Stars(_)) {
        set(c, chat, ContactPolicy::Checking);
        request(c, chat);
    }
}
