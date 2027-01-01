//! A native Mark read action can outlive the screen or the process that posted it.
use crangram_tl::{
    TlDeserialize,
    api::{functions, types},
};

use crate::{
    AuthStage, ChatId, NotificationLink,
    client::{PendingRpc, TelegramClient, expressions, messaging, request_id},
    notification_link::{MessageScope, Target},
};

pub(super) fn request(c: &mut TelegramClient, link: NotificationLink) -> bool {
    let Target::Message { chat, id, scope } = link.target else {
        return false;
    };
    if c.session.user_id != Some(link.owner) || c.session.env != link.environment {
        return false;
    }
    if c.pending_rpcs.values().any(|rpc| {
        matches!(
            rpc, PendingRpc::NotificationRead(active) if *active == link
        )
    }) {
        return true;
    }
    let request = match scope {
        MessageScope::Chat => {
            if c.dialog_read_inbox_max_id
                .get(&chat.stable_key())
                .is_some_and(|max| id <= *max)
            {
                confirmed(c, link);
                return true;
            }
            messaging::send_read_history(c, chat, id)
        }
        MessageScope::Reply(root) | MessageScope::Topic(root) => {
            c.input_peer_for(chat).and_then(|peer| {
                request_id(
                    &mut c.link,
                    &functions::messages::ReadDiscussion {
                        peer,
                        msg_id: root,
                        read_max_id: id,
                    },
                )
                .ok()
            })
        }
    };
    let Some(request) = request else {
        super::action_unavailable(c);
        return false;
    };
    c.pending_rpcs
        .insert(request, PendingRpc::NotificationRead(link));
    true
}

pub(in crate::client) fn receive(
    c: &mut TelegramClient,
    link: NotificationLink,
    body: Option<&[u8]>,
) {
    if !matches!(c.auth_stage, AuthStage::Authorized)
        || c.session.user_id != Some(link.owner)
        || c.session.env != link.environment
    {
        return;
    }
    let accepted = body.is_some_and(|bytes| match link.target {
        Target::Message {
            chat: ChatId::User(_) | ChatId::Group(_),
            scope: MessageScope::Chat,
            ..
        } => types::messages::AffectedMessages::from_bytes(bytes).is_ok(),
        Target::Message { .. } => matches!(bool::from_bytes(bytes), Ok(true)),
        _ => false,
    });
    if accepted {
        confirmed(c, link);
    } else if c.app_lock.admits_content() {
        super::action_unavailable(c);
    }
}

fn confirmed(c: &mut TelegramClient, link: NotificationLink) {
    let Target::Message { chat, id, scope } = link.target else {
        return;
    };
    let tracked = c.posted_alerts.contains(link);
    match scope {
        MessageScope::Chat => messaging::apply_dialog_read(c, chat, Some(id)),
        MessageScope::Topic(topic) => {
            expressions::apply_topic_read(c, chat, topic, id);
        }
        MessageScope::Reply(_) => c.posted_alerts.read_scope(chat, Some(scope), Some(id)),
    }
    // After a cold launch only the platform may still have the original alert.
    if !tracked {
        c.posted_alerts.dismiss(link);
    }
}
