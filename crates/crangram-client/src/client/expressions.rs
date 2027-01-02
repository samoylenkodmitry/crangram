//! Stickers, saved GIFs, group read-by receipts, and forum topic switching.

use crangram_tl::{
    TlDeserialize,
    api::{enums, functions, types},
};
use cranpose_services::unix_time_secs;

use super::{PendingRpc, TelegramClient, messaging, random_i64, sync};
use crate::{
    ForumRequest, TopicHistory,
    forum::{TopicNews, read_topic, topic_of},
    model::{
        ChatId, ChatMessage, DirtySlices, MessageReadByState, ReadReceiptParticipant, SavedGifItem,
        SharedBytes, StickerItem, StickerSetSummary,
    },
    updates::{UserRecord, expand_stripped_jpeg, format_time_label},
};

pub(crate) fn handle_load_sticker_sets(c: &mut TelegramClient) {
    if !c.link.is_ready() {
        return;
    }
    if !c.expression_picker.sticker_sets.is_empty() {
        if c.expression_picker.stickers.is_empty()
            && let Some(first) = c.expression_picker.sticker_sets.first()
        {
            handle_select_sticker_set(c, first.id, first.access_hash);
        }
        return;
    }
    c.expression_picker.loading_stickers = true;
    c.mark_dirty_slices(DirtySlices::EXPRESSION);
    c.send_rpc_tracked(
        &functions::messages::GetAllStickers { hash: 0 },
        PendingRpc::GetAllStickers,
    );
}

pub(crate) fn on_all_stickers(c: &mut TelegramClient, body: &[u8]) {
    c.expression_picker.loading_stickers = false;
    let Ok(resp) = enums::messages::AllStickers::from_bytes(body) else {
        c.mark_dirty_slices(DirtySlices::EXPRESSION);
        return;
    };
    if let enums::messages::AllStickers::AllStickers(all) = resp {
        c.expression_picker.sticker_sets = all
            .sets
            .into_iter()
            .filter(|s| !s.archived && !s.emojis && !s.masks)
            .map(|s| StickerSetSummary {
                id: s.id,
                access_hash: s.access_hash,
                title: s.title,
                short_name: s.short_name,
                count: s.count,
            })
            .collect();
        if let Some(first) = c.expression_picker.sticker_sets.first().cloned() {
            handle_select_sticker_set(c, first.id, first.access_hash);
        }
        super::stickers_gifs::sync_installed_flags(c);
    }
    c.mark_dirty_slices(DirtySlices::EXPRESSION);
}

pub(crate) fn handle_select_sticker_set(c: &mut TelegramClient, set_id: i64, access_hash: i64) {
    if !c.link.is_ready() {
        return;
    }
    c.expression_picker.selected_set_id = Some(set_id);
    c.expression_picker.loading_stickers = true;
    c.mark_dirty_slices(DirtySlices::EXPRESSION);
    let req = functions::messages::GetStickerSet {
        stickerset: enums::InputStickerSet::Id(types::InputStickerSetId {
            id: set_id,
            access_hash,
        }),
        hash: 0,
    };
    c.send_rpc_tracked(&req, PendingRpc::GetStickerSet { set_id });
}

pub(crate) fn on_sticker_set(c: &mut TelegramClient, set_id: i64, body: &[u8]) {
    c.expression_picker.loading_stickers = false;
    if c.expression_picker.selected_set_id != Some(set_id) {
        c.mark_dirty_slices(DirtySlices::EXPRESSION);
        return;
    }
    let Ok(resp) = enums::messages::StickerSet::from_bytes(body) else {
        c.mark_dirty_slices(DirtySlices::EXPRESSION);
        return;
    };
    if let enums::messages::StickerSet::StickerSet(set) = resp {
        let mut emoji_by_doc = std::collections::HashMap::new();
        for pack in &set.packs {
            for &doc_id in &pack.documents {
                emoji_by_doc
                    .entry(doc_id)
                    .or_insert_with(|| pack.emoticon.clone());
            }
        }
        c.expression_picker.stickers = set
            .documents
            .into_iter()
            .filter_map(|doc| {
                let enums::Document::Document(d) = doc else {
                    return None;
                };
                let emoji = emoji_by_doc
                    .remove(&d.id)
                    .or_else(|| sticker_alt_emoji(&d.attributes))
                    .unwrap_or_else(|| "⭐".to_owned());
                let thumb_bytes = extract_doc_stripped_thumb(d.thumbs.as_deref());
                Some(StickerItem {
                    doc_id: d.id,
                    access_hash: d.access_hash,
                    file_reference: d.file_reference,
                    emoji,
                    mime_type: d.mime_type,
                    thumb_bytes,
                })
            })
            .collect();
    }
    c.mark_dirty_slices(DirtySlices::EXPRESSION);
}

pub(crate) fn handle_load_saved_gifs(c: &mut TelegramClient) {
    if !c.link.is_ready() {
        return;
    }
    if !c.expression_picker.saved_gifs.is_empty() {
        return;
    }
    c.expression_picker.loading_gifs = true;
    c.mark_dirty_slices(DirtySlices::EXPRESSION);
    c.send_rpc_tracked(
        &functions::messages::GetSavedGifs { hash: 0 },
        PendingRpc::GetSavedGifs,
    );
}

pub(crate) fn on_saved_gifs(c: &mut TelegramClient, body: &[u8]) {
    c.expression_picker.loading_gifs = false;
    let Ok(resp) = enums::messages::SavedGifs::from_bytes(body) else {
        c.mark_dirty_slices(DirtySlices::EXPRESSION);
        return;
    };
    if let enums::messages::SavedGifs::SavedGifs(saved) = resp {
        c.expression_picker.saved_gifs = saved
            .gifs
            .into_iter()
            .filter_map(|doc| {
                let enums::Document::Document(d) = doc else {
                    return None;
                };
                let (width, height) = doc_dimensions(&d.attributes);
                let thumb_bytes = extract_doc_stripped_thumb(d.thumbs.as_deref());
                Some(SavedGifItem {
                    doc_id: d.id,
                    access_hash: d.access_hash,
                    file_reference: d.file_reference,
                    width,
                    height,
                    mime_type: d.mime_type,
                    thumb_bytes,
                })
            })
            .collect();
    }
    c.mark_dirty_slices(DirtySlices::EXPRESSION);
}

pub(crate) fn finish_expression_loading(c: &mut TelegramClient) {
    c.expression_picker.loading_stickers = false;
    c.expression_picker.loading_gifs = false;
    c.mark_dirty_slices(DirtySlices::EXPRESSION);
}

pub(crate) fn handle_send_existing_document(
    c: &mut TelegramClient,
    chat: ChatId,
    doc_id: i64,
    access_hash: i64,
    file_reference: Vec<u8>,
    reply_to_id: Option<i64>,
) {
    let target = super::DraftTarget::active(c, chat);
    if let Some(reason) = target.topic_restriction(c) {
        c.status_banner = Some(reason.into());
        c.mark_dirty_slices(DirtySlices::BANNER);
        return;
    }
    let reply_to = target.reply_header(reply_to_id);
    handle_send_existing_document_with_reply(
        c,
        chat,
        doc_id,
        access_hash,
        file_reference,
        reply_to,
    );
}

pub(crate) fn handle_send_existing_document_with_reply(
    c: &mut TelegramClient,
    chat: ChatId,
    doc_id: i64,
    access_hash: i64,
    file_reference: Vec<u8>,
    reply_to: Option<enums::InputReplyTo>,
) {
    if chat.is_secret() || !c.link.is_ready() || super::slow_mode::reject(c, chat) {
        return;
    }
    let media = existing_document(doc_id, access_hash, file_reference, false);
    let random_id = random_i64();
    if let Some(mut req) = super::transfers::upload_request(c, chat, media, "", random_id, reply_to)
    {
        req.update_stickersets_order = true;
        c.send_rpc_tracked(&req, PendingRpc::SendMedia { chat, random_id });
    }
}

fn existing_document(
    id: i64,
    access_hash: i64,
    file_reference: Vec<u8>,
    spoiler: bool,
) -> enums::InputMedia {
    enums::InputMedia::Document(Box::new(types::InputMediaDocument {
        spoiler,
        id: enums::InputDocument::InputDocument(types::InputDocument {
            id,
            access_hash,
            file_reference,
        }),
        video_cover: None,
        video_timestamp: None,
        ttl_seconds: None,
        query: None,
    }))
}

pub(super) fn send_edited_gif(
    c: &mut TelegramClient,
    target: super::DraftTarget,
    draft: crate::EditedGifRequest,
) -> super::DispatchFeedback {
    use super::{DispatchFeedback, transfers::UploadChoice};
    let chat = target.chat;
    if chat.is_secret() || target != super::DraftTarget::active(c, chat) {
        return DispatchFeedback::rejected(
            c,
            "Choose the GIF again in the destination chat.".into(),
        );
    }
    if let Err(reason) = super::effects_dice_emoji::validate_media_effect(c, chat, draft.effect_id)
    {
        return DispatchFeedback::rejected(c, reason.into());
    }
    let choice =
        UploadChoice::from_draft(draft.reply, crate::AttachmentKind::Media, draft.delivery);
    let reply = match choice.prepare(c, target) {
        Ok(reply) => reply,
        Err(reason) => return DispatchFeedback::rejected(c, reason.into()),
    };
    // A new catalog can revoke the selection or refresh its file reference.
    let results = c
        .sticker_gif_catalog
        .gif_search_results
        .iter()
        .filter_map(|item| item.doc.as_ref());
    let Some(doc) = c
        .expression_picker
        .saved_gifs
        .iter()
        .chain(results)
        .find(|doc| doc.doc_id == draft.doc_id)
    else {
        return DispatchFeedback::rejected(
            c,
            "This GIF is no longer available. Choose it again.".into(),
        );
    };
    let media = existing_document(
        doc.doc_id,
        doc.access_hash,
        doc.file_reference.clone(),
        draft.spoiler == crate::MediaSpoilerMode::Spoiler,
    );
    let random_id = random_i64();
    let Some(mut request) =
        super::transfers::upload_request(c, chat, media, &draft.caption, random_id, reply.header)
    else {
        return DispatchFeedback::rejected(c, "Open this chat again to send the GIF.".into());
    };
    request.invert_media =
        !request.message.is_empty() && draft.placement == crate::CaptionPlacement::Above;
    request.effect = draft.effect_id;
    if draft.delivery.schedule_date().is_some() {
        return match super::scheduled::send_attachment(c, target, request, draft.delivery) {
            Ok(()) => DispatchFeedback::Handled,
            Err(reason) => DispatchFeedback::rejected(c, reason),
        };
    }
    request.silent = draft.delivery == crate::SendDeliveryMode::Silent;
    let pending = PendingRpc::SendMedia { chat, random_id };
    match super::tracked_rpc(&mut c.link, &mut c.pending_rpcs, &request, pending) {
        Ok(_) => DispatchFeedback::Handled,
        Err(reason) => DispatchFeedback::rejected(c, reason),
    }
}

pub(crate) fn handle_load_message_read_by(c: &mut TelegramClient, chat: ChatId, message_id: i64) {
    if chat.is_secret() || !c.link.is_ready() {
        return;
    }
    let Ok(msg_id) = i32::try_from(message_id) else {
        return;
    };
    let Some(peer) = c.input_peer_for(chat) else {
        return;
    };
    c.message_read_by = Some(MessageReadByState {
        chat,
        message_id,
        loading: true,
        readers: Vec::new(),
    });
    c.mark_dirty_slices(DirtySlices::MESSAGES);
    if matches!(chat, ChatId::User(_)) {
        let req = functions::messages::GetOutboxReadDate { peer, msg_id };
        c.send_rpc_tracked(&req, PendingRpc::GetMessageReadBy { chat, message_id });
    } else {
        let req = functions::messages::GetMessageReadParticipants { peer, msg_id };
        c.send_rpc_tracked(&req, PendingRpc::GetMessageReadBy { chat, message_id });
    }
}

pub(crate) fn on_message_read_by(
    c: &mut TelegramClient,
    chat: ChatId,
    message_id: i64,
    body: &[u8],
) {
    let Some(state) = c
        .message_read_by
        .as_mut()
        .filter(|s| s.chat == chat && s.message_id == message_id)
    else {
        return;
    };
    state.loading = false;
    let now_secs = unix_time_secs() as i32;
    if let ChatId::User(uid) = chat {
        if let Ok(read_date) = types::OutboxReadDate::from_bytes(body)
            && read_date.date > 0
        {
            let name = c
                .users
                .get(&uid)
                .map_or_else(|| format!("User {uid}"), UserRecord::display_name);
            state.readers = vec![ReadReceiptParticipant {
                user_id: uid,
                name,
                read_time_label: format_time_label(read_date.date, now_secs),
            }];
        }
    } else if let Ok(list) = Vec::<types::ReadParticipantDate>::from_bytes(body) {
        state.readers = list
            .into_iter()
            .map(|entry| {
                let name = c.users.get(&entry.user_id).map_or_else(
                    || format!("User {}", entry.user_id),
                    UserRecord::display_name,
                );
                ReadReceiptParticipant {
                    user_id: entry.user_id,
                    name,
                    read_time_label: format_time_label(entry.date, now_secs),
                }
            })
            .collect();
    }
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

pub(crate) fn finish_message_read_by_loading(
    c: &mut TelegramClient,
    chat: ChatId,
    message_id: i64,
) {
    if let Some(state) = c
        .message_read_by
        .as_mut()
        .filter(|s| s.chat == chat && s.message_id == message_id)
    {
        state.loading = false;
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
}

pub(crate) fn fetch_forum_topics(c: &mut TelegramClient, chat: ChatId) {
    request_forum_page(c, chat, ForumRequest::Refresh);
}

pub(super) fn request_forum_page(c: &mut TelegramClient, chat: ChatId, action: ForumRequest) {
    let ChatId::Channel(cid) = chat else { return };
    if !c.chats.get(&cid).is_some_and(|rec| rec.is_forum) {
        return;
    }
    let Some(peer) = c.input_peer_for(chat) else {
        return;
    };
    let list = c.forum_topics.entry(chat.stable_key()).or_default();
    let Some(request) = list.request(peer, action) else {
        return;
    };
    let pending = PendingRpc::GetForumTopics { chat };
    if !c.link.is_ready()
        || super::tracked_rpc(&mut c.link, &mut c.pending_rpcs, &request, pending).is_err()
    {
        list.fail();
    }
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

pub(super) fn fail_forum_page(c: &mut TelegramClient, chat: ChatId) {
    if let Some(list) = c.forum_topics.get_mut(&chat.stable_key()) {
        list.fail();
        if c.active_chat == Some(chat) || c.share_forum == Some(chat) {
            c.mark_dirty_slices(DirtySlices::MESSAGES);
        }
    }
}

pub(super) fn disconnect_forums(c: &mut TelegramClient) {
    for list in c.forum_topics.values_mut() {
        list.fail();
    }
    if c.share_forum.is_some() {
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
}

pub(crate) fn on_forum_topics(c: &mut TelegramClient, chat: ChatId, body: &[u8]) {
    let Ok(mut response) = types::messages::ForumTopics::from_bytes(body) else {
        fail_forum_page(c, chat);
        return;
    };
    sync::ingest_users_chats(c, &response.users, &response.chats);
    let key = chat.stable_key();
    for entry in &mut response.topics {
        if let enums::ForumTopic::ForumTopic(topic) = entry {
            if c.topic_drafts.pending_clear(&(key, topic.id)) {
                topic.draft = None;
            }
            super::DraftTarget {
                chat,
                topic_id: Some(topic.id),
            }
            .seed_options(c, topic.draft.as_ref());
        }
    }
    super::mutes::observe_topics(c, &response.topics);
    let Some(list) = c.forum_topics.get_mut(&key) else {
        return;
    };
    list.apply_page(
        response,
        &c.users,
        &c.chats,
        unix_time_secs() as i32,
        |id| c.topic_drafts.get(&(key, id)).cloned(),
    );
    let synced_rows = list.rows().to_vec();
    super::unread_alerts::sync_forum_topics(c, chat, &synced_rows);
    if c.active_chat == Some(chat) || c.share_forum == Some(chat) {
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
}

/// Shows a live message in the topic rows of its forum.
pub(super) fn observe_topic_message(
    c: &mut TelegramClient,
    raw: &enums::Message,
    chat: ChatId,
    message: &ChatMessage,
) {
    let Some(list) = c.forum_topics.get_mut(&chat.stable_key()) else {
        return;
    };
    let topic_id = topic_of(raw);
    let news = list.observe(message, topic_id, unix_time_secs() as i32);
    if c.active_chat != Some(chat) {
        return;
    }
    match news {
        TopicNews::Shown => c.mark_dirty_slices(DirtySlices::MESSAGES),
        TopicNews::UnknownTopic if topic_id != TopicHistory::GENERAL => fetch_forum_topics(c, chat),
        TopicNews::UnknownTopic => {}
    }
}

/// Marks the open topic read and takes what it held from the count of its forum.
pub(super) fn mark_topic_read(c: &mut TelegramClient, chat: ChatId, topic_id: i32, max_id: i32) {
    if !apply_topic_read(c, chat, topic_id, max_id) {
        return;
    }
    if let Some(peer) = c.input_peer_for(chat) {
        let req = functions::messages::ReadDiscussion {
            peer,
            msg_id: topic_id,
            read_max_id: max_id,
        };
        if let Err(err) = c.link.send_rpc(&req) {
            log::debug!("failed to mark a topic read: {err}");
        }
    }
}

pub(super) fn apply_topic_read(
    c: &mut TelegramClient,
    chat: ChatId,
    topic_id: i32,
    max_id: i32,
) -> bool {
    c.posted_alerts.read(chat, Some(topic_id), Some(max_id));
    let key = chat.stable_key();
    let Some(read) = c
        .forum_topics
        .get_mut(&key)
        .and_then(|list| read_topic(&mut list.rows, topic_id, max_id))
    else {
        return false;
    };
    if let Some(dialog) = c.dialogs.get_mut(&key) {
        dialog.unread_count = dialog.unread_count.saturating_sub(read);
    }
    sync::recompute_folder_unreads(c);
    c.mark_dirty_slices(DirtySlices::DIALOGS.union(DirtySlices::MESSAGES));
    true
}

pub(crate) fn handle_select_forum_topic(
    c: &mut TelegramClient,
    chat: ChatId,
    topic_id: Option<i32>,
) {
    let next = topic_id.map(|id| TopicHistory::new(chat, id, None));
    show_topic(c, chat, next);
}

pub(super) fn show_topic(c: &mut TelegramClient, chat: ChatId, next: Option<TopicHistory>) {
    if c.active_chat != Some(chat) {
        return;
    }
    c.history_error = None;
    if c.topic_id() != next.as_ref().map(|target| target.topic_id) {
        c.active_topic = next;
        if let Some(topic) = &mut c.active_topic {
            for (&id, pending) in &c.pending_random_ids {
                if pending.chat == chat
                    && pending.topic_id.unwrap_or(TopicHistory::GENERAL) == topic.topic_id
                {
                    topic.include(id);
                }
            }
        }
        super::scheduled::switch_chat(c, Some(chat));
        let previous = c.in_chat_search.take();
        super::chat_tools::cancel_chat_navigation(c);
        if let Some(search) = previous {
            super::chat_tools::handle_search_chat_messages(c, chat, search.query);
        }
    } else if let (Some(current), Some(target)) = (&mut c.active_topic, next) {
        current.seek(target.anchor());
    }
    if c.active_topic.is_some() {
        super::album_composer::resume(c, chat);
        super::pinned::ensure_loaded(c, chat, c.topic_id());
        request_topic(c, chat);
    } else {
        sync::handle_open_chat(c, Some(chat));
    }
}

pub(super) fn request_topic(c: &mut TelegramClient, chat: ChatId) {
    let Some(topic) = c.active_topic.as_ref().filter(|topic| topic.chat == chat) else {
        return;
    };
    let Some(peer) = c.input_peer_for(chat) else {
        // Topic retries use the active TopicHistory cursor.
        sync::missing_history_peer(c, chat, 0);
        return;
    };
    let topic_id = topic.topic_id;
    let req = topic.request(peer);
    c.pending_rpcs
        .retain(|_, rpc| !matches!(rpc, PendingRpc::GetForumTopicMessages { .. }));
    c.history_error = None;
    c.jump_target_message_id = None;
    c.first_unread_id = None;
    let pending = PendingRpc::GetForumTopicMessages { chat, topic_id };
    match super::tracked_rpc(&mut c.link, &mut c.pending_rpcs, &req, pending) {
        Ok(_) => c.history_loading = Some((chat, Some(topic_id))),
        Err(reason) => {
            c.history_loading = None;
            c.history_error = Some((req.offset_id, reason));
        }
    }
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

pub(crate) fn on_forum_topic_messages(
    c: &mut TelegramClient,
    chat: ChatId,
    topic_id: i32,
    body: &[u8],
) {
    if c.history_loading == Some((chat, Some(topic_id))) {
        c.history_loading = None;
    }
    if c.active_chat != Some(chat) || c.topic_id() != Some(topic_id) {
        c.mark_dirty_slices(DirtySlices::MESSAGES);
        return;
    }
    let (raw_msgs, users, chats, extent) = match enums::messages::Messages::from_bytes(body) {
        Ok(enums::messages::Messages::Messages(m)) => {
            (m.messages, m.users, m.chats, crate::HistoryExtent::Complete)
        }
        Ok(enums::messages::Messages::Slice(m)) => {
            (m.messages, m.users, m.chats, crate::HistoryExtent::Slice)
        }
        Ok(enums::messages::Messages::ChannelMessages(m)) => {
            (m.messages, m.users, m.chats, crate::HistoryExtent::Slice)
        }
        Ok(enums::messages::Messages::NotModified(_)) | Err(_) => {
            c.history_error = Some((0, "Could not read the topic history".into()));
            c.mark_dirty_slices(DirtySlices::MESSAGES);
            return;
        }
    };
    let target = c
        .active_topic
        .as_mut()
        .and_then(|topic| topic.apply_page(&raw_msgs, extent));
    sync::ingest_users_chats(c, &users, &chats);
    let now_secs = unix_time_secs() as i32;
    for msg in raw_msgs.iter().rev() {
        sync::ingest_message(c, msg, now_secs, messaging::MessageOrigin::History);
    }
    if let Some(target) = target {
        let target = i64::from(target);
        if c.active_topic
            .as_ref()
            .is_some_and(|topic| topic.contains(target))
        {
            c.jump_target_message_id = Some(target);
        } else {
            c.status_banner = Some("Message unavailable in this topic".into());
            c.mark_dirty_slices(DirtySlices::BANNER);
        }
    }
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

pub(super) fn sticker_alt_emoji(attrs: &[enums::DocumentAttribute]) -> Option<String> {
    attrs.iter().find_map(|attr| match attr {
        enums::DocumentAttribute::Sticker(s) if !s.alt.is_empty() => Some(s.alt.clone()),
        _ => None,
    })
}

pub(super) fn doc_dimensions(attrs: &[enums::DocumentAttribute]) -> (u32, u32) {
    for attr in attrs {
        match attr {
            enums::DocumentAttribute::Video(v) => {
                return (
                    u32::try_from(v.w.max(0)).unwrap_or(240),
                    u32::try_from(v.h.max(0)).unwrap_or(180),
                );
            }
            enums::DocumentAttribute::ImageSize(s) => {
                return (
                    u32::try_from(s.w.max(0)).unwrap_or(240),
                    u32::try_from(s.h.max(0)).unwrap_or(180),
                );
            }
            _ => {}
        }
    }
    (240, 180)
}

pub(super) fn extract_doc_stripped_thumb(
    thumbs: Option<&[enums::PhotoSize]>,
) -> Option<SharedBytes> {
    thumbs?.iter().find_map(|size| match size {
        enums::PhotoSize::PhotoStrippedSize(s) => expand_stripped_jpeg(&s.bytes),
        enums::PhotoSize::PhotoCachedSize(s) if !s.bytes.is_empty() => {
            Some(SharedBytes::new(s.bytes.clone()))
        }
        _ => None,
    })
}
