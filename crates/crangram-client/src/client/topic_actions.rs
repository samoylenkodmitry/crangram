//! Actions on one topic in a forum. Only Telegram's acknowledgement changes the list.
use crangram_tl::{TlDeserialize, api::functions};

use super::{PendingRpc, TelegramClient, expressions, tracked_rpc};
use crate::{ChatId, DirtySlices, model::TopicAction};

#[derive(Clone, Copy)]
enum Change {
    ReadThrough(i32),
    MuteUntil(Option<i32>),
}

#[derive(Clone, Copy)]
pub(crate) struct Request {
    chat: ChatId,
    topic_id: i32,
    change: Change,
}

pub(super) fn perform(c: &mut TelegramClient, chat: ChatId, topic_id: i32, action: TopicAction) {
    let Some(row) = c
        .forum_topics
        .get(&chat.stable_key())
        .and_then(|list| list.rows().iter().find(|r| r.id == topic_id))
    else {
        return;
    };
    if c.active_chat != Some(chat)
        || c.pending_rpcs.values().any(|rpc| {
            matches!(rpc,
                PendingRpc::TopicAction(r) if r.chat==chat && r.topic_id==topic_id &&
                matches!(r.change,Change::ReadThrough(_))==(action==TopicAction::MarkRead)
            )
        })
    {
        return;
    }
    let Some(peer) = c.input_peer_for(chat) else {
        return;
    };
    let change = match action {
        TopicAction::MarkRead if row.unread_count > 0 && row.top_message > row.read_max_id => {
            Change::ReadThrough(row.top_message)
        }
        TopicAction::MarkRead => return,
        TopicAction::Mute => Change::MuteUntil(Some(i32::MAX)),
        TopicAction::Unmute => Change::MuteUntil(Some(0)),
        TopicAction::Snooze(duration) => {
            let now = cranpose_services::unix_time_secs() as i32;
            Change::MuteUntil(Some(duration.mute_until(now)))
        }
        TopicAction::UseGroupSettings if c.mutes.has_override(chat, topic_id) => {
            Change::MuteUntil(None)
        }
        TopicAction::UseGroupSettings => return,
    };
    let pending = PendingRpc::TopicAction(Request {
        chat,
        topic_id,
        change,
    });
    let result = match change {
        Change::ReadThrough(read_max_id) => tracked_rpc(
            &mut c.link,
            &mut c.pending_rpcs,
            &functions::messages::ReadDiscussion {
                peer,
                msg_id: topic_id,
                read_max_id,
            },
            pending,
        ),
        Change::MuteUntil(until) => tracked_rpc(
            &mut c.link,
            &mut c.pending_rpcs,
            &c.mutes.topic_request(chat, topic_id, peer, until),
            pending,
        ),
    };
    if result.is_err() {
        failed(c);
    }
}

impl Request {
    pub(super) fn on_result(self, c: &mut TelegramClient, body: &[u8]) {
        if !matches!(bool::from_bytes(body), Ok(true)) {
            failed(c);
            return;
        }
        match self.change {
            Change::ReadThrough(max_id) => {
                expressions::apply_topic_read(c, self.chat, self.topic_id, max_id);
            }
            Change::MuteUntil(until) => {
                c.mutes.set(self.chat, Some(self.topic_id), until);
                c.mark_dirty_slices(DirtySlices::MESSAGES);
            }
        }
    }
}

pub(super) fn failed(c: &mut TelegramClient) {
    c.status_banner = Some("Could not update this topic. Try again.".into());
    c.mark_dirty();
}
