//! A scheduled send has no optimistic bubble. Only a matching server update confirms it.

use crangram_tl::{TlDeserialize, api::enums};

use super::{DraftTarget, PendingRpc, TelegramClient, sync, text_request::TextRequest};
use crate::{ChatId, DirtySlices, ScheduledSend, schedule_now, scheduled_timestamp};

pub(super) fn can_send_when_online(c: &TelegramClient, chat: ChatId) -> bool {
    matches!(chat,ChatId::User(id) if c.users.get(&id).is_some_and(crate::updates::UserRecord::can_send_when_online))
}

pub(super) fn send(
    c: &mut TelegramClient,
    chat: ChatId,
    date: crate::ScheduleDate,
    req: TextRequest,
) {
    if c.active_chat != Some(chat) || c.scheduled_send == ScheduledSend::Pending {
        return;
    }
    match date {
        crate::ScheduleDate::At(at)
            if scheduled_timestamp(i64::from(at), schedule_now()).is_none() =>
        {
            failed(c, chat, "Choose a later delivery time.".into());
            return;
        }
        crate::ScheduleDate::WhenOnline if !can_send_when_online(c, chat) => {
            failed(
                c,
                chat,
                "This chat no longer supports sending when online. Pick a delivery time.".into(),
            );
            return;
        }
        _ => {}
    }
    let (sent, text) = match req {
        TextRequest::Plain(req) => (super::request_id(&mut c.link, &req), req.message),
        TextRequest::Preview(req) => (super::request_id(&mut c.link, &req), req.message),
    };
    match sent {
        Ok(id) => {
            c.pending_rpcs.insert(
                id,
                PendingRpc::ScheduleText {
                    target: DraftTarget::active(c, chat),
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
    text: &str,
    body: &[u8],
    now_ms: u64,
) {
    let chat = target.chat;
    let receipt = enums::Updates::from_bytes(body).ok().and_then(|updates| {
        let receipt = crate::scheduled::receipt_for(chat, target.topic_id, &updates);
        if let enums::Updates::UpdateShortSentMessage(short) = updates {
            // The short reply lacks a message body. This send has no optimistic bubble.
            c.sync.apply_pts(short.pts);
            c.persist_sync();
            sync::fetch_history(c, chat, 0);
        } else {
            sync::process_updates(c, updates, now_ms);
        }
        receipt
    });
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
            crate::ScheduleReceipt::Queued => "Message scheduled",
            crate::ScheduleReceipt::Sent => "Telegram sent the message immediately",
        }
        .into(),
    );
    c.mark_dirty_slices(DirtySlices::BANNER);
    c.mark_dirty_slices(DirtySlices::DIALOGS);
}
