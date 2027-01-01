//! The linked group and optional root of the thread resolved by Telegram.

use crangram_tl::api::{enums, functions, types};

use super::messaging;
use crate::{
    ChatId, PageSpan, PostComments, Posting, SendDeliveryMode, TextSpan, rich_text::parse_markdown,
    updates::peer_to_chat_id,
};

pub(super) const PAGE_SIZE: i32 = 40;

/// The message ID and the shift from it that select a page. Telegram counts from the newest
/// message, so a page after an ID starts one whole page above it.
pub(super) fn offsets(span: PageSpan) -> (i32, i32) {
    match span {
        PageSpan::Latest => (0, 0),
        PageSpan::Around(id) => (id, -(PAGE_SIZE / 2)),
        PageSpan::Before(end) => (end, 0),
        PageSpan::After(start) => (start.saturating_add(1), -PAGE_SIZE),
    }
}

/// A discussion destination verified against the channel metadata.
#[derive(Clone, Copy)]
pub struct DiscussionPeer {
    pub(super) group_id: i64,
    pub(super) root: Option<i32>,
    access_hash: i64,
    pub(super) posting: Posting,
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

    pub(super) fn resolve(group_id: i64, root: Option<i32>, chats: &[enums::Chat]) -> Option<Self> {
        let group = Self::group(group_id, chats)?;
        let banned = |rights: &types::ChatBannedRights| {
            rights.view_messages || rights.send_messages || rights.send_plain
        };
        let member_banned = group.banned_rights.as_ref().is_some_and(banned)
            || (!group.creator
                && group.admin_rights.is_none()
                && group.default_banned_rights.as_ref().is_some_and(banned));
        let posting = if member_banned {
            Posting::Closed
        } else if group.left && group.join_to_send {
            Posting::AfterJoining
        } else {
            Posting::Allowed
        };
        Some(Self {
            group_id,
            root,
            access_hash: group.access_hash?,
            posting,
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

    /// Returns the linked supergroup chat ID.
    #[must_use]
    pub const fn group_chat(self) -> ChatId {
        ChatId::Channel(self.group_id)
    }

    /// Returns whether this account may write into the discussion.
    #[must_use]
    pub const fn posting(self) -> Posting {
        self.posting
    }

    pub(super) fn peer(self) -> enums::InputPeer {
        enums::InputPeer::Channel(types::InputPeerChannel {
            channel_id: self.group_id,
            access_hash: self.access_hash,
        })
    }

    pub(super) fn input_channel(self) -> enums::InputChannel {
        enums::InputChannel::InputChannel(types::InputChannel {
            channel_id: self.group_id,
            access_hash: self.access_hash,
        })
    }

    /// Resolves `(reply_to_msg_id, top_msg_id)` for a send inside this discussion or post thread.
    ///
    /// A direct comment replies to `root` with `top_msg_id = None`.
    /// A reply to another comment `c` inside a post thread sets `reply_to_msg_id = c` and `top_msg_id = Some(root)`.
    #[must_use]
    pub fn upload_reply_ids(self, reply_to_id: Option<i64>) -> (Option<i64>, Option<i32>) {
        messaging::reply_ids(self.root, reply_to_id)
    }

    /// Builds Telegram's `InputReplyTo` header for a text, media, sticker, or voice submission.
    #[must_use]
    pub fn reply_header(self, reply_to_id: Option<i64>) -> Option<enums::InputReplyTo> {
        let (reply_id, top_msg_id) = self.upload_reply_ids(reply_to_id);
        let reply_to_msg_id = reply_id.and_then(|id| i32::try_from(id).ok())?;
        messaging::reply_header(Some(reply_to_msg_id), top_msg_id)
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
        crate::topic_history::matches_thread(header, group, root)
    }

    /// The page that opens the discussion: the first comments of a post, or the newest messages of
    /// a group.
    #[must_use]
    pub fn opening(self) -> PageSpan {
        self.root.map_or(PageSpan::Latest, PageSpan::After)
    }

    /// Fetches one page of a thread. A linked group without a post uses normal history instead.
    pub fn replies(self, span: PageSpan) -> Option<functions::messages::GetReplies> {
        let (offset_id, add_offset) = offsets(span);
        Some(functions::messages::GetReplies {
            peer: self.peer(),
            msg_id: self.root?,
            offset_id,
            offset_date: 0,
            add_offset,
            limit: PAGE_SIZE,
            max_id: 0,
            min_id: 0,
            hash: 0,
        })
    }

    /// Builds a plain text submission without clearing a regular chat draft.
    /// A comment replies directly to the forwarded root. The forum topic field stays empty.
    pub fn send_text(self, text: &str, random_id: i64) -> Option<functions::messages::SendMessage> {
        let parsed = parse_markdown(text);
        self.send_rich_text(
            &parsed.text,
            parsed.entities,
            None,
            SendDeliveryMode::Normal,
            random_id,
        )
    }

    /// Builds a formatted text submission with optional comment reply target and delivery mode.
    pub fn send_rich_text(
        self,
        text: &str,
        entities: Vec<TextSpan>,
        reply_to_id: Option<i64>,
        delivery_mode: SendDeliveryMode,
        random_id: i64,
    ) -> Option<functions::messages::SendMessage> {
        self.send_reply(text, entities, reply_to_id, None, delivery_mode, random_id)
    }

    /// Builds a comment or a threaded reply with an optional selected excerpt.
    pub fn send_reply(
        self,
        text: &str,
        entities: Vec<TextSpan>,
        reply_to_id: Option<i64>,
        quote: Option<crate::MessageQuote>,
        delivery_mode: SendDeliveryMode,
        random_id: i64,
    ) -> Option<functions::messages::SendMessage> {
        self.send_comment(
            CommentSubmission {
                text,
                entities,
                reply_to_id,
                quote,
                delivery_mode,
                random_id,
            },
            |_| None,
        )
    }

    pub(crate) fn send_comment(
        self,
        submission: CommentSubmission<'_>,
        resolve_user: impl Fn(i64) -> Option<enums::InputUser>,
    ) -> Option<functions::messages::SendMessage> {
        if self.posting != Posting::Allowed {
            return None;
        }
        let trimmed_start = submission.text.trim_start();
        let lead = submission.text.len() - trimmed_start.len();
        let body = trimmed_start.trim_end().to_owned();
        if body.is_empty() {
            return None;
        }
        let body_len = body.len();
        let adjusted: Vec<TextSpan> = submission
            .entities
            .into_iter()
            .filter_map(|span| {
                let start = span.start.saturating_sub(lead).min(body_len);
                let end = span.end.saturating_sub(lead).min(body_len);
                (start < end && body.is_char_boundary(start) && body.is_char_boundary(end))
                    .then_some(TextSpan {
                        start,
                        end,
                        kind: span.kind,
                    })
            })
            .collect();
        let tl_entities =
            crate::rich_text::encode_entities_with_users(&body, &adjusted, &resolve_user);
        let mut rpc = messaging::text_request(
            self.peer(),
            body,
            tl_entities,
            self.reply_header(submission.reply_to_id),
            submission.random_id,
            submission.delivery_mode,
        );
        if let Some(quote) = submission.quote {
            quote.apply_with_users(&mut rpc.reply_to, &resolve_user);
        }
        rpc.clear_draft = false;
        Some(rpc)
    }
}

pub(crate) struct CommentSubmission<'a> {
    pub(crate) text: &'a str,
    pub(crate) entities: Vec<TextSpan>,
    pub(crate) reply_to_id: Option<i64>,
    pub(crate) quote: Option<crate::MessageQuote>,
    pub(crate) delivery_mode: SendDeliveryMode,
    pub(crate) random_id: i64,
}
