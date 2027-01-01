//! A scheduled send has no optimistic bubble. Only a matching server update confirms it.

use super::{DispatchFeedback, DraftTarget, PendingRpc, TelegramClient, text_request::TextRequest};
use crate::{ChatId, DirtySlices, ScheduledSend};

pub(super) fn can_send_when_online(c: &TelegramClient, chat: ChatId) -> bool {
    matches!(chat,ChatId::User(id) if c.users.get(&id).is_some_and(crate::updates::UserRecord::can_send_when_online))
}

pub(super) fn send(
    c: &mut TelegramClient,
    request: super::scheduled::Submission,
    req: TextRequest,
    revision: Option<u64>,
) -> DispatchFeedback {
    let chat = request.target.chat;
    if !request.target.is_active(c) || c.scheduled_send == ScheduledSend::Pending {
        return DispatchFeedback::KeepDraft;
    }
    if let Err(reason) = super::scheduled::validate_single(c, chat, request.delivery) {
        failed(c, chat, reason.into());
        return DispatchFeedback::KeepDraft;
    }
    match req.send(&mut c.link) {
        Ok(id) => {
            c.pending_rpcs
                .insert(id, PendingRpc::ScheduleText { request, revision });
            c.scheduled_send = ScheduledSend::Pending;
            c.mark_dirty_slices(DirtySlices::SCHEDULED);
            DispatchFeedback::Handled
        }
        Err(reason) => {
            failed(c, chat, reason);
            DispatchFeedback::KeepDraft
        }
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
    let mut cleared = None;
    let receipt = super::scheduled::process_receipt(c, request, body, now_ms, |c| {
        // Apply a confirmed clear before processing Telegram's echo in the same batch.
        // A different cloud revision delivered alongside it must still win.
        if revision == Some(target.revision(c)) && target.conflict(c).is_none() {
            target.clear(c);
            cleared = Some(target.revision(c));
        }
    });
    let Some(receipt) = receipt else {
        fail_for(
            c,
            target,
            "Check scheduled messages before retrying. Telegram did not confirm delivery.".into(),
        );
        return;
    };
    let unchanged = cleared == Some(target.revision(c)) && target.conflict(c).is_none();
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
