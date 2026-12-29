// Local message alerts and the destination of a tap.
use crangram_voip::protocol::CallId;
use cranpose_services::{NotifyRequest, default_notifier};

use super::{
    TelegramClient, chat_info, scheduled,
    social::{self, Destination},
};
use crate::{
    AuthStage, ChatId, ConnectionStatus, DirtySlices, NotificationLink, notification_link::Target,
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
    if !c.viewing(chat)
        && !super::notify_settings::effective_muted(
            c,
            chat,
            None,
            cranpose_services::unix_time_secs() as i32,
        )
    {
        let body = if super::notify_settings::effective_show_previews(c, chat) {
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
        let body = if super::notify_settings::effective_show_previews(c, chat) {
            body
        } else {
            ""
        };
        post(c, Target::Message { chat, id, topic }, title, body);
    }
}

pub(super) fn open(c: &mut TelegramClient, link: NotificationLink) {
    if !matches!(c.auth_stage, AuthStage::Authorized)
        || c.session.user_id != Some(link.owner)
        || c.session.env != link.environment
    {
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
