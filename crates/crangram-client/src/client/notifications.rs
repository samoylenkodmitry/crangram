// Local message alerts, tap routing, and OS notification quick actions (`C10`).
pub(super) mod inbox;
pub(super) mod read;
pub(super) mod thread;
pub(super) mod topic;

use crangram_tl::api::{enums, functions, types};
use crangram_voip::protocol::CallId;
use cranpose_services::{NotifyRequest, default_notifier, unix_time_secs};

use super::{
    TelegramClient, chat_info, messaging, notify_settings,
    notify_settings::AlertKind,
    posted_alerts::Waiting,
    random_i64, scheduled, secret,
    social::{self, Destination},
    sync,
};
use crate::{
    AuthStage, ChatId, ConnectionStatus, DirtySlices, LinkPreview, NotificationLink,
    NotificationQuickAction, NotifyMutePreset, SendDeliveryMode,
    notification_link::{MessageScope, Target},
};

fn post(c: &TelegramClient, target: Target, title: &str, body: &str) -> Option<NotificationLink> {
    let destination = NotificationLink {
        owner: c.session.user_id?,
        environment: c.session.env,
        target,
    };
    let notifier = default_notifier();
    if !notifier.allowed() {
        return None;
    }
    let link = destination.to_string();
    // Notifications may remain on the system lock screen after the UI locks again.
    let (title, body) = if c.app_lock.hides_alerts() {
        (
            "CranGram",
            match target {
                Target::Call(_) => "Incoming call",
                Target::Story { .. } => "New story",
                _ => "New message",
            },
        )
    } else {
        (title, body)
    };
    let mut request = NotifyRequest::new(&link, title, body).with_deeplink(link);
    let reply = match target {
        Target::Message { chat, scope, .. } => {
            let topic = scope.topic();
            request = request.with_sound(notify_settings::alert_sound(
                c,
                chat,
                topic,
                AlertKind::Message,
            ));
            Some(
                c.dialogs
                    .get(&chat.stable_key())
                    .is_some_and(|d| d.id == chat && d.can_post),
            )
        }
        Target::Secret(id) => {
            request = request.with_sound(notify_settings::alert_sound(
                c,
                ChatId::Secret(id),
                None,
                AlertKind::Message,
            ));
            Some(true)
        }
        Target::Story { peer, .. } => {
            request = request.with_sound(notify_settings::alert_sound(
                c,
                peer,
                None,
                AlertKind::Story,
            ));
            None
        }
        Target::Call(_) => None,
    };
    if let Some(can_reply) = reply
        && !c.app_lock.hides_alerts()
    {
        request = request.with_category(if can_reply {
            crate::notification_controls::CONVERSATION
        } else {
            crate::notification_controls::READ_ONLY
        });
    }
    notifier.notify(request);
    Some(destination)
}

fn waiting(c: &mut TelegramClient, event: Waiting) -> bool {
    let category = notify_settings::category_for_chat(c, event.chat());
    let slot = c.notify_settings.category(category);
    if slot.loaded || !slot.loading {
        return false;
    }
    // A story or secret conversation replaces its previous alert. Messages keep
    // their separate destinations even when they belong to the same topic.
    if !matches!(event, Waiting::Message { .. }) {
        c.posted_alerts.waiting.retain(|previous| {
            matches!(*previous, Waiting::Message { .. }) || previous.chat() != event.chat()
        });
    }
    c.posted_alerts.waiting.push(event);
    true
}

pub(super) fn settings_ready(c: &mut TelegramClient) {
    super::reaction_alerts::settings_ready(c);
    for event in std::mem::take(&mut c.posted_alerts.waiting) {
        let chat = event.chat();
        let slot = c
            .notify_settings
            .category(notify_settings::category_for_chat(c, chat));
        if !slot.loaded {
            if slot.loading {
                c.posted_alerts.waiting.push(event);
            }
            continue;
        }
        match event {
            Waiting::Message {
                id, date, scope, ..
            } => {
                let topic = scope.topic();
                let key = chat.stable_key();
                if c.viewing_message(chat, topic, i64::from(id)) {
                    continue;
                }
                let Some(row) = c.messages.get(&key).and_then(|rows| {
                    rows.iter()
                        .find(|m| m.id == i64::from(id) && m.date == date)
                }) else {
                    continue;
                };
                let title = if row.outgoing {
                    "Reminder".to_owned()
                } else {
                    row.sender_name.clone()
                };
                let preview = crate::updates::message_preview(row);
                message(c, chat, i64::from(id), date, scope, &title, &preview);
            }
            Waiting::Secret(id) => {
                let title = c
                    .dialogs
                    .get(&chat.stable_key())
                    .map_or_else(|| "CranGram".into(), |d| d.title.clone());
                let label = if c.pending_secret_accepts.contains_key(&id) {
                    "Secret chat request"
                } else {
                    "Encrypted message"
                };
                secret(c, id, &title, label);
            }
            Waiting::Story { peer, id } => {
                if c.stories
                    .state
                    .viewer
                    .as_ref()
                    .is_none_or(|v| v.peer != peer || v.saved.is_some())
                    && let Some(entry) = c
                        .stories
                        .state
                        .peers
                        .iter()
                        .find(|p| p.peer == peer && !p.muted && p.max_read_id < id)
                        .and_then(|p| p.stories.iter().find(|s| s.id == id))
                    && i64::from(entry.expire_date) > unix_time_secs() as i64
                {
                    let expires = entry.expire_date;
                    story(c, peer, id, expires);
                }
            }
        }
    }
}

pub(super) fn incoming_call(c: &mut TelegramClient, id: i64, peer: &str) {
    if let Some(link) = post(c, Target::Call(CallId(id)), peer, "Incoming call") {
        c.posted_alerts.incoming(link);
    }
}

pub(super) fn secret(c: &mut TelegramClient, id: i32, peer: &str, body: &str) {
    let chat = ChatId::Secret(id);
    if !c.viewing(chat)
        && !waiting(c, Waiting::Secret(id))
        && !notify_settings::effective_muted(c, chat, None, unix_time_secs() as i32)
    {
        let body = if notify_settings::effective_show_previews(c, chat, None) {
            body
        } else {
            ""
        };
        if let Some(link) = post(c, Target::Secret(id), peer, body) {
            c.posted_alerts.incoming(link);
        }
    }
}

pub(super) fn message(
    c: &mut TelegramClient,
    chat: ChatId,
    id: i64,
    date: i32,
    scope: MessageScope,
    title: &str,
    body: &str,
) {
    let Ok(id) = i32::try_from(id) else {
        return;
    };
    let target = Target::Message { chat, id, scope };
    if id <= 0 || hidden(c, target) {
        return;
    }
    let event = Waiting::Message {
        chat,
        id,
        scope,
        date,
    };
    match topic::policy(c, chat, scope.topic()) {
        topic::Policy::Unavailable => return,
        topic::Policy::Loading => {
            c.posted_alerts.waiting.push(event);
            return;
        }
        topic::Policy::Ready => {}
    }
    if !waiting(c, event)
        && !notify_settings::effective_muted(c, chat, scope.topic(), unix_time_secs() as i32)
    {
        let body = if notify_settings::effective_show_previews(c, chat, scope.topic()) {
            body
        } else {
            ""
        };
        if let Some(link) = post(c, target, title, body) {
            c.posted_alerts.message(link, date);
        }
    }
}

pub(super) fn story(c: &mut TelegramClient, peer: ChatId, id: i32, expires: i32) {
    if waiting(c, Waiting::Story { peer, id }) {
        return;
    }
    let Some(title) = notify_settings::story_sender(c, peer) else {
        return;
    };
    if let Some(link) = post(c, Target::Story { peer, id }, &title, "New story")
        && let Some(old) = c.stories.alerts.insert(
            peer,
            super::stories::StoryAlert {
                id,
                expires,
                key: link.to_string(),
            },
        )
        && old.id != id
    {
        default_notifier().cancel(&old.key);
    }
}

pub(super) fn open(c: &mut TelegramClient, link: NotificationLink) {
    // Preview redaction survives unlock. A tap may navigate once the owner unlocks.
    // The stricter guard for notification actions remains independent.
    if !c.app_lock.admits_content() {
        return;
    }
    c.pending_notification = None;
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
        Target::Message { chat, id, scope } => (
            chat,
            scope.topic().map_or_else(
                || Destination::Post(i64::from(id)),
                |topic_id| Destination::Topic {
                    topic_id,
                    message_id: id,
                },
            ),
        ),
        Target::Story { peer, id } => {
            let needs_peer = peer != ChatId::User(link.owner) && c.access_hash_for(peer) == 0;
            if !matches!(c.connection, ConnectionStatus::Connected)
                || (needs_peer && (c.dialogs_loading || c.archived_dialogs_loading))
            {
                c.pending_notification = Some(link);
            } else if needs_peer {
                unavailable(c);
            } else {
                super::deep_link_preview::story_alert(c, peer, id);
            }
            return;
        }
        Target::Secret(id) => (ChatId::Secret(id), Destination::Chat),
        Target::Call(_) => return,
    };
    if hidden(c, link.target) {
        c.posted_alerts.dismiss(link);
        message_unavailable(c);
        return;
    }
    if thread::request(c, link) {
        return;
    }
    // A restored session can be authorized before the first dialogs arrive.
    // Never manufacture a peer or use a missing access hash for a tap.
    if !has_dialog(c, chat) {
        c.pending_notification = Some(link);
        if !loading_dialogs(c) && !resolve_dialog(c, link, chat) {
            unavailable(c);
        }
        return;
    }
    chat_info::handle_close_chat_info(c);
    scheduled::close(c);
    social::open_destination(c, chat, destination);
}

fn has_dialog(c: &TelegramClient, chat: ChatId) -> bool {
    c.dialogs
        .get(&chat.stable_key())
        .is_some_and(|dialog| dialog.id == chat)
        && (!matches!(chat, ChatId::Channel(_)) || c.access_hash_for(chat) != 0)
}

fn loading_dialogs(c: &TelegramClient) -> bool {
    c.dialogs_loading
        || c.archived_dialogs_loading
        || !matches!(c.connection, ConnectionStatus::Connected)
}

// The action and the body tap can share a peer request. Only the tap navigates.
fn resolve_dialog(c: &mut TelegramClient, link: NotificationLink, chat: ChatId) -> bool {
    if c.pending_rpcs
        .values()
        .any(|rpc| matches!(rpc,super::PendingRpc::NotificationPeer(pending) if *pending == link))
    {
        return true;
    }
    let Some(peer) = c.input_peer_for(chat).filter(|_| match chat {
        ChatId::User(id) => c.session.user_id == Some(id) || c.access_hash_for(chat) != 0,
        ChatId::Group(id) => c.chats.get(&id).is_some_and(|g| !g.is_channel),
        ChatId::Channel(_) => c.access_hash_for(chat) != 0,
        ChatId::Secret(_) => false,
    }) else {
        return false;
    };
    let query = functions::messages::GetPeerDialogs {
        peers: vec![enums::InputDialogPeer::InputDialogPeer(
            types::InputDialogPeer { peer },
        )],
    };
    super::tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &query,
        super::PendingRpc::NotificationPeer(link),
    )
    .is_ok()
}

// A body tap and a native action can share a lookup. Either can also exist
// alone while the account reconnects or restores an off-page conversation.
pub(super) fn cancel_deleted(
    c: &mut TelegramClient,
    deleted: impl Fn(ChatId, i64, Option<i32>) -> bool,
) {
    if c.pending_notification.is_none() && c.posted_alerts.actions.is_empty() {
        return;
    }
    let mut actions = std::mem::take(&mut c.posted_alerts.actions);
    let messages = &c.messages;
    let discussion = c.discussion.as_ref();
    let owner = c.session.account_key();
    let affected = |link: NotificationLink| {
        Some(link.account_key()) == owner
            && link.target.references_message(|chat, id| {
                let date = c.posted_alerts.message_date(chat, id).or_else(|| {
                    let id = i64::from(id);
                    discussion
                        .and_then(|session| session.view.message(chat, id))
                        .or_else(|| {
                            messages.get(&chat.stable_key())?.iter().find(|row| {
                                row.id == id && super::history_cleanup::is_cloud_row(row)
                            })
                        })
                        .map(|row| row.date)
                });
                deleted(chat, i64::from(id), date)
            })
    };
    let before = actions.len();
    actions.retain(|(link, _)| !affected(*link));
    let tap = c.pending_notification.is_some_and(&affected);
    let cancelled = tap || actions.len() != before;
    if cancelled {
        c.pending_rpcs.retain(|_, request| {
            !matches!(
                request,
                super::PendingRpc::NotificationThread(link)
                    | super::PendingRpc::NotificationPeer(link)
                    | super::PendingRpc::InboxReply(link) if affected(*link)
            )
        });
    }
    c.posted_alerts.actions = actions;
    if tap {
        c.pending_notification = None;
    }
    if cancelled && c.app_lock.admits_content() {
        message_unavailable(c);
    }
}

fn message_unavailable(c: &mut TelegramClient) {
    c.status_banner = Some("This message is no longer available.".into());
    c.mark_dirty_slices(DirtySlices::BANNER);
}

pub(super) fn hidden(c: &TelegramClient, target: Target) -> bool {
    target.references_message(|chat, id| !sync::available(c, chat, id))
}

fn unavailable(c: &mut TelegramClient) {
    c.pending_notification = None;
    c.status_banner = Some("This conversation is unavailable".into());
    c.mark_dirty_slices(DirtySlices::BANNER);
}

// A targeted read can restore a chat outside both initial pages. Do not follow
// stale responses after a different tap, manual navigation or an account switch.
pub(super) fn peer(c: &mut TelegramClient, link: NotificationLink, body: Option<&[u8]>) {
    let navigate = c.pending_notification == Some(link);
    let pending = c
        .posted_alerts
        .actions
        .iter()
        .position(|(origin, _)| *origin == link);
    if (!navigate && pending.is_none())
        || c.session.env != link.environment
        || c.session.user_id != Some(link.owner)
    {
        return;
    }
    if navigate {
        c.pending_notification = None;
    }
    // on_peer_dialogs resumes the other queued destinations. Consume this one
    // first so a missing dialog cannot trigger a second lookup for the same action.
    let action = pending.map(|index| c.posted_alerts.actions.remove(index).1);
    if let (Target::Message { chat, .. }, Some(bytes)) = (link.target, body) {
        sync::on_peer_dialogs(c, bytes);
        if has_dialog(c, chat) {
            if let Some(action) = action {
                handle_action(c, link, action);
            }
            if navigate {
                open(c, link);
            }
            return;
        }
    }
    if navigate {
        unavailable(c);
    } else {
        action_unavailable(c);
    }
}

fn action_unavailable(c: &mut TelegramClient) {
    c.status_banner =
        Some("Could not apply the notification action. Open the chat to try again.".into());
    c.mark_dirty_slices(DirtySlices::BANNER);
}

pub(super) fn resume(c: &mut TelegramClient) {
    if let Some(link) = c.pending_notification
        && !c
            .pending_rpcs
            .values()
            .any(|rpc| matches!(rpc,super::PendingRpc::InboxReply(active) if *active==link))
    {
        c.pending_notification = None;
        open(c, link);
    }
    if c.link.is_ready() {
        for (link, action) in std::mem::take(&mut c.posted_alerts.actions) {
            handle_action(c, link, action);
        }
    }
}

// Do not let a late confirmation interrupt a call, abandon a recording or
// execute under a different account. An ordinary quick action can never switch.
pub(super) fn switch_for_action(
    c: &mut TelegramClient,
    from: crate::AccountKey,
    link: NotificationLink,
    action: NotificationQuickAction,
) {
    let owner = link.account_key();
    if c.app_lock.hides_alerts()
        || !c.app_lock.admits_content()
        || !matches!(c.auth_stage, AuthStage::Authorized)
        || c.session.account_key() != Some(from)
        || c.accounts.active_account != Some(from)
        || c.accounts.is_adding_account()
        || owner == from
        || !c.accounts.has_account(owner)
        || !matches!(link.target, Target::Message { .. } | Target::Secret(_))
        || matches!(&action, NotificationQuickAction::InlineReply(text) if text.trim().is_empty())
    {
        return;
    }
    if c.active_call.is_some()
        || c.group_call.busy
        || c.group_call.room.as_ref().is_some_and(|room| room.joined)
        || c.voice_recorder.phase.is_active()
    {
        action_unavailable(c);
        return;
    }
    super::accounts::handle_switch_account(c, owner);
    if c.session.account_key() != Some(owner) || c.accounts.active_account != Some(owner) {
        action_unavailable(c);
        return;
    }
    // The new connection may still be starting. The normal action path owns
    // the queue and rechecks the dialog's permissions when it resumes.
    handle_action(c, link, action);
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
    if !matches!(link.target, Target::Message { .. } | Target::Secret(_)) {
        return;
    }
    if c.posted_alerts
        .actions
        .iter()
        .any(|(origin, _)| *origin == link)
    {
        return;
    }
    if hidden(c, link.target) {
        c.posted_alerts.dismiss(link);
        message_unavailable(c);
        return;
    }
    // The OS can deliver a response before the authenticated connection and
    // the first dialog page. Keep it only in this account's memory.
    let defer = if !c.link.is_ready() {
        true
    } else if let Target::Message { chat, .. } = link.target
        && !has_dialog(c, chat)
    {
        if !loading_dialogs(c) && !resolve_dialog(c, link, chat) {
            action_unavailable(c);
            return;
        }
        true
    } else {
        false
    };
    if defer {
        c.posted_alerts.actions.push((link, action));
        return;
    }
    let tracked = c.posted_alerts.contains(link);
    let handled = match link.target {
        Target::Call(_) | Target::Story { .. } => return,
        Target::Secret(secret_id) => {
            let chat = ChatId::Secret(secret_id);
            if !c.secret_chats.iter().any(|s| s.id().0 == secret_id) {
                return;
            }
            apply_secret_action(c, secret_id, chat, action)
        }
        Target::Message { chat, scope, .. } => {
            let Some(dialog) = c.dialogs.get(&chat.stable_key()).filter(|d| d.id == chat) else {
                return;
            };
            if matches!(chat, ChatId::Channel(_)) && c.access_hash_for(chat) == 0 {
                return;
            }
            if matches!(action, NotificationQuickAction::InlineReply(_)) && !dialog.can_post {
                return;
            }
            apply_cloud_action(c, chat, scope, link, action);
            return;
        }
    };
    // A read can already have removed this alert along with older ones. After a
    // cold launch the platform still knows the ID even when the client does not.
    // Cloud actions use their receipt handlers instead.
    if handled && (!tracked || c.posted_alerts.contains(link)) {
        c.posted_alerts.dismiss(link);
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
            messaging::mark_dialog_read(c, chat, None, messaging::ReadSource::External)
        }
        NotificationQuickAction::Mute(preset) => {
            let now_secs = unix_time_secs() as i32;
            let Some(until) = preset.checked_until(now_secs) else {
                return false;
            };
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
    scope: MessageScope,
    link: NotificationLink,
    action: NotificationQuickAction,
) -> bool {
    let topic = scope.topic();
    match action {
        NotificationQuickAction::MarkRead => read::request(c, link),
        NotificationQuickAction::Mute(preset) => {
            apply_cloud_mute_action(c, chat, topic, link, preset)
        }
        NotificationQuickAction::InlineReply(text) => {
            apply_cloud_inline_reply(c, chat, link, scope.thread_id(), text)
        }
    }
}

fn apply_cloud_mute_action(
    c: &mut TelegramClient,
    chat: ChatId,
    topic: Option<i32>,
    link: NotificationLink,
    preset: NotifyMutePreset,
) -> bool {
    if let Some(id) = topic {
        return super::topic_actions::mute_from_notification(c, chat, id, link, preset);
    }
    super::archive_snooze::handle_snooze_dialog(c, chat, preset.into(), Some(link))
}

fn apply_cloud_inline_reply(
    c: &mut TelegramClient,
    chat: ChatId,
    link: NotificationLink,
    topic: Option<i32>,
    text: String,
) -> bool {
    if c.pending_random_ids
        .values()
        .any(|pending| pending.alert() == Some(link))
    {
        c.status_banner = Some(
            "A reply to this notification is still pending. Check the chat before retrying.".into(),
        );
        c.mark_dirty_slices(DirtySlices::BANNER);
        return false;
    }
    messaging::handle_send_text(
        c,
        chat,
        crate::RichText {
            text,
            entities: Vec::new(),
        },
        messaging::TextReply::Direct {
            topic_id: topic,
            alert: Some(link),
        },
        SendDeliveryMode::Normal,
        LinkPreview::Automatic,
    ) == super::DispatchFeedback::Handled
}
