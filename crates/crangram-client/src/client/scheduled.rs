//! Keep schedule requests separate from chat history, including across chat switches.

use std::sync::Arc;

use crangram_tl::{
    TlDeserialize, TlFunction,
    api::{enums, functions::messages},
};

use super::{
    DraftTarget, PendingRpc, TelegramClient, outgoing::scheduled_upload, scheduled_edits, sync,
};
use crate::{
    ChatId, DirtySlices, OutboxStatus, ScheduledAction, ScheduledOutbox, ScheduledSend,
    schedule_now, scheduled_timestamp,
};

pub(super) fn validate_delivery(
    c: &TelegramClient,
    chat: ChatId,
    date: crate::ScheduleDate,
) -> Result<(), &'static str> {
    if chat.is_secret() {
        return Err("Secret chats do not support scheduling.");
    }
    match date {
        crate::ScheduleDate::At(at)
            if scheduled_timestamp(i64::from(at), schedule_now()).is_none() =>
        {
            Err("Choose a later delivery time.")
        }
        crate::ScheduleDate::WhenOnline
            if !super::scheduled_text::can_send_when_online(c, chat) =>
        {
            Err("This chat no longer supports sending when online. Pick a delivery time.")
        }
        _ => Ok(()),
    }
}

pub(super) fn validate_single(
    c: &TelegramClient,
    chat: ChatId,
    delivery: crate::SendDeliveryMode,
) -> Result<crate::ScheduleDate, &'static str> {
    let date = delivery.schedule_date().ok_or("Choose a delivery time.")?;
    validate_delivery(c, chat, date)?;
    if delivery.repeat().is_some() && !c.is_premium() {
        return Err("Repeating messages require Telegram Premium.");
    }
    Ok(date)
}

pub(crate) struct Submission {
    pub(super) target: DraftTarget,
    pub(super) delivery: crate::SendDeliveryMode,
    pub(super) random_id: i64,
}

pub(super) fn send_attachment(
    c: &mut TelegramClient,
    target: DraftTarget,
    mut request: messages::SendMedia,
    delivery: crate::SendDeliveryMode,
) -> Result<(), String> {
    if let Some(reason) = target.topic_restriction(c) {
        return Err(reason.into());
    }
    // Uploading a large file can outlast its delivery time or a presence permission.
    let date = validate_single(c, target.chat, delivery)?;
    request.schedule_date = Some(date.wire_date());
    request.schedule_repeat_period = delivery.repeat().map(crate::ScheduleRepeat::seconds);
    let pending = PendingRpc::ScheduleAttachment(Submission {
        target,
        delivery,
        random_id: request.random_id,
    });
    super::tracked_rpc(&mut c.link, &mut c.pending_rpcs, &request, pending)?;
    c.status_banner = Some("Scheduling attachment…".into());
    c.mark_dirty_slices(DirtySlices::BANNER);
    Ok(())
}

pub(super) fn process_receipt(
    c: &mut TelegramClient,
    request: Submission,
    body: &[u8],
    now_ms: u64,
    on_confirmed: impl FnOnce(&mut TelegramClient),
) -> Option<crate::ScheduleReceipt> {
    let chat = request.target.chat;
    enums::Updates::from_bytes(body).ok().and_then(|updates| {
        let receipt = crate::scheduled::receipt_for(
            chat,
            request.target.topic_id,
            &updates,
            Some((request.delivery, request.random_id)),
        );
        if receipt.is_some() {
            on_confirmed(c);
        }
        if let enums::Updates::UpdateShortSentMessage(short) = updates {
            // The short reply lacks a message body. This send has no optimistic bubble.
            c.sync.apply_pts(short.pts);
            c.persist_sync();
            sync::fetch_history(c, chat, 0);
        } else {
            sync::process_updates(c, updates, now_ms);
        }
        receipt
    })
}

pub(super) fn on_attachment_result(
    c: &mut TelegramClient,
    request: Submission,
    body: &[u8],
    now_ms: u64,
) {
    let target = request.target;
    scheduled_upload::retire_request(c, request.random_id);
    let message = match process_receipt(c, request, body, now_ms, |_| {}) {
        Some(crate::ScheduleReceipt::Queued)
            if target.chat.is_saved_messages(c.session.user_id) =>
        {
            "Reminder set"
        }
        Some(crate::ScheduleReceipt::Queued) => "Attachment scheduled",
        Some(crate::ScheduleReceipt::Sent) => "Telegram sent the attachment immediately",
        None => scheduled_upload::UNCERTAIN,
    };
    c.status_banner = Some(message.into());
    c.mark_dirty_slices(DirtySlices::BANNER);
}

// The write can outlive its sheet. Verify the next delivery against fresh history.
#[derive(Clone, Copy)]
pub(crate) struct DeliveryCheck {
    id: crate::ScheduledId,
    topic_id: Option<i32>,
    destination: Option<i32>,
    reply_key: Option<[u8; 32]>,
    date: crate::ScheduleDate,
    seconds: Option<i32>,
}

impl DeliveryCheck {
    fn confirmed(self, view: &ScheduledOutbox) -> bool {
        view.messages.iter().any(|row| {
            row.id == self.id
                && row.date == self.date
                && row.repeat_period == self.seconds
                && row.context.topic_id == self.destination
                && row.context.reply_key == self.reply_key
        })
    }
}

pub(super) struct Session {
    delivery_check: Option<DeliveryCheck>,
    pub(super) view: Arc<ScheduledOutbox>,
    pending: Option<i64>,
    changed_during_load: bool,
}

pub(super) fn close(c: &mut TelegramClient) {
    if let Some(session) = c.outbox.take() {
        // Let outstanding writes deliver their updates to the normal sync path.
        if session.view.status == OutboxStatus::Loading
            && let Some(id) = session.pending
        {
            c.pending_rpcs.remove(&id);
        }
        c.mark_dirty_slices(DirtySlices::SCHEDULED);
    }
}

pub(super) fn switch_chat(c: &mut TelegramClient, chat: Option<ChatId>) {
    close(c);
    let active = chat.map(|chat| DraftTarget::active(c, chat));
    c.scheduled_send = if c.pending_rpcs.values().any(
        |p| matches!(p, PendingRpc::ScheduleText{request,..} if Some(request.target) == active),
    ) {
        ScheduledSend::Pending
    } else {
        ScheduledSend::Idle
    };
    c.mark_dirty_slices(DirtySlices::SCHEDULED);
}

pub(super) fn disconnected(c: &mut TelegramClient) {
    let outstanding: Vec<_> = c
        .pending_rpcs
        .values()
        .filter_map(|rpc| match rpc {
            PendingRpc::ScheduleAttachment(request) => Some(request.random_id),
            _ => None,
        })
        .collect();
    if !outstanding.is_empty() {
        for id in outstanding {
            scheduled_upload::retire_request(c, id);
        }
        c.status_banner = Some(scheduled_upload::UNCERTAIN.into());
        c.mark_dirty_slices(DirtySlices::BANNER);
    }
    if let Some(id) = c.outbox.as_ref().and_then(|s| s.pending) {
        fail(c, id, "Connection lost. Refresh scheduled messages.".into());
    }
    if let Some(chat) = c.active_chat
        && c.scheduled_send == ScheduledSend::Pending
    {
        super::scheduled_text::failed(
            c,
            chat,
            "Connection lost. Check scheduled messages before retrying.".into(),
        );
    }
}

pub(super) fn fail(c: &mut TelegramClient, id: i64, reason: String) {
    if let Some(session) = &mut c.outbox
        && session.pending == Some(id)
    {
        session.pending = None;
        session.delivery_check = None;
        Arc::make_mut(&mut session.view).status = OutboxStatus::Failed(reason);
        c.mark_dirty_slices(DirtySlices::SCHEDULED);
    } else {
        c.status_banner = Some(reason);
        c.mark_dirty_slices(DirtySlices::BANNER);
    }
}

fn request(c: &mut TelegramClient, rpc: &impl TlFunction, status: OutboxStatus) {
    let Some(session) = &mut c.outbox else { return };
    let pending = match status {
        OutboxStatus::Updating(id) => {
            PendingRpc::ScheduledChange(session.view.chat, id, session.delivery_check)
        }
        OutboxStatus::Loading => PendingRpc::ScheduledHistory,
        _ => return,
    };
    let view = Arc::make_mut(&mut session.view);
    session.changed_during_load = false;
    view.status = match super::tracked_rpc(&mut c.link, &mut c.pending_rpcs, rpc, pending) {
        Ok(id) => {
            session.pending = Some(id);
            status
        }
        Err(reason) => {
            session.delivery_check = None;
            OutboxStatus::Failed(reason)
        }
    };
    c.mark_dirty_slices(DirtySlices::SCHEDULED);
}

fn load(c: &mut TelegramClient, peer: enums::InputPeer) {
    request(
        c,
        &messages::GetScheduledHistory { peer, hash: 0 },
        OutboxStatus::Loading,
    );
}

pub(super) fn dispatch(c: &mut TelegramClient, chat: ChatId, action: ScheduledAction) {
    if c.active_chat != Some(chat) {
        return;
    }
    let Some(peer) = c.input_peer_for(chat) else {
        return;
    };
    if action == ScheduledAction::Open && c.outbox.is_none() {
        let Some(mut view) = ScheduledOutbox::open_for(chat, c.topic_id()) else {
            return;
        };
        view.uploads = super::outgoing::interrupted_uploads(c, chat, view.topic_id);
        // A write outlives its sheet. A new snapshot could still show the pre-edit row.
        let outstanding = c.pending_rpcs.iter().find_map(|(&request, rpc)| match rpc {
            PendingRpc::ScheduledChange(owner, id, check) if *owner == chat => {
                Some((request, *id, check.filter(|r| r.topic_id == view.topic_id)))
            }
            _ => None,
        });
        if let Some((_, id, _)) = outstanding {
            view.status = OutboxStatus::Updating(id);
        }
        c.outbox = Some(Session {
            view: Arc::new(view),
            pending: outstanding.map(|(request, ..)| request),
            delivery_check: outstanding.and_then(|(_, _, check)| check),
            changed_during_load: false,
        });
        if outstanding.is_none() {
            load(c, peer);
        } else {
            c.mark_dirty_slices(DirtySlices::SCHEDULED);
        }
        return;
    }
    let Some(session) = c
        .outbox
        .as_ref()
        .filter(|s| s.view.chat == chat && s.view.topic_id == c.topic_id())
    else {
        return;
    };
    if action == ScheduledAction::Close {
        close(c);
        return;
    }
    if let ScheduledAction::ResumeUpload { original, .. }
    | ScheduledAction::DiscardUpload(original) = &action
    {
        if !session.view.uploads.contains(original) {
            return;
        }
        let result = super::outgoing::recover_upload(c, chat, action);
        let uploads = super::outgoing::interrupted_uploads(c, chat, c.topic_id());
        if let Some(session) = &mut c.outbox {
            let view = Arc::make_mut(&mut session.view);
            view.uploads = uploads;
            view.upload_error = result.err();
            c.mark_dirty_slices(DirtySlices::SCHEDULED);
        }
        return;
    }
    if session.pending.is_some() {
        return;
    }
    let original = match &action {
        ScheduledAction::Edit { original, .. }
        | ScheduledAction::SetRepeat { original, .. }
        | ScheduledAction::DiscardEdit(original)
        | ScheduledAction::Delete(original)
        | ScheduledAction::SendNow(original)
        | ScheduledAction::Reschedule(original, _) => original,
        ScheduledAction::Refresh => return load(c, peer),
        _ => return,
    };
    if session.view.status != OutboxStatus::Ready {
        return;
    }
    let Some(row) = session.view.messages.iter().find(|row| *row == original) else {
        c.status_banner = Some("The scheduled message changed. Review it again.".into());
        c.mark_dirty_slices(DirtySlices::BANNER);
        return;
    };
    if matches!(&action, ScheduledAction::SendNow(_))
        && let Some(reason) = (DraftTarget {
            chat,
            topic_id: row.context.topic_id,
        })
        .topic_restriction(c)
    {
        c.status_banner = Some(reason.into());
        c.mark_dirty_slices(DirtySlices::BANNER);
        return;
    }
    let id = row.id;
    let updating = OutboxStatus::Updating(id);
    match action {
        ScheduledAction::DiscardEdit(_)
            if row.body.as_ref().is_some_and(|b| b.recovery.is_some()) =>
        {
            scheduled_edits::discard(c, chat, id);
        }
        ScheduledAction::SendNow(_) => request(
            c,
            &messages::SendScheduledMessages {
                peer,
                id: vec![id.0],
            },
            updating,
        ),
        ScheduledAction::Delete(_) => request(
            c,
            &messages::DeleteScheduledMessages {
                peer,
                id: vec![id.0],
            },
            updating,
        ),
        ScheduledAction::Edit { .. }
        | ScheduledAction::SetRepeat { .. }
        | ScheduledAction::Reschedule(_, _) => {
            let mut copy = None;
            let mut edit = messages::EditMessage {
                no_webpage: row.body.as_ref().is_some_and(|body| body.no_webpage),
                invert_media: row.invert_media,
                peer,
                id: id.0,
                message: None,
                media: None,
                reply_markup: None,
                entities: None,
                schedule_date: Some(row.date.wire_date()),
                schedule_repeat_period: row.repeat_period,
                quick_reply_shortcut_id: None,
                rich_message: None,
            };
            let delivery = match action {
                ScheduledAction::Reschedule(_, at) => {
                    if scheduled_timestamp(i64::from(at), schedule_now()).is_none() {
                        c.status_banner = Some("Choose a later delivery time.".into());
                        c.mark_dirty_slices(DirtySlices::BANNER);
                        return;
                    }
                    edit.schedule_date = Some(at);
                    Some(crate::ScheduleDate::At(at))
                }
                ScheduledAction::SetRepeat { every, .. } => {
                    if !row.can_edit_repeat() || row.repeat() == every {
                        return;
                    }
                    if every.is_some() && !c.is_premium() {
                        c.status_banner =
                            Some("Repeating messages require Telegram Premium.".into());
                        c.mark_dirty_slices(DirtySlices::BANNER);
                        return;
                    }
                    if validate_delivery(c, chat, row.date).is_err() {
                        load(c, edit.peer);
                        return;
                    }
                    edit.schedule_repeat_period = every.map(crate::ScheduleRepeat::seconds);
                    Some(row.date)
                }
                ScheduledAction::Edit { text, .. } => {
                    if let crate::ScheduleDate::At(at) = row.date
                        && scheduled_timestamp(i64::from(at), schedule_now()).is_none()
                    {
                        load(c, edit.peer);
                        return;
                    }
                    let Some(body) = row.body.as_ref().filter(|body| body.accepts(&text)) else {
                        return;
                    };
                    let spans: Vec<_> =
                        crate::rich_text::edited_spans(&body.text, &text, &body.entities).collect();
                    if !crate::updates::chat_protected(chat, &c.chats) {
                        copy = scheduled_edits::prepare(row, &text, &spans);
                    }
                    edit.entities = Some(crate::rich_text::encode_entities(&text, &spans));
                    edit.message = Some(text);
                    None
                }
                _ => return,
            };
            if let Some(date) = delivery {
                let check = DeliveryCheck {
                    id,
                    topic_id: session.view.topic_id,
                    destination: row.context.topic_id,
                    reply_key: row.context.reply_key,
                    date,
                    seconds: edit.schedule_repeat_period,
                };
                if let Some(session) = &mut c.outbox {
                    session.delivery_check = Some(check);
                }
            }
            request(c, &edit, updating);
            if let Some(copy) = copy
                && c.outbox.as_ref().is_some_and(|s| s.pending.is_some())
            {
                scheduled_edits::remember(c, chat, id, copy);
            }
        }
        _ => {}
    }
}

pub(super) fn on_history(c: &mut TelegramClient, id: i64, body: &[u8]) {
    let Some(session) = c.outbox.as_mut().filter(|s| s.pending == Some(id)) else {
        return;
    };
    // A push may overtake an older server snapshot, including a deletion of an unseen row.
    if session.changed_during_load {
        let chat = session.view.chat;
        session.pending = None;
        dispatch(c, chat, ScheduledAction::Refresh);
        return;
    }
    let history = enums::messages::Messages::from_bytes(body);
    let coverage = if matches!(&history, Ok(enums::messages::Messages::Messages(_))) {
        scheduled_edits::Coverage::Complete
    } else {
        scheduled_edits::Coverage::Partial
    };
    if history.is_ok_and(|h| Arc::make_mut(&mut session.view).replace_history(h)) {
        session.pending = None;
        if let Some(check) = session.delivery_check.take()
            && !check.confirmed(&session.view)
        {
            Arc::make_mut(&mut session.view).status = OutboxStatus::Failed(
                "Telegram did not confirm the new schedule. Refresh before retrying.".into(),
            );
        }
        super::schedule_offsets::reconcile(c, &coverage);
        scheduled_edits::reconcile(c, coverage);
        c.mark_dirty_slices(DirtySlices::SCHEDULED);
    } else {
        fail(c, id, "Telegram did not return scheduled messages.".into());
    }
}

pub(super) fn on_change(c: &mut TelegramClient, id: i64, body: &[u8], now_ms: u64) {
    let Ok(updates) = enums::Updates::from_bytes(body) else {
        fail(
            c,
            id,
            "Telegram did not confirm the change. Refresh before retrying.".into(),
        );
        return;
    };
    sync::process_updates(c, updates, now_ms);
    if let Some(session) = c.outbox.as_mut().filter(|s| s.pending == Some(id)) {
        session.pending = None;
        let chat = session.view.chat;
        dispatch(c, chat, ScheduledAction::Refresh);
    }
}

pub(super) fn on_update(c: &mut TelegramClient, update: &enums::Update) {
    super::schedule_offsets::on_update(c, update);
    scheduled_edits::on_update(c, update);
    if let Some(session) = &mut c.outbox
        && Arc::make_mut(&mut session.view).apply_update(update)
    {
        session.changed_during_load |= session.view.status == OutboxStatus::Loading;
        super::schedule_offsets::reconcile(c, &scheduled_edits::Coverage::Partial);
        scheduled_edits::reconcile(c, scheduled_edits::Coverage::Partial);
        c.mark_dirty_slices(DirtySlices::SCHEDULED);
    }
}
