//! Cloud message send/edit/delete/react, optimistic correlation, drafts, typing, and voice notes.

use crangram_tl::{
    TlDeserialize,
    api::{enums, functions, types},
    secret::{
        enums::DecryptedMessageAction,
        types::{DecryptedMessageActionDeleteMessages, DecryptedMessageActionReadMessages},
    },
};
use cranpose_services::{AudioFocus, fill_random, unix_time_ms, unix_time_secs};

use super::{
    DispatchFeedback, PendingRpc, TelegramClient,
    downloads::{self, FileState},
    random_i64, secret, sync,
};
use crate::{
    MediaStream,
    media::{MAX_FILE_BYTES, PartsFor},
    model::{
        ChatId, ChatMessage, DeliveryState, DialogSummary, DirtySlices, ExportContent,
        MessageAttachment, SendDeliveryMode, SharedBytes, TextSpan,
    },
    rich_text::parse_markdown,
    storage::{
        load_cached_message_media, load_media, media_blob_key, message_media_cache_key,
        save_secrets_for_session,
    },
    updates::{
        UserRecord, extract_forwarded_from, extract_media, format_time_label, message_preview,
        parse_entities, pending_webpage_id,
    },
};

pub(crate) const TYPING_EXPIRY_MS: u64 = 6_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MessageOrigin {
    Live,
    Reminder,
    ForumTopic(i32),
    GroupReply(i32),
    Direct(Option<i32>),
    History,
}

pub(super) enum TextReply {
    Local {
        reply_to_id: Option<i64>,
        quote: Option<crate::MessageQuote>,
    },
    External(crate::SelectedQuote),
    DraftQuote(crate::SelectedQuote),
    Direct {
        topic_id: Option<i32>,
        alert: Option<crate::NotificationLink>,
    },
}

pub(super) fn handle_send_text(
    c: &mut TelegramClient,
    chat: ChatId,
    crate::RichText { text, entities }: crate::RichText,
    reply: TextReply,
    delivery_mode: SendDeliveryMode,
    preview: crate::LinkPreview,
) -> DispatchFeedback {
    if super::contact_policy::reject(c, chat)
        || (delivery_mode.schedule_date().is_none() && super::slow_mode::reject(c, chat))
    {
        return DispatchFeedback::KeepDraft;
    }
    let trimmed_start = text.trim_start();
    let lead = text.len() - trimmed_start.len();
    let body = trimmed_start.trim_end().to_owned();
    if body.is_empty() {
        return DispatchFeedback::KeepDraft;
    }
    let body_len = body.len();
    let adjusted_entities: Vec<TextSpan> = entities
        .into_iter()
        .filter_map(|span| {
            let start = span.start.saturating_sub(lead).min(body_len);
            let end = span.end.saturating_sub(lead).min(body_len);
            (start < end && body.is_char_boundary(start) && body.is_char_boundary(end)).then_some(
                TextSpan {
                    start,
                    end,
                    kind: span.kind,
                },
            )
        })
        .collect();
    let random_id = random_i64();
    let now_secs = unix_time_secs() as i32;
    let schedule = delivery_mode.schedule_date();
    if schedule.is_some() && chat.is_secret() {
        super::scheduled_text::failed(c, chat, "Scheduled messages require a cloud chat.".into());
        return DispatchFeedback::KeepDraft;
    }
    let from_composer = matches!(reply, TextReply::Local { .. } | TextReply::DraftQuote(_));
    let mut notification = None;
    let (target, reply_to_id, quote, external, origin) = match reply {
        TextReply::Local { reply_to_id, quote } => (
            super::DraftTarget::active(c, chat),
            reply_to_id,
            quote,
            None,
            MessageOrigin::Live,
        ),
        TextReply::External(selection) | TextReply::DraftQuote(selection) => (
            super::DraftTarget::active(c, chat),
            None,
            None,
            Some(selection),
            MessageOrigin::Live,
        ),
        TextReply::Direct { topic_id, alert } => {
            let parent = if let Some(link) = alert {
                let crate::notification_link::Target::Message {
                    chat: destination,
                    id,
                    ..
                } = link.target
                else {
                    return DispatchFeedback::KeepDraft;
                };
                if destination != chat || c.session.account_key() != Some(link.account_key()) {
                    return DispatchFeedback::KeepDraft;
                }
                notification = Some(link);
                Some(i64::from(id))
            } else {
                None
            };
            let captured = super::DraftTarget { chat, topic_id };
            if !captured.valid() {
                return DispatchFeedback::rejected(c, "Invalid forum topic for this chat.".into());
            }
            (
                captured,
                parent,
                None,
                None,
                MessageOrigin::Direct(topic_id),
            )
        }
    };
    if let Some(reason) = target.topic_restriction(c) {
        if schedule.is_some() {
            super::scheduled_text::fail_for(c, target, reason.into());
        }
        return DispatchFeedback::rejected(c, reason.into());
    }
    if let ChatId::Secret(secret_id) = chat {
        if external.is_some() {
            return DispatchFeedback::rejected(c, "Select a cloud chat for this reply.".into());
        }
        if !c.link.is_ready() {
            return DispatchFeedback::rejected(c, "Connect to Telegram and retry.".into());
        }
        return match secret::send_secret_text(c, secret_id, body, reply_to_id, random_id, now_secs)
        {
            Ok(()) => {
                if from_composer {
                    target.clear(c);
                }
                DispatchFeedback::Handled
            }
            Err(reason) => DispatchFeedback::rejected(c, reason),
        };
    }
    if let Some(passage) = &quote
        && let Err(reason) = super::quoted_reply::validate_local(c, chat, reply_to_id, passage)
    {
        return DispatchFeedback::rejected(c, reason.into());
    }
    let Some(peer) = c.input_peer_for(chat) else {
        return DispatchFeedback::KeepDraft;
    };
    let preview = preview.checked(&body, &adjusted_entities);
    let tl_entities =
        crate::rich_text::encode_entities_with_users(&body, &adjusted_entities, |uid| {
            c.input_user_for(uid)
        });
    // Remember the range and a digest of the formatted selection. The source
    // text stays in chat history and must still match at retry time.
    let anchor = if let Some(selection) = &external {
        Some(crate::storage::outbox::QuoteAnchor::cross_chat(selection))
    } else {
        quote
            .as_ref()
            .filter(|_| reply_to_id.is_some() && schedule.is_none())
            .map(crate::storage::outbox::QuoteAnchor::capture)
    };
    let (reply_to, reply_preview) = if let Some(selection) = external {
        match super::quoted_reply::prepare(c, target, selection) {
            Ok(verified) => {
                let (header, excerpt) = verified.into_parts(c);
                (header, Some(excerpt))
            }
            Err(reason) => return DispatchFeedback::rejected(c, reason.into()),
        }
    } else {
        let excerpt = if schedule.is_none() {
            quote
                .as_ref()
                .map(|q| q.preview().into_owned())
                .or_else(|| reply_to_id.and_then(|id| resolve_reply_preview(c, chat, id)))
                .map(Into::into)
        } else {
            None
        };
        let mut header = target.reply_header(reply_to_id);
        if let Some(quote) = quote {
            quote.apply_with_users(&mut header, |uid| c.input_user_for(uid));
        }
        (header, excerpt)
    };
    let mut req = text_request(peer, body, tl_entities, reply_to, random_id, delivery_mode);
    req.send_as = super::send_as::input_peer_for(c, chat);
    // Only the main composer owns the saved draft and armed message effect.
    req.clear_draft = from_composer
        && (schedule.is_none()
            || (target.conflict(c).is_none()
                && target.text(c).is_none_or(|draft| {
                    draft.trim() == req.message
                        || crate::parse_markdown(draft.trim()).text == req.message
                })));
    let armed_effect = if from_composer {
        super::effects_dice_emoji::armed_effect_for_chat(c, chat)
    } else {
        None
    };
    req.effect = armed_effect;
    let layout = preview.layout();
    let options = if schedule.is_none() {
        Some(crate::storage::outbox::Options {
            notification,
            silent: req.silent,
            send_as: req.send_as.as_ref().and_then(|sender| {
                crate::updates::input_peer_to_chat_id(sender, c.session.user_id)
            }),
            effect: req.effect,
            preview: preview.clone(),
            quote: anchor,
        })
    } else {
        None
    };
    let clear_draft = req.clear_draft;
    let req = super::text_request::TextRequest::new(req, preview);
    if schedule.is_some() {
        let request = super::scheduled::Submission {
            target,
            delivery: delivery_mode,
            random_id,
        };
        let revision = clear_draft.then(|| target.revision(c));
        return super::scheduled_text::send(c, request, req, revision);
    }
    let body = match req.submit_now(c, target, random_id, layout, options.as_ref()) {
        Ok(sent) => sent,
        Err(reason) => return DispatchFeedback::rejected(c, reason),
    };
    super::effects_dice_emoji::consume_selected_effect(
        c,
        chat,
        random_id,
        armed_effect,
        unix_time_ms(),
    );
    let local_msg = local_text(
        c,
        chat,
        random_id,
        now_secs,
        crate::RichText {
            text: body,
            entities: adjusted_entities,
        },
        reply_to_id,
        reply_preview,
    );
    if let Some(options) = options
        && let Err(err) = crate::storage::outbox::save(&c.session, target, &local_msg, &options)
    {
        log::warn!("failed to persist pending text: {err}");
        c.status_banner = Some("This message may be unavailable for retry after restart.".into());
        c.mark_dirty_slices(DirtySlices::BANNER);
    }
    if from_composer {
        target.clear(c);
    }
    append_message(c, chat, local_msg, origin);
    DispatchFeedback::Handled
}

pub(super) fn local_text(
    c: &TelegramClient,
    chat: ChatId,
    random_id: i64,
    date: i32,
    body: crate::RichText,
    reply_to_id: Option<i64>,
    reply_preview: Option<crate::ReplyExcerpt>,
) -> ChatMessage {
    ChatMessage {
        protected: crate::updates::chat_protected(chat, &c.chats),
        comments: None,
        id: random_id,
        sender_id: c.session.user_id.map(ChatId::User),
        sender_name: "You".to_owned(),
        outgoing: true,
        text: body.text,
        entities: body.entities,
        date,
        time_label: format_time_label(date, unix_time_secs() as i32),
        edited: false,
        pinned: false,
        forwarded_from: None,
        forwarded_from_chat: None,
        reply_to_id,
        reply_preview,
        delivery: DeliveryState::Pending,
        reactions: Vec::new(),
        attachment: None,
        ttl_seconds: 0,
        ttl_remaining_secs: None,
        is_service: false,
        views: None,
        post_author: None,
        grouped_id: None,
        fact_check: None,
    }
}

// A direct post addresses the root. Only a reply below the root needs both IDs.
pub(super) fn reply_ids(root: Option<i32>, parent_id: Option<i64>) -> (Option<i64>, Option<i32>) {
    let specific = parent_id.and_then(|id| i32::try_from(id).ok().filter(|&n| n > 0));
    match (root, specific) {
        (Some(root), Some(parent)) if parent != root => (Some(i64::from(parent)), Some(root)),
        (Some(root), _) => (Some(i64::from(root)), None),
        (None, Some(parent)) => (Some(i64::from(parent)), None),
        (None, None) => (None, None),
    }
}

pub(super) fn reply_header(
    reply_to_id: Option<i32>,
    top_msg_id: Option<i32>,
) -> Option<enums::InputReplyTo> {
    reply_to_id.or(top_msg_id).map(|id| {
        enums::InputReplyTo::Message(Box::new(types::InputReplyToMessage {
            reply_to_msg_id: id,
            top_msg_id,
            reply_to_peer_id: None,
            quote_text: None,
            quote_entities: None,
            quote_offset: None,
            monoforum_peer_id: None,
            todo_item_id: None,
            poll_option: None,
            quote_rich: None,
        }))
    })
}

pub(super) fn text_request(
    peer: enums::InputPeer,
    body: String,
    tl_entities: Vec<enums::MessageEntity>,
    reply_to: Option<enums::InputReplyTo>,
    random_id: i64,
    delivery_mode: SendDeliveryMode,
) -> functions::messages::SendMessage {
    functions::messages::SendMessage {
        no_webpage: false,
        silent: delivery_mode == SendDeliveryMode::Silent,
        background: false,
        clear_draft: true,
        noforwards: false,
        update_stickersets_order: false,
        invert_media: false,
        allow_paid_floodskip: false,
        peer,
        reply_to,
        message: body,
        random_id,
        reply_markup: None,
        entities: (!tl_entities.is_empty()).then_some(tl_entities),
        schedule_date: delivery_mode
            .schedule_date()
            .map(crate::ScheduleDate::wire_date),
        schedule_repeat_period: delivery_mode.repeat().map(crate::ScheduleRepeat::seconds),
        send_as: None,
        quick_reply_shortcut: None,
        effect: None,
        allow_paid_stars: None,
        suggested_post: None,
        rich_message: None,
    }
}

pub(crate) fn prepare_edited_text(
    c: &TelegramClient,
    chat: ChatId,
    message_id: i64,
    text: &str,
) -> crate::RichText {
    let mut parsed = parse_markdown(text);
    if let Some(original) = c
        .messages
        .get(&chat.stable_key())
        .and_then(|items| items.iter().find(|m| m.id == message_id))
        .or_else(|| super::discussion::find_message(c, chat, message_id))
    {
        parsed.preserve_quotes(&original.text, &original.entities);
        parsed.preserve_links(&original.text, &original.entities);
        parsed.preserve_mentions(&original.text, &original.entities);
        parsed.preserve_dates(&original.text, &original.entities);
        parsed.preserve_custom_emoji(&original.text, &original.entities);
    }
    parsed
}

pub(crate) fn handle_edit_message(
    c: &mut TelegramClient,
    chat: ChatId,
    message_id: i64,
    text: String,
    preview: crate::LinkPreview,
) -> DispatchFeedback {
    if chat.is_secret() {
        return DispatchFeedback::KeepDraft;
    }
    let Some(peer) = c.input_peer_for(chat) else {
        return DispatchFeedback::KeepDraft;
    };
    let parsed = prepare_edited_text(c, chat, message_id, &text);
    let preview = preview.checked(&parsed.text, &parsed.entities);
    let edit = match super::interrupted_edits::prepare(c, chat, message_id, text, &parsed, &preview)
    {
        Ok(edit) => edit,
        Err(reason) => return DispatchFeedback::rejected(c, reason.into()),
    };
    let body = parsed.text;
    let tl_entities =
        crate::rich_text::encode_entities_with_users(&body, &parsed.entities, |uid| {
            c.input_user_for(uid)
        });
    let req = functions::messages::EditMessage {
        no_webpage: preview == crate::LinkPreview::Hidden,
        invert_media: preview.above(),
        peer,
        id: message_id as i32,
        message: Some(body.clone()),
        media: preview.into_media(),
        reply_markup: None,
        entities: (!tl_entities.is_empty()).then_some(tl_entities),
        schedule_date: None,
        schedule_repeat_period: None,
        quick_reply_shortcut_id: None,
        rich_message: None,
    };
    match super::tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::EditMessage {
            chat,
            message_id,
            text: body,
            entities: parsed.entities,
        },
    ) {
        Ok(request) => {
            if let Some(edit) = edit {
                super::interrupted_edits::submitted(c, chat, message_id, request, edit);
            }
            DispatchFeedback::Handled
        }
        Err(reason) => DispatchFeedback::rejected(c, reason),
    }
}

fn deletion_failed(c: &mut TelegramClient, reason: &str) {
    c.status_banner = Some(reason.into());
    c.mark_dirty_slices(DirtySlices::BANNER);
}

pub(crate) fn on_deleted_messages(c: &mut TelegramClient, chat: ChatId, ids: &[i64], body: &[u8]) {
    if let ChatId::Secret(cid) = chat {
        if enums::messages::SentEncryptedMessage::from_bytes(body).is_ok() {
            super::history_cleanup::prune_secret_local(
                c,
                cid,
                crate::HistoryDeleteScope::All,
                Some(ids),
            );
            c.mark_dirty();
        } else {
            deletion_failed(c, "Telegram did not confirm the deletion request.");
        }
        return;
    }
    let Ok(affected) = types::messages::AffectedMessages::from_bytes(body) else {
        deletion_failed(
            c,
            "Telegram did not confirm deletion. Refresh the conversation.",
        );
        return;
    };
    if let ChatId::Channel(channel_id) = chat {
        sync::record_channel_pts(c, channel_id, affected.pts);
    } else {
        c.sync.apply_pts(affected.pts);
    }
    remove_cloud_messages(c, chat, ids);
}

fn deletion_allowed(
    c: &TelegramClient,
    chat: ChatId,
    ids: &[i64],
    audience: crate::HistoryDeleteAudience,
) -> bool {
    let rows = match chat {
        ChatId::Secret(id) => c.secret_messages.get(&id),
        _ => c.messages.get(&chat.stable_key()),
    };
    let rights = c.message_deletion_rights(chat);
    ids.iter().all(|&id| {
        rows.and_then(|list| list.iter().find(|row| row.id == id))
            .or_else(|| super::discussion::find_message(c, chat, id))
            .is_some_and(|row| rights.permits(chat, audience, row))
    })
}

fn send_secret_deletion(c: &mut TelegramClient, chat_id: i32, message_ids: Vec<i64>) -> bool {
    let Some(chat) = c.secret_chats.iter_mut().find(|s| s.id().0 == chat_id) else {
        return false;
    };
    let mut entropy = [0u8; 64];
    if fill_random(&mut entropy).is_err() {
        return false;
    }
    let random_id = random_i64();
    // The service consumes its IDs. Keep the same snapshot for the acknowledgement.
    let action = DecryptedMessageAction::DeleteMessages(DecryptedMessageActionDeleteMessages {
        random_ids: message_ids.clone(),
    });
    let Ok(data) = chat.encrypt_action(action, random_id, &entropy, unix_time_secs() as i32) else {
        return false;
    };
    let access_hash = chat.access_hash();
    if let Err(err) = save_secrets_for_session(&c.session, &c.secret_chats) {
        log::warn!("failed to save secret chats after delete: {err}");
    }
    secret::send_service_tracked(
        c,
        chat_id,
        access_hash,
        random_id,
        data,
        PendingRpc::DeleteMessages {
            chat: ChatId::Secret(chat_id),
            message_ids,
        },
    );
    true
}

pub(crate) fn handle_delete_messages(
    c: &mut TelegramClient,
    chat: ChatId,
    mut message_ids: Vec<i64>,
    audience: crate::HistoryDeleteAudience,
) {
    message_ids.sort_unstable();
    message_ids.dedup();
    if message_ids.is_empty() {
        return;
    }
    let revoke = audience == crate::HistoryDeleteAudience::Everyone;
    if !deletion_allowed(c, chat, &message_ids, audience) {
        deletion_failed(
            c,
            "Messages or permissions changed. Review the selection again.",
        );
        return;
    }
    if (!chat.is_secret() || revoke) && !c.link.is_ready() {
        deletion_failed(c, "Reconnect before deleting messages.");
        return;
    }
    if let ChatId::Secret(secret_id) = chat {
        if !revoke {
            super::history_cleanup::prune_secret_local(
                c,
                secret_id,
                crate::HistoryDeleteScope::All,
                Some(&message_ids),
            );
            c.mark_dirty();
        } else if !send_secret_deletion(c, secret_id, message_ids) {
            deletion_failed(
                c,
                "Could not send the deletion request. The messages remain on this device.",
            );
        }
        return;
    }
    let tl_ids: Vec<i32> = message_ids
        .iter()
        .copied()
        .filter_map(|id| i32::try_from(id).ok().filter(|&n| n > 0))
        .collect();
    match chat {
        ChatId::Channel(id) => {
            if let Some(rec) = c.chats.get(&id).filter(|rec| rec.access_hash != 0) {
                let req = functions::channels::DeleteMessages {
                    channel: enums::InputChannel::InputChannel(types::InputChannel {
                        channel_id: id,
                        access_hash: rec.access_hash,
                    }),
                    id: tl_ids,
                };
                c.send_rpc_tracked(&req, PendingRpc::DeleteMessages { chat, message_ids });
            } else {
                deletion_failed(c, crate::updates::CHANNEL_UNAVAILABLE);
            }
        }
        ChatId::User(_) | ChatId::Group(_) => {
            let req = functions::messages::DeleteMessages { revoke, id: tl_ids };
            c.send_rpc_tracked(&req, PendingRpc::DeleteMessages { chat, message_ids });
        }
        ChatId::Secret(_) => {}
    }
}

pub(crate) fn handle_vote_poll(
    c: &mut TelegramClient,
    chat: ChatId,
    message_id: i64,
    options: Vec<Vec<u8>>,
) {
    if chat.is_secret() {
        return;
    }
    let Some(peer) = c.input_peer_for(chat) else {
        return;
    };
    let req = functions::messages::SendVote {
        peer,
        msg_id: message_id as i32,
        options,
    };
    c.send_rpc_tracked(&req, PendingRpc::VotePoll);
}

pub(super) fn call_owns_audio(c: &TelegramClient) -> bool {
    (c.active_call.is_some() && c.call_ended_at_ms.is_none()) || c.group_call.owns_audio()
}

pub(super) fn interrupt_for_call(c: &mut TelegramClient) {
    super::voice_recorder::handle_pause(c);
    if c.voice_player.state().is_some() {
        c.voice_player.pause_for_other_audio(&mut c.audio);
        c.mark_dirty_slices(DirtySlices::MESSAGES.union(DirtySlices::DISCUSSION));
    }
    super::ephemeral_media::cancel_pending_playback(c);
}

pub(super) fn handle_voice_focus(c: &mut TelegramClient, focus: AudioFocus) {
    if matches!(focus, AudioFocus::LostTransient | AudioFocus::Lost) {
        // Freeze the recording or save the preview cursor before the player drops its source.
        super::voice_recorder::handle_pause(c);
    }
    let preview = c.voice_player.is_preview();
    let target = c.voice_player.state();
    if call_owns_audio(c) || (!preview && target.is_none()) {
        return;
    }
    // Never resume content removed while the platform owned the audio device.
    if focus == AudioFocus::Gained
        && target.is_some_and(|(chat, id, _)| {
            !matches!(
                super::downloads::media_message(c, chat, id)
                    .and_then(|msg| msg.attachment.as_ref()),
                Some(MessageAttachment::VoiceNote { .. } | MessageAttachment::Audio { .. })
            )
        })
    {
        c.voice_player.stop(&mut c.audio);
    } else if let Err(error) = c.voice_player.on_audio_focus(focus, &mut c.audio) {
        c.status_banner = Some(error.to_string());
        c.mark_dirty_slices(DirtySlices::BANNER);
    }
    c.mark_dirty_slices(if preview {
        DirtySlices::RECORDING
    } else {
        DirtySlices::MESSAGES.union(DirtySlices::DISCUSSION)
    });
}

pub(crate) fn handle_voice_playback(
    c: &mut TelegramClient,
    chat: ChatId,
    message_id: i64,
    position: Option<std::time::Duration>,
) {
    if call_owns_audio(c) || super::ephemeral_media::owns_playback(c) {
        return;
    }
    let msg_opt = super::downloads::media_message(c, chat, message_id);
    let ogg_opt = match msg_opt.and_then(|msg| msg.attachment.as_ref()) {
        Some(MessageAttachment::VoiceNote {
            ogg_bytes,
            duration_secs,
            ..
        }) => {
            if position
                .is_some_and(|at| at.as_secs() >= u64::try_from(*duration_secs).unwrap_or_default())
            {
                return;
            }
            ogg_bytes.clone()
        }
        Some(MessageAttachment::Audio {
            downloaded: true, ..
        }) if position.is_none() => load_cached_message_media(chat, message_id),
        _ => return,
    };
    let Some(ogg) = ogg_opt else {
        c.status_banner = Some("Voice note is still downloading".to_owned());
        c.mark_dirty();
        return;
    };
    let result = match position {
        Some(at) => c
            .voice_player
            .play_from(chat, message_id, &ogg, at, &mut c.audio),
        None => c
            .voice_player
            .toggle(chat, message_id, &ogg, &mut c.audio)
            .map(|_| ()),
    };
    if let Err(err) = result {
        c.status_banner = Some(err.to_string());
    }
    c.mark_dirty();
}

pub(crate) fn handle_seek_voice_playback(
    c: &mut TelegramClient,
    chat: ChatId,
    message_id: i64,
    fraction: f32,
) {
    if !call_owns_audio(c)
        && !super::ephemeral_media::owns_playback(c)
        && c.voice_player
            .seek(chat, message_id, fraction, &mut c.audio)
    {
        c.mark_dirty_slices(DirtySlices::MESSAGES.union(DirtySlices::DISCUSSION));
    }
}

pub(crate) fn handle_set_voice_playback_speed(c: &mut TelegramClient, speed: f32) {
    if c.voice_player.set_speed(speed, &mut c.audio) {
        c.mark_dirty_slices(DirtySlices::MESSAGES.union(DirtySlices::DISCUSSION));
    }
}

pub(super) fn on_video_qualities(
    c: &TelegramClient,
    stream: &MediaStream,
    original: i64,
    body: &[u8],
) {
    use crangram_tl::api::enums::{JsonValue, help::AppConfig};
    let Ok(AppConfig::AppConfig(config)) = AppConfig::from_bytes(body) else {
        return;
    };
    let JsonValue::JsonObject(object) = config.config else {
        return;
    };
    if object.value.iter().any(|item| {
        item.key == "video_ignore_alt_documents"
            && matches!(&item.value,JsonValue::JsonBool(flag) if flag.value)
    }) {
        return;
    }
    let key = (stream.chat().stable_key(), stream.message_id());
    if let Some(files) = c
        .pending_doc_downloads
        .get(&key)
        .and_then(crate::media::DownloadTarget::alternatives)
        && files.primary() == Some(original)
    {
        stream.offer_video_qualities(original, files.qualities());
    }
}

/// Tells the stream of a player where its bytes are. The missing ones load for the player.
pub(crate) fn handle_stream_media(c: &mut TelegramClient, stream: &MediaStream) {
    let message = (stream.chat(), stream.message_id());
    let key = (stream.chat().stable_key(), stream.message_id());
    let current = c.pending_doc_downloads.get(&key);
    if let Some((original, choice)) = stream.selection() {
        let Some(target) = current.and_then(|target| target.selected_file(original, choice)) else {
            stream.fail("The selected video is no longer available.");
            return;
        };
        match downloads::open_target(
            c.media_cache.as_ref(),
            &mut c.media,
            &target,
            stream.size(),
            PartsFor::Playback,
        ) {
            Ok((media, _)) => {
                c.media.observe_video(&target, stream);
                stream.play_parts(media);
            }
            Err(reason) => stream.fail(reason),
        }
        return;
    }
    if let Some(original) = current
        .and_then(crate::media::DownloadTarget::alternatives)
        .and_then(crate::VideoAlternatives::primary)
    {
        c.send_rpc_tracked(
            &functions::help::GetAppConfig { hash: 0 },
            PendingRpc::VideoQualities {
                stream: stream.pending_reader(),
                original,
            },
        );
    }
    let stored = message_media_cache_key(stream.chat(), stream.message_id());
    if !downloads::uses_document_cache(c, stream.chat(), stream.message_id())
        && c.cached_media_keys.contains(&media_blob_key(&stored))
    {
        stream.play_stored(stored);
        return;
    }
    match downloads::open(c, message, stream.size(), PartsFor::Playback) {
        Ok((media, _)) => {
            if let Some(target) = c.pending_doc_downloads.get(&key)
                && target
                    .alternatives()
                    .and_then(crate::VideoAlternatives::primary)
                    .is_some()
            {
                c.media.observe_video(target, stream);
            }
            stream.play_parts(media);
        }
        Err(reason) => stream.fail(reason),
    }
}

pub(crate) fn handle_download_document(c: &mut TelegramClient, chat: ChatId, message_id: i64) {
    if downloads::media_message(c, chat, message_id)
        .is_some_and(|message| message.local_document().is_some())
    {
        return;
    }
    let refused = if downloads::uses_document_cache(c, chat, message_id) {
        downloads::start(c, (chat, message_id), None).err()
    } else {
        download_whole(c, chat, message_id).err()
    };
    if let Some(reason) = refused {
        c.status_banner = Some(format!("The file did not load: {reason}"));
        c.mark_dirty();
    }
}

// Brings all bytes of a file into the memory and then into the blob store.
fn download_whole(
    c: &mut TelegramClient,
    chat: ChatId,
    message_id: i64,
) -> Result<(), &'static str> {
    let target = c
        .pending_doc_downloads
        .get(&(chat.stable_key(), message_id))
        .cloned()
        .ok_or("the message has no file")?;
    let size = downloads::file_size(c, chat, message_id);
    if size.is_some_and(|size| size > MAX_FILE_BYTES as u64) {
        return Err("it has over 64 MiB");
    }
    downloads::mark(c, chat, message_id, FileState::Loading);
    let key = target
        .motion_cache_key()
        .unwrap_or_else(|| message_media_cache_key(chat, message_id));
    c.media.enqueue_download(key, target);
    c.mark_dirty();
    Ok(())
}

pub(crate) fn handle_request_export_media(c: &mut TelegramClient, chat: ChatId, message_id: i64) {
    let Some(attachment) = downloads::exportable(c, chat, message_id) else {
        return;
    };
    let file_name = export_name_for(message_id, Some(attachment)).unwrap_or_else(|| {
        if chat.is_secret() {
            format!("secret_{message_id}.bin")
        } else {
            format!("media_{message_id}.bin")
        }
    });
    let Some(request) = super::media_export::SaveRequest::new(c, file_name) else {
        return;
    };
    let local = match super::outgoing::pending_document(c, chat, message_id) {
        Ok(bytes) => bytes,
        Err(problem) => {
            problem.report(c, chat, message_id);
            return;
        }
    };
    let data = match attachment {
        MessageAttachment::Document { .. } | MessageAttachment::Video { .. } if local.is_some() => {
            Ok(local.map(SharedBytes::from))
        }
        // A gallery photo has already resolved the original variant. An older
        // message-only cache entry can be a smaller preview or a replaced photo.
        MessageAttachment::Photo { .. } | MessageAttachment::LivePhoto { .. } => {
            Ok(attachment.original_photo().cloned())
        }
        _ if downloads::uses_document_cache(c, chat, message_id) => Ok(None),
        _ => load_media(&message_media_cache_key(chat, message_id))
            .map(|bytes| bytes.map(SharedBytes::from)),
    };
    match data {
        Ok(Some(bytes)) => {
            super::media_export::queue(
                c,
                request,
                ExportContent::Bytes(bytes),
                Some((chat, message_id)),
            );
        }
        Ok(None) => match downloads::start(c, (chat, message_id), Some(request)) {
            Ok(()) if c.pending_export.is_none() => {
                c.status_banner = Some("Saving after the download".to_owned());
            }
            Ok(()) => {}
            Err(_) => c.status_banner = Some("Media is not downloaded yet".to_owned()),
        },
        Err(err) => {
            c.status_banner = Some(err.to_string());
        }
    }
    c.mark_dirty();
}

pub(crate) fn handle_send_typing(c: &mut TelegramClient, chat: ChatId) {
    if chat.is_secret() {
        return;
    }
    let Some(peer) = c.input_peer_for(chat) else {
        return;
    };
    let req = functions::messages::SetTyping {
        peer,
        top_msg_id: None,
        action: enums::SendMessageAction::SendMessageTypingAction(types::SendMessageTypingAction),
    };
    if let Err(err) = c.link.send_rpc(&req) {
        log::debug!("failed to send typing indicator: {err}");
    }
}

pub(crate) fn handle_trigger_interactive_emoji(
    c: &mut TelegramClient,
    chat: ChatId,
    message_id: i64,
    emoticon: String,
) {
    let glyph = emoticon.trim().to_owned();
    if glyph.is_empty() || chat.is_secret() {
        return;
    }
    let now_ms = unix_time_ms();
    let tap_count = c
        .interactive_emoji
        .as_ref()
        .filter(|cur| cur.chat == chat && cur.message_id == message_id && cur.emoticon == glyph)
        .map_or(1, |cur| cur.tap_count.saturating_add(1));
    c.interactive_emoji = Some(crate::InteractiveEmojiPlayback {
        chat,
        message_id,
        emoticon: glyph.clone(),
        tap_count,
        seen_by_peer: false,
        from_peer: false,
        updated_at_ms: now_ms,
    });
    if let (Ok(msg_id), Some(peer)) = (i32::try_from(message_id), c.input_peer_for(chat))
        && c.link.is_ready()
    {
        let variation = (tap_count % 5) + 1;
        let payload = format!(r#"{{"v":1,"a":[{{"t":0.0,"i":{variation}}}]}}"#);
        let req = functions::messages::SetTyping {
            peer,
            top_msg_id: None,
            action: enums::SendMessageAction::SendMessageEmojiInteraction(
                types::SendMessageEmojiInteraction {
                    emoticon: glyph,
                    msg_id,
                    interaction: types::DataJson { data: payload },
                },
            ),
        };
        if let Err(err) = c.link.send_rpc(&req) {
            log::debug!("failed to send interactive emoji trigger: {err}");
        }
    }
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

pub(crate) fn on_peer_emoji_interaction(
    c: &mut TelegramClient,
    chat: ChatId,
    msg_id: i32,
    emoticon: String,
    now_ms: u64,
) {
    let message_id = i64::from(msg_id);
    let tap_count = c
        .interactive_emoji
        .as_ref()
        .filter(|cur| cur.chat == chat && cur.message_id == message_id && cur.emoticon == emoticon)
        .map_or(1, |cur| cur.tap_count.saturating_add(1));
    c.interactive_emoji = Some(crate::InteractiveEmojiPlayback {
        chat,
        message_id,
        emoticon: emoticon.clone(),
        tap_count,
        seen_by_peer: true,
        from_peer: true,
        updated_at_ms: now_ms,
    });
    if let Some(peer) = c.input_peer_for(chat)
        && c.link.is_ready()
    {
        let ack = functions::messages::SetTyping {
            peer,
            top_msg_id: None,
            action: enums::SendMessageAction::SendMessageEmojiInteractionSeen(
                types::SendMessageEmojiInteractionSeen { emoticon },
            ),
        };
        if let Err(err) = c.link.send_rpc(&ack) {
            log::debug!("failed to send emoji interaction seen ack: {err}");
        }
    }
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

pub(crate) fn on_peer_emoji_interaction_seen(
    c: &mut TelegramClient,
    chat: ChatId,
    emoticon: &str,
    now_ms: u64,
) {
    if let Some(cur) = c.interactive_emoji.as_mut()
        && cur.chat == chat
        && cur.emoticon == emoticon
    {
        cur.seen_by_peer = true;
        cur.updated_at_ms = now_ms;
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
}

pub(crate) fn handle_mark_read(c: &mut TelegramClient, chat: ChatId, max_id: Option<i64>) {
    if !c.app_lock.admits_content() {
        return;
    }
    if let Some(topic) = c.topic_id().filter(|_| c.active_chat == Some(chat))
        && let Some(max) = max_id
    {
        if let Ok(through) = i32::try_from(max)
            && through > 0
        {
            super::expressions::mark_topic_read(c, chat, topic, through);
        }
        return;
    }
    mark_dialog_read(c, chat, max_id, ReadSource::Conversation);
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ReadSource {
    Conversation,
    External,
}

// A watch or notification specifies its own destination. The open topic on the
// phone must never change that destination.
pub(super) fn mark_dialog_read(
    c: &mut TelegramClient,
    chat: ChatId,
    max_id: Option<i64>,
    source: ReadSource,
) -> bool {
    if !c.app_lock.admits_content() {
        return false;
    }
    let key = chat.stable_key();
    if let ChatId::Secret(secret_id) = chat {
        if let Some(dialog) = c.dialogs.get_mut(&key) {
            dialog.unread_count = 0;
        }
        if c.active_chat == Some(chat) {
            c.first_unread_id = None;
        }
        mark_secret_chat_read(c, secret_id);
    } else {
        let through = match max_id {
            None => None,
            Some(id) => {
                let Ok(id) = i32::try_from(id) else {
                    return false;
                };
                if id <= 0 {
                    return false;
                }
                Some(id)
            }
        };
        let previous = c.dialog_read_inbox_max_id.get(&key).copied().unwrap_or(0);
        if through.is_some_and(|id| id <= previous) {
            c.posted_alerts.read(chat, None, through);
            return true;
        }
        // Telegram represents a read of the entire conversation with zero.
        let max = through.unwrap_or(0);
        if send_read_history(c, chat, max).is_none() && source == ReadSource::External {
            return false;
        }
        apply_dialog_read(c, chat, through);
        return true;
    }
    refresh_read_counts(c, chat);
    true
}

// Another client can advance the inbox while a notification read is in flight.
pub(super) fn apply_dialog_read(c: &mut TelegramClient, chat: ChatId, through: Option<i32>) {
    c.posted_alerts.read(chat, None, through);
    let previous = c
        .dialog_read_inbox_max_id
        .get(&chat.stable_key())
        .copied()
        .unwrap_or(0);
    if let Some(id) = through {
        if id <= previous {
            return;
        }
        if matches!(chat, ChatId::User(_) | ChatId::Group(_)) {
            super::effects_dice_emoji::on_read(c, chat, previous, id);
        }
    }
    update_local_read_state(c, chat, through.is_none(), through.unwrap_or(0));
    refresh_read_counts(c, chat);
}

fn refresh_read_counts(c: &mut TelegramClient, chat: ChatId) {
    sync::recompute_folder_unreads(c);
    let dirty = if c.active_chat == Some(chat) {
        DirtySlices::DIALOGS.union(DirtySlices::MESSAGES)
    } else {
        DirtySlices::DIALOGS
    };
    c.mark_dirty_slices(dirty);
}

pub(super) fn send_read_history(c: &mut TelegramClient, chat: ChatId, max_id: i32) -> Option<i64> {
    let result = if let ChatId::Channel(id) = chat {
        let channel = c.input_channel_for(id)?;
        c.link
            .send_rpc(&functions::channels::ReadHistory { channel, max_id })
    } else {
        let peer = c.input_peer_for(chat)?;
        c.link
            .send_rpc(&functions::messages::ReadHistory { peer, max_id })
    };
    result
        .inspect_err(|err| log::debug!("failed to mark history read: {err}"))
        .ok()
}

fn update_local_read_state(c: &mut TelegramClient, chat: ChatId, mark_all: bool, tl_max_id: i32) {
    let key = chat.stable_key();
    if mark_all {
        if let Some(forum) = c.forum_topics.get_mut(&key) {
            for row in &mut forum.rows {
                row.read_max_id = row.read_max_id.max(row.top_message);
                row.unread_count = 0;
            }
        }
        if let Some(latest_id) = c
            .messages
            .get(&key)
            .and_then(|list| list.last())
            .and_then(|m| i32::try_from(m.id).ok())
            .filter(|&id| id > 0)
        {
            c.dialog_read_inbox_max_id.insert(key, latest_id);
        }
        if let Some(dialog) = c.dialogs.get_mut(&key) {
            dialog.unread_count = 0;
        }
        if c.active_chat == Some(chat) {
            c.first_unread_id = None;
        }
        return;
    }

    c.dialog_read_inbox_max_id.insert(key, tl_max_id);
    let max_i64 = i64::from(tl_max_id);
    if let Some(dialog) = c.dialogs.get_mut(&key)
        && dialog.unread_count > 0
    {
        if let Some(list) = c.messages.get(&key) {
            let latest_id = list.last().map_or(0, |m| m.id);
            if latest_id > 0 && max_i64 >= latest_id {
                dialog.unread_count = 0;
            } else {
                let remaining = list
                    .iter()
                    .filter(|m| !m.outgoing && m.id > max_i64 && m.id <= i64::from(i32::MAX))
                    .count() as u32;
                dialog.unread_count = remaining.min(dialog.unread_count);
            }
        } else {
            dialog.unread_count = 0;
        }
    }
}

pub(crate) fn mark_secret_chat_read(c: &mut TelegramClient, secret_id: i32) {
    if !c.app_lock.admits_content() {
        return;
    }
    c.posted_alerts.read_secret(secret_id);
    let now_ms = unix_time_ms();
    let mut read_ids = Vec::new();
    let mut started_ttl = false;
    if let Some(list) = c.secret_messages.get_mut(&secret_id) {
        for msg in list.iter_mut() {
            if !msg.outgoing && !msg.is_service {
                if msg.ttl_seconds > 0 && !c.secret_expiry_ms.contains_key(&(secret_id, msg.id)) {
                    let deadline = now_ms.saturating_add(msg.ttl_seconds as u64 * 1_000);
                    c.secret_expiry_ms.insert((secret_id, msg.id), deadline);
                    msg.ttl_remaining_secs = Some(msg.ttl_seconds as u32);
                    started_ttl = true;
                }
                read_ids.push(msg.id);
            }
        }
    }
    if started_ttl {
        secret::persist_secret_messages(c, secret_id);
    }
    if read_ids.is_empty() {
        return;
    }
    if let Some(sc) = c.secret_chats.iter_mut().find(|s| s.id().0 == secret_id) {
        let mut entropy = [0u8; 64];
        if fill_random(&mut entropy).is_ok() {
            let act_id = random_i64();
            let action = DecryptedMessageAction::ReadMessages(DecryptedMessageActionReadMessages {
                random_ids: read_ids,
            });
            let now_secs = unix_time_secs() as i32;
            if let Ok(data) = sc.encrypt_action(action, act_id, &entropy, now_secs) {
                let access_hash = sc.access_hash();
                secret::send_encrypted_service(c, secret_id, access_hash, act_id, data);
                if let Err(err) = save_secrets_for_session(&c.session, &c.secret_chats) {
                    log::warn!("failed to save secret chats after read ack: {err}");
                }
            }
        }
    }
}

// The server may include unrelated updates in a successful RPC response.
pub(super) fn has_receipt(updates: &enums::Updates, random_id: i64) -> bool {
    if let enums::Updates::UpdateShortSentMessage(short) = updates {
        return short.out && short.id > 0;
    }
    let entries = crate::updates::receipts::items(updates);
    entries.iter().any(|entry| matches!(entry, enums::Update::MessageId(id) if id.random_id == random_id && id.id > 0))
}

pub(crate) fn on_sent_message(
    c: &mut TelegramClient,
    chat: ChatId,
    random_id: i64,
    body: &[u8],
    now_ms: u64,
    preview: Option<crate::PreviewLayout>,
) {
    if let Ok(updates) = enums::Updates::from_bytes(body) {
        match updates {
            enums::Updates::UpdateShortSentMessage(short) if short.out && short.id > 0 => {
                let real_id = i64::from(short.id);
                super::outgoing::confirm(c, random_id, real_id);
                promote_optimistic_message(c, chat, random_id, real_id, short.date);
                if let Some(wp_id) = pending_webpage_id(short.media.as_ref()) {
                    c.pending_webpages
                        .entry(wp_id)
                        .or_default()
                        .push((chat, real_id));
                }
                let media_extracted = short
                    .media
                    .as_ref()
                    .map(|media| extract_media(chat, real_id, media, &c.users, &c.chats));
                if let Some(list) = c.messages.get_mut(&chat.stable_key())
                    && let Some(msg) = list.iter_mut().find(|m| m.id == real_id)
                {
                    if let Some(ref ents) = short.entities {
                        msg.entities = parse_entities(&msg.text, ents);
                    }
                    if let Some(ttl) = short.ttl_period {
                        msg.ttl_seconds = ttl;
                    }
                    if let Some((Some(att), _, _)) = &media_extracted {
                        let mut card = att.clone();
                        if let (Some(chosen), MessageAttachment::WebPage { layout, .. }) =
                            (preview, &mut card)
                        {
                            *layout = chosen;
                        }
                        let mut attachment = Some(card);
                        preserve_local_bytes(&mut attachment, msg.attachment.take());
                        msg.attachment = attachment;
                    }
                }
                if let Some((_, auto_dl, deferred_dl)) = media_extracted {
                    if let Some(target) = auto_dl {
                        let dl_key = match target {
                            crate::media::DownloadTarget::CloudDocumentThumb { .. } => {
                                format!("cloud_thumb_{}_{}", chat.stable_key(), real_id)
                            }
                            _ => format!("cloud_{}_{}", chat.stable_key(), real_id),
                        };
                        c.media.enqueue_download(dl_key, target);
                    }
                    if let Some(target) = deferred_dl {
                        c.pending_doc_downloads
                            .insert((chat.stable_key(), real_id), target);
                    }
                }
                c.sync.apply_pts(short.pts);
                c.persist_sync();
            }
            other => {
                // Only a matching UpdateMessageID can assign the server ID.
                sync::process_updates(c, other, now_ms);
                super::outgoing::missing_receipt(c, random_id);
            }
        }
    } else {
        super::outgoing::missing_receipt(c, random_id);
    }
    c.mark_dirty();
}

pub(crate) fn on_message_id(c: &mut TelegramClient, random_id: i64, real_id: i64) {
    if real_id <= 0 {
        return;
    }
    let Some(chat) = super::outgoing::confirm(c, random_id, real_id) else {
        return;
    };
    promote_optimistic_message(c, chat, random_id, real_id, unix_time_secs() as i32);
    c.mark_dirty();
}

fn promote_optimistic_message(
    c: &mut TelegramClient,
    chat: ChatId,
    temp_id: i64,
    real_id: i64,
    date: i32,
) {
    let key = chat.stable_key();
    let Some(list) = c.messages.get_mut(&key) else {
        return;
    };
    let Some(temp_pos) = list.iter().position(|m| m.id == temp_id) else {
        return;
    };
    super::effect_playback::promote(&mut c.effects_dice_emoji, chat, temp_id, real_id);
    if let Some(topic) = &mut c.active_topic
        && topic.chat == chat
    {
        topic.promote(temp_id, real_id);
    }
    if let Some(real_pos) = list.iter().position(|m| m.id == real_id) {
        // Server NewMessage arrived before MessageId; preserve local media bytes if still downloading.
        let temp = list.remove(temp_pos);
        let adjusted_real = if temp_pos < real_pos {
            real_pos - 1
        } else {
            real_pos
        };
        if let Some(ref mut real_msg) = list.get_mut(adjusted_real) {
            preserve_local_bytes(&mut real_msg.attachment, temp.attachment);
            if real_msg.outgoing {
                real_msg.delivery = DeliveryState::Sent;
            }
        }
    } else {
        let msg = &mut list[temp_pos];
        msg.id = real_id;
        msg.delivery = DeliveryState::Sent;
        if date > 0 {
            msg.date = date;
            msg.time_label = format_time_label(date, unix_time_secs() as i32);
        }
        list.sort_by_key(|m| (m.date, m.id));
    }
}

pub(crate) fn on_edited_message(
    c: &mut TelegramClient,
    chat: ChatId,
    message_id: i64,
    text: String,
    entities: Vec<TextSpan>,
) {
    super::discussion::on_message_edited(c, chat, message_id, &text, &entities);
    if let Some(list) = c.messages.get_mut(&chat.stable_key())
        && let Some(msg) = list.iter_mut().find(|m| m.id == message_id)
    {
        msg.text = text;
        msg.entities = entities;
        msg.edited = true;
        c.mark_dirty();
    }
}

pub(crate) fn ingest_short_user_message(
    c: &mut TelegramClient,
    m: types::UpdateShortMessage,
    now_secs: i32,
) {
    let chat = ChatId::User(m.user_id);
    let sender_name = if m.out {
        "You".to_owned()
    } else {
        c.users
            .get(&m.user_id)
            .map_or_else(|| format!("User {}", m.user_id), UserRecord::display_name)
    };
    let entities = m
        .entities
        .as_deref()
        .map_or_else(Vec::new, |list| parse_entities(&m.message, list));
    let forwarded_from = extract_forwarded_from(m.fwd_from.as_ref(), &c.users, &c.chats);
    let forwarded_from_chat = m
        .fwd_from
        .as_ref()
        .and_then(|fwd| fwd.from_id.as_ref())
        .map(crate::updates::peer_to_chat_id);
    let (reply_to_id, excerpt) =
        crate::updates::reply_fields(chat, m.reply_to.as_ref(), &c.users, &c.chats);
    let chat_msg = ChatMessage {
        protected: crate::updates::chat_protected(chat, &c.chats),
        comments: None,
        id: i64::from(m.id),
        sender_id: if m.out {
            c.session.user_id.map(ChatId::User)
        } else {
            Some(chat)
        },
        sender_name,
        outgoing: m.out,
        text: m.message,
        entities,
        date: m.date,
        time_label: format_time_label(m.date, now_secs),
        edited: false,
        pinned: false,
        forwarded_from,
        forwarded_from_chat,
        reply_to_id,
        reply_preview: excerpt,
        delivery: if m.out {
            DeliveryState::Sent
        } else {
            DeliveryState::Read
        },
        reactions: Vec::new(),
        attachment: None,
        ttl_seconds: m.ttl_period.unwrap_or(0),
        ttl_remaining_secs: None,
        is_service: false,
        views: None,
        post_author: None,
        grouped_id: None,
        fact_check: None,
    };
    append_message(c, chat, chat_msg, MessageOrigin::Live);
    c.sync.apply_pts(m.pts);
    c.persist_sync();
}

pub(crate) fn ingest_short_chat_message(
    c: &mut TelegramClient,
    m: types::UpdateShortChatMessage,
    now_secs: i32,
) {
    let chat = ChatId::Group(m.chat_id);
    let sender_name = if m.out {
        "You".to_owned()
    } else {
        c.users
            .get(&m.from_id)
            .map_or_else(|| format!("User {}", m.from_id), UserRecord::display_name)
    };
    let entities = m
        .entities
        .as_deref()
        .map_or_else(Vec::new, |list| parse_entities(&m.message, list));
    let forwarded_from = extract_forwarded_from(m.fwd_from.as_ref(), &c.users, &c.chats);
    let forwarded_from_chat = m
        .fwd_from
        .as_ref()
        .and_then(|fwd| fwd.from_id.as_ref())
        .map(crate::updates::peer_to_chat_id);
    let (reply_to_id, excerpt) =
        crate::updates::reply_fields(chat, m.reply_to.as_ref(), &c.users, &c.chats);
    let chat_msg = ChatMessage {
        protected: crate::updates::chat_protected(chat, &c.chats),
        comments: None,
        id: i64::from(m.id),
        sender_id: Some(ChatId::User(m.from_id)),
        sender_name,
        outgoing: m.out,
        text: m.message,
        entities,
        date: m.date,
        time_label: format_time_label(m.date, now_secs),
        edited: false,
        pinned: false,
        forwarded_from,
        forwarded_from_chat,
        reply_to_id,
        reply_preview: excerpt,
        delivery: if m.out {
            DeliveryState::Sent
        } else {
            DeliveryState::Read
        },
        reactions: Vec::new(),
        attachment: None,
        ttl_seconds: m.ttl_period.unwrap_or(0),
        ttl_remaining_secs: None,
        is_service: false,
        views: None,
        post_author: None,
        grouped_id: None,
        fact_check: None,
    };
    append_message(c, chat, chat_msg, MessageOrigin::Live);
    c.sync.apply_pts(m.pts);
    c.persist_sync();
}

pub(crate) fn append_message(
    c: &mut TelegramClient,
    chat: ChatId,
    mut msg: ChatMessage,
    origin: MessageOrigin,
) -> bool {
    super::interrupted_edits::reconcile(c, chat, &msg);
    let key = chat.stable_key();
    if let Some(reply_id) = msg.reply_to_id
        && msg.reply_preview.is_none()
    {
        msg.reply_preview = resolve_reply_preview(c, chat, reply_id).map(Into::into);
    }
    let topic = match origin {
        MessageOrigin::ForumTopic(id) => Some(id),
        MessageOrigin::Direct(id) => id,
        MessageOrigin::Live
        | MessageOrigin::GroupReply(_)
        | MessageOrigin::Reminder
        | MessageOrigin::History => None,
    };
    if msg.outgoing
        && msg.delivery == DeliveryState::Pending
        && let Some(active) = &mut c.active_topic
        && active.chat == chat
        && match origin {
            MessageOrigin::Direct(id) => id == Some(active.topic_id),
            MessageOrigin::ForumTopic(id) => id == active.topic_id,
            MessageOrigin::Live
            | MessageOrigin::GroupReply(_)
            | MessageOrigin::Reminder
            | MessageOrigin::History => true,
        }
    {
        active.include(msg.id);
    }
    let preview = message_preview(&msg);
    let preview_thumb_bytes = crate::updates::message_preview_thumb(&msg);
    let date = msg.date;
    let time_label = msg.time_label.clone();
    let viewing = c.viewing_message(chat, topic, msg.id);
    let now = unix_time_secs() as i32;
    let reminder = origin == MessageOrigin::Reminder;
    let unread = !msg.outgoing && !reminder && origin != MessageOrigin::History && !viewing;
    let existing = c
        .messages
        .get_mut(&key)
        .and_then(|list| list.iter_mut().find(|m| m.id == msg.id));
    let should_bump_unread = if let Some(existing) = existing {
        preserve_local_bytes(&mut msg.attachment, existing.attachment.take());
        preserve_resolved_fact_check(&mut msg.fact_check, existing.fact_check.take());
        *existing = msg;
        false
    } else {
        // Saved reminders are outgoing messages. They use the normal privacy and deduplication gates.
        if unread || (reminder && !viewing) {
            let title = if reminder {
                "Reminder"
            } else {
                &msg.sender_name
            };
            let scope = match origin {
                MessageOrigin::GroupReply(root) => {
                    crate::notification_link::MessageScope::Reply(root)
                }
                _ => topic.into(),
            };
            super::notifications::message(c, chat, msg.id, date, scope, title, &preview);
        }
        let list = c.messages.entry(key).or_default();
        list.push(msg);
        list.sort_by_key(|m| (m.date, m.id));
        unread
    };
    let dialog_muted = super::notify_settings::effective_muted(c, chat, None, now);
    if let Some(dialog) = c.dialogs.get_mut(&key) {
        dialog.muted = dialog_muted;
        if date >= dialog.last_date {
            dialog.preview = preview;
            dialog.preview_thumb_bytes = preview_thumb_bytes;
            dialog.last_date = date;
            dialog.time_label = time_label;
        }
        if should_bump_unread {
            dialog.unread_count = dialog.unread_count.saturating_add(1);
        }
    } else if !chat.is_secret() {
        let title = chat_title_for(c, chat);
        let avatar_bytes = c.avatar_cache.get(&key).cloned();
        let draft = c.drafts.get(&key).cloned();
        c.dialogs.insert(
            key,
            DialogSummary {
                id: chat,
                title,
                username: None,
                preview,
                preview_thumb_bytes,
                time_label,
                last_date: date,
                unread_count: u32::from(should_bump_unread),
                unread_mark: false,
                unread_mentions_count: 0,
                unread_reactions_count: 0,
                pinned: false,
                muted: super::notify_settings::effective_muted(c, chat, None, now),
                online: false,
                activity_label: None,
                is_secret: false,
                secret_status: None,
                pending_secret_request: false,
                draft,
                avatar_color: (key.unsigned_abs() % 8) as u8,
                avatar_bytes,
                folder_id: 0,
                supports_calls: matches!(chat, ChatId::User(id) if !c.users.get(&id).is_some_and(|u| u.is_replies())),
                access_hash: c.access_hash_for(chat),
                is_channel: matches!(chat, ChatId::Channel(cid) if c.chats.get(&cid).is_some_and(|r| r.is_broadcast)),
                can_post: match chat {
                    ChatId::User(id) => !c.users.get(&id).is_some_and(|u| u.is_replies()),
                    ChatId::Channel(cid) => c.chats.get(&cid).is_some_and(|r| r.can_post),
                    _ => true,
                },
                verified: match chat {
                    ChatId::User(uid) => c.users.get(&uid).is_some_and(|u| u.verified),
                    ChatId::Channel(cid) | ChatId::Group(cid) => {
                        c.chats.get(&cid).is_some_and(|r| r.verified)
                    }
                    ChatId::Secret(_) => false,
                },
                status_subtitle: match chat {
                    ChatId::User(uid) => c
                        .users
                        .get(&uid)
                        .map_or_else(|| "cloud chat".to_owned(), UserRecord::chat_subtitle),
                    ChatId::Channel(cid) | ChatId::Group(cid) => c.chats.get(&cid).map_or_else(
                        || "channel".to_owned(),
                        crate::updates::format_chat_subtitle,
                    ),
                    ChatId::Secret(_) => "End-to-end encrypted".to_owned(),
                },
            },
        );
    }
    if should_bump_unread {
        sync::recompute_folder_unreads(c);
    }
    let dirty = if c.active_chat == Some(chat) {
        DirtySlices::DIALOGS.union(DirtySlices::MESSAGES)
    } else {
        DirtySlices::DIALOGS
    };
    c.mark_dirty_slices(dirty);
    should_bump_unread
}

pub(crate) fn remove_cloud_messages(c: &mut TelegramClient, chat: ChatId, message_ids: &[i64]) {
    c.posted_alerts
        .forget(|peer, id, _| peer == chat && message_ids.contains(&id));
    downloads::restore::forget(c, |peer, id| peer == chat && message_ids.contains(&id));
    super::outgoing::forget(c, |id, pending| {
        pending.chat == chat && message_ids.contains(&id)
    });
    for &message_id in message_ids {
        c.pending_doc_downloads
            .remove(&(chat.stable_key(), message_id));
    }
    super::interrupted_edits::forget(c, |owner, id, _| owner == chat && message_ids.contains(&id));
    super::draft_reply::forget(c, chat, message_ids);
    super::effect_playback::forget(c, chat, message_ids);
    super::notifications::cancel_deleted(c, |peer, id, _| {
        peer == chat && message_ids.contains(&id)
    });
    super::discussion::on_local_delete(c, chat, message_ids);
    let key = chat.stable_key();
    let removed = if let Some(list) = c.messages.get_mut(&key) {
        let before = list.len();
        list.retain(|m| !message_ids.contains(&m.id));
        list.len() != before
    } else {
        false
    };
    if removed {
        super::history_cleanup::refresh_cloud_dialog_preview(c, key);
        c.mark_dirty();
    }
}

pub(crate) fn resolve_reply_preview(
    c: &TelegramClient,
    chat: ChatId,
    reply_id: i64,
) -> Option<String> {
    let target = match chat {
        ChatId::Secret(sid) => c
            .secret_messages
            .get(&sid)?
            .iter()
            .find(|m| m.id == reply_id),
        other => c
            .messages
            .get(&other.stable_key())?
            .iter()
            .find(|m| m.id == reply_id),
    }?;
    let snippet = message_preview(target);
    (!snippet.is_empty()).then_some(snippet)
}

pub(crate) fn update_typing(
    c: &mut TelegramClient,
    chat_key: i64,
    label: Option<String>,
    now_ms: u64,
) {
    if let Some(text) = label {
        c.typing_labels.insert(
            chat_key,
            (text.clone(), now_ms.saturating_add(TYPING_EXPIRY_MS)),
        );
        if let Some(d) = c.dialogs.get_mut(&chat_key) {
            d.activity_label = Some(text);
        }
    } else {
        c.typing_labels.remove(&chat_key);
        if let Some(d) = c.dialogs.get_mut(&chat_key) {
            d.activity_label = None;
        }
    }
    c.mark_dirty_slices(DirtySlices::DIALOGS);
}

pub(crate) fn prune_typing(c: &mut TelegramClient, now_ms: u64) {
    let expired: Vec<i64> = c
        .typing_labels
        .iter()
        .filter(|(_, (_, deadline))| now_ms >= *deadline)
        .map(|(&key, _)| key)
        .collect();
    if expired.is_empty() {
        return;
    }
    for key in expired {
        c.typing_labels.remove(&key);
        if let Some(d) = c.dialogs.get_mut(&key) {
            d.activity_label = None;
        }
    }
    c.mark_dirty_slices(DirtySlices::DIALOGS);
}

/// The title of `chat` in a list of chats, where the account finds itself as its saved messages.
pub(super) fn chat_title_for(c: &TelegramClient, chat: ChatId) -> String {
    match chat {
        ChatId::User(id) if c.users.get(&id).is_some_and(|user| user.is_self) => {
            DialogSummary::SAVED.to_owned()
        }
        _ => dialog_title_for(c, chat),
    }
}

pub(super) fn dialog_title_for(c: &TelegramClient, chat: ChatId) -> String {
    match chat {
        ChatId::User(id) => c
            .users
            .get(&id)
            .map_or_else(|| format!("User {id}"), UserRecord::display_name),
        ChatId::Group(id) => c
            .chats
            .get(&id)
            .map_or_else(|| format!("Group {id}"), |r| r.title.clone()),
        ChatId::Channel(id) => c
            .chats
            .get(&id)
            .map_or_else(|| format!("Channel {id}"), |r| r.title.clone()),
        ChatId::Secret(id) => format!("Secret #{id}"),
    }
}

fn preserve_resolved_fact_check(
    target: &mut Option<crate::MessageFactCheck>,
    previous: Option<crate::MessageFactCheck>,
) {
    if let (Some(incoming), Some(old)) = (target.as_mut(), previous)
        && incoming.need_check
        && incoming.text.is_empty()
        && incoming.hash != 0
        && incoming.hash == old.hash
        && !old.text.is_empty()
    {
        *incoming = old;
    }
}

pub(crate) fn preserve_local_bytes(
    target: &mut Option<MessageAttachment>,
    previous: Option<MessageAttachment>,
) {
    let (Some(new_att), Some(old_att)) = (target.as_mut(), previous) else {
        return;
    };
    match (new_att, old_att) {
        (
            MessageAttachment::Photo { bytes, still, .. },
            MessageAttachment::Photo {
                bytes: old_bytes,
                still: old_still,
                ..
            },
        ) if old_bytes.is_some() && bytes.is_none() => {
            *bytes = old_bytes;
            if old_still == crate::PhotoStill::Original {
                *still = old_still;
            }
        }
        (
            MessageAttachment::VoiceNote { ogg_bytes, .. },
            MessageAttachment::VoiceNote {
                ogg_bytes: old_ogg, ..
            },
        ) if ogg_bytes.is_none() && old_ogg.is_some() => {
            *ogg_bytes = old_ogg;
        }
        (
            MessageAttachment::Document {
                downloaded,
                downloading,
                ..
            },
            MessageAttachment::Document {
                downloaded: old_done,
                downloading: old_dl,
                ..
            },
        ) if !*downloaded && old_done => {
            *downloaded = true;
            *downloading = old_dl;
        }
        (
            MessageAttachment::Video {
                downloaded,
                downloading,
                thumb_bytes,
                ..
            },
            MessageAttachment::Video {
                downloaded: old_done,
                downloading: old_dl,
                thumb_bytes: old_thumb,
                ..
            },
        ) => {
            if !*downloaded && old_done {
                *downloaded = true;
                *downloading = old_dl;
            }
            if thumb_bytes.is_none() && old_thumb.is_some() {
                *thumb_bytes = old_thumb;
            }
        }
        (
            MessageAttachment::Audio {
                downloaded,
                downloading,
                ..
            },
            MessageAttachment::Audio {
                downloaded: old_done,
                downloading: old_dl,
                ..
            },
        ) if !*downloaded && old_done => {
            *downloaded = true;
            *downloading = old_dl;
        }
        (
            MessageAttachment::Sticker { bytes, .. },
            MessageAttachment::Sticker {
                bytes: old_bytes, ..
            },
        ) if bytes.is_none() && old_bytes.is_some() => {
            *bytes = old_bytes;
        }
        (
            MessageAttachment::WebPage {
                page_id,
                photo_bytes,
                ..
            },
            MessageAttachment::WebPage {
                page_id: old_id,
                photo_bytes: old_bytes,
                ..
            },
        ) if *page_id == old_id && photo_bytes.is_none() && old_bytes.is_some() => {
            *photo_bytes = old_bytes;
        }
        _ => {}
    }
}

fn export_name_for(msg_id: i64, attachment: Option<&MessageAttachment>) -> Option<String> {
    match attachment? {
        MessageAttachment::Document { file_name, .. }
        | MessageAttachment::Video { file_name, .. } => Some(file_name.clone()),
        MessageAttachment::Audio { title, .. } => Some(format!("{title}.mp3")),
        MessageAttachment::Photo { .. } | MessageAttachment::LivePhoto { .. } => {
            Some(format!("photo_{msg_id}.jpg"))
        }
        MessageAttachment::VoiceNote { .. } => Some(format!("voice_{msg_id}.ogg")),
        MessageAttachment::Sticker { .. }
        | MessageAttachment::WebPage { .. }
        | MessageAttachment::Poll { .. }
        | MessageAttachment::Checklist { .. }
        | MessageAttachment::Contact { .. }
        | MessageAttachment::GeoPoint { .. }
        | MessageAttachment::Venue { .. }
        | MessageAttachment::GeoLive { .. }
        | MessageAttachment::Restricted
        | MessageAttachment::Unsupported
        | MessageAttachment::SuggestedProfilePhoto { .. }
        | MessageAttachment::NoForwardsRequest { .. }
        | MessageAttachment::PaidAlbum(_)
        | MessageAttachment::PaidPreview { .. }
        | MessageAttachment::Giveaway { .. }
        | MessageAttachment::IllustratedInvoice { .. }
        | MessageAttachment::InfoCard { .. }
        | MessageAttachment::EphemeralMedia(_)
        | MessageAttachment::Dice { .. } => None,
    }
}

pub(crate) fn mark_media_downloaded_from_cache(
    c: &TelegramClient,
    cache_key: &str,
    attachment: &mut Option<MessageAttachment>,
) -> bool {
    let blob_key = media_blob_key(cache_key);
    if !c.cached_media_keys.contains(&blob_key) {
        return false;
    }
    if let Some(
        MessageAttachment::Document {
            downloaded,
            downloading,
            ..
        }
        | MessageAttachment::Video {
            downloaded,
            downloading,
            ..
        }
        | MessageAttachment::Audio {
            downloaded,
            downloading,
            ..
        },
    ) = attachment
    {
        *downloaded = true;
        *downloading = false;
        return true;
    }
    false
}
