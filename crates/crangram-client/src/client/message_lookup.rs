//! Fetch a cloud message by identity without opening or reading its conversation.

use crangram_tl::api::{enums, functions, types};

use super::{PendingRpc, TelegramClient, tracked_rpc};
use crate::ChatId;

pub(super) fn send(
    c: &mut TelegramClient,
    chat: ChatId,
    message_id: i64,
    pending: PendingRpc,
) -> Result<i64, String> {
    let id = i32::try_from(message_id).map_err(|_| "The message is unavailable")?;
    let id = vec![enums::InputMessage::Id(types::InputMessageId { id })];
    if let ChatId::Channel(channel_id) = chat {
        let channel = c
            .input_channel_for(channel_id)
            .ok_or("Open this channel to refresh access to the message")?;
        let rpc = functions::channels::GetMessages { channel, id };
        tracked_rpc(&mut c.link, &mut c.pending_rpcs, &rpc, pending)
    } else {
        let rpc = functions::messages::GetMessages { id };
        tracked_rpc(&mut c.link, &mut c.pending_rpcs, &rpc, pending)
    }
}
