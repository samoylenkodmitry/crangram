//! A date lookup resolves one message. Normal jump navigation loads its context.

use crangram_tl::{
    TlDeserialize,
    api::{enums, functions},
};

use super::{PendingRpc, TelegramClient, chat_tools, tracked_rpc};
use crate::{ChatId, DirtySlices, HistoryDay, updates::message_date};

#[derive(Clone, Copy)]
pub(crate) struct Lookup {
    chat: ChatId,
    topic: Option<i32>,
    day: HistoryDay,
}

fn report(c: &mut TelegramClient, text: &str) {
    c.status_banner = Some(text.into());
    c.mark_dirty_slices(DirtySlices::BANNER);
}

pub(super) fn start(c: &mut TelegramClient, chat: ChatId, day: HistoryDay) {
    if c.active_chat != Some(chat) {
        return;
    }
    chat_tools::cancel_jump(c);
    let lookup = Lookup {
        chat,
        topic: c.topic_id(),
        day,
    };
    if chat.is_secret() || !c.link.is_ready() {
        lookup.cached(c);
        return;
    }
    let Some(peer) = c.input_peer_for(chat) else {
        report(c, "Chat unavailable");
        return;
    };
    // Telegram excludes offset_date. The next midnight includes the entire selected day.
    let pending = PendingRpc::JumpToDate(lookup);
    let result = request(c, peer, lookup.topic, day, 1, pending);
    if result.is_err() {
        lookup.cached(c);
    }
}

pub(super) fn request(
    c: &mut TelegramClient,
    peer: enums::InputPeer,
    topic: Option<i32>,
    day: HistoryDay,
    limit: i32,
    pending: PendingRpc,
) -> Result<i64, String> {
    if let Some(msg_id) = topic {
        let request = functions::messages::GetReplies {
            peer,
            msg_id,
            offset_id: 0,
            offset_date: day.before(),
            add_offset: 0,
            limit,
            max_id: 0,
            min_id: 0,
            hash: 0,
        };
        tracked_rpc(&mut c.link, &mut c.pending_rpcs, &request, pending)
    } else {
        let request = functions::messages::GetHistory {
            peer,
            offset_id: 0,
            offset_date: day.before(),
            add_offset: 0,
            limit,
            max_id: 0,
            min_id: 0,
            hash: 0,
        };
        tracked_rpc(&mut c.link, &mut c.pending_rpcs, &request, pending)
    }
}

pub(super) fn messages(body: &[u8]) -> Option<Vec<enums::Message>> {
    match enums::messages::Messages::from_bytes(body).ok()? {
        enums::messages::Messages::Messages(m) => Some(m.messages),
        enums::messages::Messages::Slice(m) => Some(m.messages),
        enums::messages::Messages::ChannelMessages(m) => Some(m.messages),
        _ => None,
    }
}

impl Lookup {
    fn cached(self, c: &mut TelegramClient) {
        let rows = match self.chat {
            ChatId::Secret(id) => c.secret_messages.get(&id),
            chat => c.messages.get(&chat.stable_key()),
        };
        let id = rows
            .into_iter()
            .flatten()
            .filter(|m| {
                self.day.contains(m.date)
                    && c.active_topic
                        .as_ref()
                        .is_none_or(|topic| topic.contains(m.id))
            })
            .max_by_key(|m| (m.date, m.id))
            .map(|m| m.id);
        if let Some(id) = id {
            chat_tools::handle_jump_to_message(c, self.chat, id);
        } else if self.chat.is_secret() {
            report(c, "No messages on this date");
        } else {
            report(c, "Connect to Telegram to find messages on this date");
        }
    }

    pub(super) fn on_result(self, c: &mut TelegramClient, body: &[u8]) {
        if c.active_chat != Some(self.chat) || c.topic_id() != self.topic {
            return;
        }
        let Some(rows) = messages(body) else {
            report(c, "Could not load this date. Try again.");
            return;
        };
        let id = rows
            .iter()
            .filter_map(message_date)
            .filter(|&(peer, id, date)| peer == self.chat && id > 0 && self.day.contains(date))
            .max_by_key(|&(_, id, date)| (date, id));
        if let Some((_, id, _)) = id {
            chat_tools::handle_jump_to_message(c, self.chat, i64::from(id));
        } else {
            report(c, "No messages on this date");
        }
    }
}
