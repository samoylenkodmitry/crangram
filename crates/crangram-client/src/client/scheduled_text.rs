//! A scheduled send has no optimistic bubble. Only a matching server update confirms it.

use super::{DraftTarget, PendingRpc, TelegramClient, text_request::TextRequest};
use crate::{ChatId, DirtySlices, ScheduledSend};

pub(super) fn can_send_when_online(c: &TelegramClient, chat: ChatId) -> bool {
    matches!(chat,ChatId::User(id) if c.users.get(&id).is_some_and(crate::updates::UserRecord::can_send_when_online))
}

pub(super) fn send(
    c: &mut TelegramClient,
    chat: ChatId,
    delivery: crate::SendDeliveryMode,
    req: TextRequest,
) {
    if c.active_chat != Some(chat) || c.scheduled_send == ScheduledSend::Pending {
        return;
    }
    if let Err(reason) = super::scheduled::validate_single(c, chat, delivery) {
        failed(c, chat, reason.into());
        return;
    }
    match req.submit(&mut c.link) {
        Ok((id, text)) => {
            c.pending_rpcs.insert(
                id,
                PendingRpc::ScheduleText {
                    target: DraftTarget::active(c, chat),
                    delivery,
                    text,
                },
            );
            c.scheduled_send = ScheduledSend::Pending;
            c.mark_dirty_slices(DirtySlices::SCHEDULED);
        }
        Err(reason) => failed(c, chat, reason),
    }
}

pub(super) fn failed(c: &mut TelegramClient, chat: ChatId, reason: String) {
    fail_for(c, DraftTarget::active(c, chat), reason);
}

pub(super) fn fail_for(c: &mut TelegramClient, target: DraftTarget, reason: String) {
    if target.is_active(c) {
        c.scheduled_send = ScheduledSend::Failed;
        c.mark_dirty_slices(DirtySlices::SCHEDULED);
    }
    c.status_banner = Some(reason);
    c.mark_dirty_slices(DirtySlices::BANNER);
}

pub(super) fn on_result(
    c: &mut TelegramClient,
    target: DraftTarget,
    delivery: crate::SendDeliveryMode,
    text: &str,
    body: &[u8],
    now_ms: u64,
) {
    let receipt = super::scheduled::process_receipt(c, target, delivery, body, now_ms);
    let Some(receipt) = receipt else {
        fail_for(
            c,
            target,
            "Check scheduled messages before retrying. Telegram did not confirm delivery.".into(),
        );
        return;
    };
    // Switching chats can persist newer edits before Telegram replies.
    if target.text(c).is_some_and(|draft| {
        draft.trim() == text || crate::parse_markdown(draft.trim()).text == text
    }) {
        target.clear(c);
    }
    if target.is_active(c) {
        c.scheduled_send = ScheduledSend::Confirmed;
        c.mark_dirty_slices(DirtySlices::SCHEDULED);
    }
    c.status_banner = Some(
        match receipt {
            crate::ScheduleReceipt::Queued if target.chat.is_saved_messages(c.session.user_id) => {
                "Reminder set"
            }
            crate::ScheduleReceipt::Queued => "Message scheduled",
            crate::ScheduleReceipt::Sent => "Telegram sent the message immediately",
        }
        .into(),
    );
    c.mark_dirty_slices(DirtySlices::BANNER);
    c.mark_dirty_slices(DirtySlices::DIALOGS);
}
