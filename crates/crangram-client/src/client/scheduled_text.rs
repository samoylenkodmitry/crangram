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
    let random_id = req.random_id();
    match req.submit(&mut c.link) {
        Ok((id, text)) => {
            let target = DraftTarget::active(c, chat);
            let owns_draft = target.conflict(c).is_none()
                && target.text(c).is_none_or(|draft| {
                    draft.trim() == text || crate::parse_markdown(draft.trim()).text == text
                });
            c.pending_rpcs.insert(
                id,
                PendingRpc::ScheduleText {
                    request: super::scheduled::Submission {
                        target,
                        delivery,
                        random_id,
                    },
                    revision: owns_draft.then(|| target.revision(c)),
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
    request: super::scheduled::Submission,
    revision: Option<u64>,
    body: &[u8],
    now_ms: u64,
) {
    let target = request.target;
    let receipt = super::scheduled::process_receipt(c, request, body, now_ms);
    let Some(receipt) = receipt else {
        fail_for(
            c,
            target,
            "Check scheduled messages before retrying. Telegram did not confirm delivery.".into(),
        );
        return;
    };
    let unchanged = revision == Some(target.revision(c)) && target.conflict(c).is_none();
    if unchanged {
        target.clear(c);
    }
    if target.is_active(c) {
        c.scheduled_send = if unchanged {
            ScheduledSend::Confirmed
        } else {
            ScheduledSend::ConfirmedWithNewDraft
        };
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
