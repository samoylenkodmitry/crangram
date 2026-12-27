//! The linked group and optional root of the thread resolved by Telegram.

use crangram_tl::api::{enums, functions, types};

use super::messaging;
use crate::{ChatId, PostComments, updates::peer_to_chat_id};

pub(super) const PAGE_SIZE: i32 = 40;

/// A discussion destination verified against the channel metadata.
#[derive(Clone, Copy)]
pub struct DiscussionPeer {
    pub(super) group_id: i64,
    pub(super) root: Option<i32>,
    access_hash: i64,
    pub(super) can_send: bool,
}

impl DiscussionPeer {
    /// Resolves the forwarded message and rejects mismatched or missing groups.
    pub fn from_forward(
        info: PostComments,
        result: &types::messages::DiscussionMessage,
    ) -> Option<Self> {
        Self::resolve(info.group_id, Some(info.root_id(result)?), &result.chats)
    }

    /// Resolves the linked group from the requested channel's full record.
    pub fn from_channel(channel_id: i64, full: &types::messages::ChatFull) -> Option<Self> {
        let enums::ChatFull::ChannelFull(channel) = &full.full_chat else {
            return None;
        };
        if channel.id != channel_id {
            return None;
        }
        Self::resolve(channel.linked_chat_id?, None, &full.chats)
    }

    fn resolve(group_id: i64, root: Option<i32>, chats: &[enums::Chat]) -> Option<Self> {
        let group = Self::group(group_id, chats)?;
        let banned = |rights: &types::ChatBannedRights| {
            rights.view_messages || rights.send_messages || rights.send_plain
        };
        let restricted = (group.left && group.join_to_send)
            || group.banned_rights.as_ref().is_some_and(banned)
            || (!group.creator
                && group.admin_rights.is_none()
                && group.default_banned_rights.as_ref().is_some_and(banned));
        Some(Self {
            group_id,
            root,
            access_hash: group.access_hash?,
            can_send: !restricted,
        })
    }

    pub(super) fn group(group_id: i64, chats: &[enums::Chat]) -> Option<&types::Channel> {
        chats.iter().find_map(|chat| match chat {
            enums::Chat::Channel(channel) if channel.id == group_id && channel.megagroup => {
                Some(channel.as_ref())
            }
            _ => None,
        })
    }

    pub(super) fn peer(self) -> enums::InputPeer {
        enums::InputPeer::Channel(types::InputPeerChannel {
            channel_id: self.group_id,
            access_hash: self.access_hash,
        })
    }

    /// Matches new messages by group and by thread, including replies to other comments.
    pub fn contains(self, msg: &enums::Message) -> bool {
        let enums::Message::Message(message) = msg else {
            return false;
        };
        let group = ChatId::Channel(self.group_id);
        if peer_to_chat_id(&message.peer_id) != group {
            return false;
        }
        let Some(root) = self.root else { return true };
        let Some(enums::MessageReplyHeader::MessageReplyHeader(header)) = &message.reply_to else {
            return false;
        };
        if let Some(parent) = header.reply_to_top_id {
            return parent == root;
        }
        header.reply_to_msg_id == Some(root)
            && header
                .reply_to_peer_id
                .as_ref()
                .is_none_or(|id| peer_to_chat_id(id) == group)
    }

    /// Fetches a thread page before an optional exclusive message ID.
    /// A linked group without a post uses normal history instead.
    pub fn replies(self, before: Option<i32>) -> Option<functions::messages::GetReplies> {
        Some(functions::messages::GetReplies {
            peer: self.peer(),
            msg_id: self.root?,
            offset_id: before.unwrap_or_default(),
            offset_date: 0,
            add_offset: 0,
            limit: PAGE_SIZE,
            max_id: 0,
            min_id: 0,
            hash: 0,
        })
    }

    /// Builds a text submission without clearing a regular chat draft.
    /// A comment replies directly to the forwarded root. The forum topic field stays empty.
    pub fn send_text(self, text: &str, random_id: i64) -> Option<functions::messages::SendMessage> {
        if !self.can_send || text.trim().is_empty() {
            return None;
        }
        let mut rpc = messaging::text_request(
            self.peer(),
            text.trim().to_owned(),
            Vec::new(),
            self.root,
            random_id,
            crate::model::SendDeliveryMode::Normal,
        );
        rpc.clear_draft = false;
        Some(rpc)
    }
}
