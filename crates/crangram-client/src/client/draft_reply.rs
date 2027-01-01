//! A draft may address a message inside a topic. The topic alone is not a reply.

use crangram_tl::api::{enums, types};

use super::{DraftTarget, TelegramClient, downloads};
use crate::{
    AttachmentReply, ChatId, DirtySlices, DraftReply, MessageQuote, SelectedQuote, updates,
};

pub(super) fn accepts(target: DraftTarget, c: &TelegramClient, reply: &DraftReply) -> bool {
    if target.chat.is_secret() || reply.id() <= 0 || i32::try_from(reply.id()).is_err() {
        return false;
    }
    let Some(quote) = reply.quote() else {
        return Some(reply.id()) != target.thread_root().map(i64::from);
    };
    // A draft can arrive before its history page.
    let source = reply.source().unwrap_or(target.chat);
    if let Some(chat) = reply.source() {
        let id = match chat {
            ChatId::Group(id) | ChatId::Channel(id) | ChatId::User(id) => id,
            ChatId::Secret(_) => return false,
        };
        if chat == target.chat || !(1..ChatId::CHANNEL_OFFSET).contains(&id) {
            return false;
        }
    }
    !updates::chat_protected(source, &c.chats)
        && downloads::cloud_message(c, source, reply.id()).is_none_or(|msg| {
            !msg.protected
                && !msg.is_service
                && quote.matches(msg)
                && (reply.source().is_none() || msg.external_quote_id(source).is_some())
        })
}

pub(super) fn incoming(
    target: DraftTarget,
    c: &TelegramClient,
    draft: &types::DraftMessage,
) -> Option<DraftReply> {
    let enums::InputReplyTo::Message(header) = draft.reply_to.as_ref()? else {
        return None;
    };
    if header.monoforum_peer_id.is_some()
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
    let reply = match &header.reply_to_peer_id {
        Some(peer) => DraftReply::External(SelectedQuote {
            source: updates::input_peer_to_chat_id(peer, c.session.user_id)?,
            message_id: header.reply_to_msg_id,
            excerpt: quote?,
        }),
        None => DraftReply::Local(AttachmentReply {
            message_id: header.reply_to_msg_id.into(),
            quote,
        }),
    };
    accepts(target, c, &reply).then_some(reply)
}

pub(super) fn current(c: &TelegramClient, target: DraftTarget, selection: &SelectedQuote) -> bool {
    target.is_active(c)
        && matches!(target.reply(c), Some(DraftReply::External(stored)) if stored == selection)
}

pub(super) fn open(c: &mut TelegramClient, target: DraftTarget, selection: &SelectedQuote) {
    if current(c, target, selection) && super::quote_jump::check_access(c, selection.source) {
        super::sync::handle_open_chat(c, Some(selection.source));
        super::chat_tools::handle_jump_to_message(c, selection.source, selection.message_id.into());
    }
}

pub(super) fn forget(c: &mut TelegramClient, chat: ChatId, message_ids: &[i64]) {
    forget_matching(c, |key, reply| {
        key == chat.stable_key() && message_ids.contains(&reply.id())
    });
}

/// Remove the cached header even if the original has never entered local history.
pub(super) fn forget_matching(c: &mut TelegramClient, matches: impl Fn(i64, &DraftReply) -> bool) {
    let affected = |key: &i64, reply: &DraftReply| {
        matches(reply.source().map_or(*key, ChatId::stable_key), reply)
    };
    let mut conflicts = false;
    for (target, version) in &mut c.draft_versions {
        conflicts |= version.forget_conflicting_reply(target.chat.stable_key(), affected);
    }
    let chats = c.drafts.forget_replies(affected);
    let topics = c
        .topic_drafts
        .forget_replies(|(key, _), reply| affected(key, reply));
    if chats {
        let result = crate::storage::save_drafts_for_session(&c.session, &c.drafts);
        super::draft_target::report_write(c, result);
    }
    if topics {
        let result = crate::storage::save_topic_drafts_for_session(&c.session, &c.topic_drafts);
        super::draft_target::report_write(c, result);
    }
    if chats || topics || conflicts {
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
}
