//! A draft may address a message inside a topic. The topic alone is not a reply.

use crangram_tl::api::{enums, types};

use super::{DraftTarget, TelegramClient, downloads};
use crate::{AttachmentReply, ChatId, DirtySlices, MessageQuote, updates};

pub(super) fn accepts(target: DraftTarget, c: &TelegramClient, reply: &AttachmentReply) -> bool {
    if target.chat.is_secret() || reply.message_id <= 0 || i32::try_from(reply.message_id).is_err()
    {
        return false;
    }
    let Some(quote) = &reply.quote else {
        return Some(reply.message_id) != target.thread_root().map(i64::from);
    };
    // A draft can arrive before its history page.
    !updates::chat_protected(target.chat, &c.chats)
        && downloads::cloud_message(c, target.chat, reply.message_id)
            .is_none_or(|msg| !msg.protected && !msg.is_service && quote.matches(msg))
}

pub(super) fn incoming(
    target: DraftTarget,
    c: &TelegramClient,
    draft: &types::DraftMessage,
) -> Option<AttachmentReply> {
    let enums::InputReplyTo::Message(header) = draft.reply_to.as_ref()? else {
        return None;
    };
    if header.reply_to_peer_id.is_some()
        || header.monoforum_peer_id.is_some()
        || header.todo_item_id.is_some()
        || header.poll_option.is_some()
        || header.quote_rich.is_some()
        || header
            .top_msg_id
            .is_some_and(|id| target.topic_id != Some(id))
    {
        return None;
    }
    let quote = match &header.quote_text {
        Some(text) => {
            let offset = usize::try_from(header.quote_offset.unwrap_or_default()).ok()?;
            let spans =
                updates::parse_entities(text, header.quote_entities.as_deref().unwrap_or_default());
            Some(MessageQuote::selected_in(
                text,
                &spans,
                offset,
                0,
                text.len(),
            )?)
        }
        None => None,
    };
    let reply = AttachmentReply {
        message_id: header.reply_to_msg_id.into(),
        quote,
    };
    accepts(target, c, &reply).then_some(reply)
}

pub(super) fn forget(c: &mut TelegramClient, chat: ChatId, message_ids: &[i64]) {
    let active = DraftTarget::active(c, chat);
    let mut changed = false;
    for (target, version) in &mut c.draft_versions {
        if target.chat == chat
            && version
                .reply
                .as_ref()
                .is_some_and(|r| message_ids.contains(&r.message_id))
        {
            version.reply = None;
            changed |= *target == active;
        }
    }
    if changed && active.is_active(c) {
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
}
