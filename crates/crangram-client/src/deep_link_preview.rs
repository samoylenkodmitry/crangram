//! Preview models for extended Telegram deep links and private invitation inspection (`D09`).

use crate::{BotStartScope, ChatId, SharedBytes, StickerPackKind};

/// One included chat listed in a shareable folder invitation (`chatlists.checkChatlistInvite`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderInvitePeer {
    /// Target chat identifier.
    pub chat: ChatId,
    /// Display title.
    pub title: String,
    /// Optional public `@username` without leading `@`.
    pub username: Option<String>,
    /// Whether the user is already a member of this peer.
    pub already_member: bool,
}

/// Preview payload rendered in the Liquid Glass deep-link confirmation sheet (`D09`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeepLinkPreview {
    /// A local page requested by an embedded application.
    Settings(crate::SettingsLink),
    /// A public gift auction. A preview cannot submit a bid.
    Auction {
        /// Validated public auction identifier.
        slug: String,
        /// Name returned by Telegram, if available.
        title: Option<String>,
        /// The account's current standing and the public round.
        auction: std::sync::Arc<crate::GiftAuction>,
    },
    /// Private chat/channel invitation preview returned by `messages.checkChatInvite`.
    PrivateInvite {
        /// Invite hash used when confirming join.
        hash: String,
        /// Target chat or channel title.
        title: String,
        /// Optional description / about text.
        about: Option<String>,
        /// Member or subscriber count.
        participants_count: i32,
        /// Sample participant display names shown in the preview.
        sample_participants: Vec<String>,
        /// Whether this invite targets a channel/supergroup.
        is_channel: bool,
        /// Whether this invite targets a broadcast channel.
        is_broadcast: bool,
        /// Whether Telegram verified this chat.
        verified: bool,
        /// Whether Telegram flagged this chat as scam or fake.
        scam_or_fake: bool,
        /// Whether admins must approve join requests.
        request_needed: bool,
        /// Set when the account is already a member (`chatInviteAlready` or `chatInvitePeek`).
        already_joined_chat: Option<ChatId>,
        /// Membership and pricing from the checked invitation.
        access: InviteAccess,
        /// Optional inline thumbnail bytes for the chat photo.
        photo_bytes: Option<SharedBytes>,
    },
    /// Bot deep link preview before invoking `messages.startBot`.
    BotStart {
        /// Bot username without `@`.
        username: String,
        /// Resolved bot user ID.
        bot_id: i64,
        /// Bot display name.
        display_name: String,
        /// Optional start payload parameter.
        param: Option<String>,
        /// Direct chat, group, or channel start mode.
        scope: BotStartScope,
    },
    /// Suggested message for a specific business. Confirmation opens a draft.
    BusinessChat {
        /// Identity of this preview. A newer link invalidates previous actions.
        preview_id: u64,
        /// User returned by Telegram.
        chat: ChatId,
        /// Business profile name.
        name: String,
        /// Editable text with the same markup as synced drafts.
        message: String,
    },
    /// Share intent preview (`t.me/share/url` / `tg://msg_url`).
    ShareIntent {
        /// Optional shared URL.
        url: Option<String>,
        /// Optional accompanying text.
        text: Option<String>,
        /// Composed message text ready to send or draft into a chosen chat.
        composed: String,
    },
    /// Proxy link inspection card (`t.me/proxy` / `t.me/socks`).
    ///
    /// Proxy secrets and passwords are never exposed in UI state.
    Proxy {
        /// Proxy hostname or IP address.
        server: String,
        /// Proxy TCP port.
        port: u16,
        /// Protocol label (`"MTProto"` or `"SOCKS5"`).
        protocol: String,
        /// Whether credentials/secret were supplied in the link.
        has_credentials: bool,
    },
    /// Sticker or custom emoji pack preview (`messages.getStickerSet`).
    StickerPack {
        /// Pack short name.
        short_name: String,
        /// Stickers vs. custom emoji pack.
        kind: StickerPackKind,
        /// Human-readable pack title.
        title: String,
        /// Number of stickers/emoji in the pack.
        count: i32,
        /// Whether the pack is already installed on this account.
        installed: bool,
        /// Whether the pack contains animated/video stickers.
        animated: bool,
    },
    /// Premium gift details and confirmation state. This never holds the slug.
    GiftCode {
        /// Number of days offered by Telegram.
        days: i32,
        /// Sender name when supplied with the response.
        sender: Option<String>,
        /// The original recipient of this gift, if disclosed.
        recipient: GiftRecipient,
        /// Display name of the signed-in account that would receive Premium.
        account_name: Option<String>,
        /// Available actions and redemption result.
        stage: GiftStage,
        /// Whether the gift came from a giveaway.
        giveaway: bool,
    },
    /// Shareable folder preview (`chatlists.checkChatlistInvite`).
    FolderInvite {
        /// Folder invite slug.
        slug: String,
        /// Folder display title.
        title: String,
        /// Chats included in this shared folder.
        peers: Vec<FolderInvitePeer>,
        /// Whether this shared folder is already added to the account.
        already_added: bool,
    },
    /// Public story preview (`stories.getStoriesByID`).
    Story {
        /// Author username without `@`.
        username: String,
        /// Resolved peer chat ID.
        peer_chat: ChatId,
        /// Story ID.
        story_id: i32,
        /// Story caption, if present.
        caption: Option<String>,
        /// View count, if available.
        views: Option<i32>,
        /// True when the story expired or is no longer accessible.
        expired_or_missing: bool,
    },
    /// Voice chat / group call / livestream link preview.
    Call {
        /// Host username, when present in the link.
        username: Option<String>,
        /// Call slug, when present in the link.
        slug: Option<String>,
        /// True when the link targets a video chat or livestream.
        video: bool,
        /// Resolved host chat ID if known.
        resolved_chat: Option<ChatId>,
    },
}

/// Public snapshot slice for the active deep-link preview modal (`D09`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DeepLinkPreviewState {
    /// Whether preview metadata is currently loading from Telegram.
    pub loading: bool,
    /// Whether a confirm action (join invite, start bot, install pack, add folder) is in flight.
    pub busy: bool,
    /// Original raw link string that opened this preview.
    pub raw_link: Option<String>,
    /// Loaded preview payload, if ready.
    pub preview: Option<DeepLinkPreview>,
    /// Transient confirmation status line.
    pub status_message: Option<String>,
    /// Inline error message if checking or confirming the link failed.
    pub error: Option<String>,
}

impl DeepLinkPreviewState {
    /// Whether the deep-link preview modal should be displayed.
    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.loading || self.preview.is_some() || self.error.is_some()
    }
}

/// A single step for one checked gift on one account. Contains no gift code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GiftOffer {
    /// Account that would receive Premium.
    pub account: i64,
    /// Unique within this client's sequence of previews and decisions.
    pub sequence: u64,
}

/// Current step in the gift sheet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GiftStage {
    /// The gift was used before this preview.
    Used,
    /// An unused gift is ready for review.
    Ready(GiftOffer),
    /// Only this step permits a final decision.
    Confirm(GiftOffer),
    /// Telegram has not yet confirmed the outcome.
    Redeeming,
    /// Telegram accepted this redemption.
    Redeemed,
}

/// A decision made on the displayed gift sheet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GiftDecision {
    /// Open the confirmation prompt.
    Review,
    /// Go back without using the gift.
    Cancel,
    /// Apply this gift to the signed-in account.
    Redeem,
}

/// Original recipient reported by Telegram.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GiftRecipient {
    /// Telegram specified no recipient.
    Unspecified,
    /// The signed-in user.
    CurrentAccount,
    /// A different user. Telegram may omit the display name.
    Other(Option<String>),
}

/// Server-checked access to a private invite. Only the review step accepts payment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InviteAccess {
    /// Ordinary invite or membership already held by this account.
    Free,
    /// A paid period is still active. Joining again costs nothing.
    Rejoin,
    /// Telegram omitted a required field or rejected the offer.
    Unavailable,
    /// A recurring price, bound to one account and one preview step.
    Subscription(SubscriptionOffer),
    /// The client consumed the form and awaits Telegram's answer.
    Submitting,
}

/// The information needed for one review of a recurring channel charge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SubscriptionOffer {
    /// Account to charge.
    pub account: i64,
    /// Identity of this step. Stale decisions have no effect.
    pub sequence: u64,
    /// Price for one billing period.
    pub amount: std::num::NonZeroU64,
    /// Interval from the checked invite.
    pub period: std::time::Duration,
    /// True only when the user requested a final confirmation.
    pub reviewing: bool,
}

/// Explicit actions on a recurring channel subscription.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SubscriptionDecision {
    /// Read the renewal terms before paying.
    Review,
    /// Return to the preview and invalidate the prior confirmation.
    Cancel,
    /// Pay once for this form and authorize the stated renewals.
    Subscribe,
}

impl SubscriptionOffer {
    /// One period at the checked price.
    #[must_use]
    pub fn price(self) -> String {
        crate::invoice::stars_label(self.amount.get())
    }
}
