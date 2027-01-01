//! One-shot private text approvals. A paid request has no replayable outbox entry.

use crangram_mtproto::RpcErrorInfo;
use crangram_tl::{TlDeserialize, api::enums};

use super::{
    DispatchFeedback, PendingRpc, TelegramClient, contact_policy, messaging, random_i64, sync,
    tracked_rpc,
};
use crate::{ChatId, ContactPolicy, DirtySlices, PrivateTextQuote, RichText, SendDeliveryMode};

pub(crate) struct Submission {
    quote: PrivateTextQuote,
    random_id: i64,
    body: RichText,
}

pub(super) fn update(c: &mut TelegramClient) {
    let pending = c.pending_rpcs.values().any(
        |p| matches!(p, PendingRpc::PaidPrivateText(s) if Some(s.quote.recipient) == c.active_chat),
    );
    c.album_store.state.payment = None;
    c.private_text.sending = pending;
    c.private_text.quote = if pending { None } else { current_price(c) };
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

fn current_price(c: &TelegramClient) -> Option<PrivateTextQuote> {
    let recipient = c.active_chat?;
    let ContactPolicy::Stars(amount) = contact_policy::policy(c, recipient) else {
        return None;
    };
    Some(PrivateTextQuote {
        sender: ChatId::User(c.session.user_id?),
        recipient,
        stars: std::num::NonZeroU64::new(u64::try_from(amount).ok()?)?,
        revision: random_i64(),
    })
}

pub(super) fn price(c: &TelegramClient, chat: ChatId, quote: PrivateTextQuote) -> Option<i64> {
    let stars = i64::try_from(quote.stars.get()).ok()?;
    (quote.recipient == chat
        && c.active_chat == Some(chat)
        && c.private_text.quote == Some(quote)
        && !c.private_text.sending
        && c.session.user_id.map(ChatId::User) == Some(quote.sender)
        && contact_policy::policy(c, chat) == ContactPolicy::Stars(stars))
    .then_some(stars)
}

pub(super) fn submit(
    c: &mut TelegramClient,
    quote: PrivateTextQuote,
    text: String,
) -> DispatchFeedback {
    let chat = quote.recipient;
    let Some(stars) = price(c, chat, quote) else {
        return DispatchFeedback::rejected(c, "Review the current price before sending.".into());
    };
    let Some(peer) = c.input_peer_for(chat) else {
        return DispatchFeedback::KeepDraft;
    };
    let body = crate::parse_markdown(text.trim());
    if body.text.trim().is_empty() {
        return DispatchFeedback::KeepDraft;
    }
    let random_id = random_i64();
    let entities = crate::rich_text::encode_entities_with_users(&body.text, &body.entities, |id| {
        c.input_user_for(id)
    });
    let mut req = messaging::text_request(
        peer,
        body.text.clone(),
        entities,
        None,
        random_id,
        SendDeliveryMode::Normal,
    );
    req.allow_paid_stars = Some(stars);
    // The editor clears the unchanged draft only after a matching server receipt.
    req.clear_draft = false;
    let submission = Submission {
        quote,
        random_id,
        body,
    };
    let result = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::PaidPrivateText(submission),
    );
    update(c);
    match result {
        Ok(_) => DispatchFeedback::Handled,
        Err(reason) => DispatchFeedback::rejected(c, reason),
    }
}

fn has_receipt(updates: &[enums::Update], random_id: i64) -> bool {
    updates
        .iter()
        .any(|u| matches!(u,enums::Update::MessageId(id) if id.random_id == random_id && id.id > 0))
}

pub(super) fn received(c: &mut TelegramClient, submission: Submission, bytes: &[u8], now_ms: u64) {
    let Submission {
        quote,
        random_id,
        body,
    } = submission;
    let chat = quote.recipient;
    let result = enums::Updates::from_bytes(bytes);
    let confirmed = match &result {
        Ok(enums::Updates::UpdateShortSentMessage(short)) if short.out && short.id > 0 => {
            let row = messaging::local_text(c, chat, random_id, short.date, body, None, None);
            messaging::append_message(c, chat, row, messaging::MessageOrigin::Live);
            messaging::on_sent_message(c, chat, random_id, bytes, now_ms, None);
            true
        }
        Ok(enums::Updates::Updates(batch)) => has_receipt(&batch.updates, random_id),
        Ok(enums::Updates::Combined(batch)) => has_receipt(&batch.updates, random_id),
        _ => false,
    };
    if let Ok(other) = result
        && !matches!(other, enums::Updates::UpdateShortSentMessage(_))
    {
        sync::process_updates(c, other, now_ms);
    }
    if c.active_chat == Some(chat) {
        if confirmed {
            c.private_text.delivered = Some(quote.revision);
        } else {
            c.status_banner = Some(
                "Telegram did not confirm the payment. Check this chat before retrying.".into(),
            );
            c.mark_dirty_slices(DirtySlices::BANNER);
        }
        update(c);
    }
}

pub(super) fn failed(c: &mut TelegramClient, submission: Submission, error: &RpcErrorInfo) {
    let chat = submission.quote.recipient;
    if c.active_chat != Some(chat) {
        return;
    }
    let (changed, reason) = contact_policy::send_error(error);
    c.status_banner = Some(reason);
    c.mark_dirty_slices(DirtySlices::BANNER);
    update(c);
    if changed {
        contact_policy::refresh(c, chat);
    }
}
