//! Direct messages to channels (monoforum inbox), free suggested posts,
//! channel posting identities, and free channel inbox permissions (`G09`).

use crate::model::ChatId;

/// Free channel direct-message inbox permission setting (`channels.updatePaidMessagesPrice` with 0 Stars).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChannelInboxPermission {
    /// Subscribers cannot send direct messages to the channel.
    Disabled,
    /// Subscribers can send free direct messages to the channel (`send_paid_messages_stars = 0`).
    FreeDirectMessages,
}

/// Kind of outgoing message in a channel direct-message monoforum thread.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChannelDirectMessageKind {
    /// Regular direct message inside the channel inbox thread.
    DirectMessage,
    /// Free suggested channel post (never carries Stars or TON pricing).
    FreeSuggestedPost {
        /// Optional preferred Unix publish timestamp in seconds.
        schedule_date: Option<i32>,
    },
}

/// Current moderation status of a suggested post message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SuggestedPostStatus {
    /// Waiting for channel admin approval or rejection.
    Pending,
    /// Approved for publication in the channel.
    Accepted,
    /// Rejected by a channel admin.
    Rejected,
}

/// Admin moderation action on a free pending suggested post (`messages.toggleSuggestedPostApproval`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SuggestedPostDecision {
    /// Approve the free suggested post, optionally scheduling its publication time.
    Approve {
        /// Optional Unix timestamp in seconds when the post should publish.
        schedule_date: Option<i32>,
    },
    /// Reject the suggested post with an optional explanation comment.
    Reject {
        /// Optional rejection reason shown to the author.
        comment: Option<String>,
    },
}

/// Suggested-post metadata decoded from `Message.suggested_post`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SuggestedPostView {
    /// Moderation state.
    pub status: SuggestedPostStatus,
    /// Optional suggested or scheduled Unix publication timestamp.
    pub schedule_date: Option<i32>,
    /// Whether this suggestion involves Telegram Stars or TON payment (refused by free-only policy).
    pub requires_payment: bool,
}

/// One subscriber conversation thread inside a channel's direct-messages monoforum inbox.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChannelDirectThreadSummary {
    /// Subscriber or sender peer ID within the monoforum.
    pub peer: ChatId,
    /// Display title of the sender.
    pub title: String,
    /// Most recent message ID in this thread.
    pub top_message_id: i32,
    /// Highest read incoming message ID.
    pub read_inbox_max_id: i32,
    /// Highest read outgoing message ID.
    pub read_outbox_max_id: i32,
    /// Number of unread messages in this thread.
    pub unread_count: i32,
    /// Manual unread marker.
    pub unread_mark: bool,
}

/// One message inside a channel direct-message thread.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChannelDirectMessage {
    /// Telegram message ID within the monoforum.
    pub id: i32,
    /// Display name of the sender.
    pub sender_title: String,
    /// Whether the signed-in account sent this message.
    pub outgoing: bool,
    /// Unix timestamp in seconds.
    pub date: i32,
    /// Plain readable text body.
    pub text: String,
    /// The fee Telegram recorded for sending this message, separate from any proposed post price.
    pub paid_stars: Option<std::num::NonZeroU64>,
    /// Suggested-post metadata when this message proposes a channel post.
    pub suggested_post: Option<SuggestedPostView>,
}

impl ChannelDirectMessage {
    /// Describes the actual fee paid by the sender, before Telegram's commission.
    #[must_use]
    pub fn fee_label(&self) -> Option<String> {
        let amount = crate::invoice::stars_label(self.paid_stars?.get());
        let who = if self.outgoing { "You" } else { "Sender" };
        Some(format!("{who} paid {amount}"))
    }

    /// Only the recipient may respond to a pending suggestion.
    #[must_use]
    pub fn can_review(&self) -> bool {
        !self.outgoing
            && self
                .suggested_post
                .is_some_and(|s| s.status == SuggestedPostStatus::Pending)
    }
}

/// A single-use sender price from Telegram for one subscriber message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChannelMessageQuote {
    /// Broadcast selected by the sender.
    pub channel: ChatId,
    /// Destination of the message.
    pub inbox: ChatId,
    /// Personal account whose exemption was checked.
    pub sender: ChatId,
    /// Maximum charge for this one message.
    pub stars: std::num::NonZeroU64,
    /// Identifies this price check across changes and reopenings.
    pub revision: i64,
}

impl ChannelMessageQuote {
    /// Amount for the payment confirmation.
    #[must_use]
    pub fn amount(self) -> String {
        crate::invoice::stars_label(self.stars.get())
    }
}

/// Public snapshot slice for channel direct messages, suggested posts, and inbox settings (`G09`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChannelDirectMessagesState {
    /// Broadcast channel whose direct-messages inbox is open, or `None` when closed.
    pub channel: Option<ChatId>,
    /// Display title of the channel.
    pub channel_title: String,
    /// Linked monoforum chat ID hosting the direct-message threads, if present.
    pub monoforum_chat: Option<ChatId>,
    /// Whether the channel currently allows direct messages from subscribers.
    pub inbox_enabled: bool,
    /// Whether the signed-in user has admin rights to toggle channel inbox permissions.
    pub can_manage_inbox: bool,
    /// Subscribers have one conversation and no admin topic selector.
    pub subscriber: bool,
    /// A full channel request is checking the current account's price.
    pub checking_price: bool,
    /// Price confirmed for this subscriber. Public prices never authorize payment.
    pub quote: Option<ChannelMessageQuote>,
    /// The sender price could not be established. Block sends until a fresh check.
    pub price_failed: bool,
    /// Price of one message in the linked inbox. Free inboxes have no price.
    pub price_stars: Option<std::num::NonZeroU64>,
    /// Whether `messages.getSavedDialogs` is loading the monoforum inbox threads.
    pub loading_threads: bool,
    /// Subscriber threads inside the channel's monoforum inbox.
    pub threads: Vec<ChannelDirectThreadSummary>,
    /// Currently open subscriber thread peer inside the inbox.
    pub active_peer: Option<ChatId>,
    /// Whether `messages.getSavedHistory` is loading messages for `active_peer`.
    pub loading_messages: bool,
    /// Messages in the currently open thread.
    pub messages: Vec<ChannelDirectMessage>,
    /// Request ID of the last confirmed send, for clearing only its submitted draft.
    pub last_sent: Option<i64>,
    /// Whether sending a direct message or free suggested post is in flight.
    pub sending: bool,
    /// Whether `channels.updatePaidMessagesPrice` is in flight.
    pub updating_permission: bool,
    /// Suggested-post message ID currently undergoing approve/reject RPC, if any.
    pub reviewing_msg_id: Option<i32>,
    /// Latest confirmed status message.
    pub status_message: Option<String>,
    /// Latest validation, free-policy refusal, or RPC error.
    pub error: Option<String>,
}

impl ChannelDirectMessagesState {
    /// Describe the current price without offering to pay it.
    #[must_use]
    pub fn price_notice(&self) -> Option<String> {
        let price = crate::invoice::stars_label(self.price_stars?.get());
        Some(format!("{price} per message."))
    }
}
