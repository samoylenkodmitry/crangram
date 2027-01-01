//! Fetch a cloud message by identity without opening or reading its conversation.

use crangram_tl::{
    TlDeserialize,
    api::{enums, functions, types},
};

use super::{PendingRpc, TelegramClient, tracked_rpc};
use crate::ChatId;

pub(super) fn send(
    c: &mut TelegramClient,
    chat: ChatId,
    message_id: i64,
    pending: PendingRpc,
) -> Result<i64, String> {
    let channel = if let ChatId::Channel(channel_id) = chat {
        Some(
            c.input_channel_for(channel_id)
                .ok_or("Open this channel to refresh access to the message")?,
        )
    } else {
        None
    };
    request(c, channel, message_id, pending)
}

pub(super) fn request(
    c: &mut TelegramClient,
    channel: Option<enums::InputChannel>,
    message_id: i64,
    pending: PendingRpc,
) -> Result<i64, String> {
    let id = i32::try_from(message_id).map_err(|_| "The message is unavailable")?;
    let id = vec![enums::InputMessage::Id(types::InputMessageId { id })];
    if let Some(channel) = channel {
        let rpc = functions::channels::GetMessages { channel, id };
        tracked_rpc(&mut c.link, &mut c.pending_rpcs, &rpc, pending)
    } else {
        let rpc = functions::messages::GetMessages { id };
        tracked_rpc(&mut c.link, &mut c.pending_rpcs, &rpc, pending)
    }
}

pub(super) struct Page {
    pub(super) messages: Vec<enums::Message>,
    chats: Vec<enums::Chat>,
}

impl Page {
    pub(super) fn decode(body: &[u8]) -> Option<Self> {
        use enums::messages::Messages;
        let (messages, chats) = match Messages::from_bytes(body).ok()? {
            Messages::Messages(rows) => (rows.messages, rows.chats),
            Messages::Slice(rows) => (rows.messages, rows.chats),
            Messages::ChannelMessages(rows) => (rows.messages, rows.chats),
            Messages::NotModified(_) => return None,
        };
        Some(Self { messages, chats })
    }

    pub(super) fn protects(&self, chat: ChatId) -> bool {
        self.chats
            .iter()
            .filter_map(crate::updates::extract_chat_record)
            .any(|peer| {
                peer.protected
                    && match chat {
                        ChatId::Channel(id) => peer.is_channel && peer.id == id,
                        ChatId::Group(id) => !peer.is_channel && peer.id == id,
                        _ => false,
                    }
            })
    }
}
