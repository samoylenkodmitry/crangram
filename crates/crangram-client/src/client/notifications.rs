// Local message alerts, tap routing, and OS notification quick actions (`C10`).
use crangram_tl::api::{enums, functions, types};
use crangram_voip::protocol::CallId;
use cranpose_services::{NotifyRequest, default_notifier, unix_time_secs};

use super::{
    TelegramClient, chat_info, expressions, messaging, notify_settings, random_i64, scheduled,
    secret,
    social::{self, Destination},
    sync, text_request,
};
use crate::{
    AuthStage, ChatId, ChatMessage, ConnectionStatus, DeliveryState, DirtySlices, LinkPreview,
    NotificationLink, NotificationQuickAction, NotifyMutePreset, SendDeliveryMode,
    notification_link::Target,
    updates::{chat_protected, format_time_label},
};

fn post(c: &TelegramClient, target: Target, title: &str, body: &str) {
    let Some(owner) = c.session.user_id else {
        return;
    };
    let link = NotificationLink {
        owner,
        environment: c.session.env,
        target,
    }
    .to_string();
    // Notifications may remain on the system lock screen after the UI locks again.
    let (title, body) = if c.app_lock.hides_alerts() {
        (
            "CranGram",
            if matches!(target, Target::Call(_)) {
                "Incoming call"
            } else {
                "New message"
            },
        )
    } else {
        (title, body)
    };
    let request = NotifyRequest::new(&link, title, body).with_deeplink(link);
    default_notifier().notify(request);
}

pub(super) fn incoming_call(c: &TelegramClient, id: i64, peer: &str) {
    post(c, Target::Call(CallId(id)), peer, "Incoming call");
}

pub(super) fn secret(c: &TelegramClient, id: i32, peer: &str, body: &str) {
    let chat = ChatId::Secret(id);
    if !c.viewing(chat) && !notify_settings::effective_muted(c, chat, None, unix_time_secs() as i32)
    {
        let body = if notify_settings::effective_show_previews(c, chat) {
            body
        } else {
            ""
        };
        post(c, Target::Secret(id), peer, body);
    }
}

pub(super) fn message(
    c: &TelegramClient,
    chat: ChatId,
    id: i64,
    topic: Option<i32>,
    title: &str,
    body: &str,
) {
    if let Ok(id) = i32::try_from(id)
        && id > 0
    {
        let body = if notify_settings::effective_show_previews(c, chat) {
            body
        } else {
            ""
        };
        post(c, Target::Message { chat, id, topic }, title, body);
    }
}

pub(super) fn open(c: &mut TelegramClient, link: NotificationLink) {
    if c.app_lock.hides_alerts() || !c.app_lock.admits_content() {
        return;
    }
    let target_account = link.account_key();
    let matches_active = matches!(c.auth_stage, AuthStage::Authorized)
        && c.session.user_id == Some(link.owner)
        && c.session.env == link.environment;
    if !matches_active {
        if !c.accounts.has_account(target_account) {
            return;
        }
        super::accounts::handle_switch_account(c, target_account);
        if c.session.user_id == Some(link.owner) && c.session.env == link.environment {
            c.pending_notification = Some(link);
        }
        return;
    }
    let (chat, destination) = match link.target {
        Target::Message { chat, id, topic } => (
            chat,
            topic.map_or_else(
                || Destination::Post(i64::from(id)),
                |topic_id| Destination::Topic {
                    topic_id,
                    message_id: id,
                },
            ),
        ),
        Target::Secret(id) => (ChatId::Secret(id), Destination::Chat),
        Target::Call(_) => return,
    };
    // A restored session can be authorized before the first dialogs arrive.
    // Never manufacture a peer or use a missing access hash for a tap.
    if c.dialogs
        .get(&chat.stable_key())
        .is_none_or(|dialog| dialog.id != chat)
        || (matches!(chat, ChatId::Channel(_)) && c.access_hash_for(chat) == 0)
    {
        if c.dialogs_loading
            || c.archived_dialogs_loading
            || !matches!(c.connection, ConnectionStatus::Connected)
        {
            c.pending_notification = Some(link);
        } else {
            c.status_banner = Some("This conversation is unavailable".into());
            c.mark_dirty_slices(DirtySlices::BANNER);
        }
        return;
    }
    chat_info::handle_close_chat_info(c);
    scheduled::close(c);
    social::open_destination(c, chat, destination);
}

pub(super) fn resume(c: &mut TelegramClient) {
    if let Some(link) = c.pending_notification.take() {
        open(c, link);
    }
}

pub(super) fn handle_action(
    c: &mut TelegramClient,
    link: NotificationLink,
    action: NotificationQuickAction,
) {
    if !matches!(c.auth_stage, AuthStage::Authorized)
        || c.session.user_id != Some(link.owner)
        || c.session.env != link.environment
    {
        return;
    }
    // Never execute notification actions while the app is locked.
    if c.app_lock.hides_alerts() || !c.app_lock.admits_content() {
        return;
    }
    if !c.link.is_ready() {
        return;
    }
    let alert_id = link.to_string();
    match link.target {
        Target::Call(_) => {}
        Target::Secret(secret_id) => {
            let chat = ChatId::Secret(secret_id);
            if !c.secret_chats.iter().any(|s| s.id().0 == secret_id) {
                return;
            }
            if apply_secret_action(c, secret_id, chat, action) {
                default_notifier().cancel(&alert_id);
            }
        }
        Target::Message { chat, id, topic } => {
            if c.dialogs
                .get(&chat.stable_key())
                .is_none_or(|dialog| dialog.id != chat)
                || (matches!(chat, ChatId::Channel(_)) && c.access_hash_for(chat) == 0)
            {
                return;
            }
            if apply_cloud_action(c, chat, id, topic, action) {
                default_notifier().cancel(&alert_id);
            }
        }
    }
}

fn apply_secret_action(
    c: &mut TelegramClient,
    secret_id: i32,
    chat: ChatId,
    action: NotificationQuickAction,
) -> bool {
    match action {
        NotificationQuickAction::MarkRead => {
            messaging::handle_mark_read(c, chat, None);
            true
        }
        NotificationQuickAction::Mute(preset) => {
            let now_secs = unix_time_secs() as i32;
            let until = preset.mute_until(now_secs);
            notify_settings::record_quick_mute(c, chat, until);
            notify_settings::sync_dialog_muted_states(c, now_secs);
            true
        }
        NotificationQuickAction::InlineReply(text) => {
            let trimmed = text.trim();
            if trimmed.is_empty() {
                return false;
            }
            let random_id = random_i64();
            let now_secs = unix_time_secs() as i32;
            secret::send_secret_text(c, secret_id, trimmed.to_owned(), None, random_id, now_secs)
                .is_ok()
        }
    }
}

fn apply_cloud_action(
    c: &mut TelegramClient,
    chat: ChatId,
    msg_id: i32,
    topic: Option<i32>,
    action: NotificationQuickAction,
) -> bool {
    match action {
        NotificationQuickAction::MarkRead => {
            if let Some(topic_id) = topic {
                let updated = expressions::apply_topic_read(c, chat, topic_id, msg_id);
                if let Some(peer) = c.input_peer_for(chat) {
                    let req = functions::messages::ReadDiscussion {
                        peer,
                        msg_id: topic_id,
                        read_max_id: msg_id,
                    };
                    if let Err(err) = c.link.send_rpc(&req) {
                        log::debug!("failed to mark topic read from notification: {err}");
                        return false;
                    }
                } else {
                    return false;
                }
                if !updated {
                    sync::recompute_folder_unreads(c);
                    c.mark_dirty_slices(DirtySlices::DIALOGS);
                }
                return true;
            }
            messaging::handle_mark_read(c, chat, Some(i64::from(msg_id)));
            true
        }
        NotificationQuickAction::Mute(preset) => apply_cloud_mute_action(c, chat, topic, preset),
        NotificationQuickAction::InlineReply(text) => {
            apply_cloud_inline_reply(c, chat, msg_id, topic, &text)
        }
    }
}

fn apply_cloud_mute_action(
    c: &mut TelegramClient,
    chat: ChatId,
    topic: Option<i32>,
    preset: NotifyMutePreset,
) -> bool {
    let Some(peer) = c.input_peer_for(chat) else {
        return false;
    };
    let now_secs = unix_time_secs() as i32;
    let until = preset.mute_until(now_secs);
    if let Some(topic_id) = topic {
        let req = c.mutes.topic_request(chat, topic_id, peer, Some(until));
        if let Err(err) = c.link.send_rpc(&req) {
            log::debug!("failed to mute topic from notification: {err}");
            return false;
        }
        c.mutes.set(chat, Some(topic_id), Some(until));
        c.mark_dirty_slices(DirtySlices::MESSAGES);
        return true;
    }
    let settings = notify_settings::build_quick_mute_settings(c, chat, until);
    let req = functions::account::UpdateNotifySettings {
        peer: enums::InputNotifyPeer::InputNotifyPeer(types::InputNotifyPeer { peer }),
        settings,
    };
    if let Err(err) = c.link.send_rpc(&req) {
        log::debug!("failed to mute chat from notification: {err}");
        return false;
    }
    notify_settings::record_quick_mute(c, chat, until);
    notify_settings::sync_dialog_muted_states(c, now_secs);
    true
}

fn apply_cloud_inline_reply(
    c: &mut TelegramClient,
    chat: ChatId,
    msg_id: i32,
    topic: Option<i32>,
    text: &str,
) -> bool {
    let body = text.trim();
    if body.is_empty() {
        return false;
    }
    let Some(peer) = c.input_peer_for(chat) else {
        return false;
    };
    let reply_to = Some(enums::InputReplyTo::Message(Box::new(
        types::InputReplyToMessage {
            reply_to_msg_id: msg_id,
            top_msg_id: topic,
            reply_to_peer_id: None,
            quote_text: None,
            quote_entities: None,
            quote_offset: None,
            quote_rich: None,
            monoforum_peer_id: None,
            todo_item_id: None,
            poll_option: None,
        },
    )));
    let random_id = random_i64();
    let now_secs = unix_time_secs() as i32;
    let mut req = messaging::text_request(
        peer,
        body.to_owned(),
        Vec::new(),
        reply_to,
        random_id,
        SendDeliveryMode::Normal,
    );
    // OS notification replies must never discard the user's open draft in the app.
    req.clear_draft = false;
    req.send_as = super::send_as::input_peer_for(c, chat);
    let text_req = text_request::TextRequest::new(req, LinkPreview::default());
    let Ok(sent_body) = text_req.submit_now(c, chat, random_id, None, None) else {
        return false;
    };
    let reply_preview = messaging::resolve_reply_preview(c, chat, i64::from(msg_id));
    let local_msg = ChatMessage {
        protected: chat_protected(chat, &c.chats),
        comments: None,
        id: random_id,
        sender_id: c.session.user_id.map(ChatId::User),
        sender_name: "You".to_owned(),
        outgoing: true,
        text: sent_body,
        entities: Vec::new(),
        date: now_secs,
        time_label: format_time_label(now_secs, now_secs),
        edited: false,
        pinned: false,
        forwarded_from: None,
        forwarded_from_chat: None,
        reply_to_id: Some(i64::from(msg_id)),
        reply_preview: reply_preview.map(Into::into),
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
    };
    let origin = topic.map_or(
        messaging::MessageOrigin::Live,
        messaging::MessageOrigin::ForumTopic,
    );
    messaging::append_message(c, chat, local_msg, origin);
    true
}
