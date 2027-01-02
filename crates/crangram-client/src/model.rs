//! Shared reactive view-model types and commands between `crangram-client` and `crangram-ui`.

mod verification;
use core::{fmt, ops::Deref};
use std::sync::Arc;

use crangram_mtproto::Environment;
use crangram_voip::protocol::{CallEndReason, CallId, CallMedia, CallState, EndpointKind};
pub use cranpose_services::CallMuteState;
use cranpose_services::{DecodedFrames, ProgressiveMedia};
pub use verification::{CodeDelivery, LoginEmailReset, ResendMethod, ResendOption};

use crate::{
    Discussion, DiscussionAction, DiscussionTarget, MediaStream, PostComments, ScheduledAction,
    ScheduledOutbox, ScheduledSend,
};

/// Reference-counted immutable byte buffer with a precomputed FNV-1a fingerprint.
///
/// Cloning is an O(1) atomic increment, equality checks short-circuit on shared
/// pointers, and image cache keys never re-hash media payloads on recomposition.
#[derive(Clone)]
pub struct SharedBytes {
    bytes: Arc<[u8]>,
    fingerprint: u64,
}

impl SharedBytes {
    /// Wraps immutable bytes and computes their content fingerprint once.
    #[must_use]
    pub fn new(bytes: impl Into<Arc<[u8]>>) -> Self {
        let bytes: Arc<[u8]> = bytes.into();
        let fingerprint = fnv1a_64(&bytes);
        Self { bytes, fingerprint }
    }

    /// Suggested file name for a photo without converting its original format.
    #[must_use]
    pub fn photo_file_name(&self, id: i64) -> String {
        let extension = if self.starts_with(b"\x89PNG\r\n\x1a\n") {
            "png"
        } else if self.starts_with(b"RIFF") && self.get(8..12) == Some(b"WEBP") {
            "webp"
        } else if self.starts_with(b"GIF8") {
            "gif"
        } else {
            "jpg"
        };
        format!("photo_{id}.{extension}")
    }

    /// Returns the underlying byte slice.
    #[must_use]
    pub fn as_slice(&self) -> &[u8] {
        &self.bytes
    }

    /// Returns a cloned [`Arc<[u8]>`] handle without copying bytes.
    #[must_use]
    pub fn to_arc(&self) -> Arc<[u8]> {
        Arc::clone(&self.bytes)
    }

    /// Returns the precomputed 64-bit FNV-1a content fingerprint.
    #[must_use]
    pub const fn fingerprint(&self) -> u64 {
        self.fingerprint
    }

    /// Number of bytes stored.
    #[must_use]
    pub fn len(&self) -> usize {
        self.bytes.len()
    }

    /// Whether the buffer is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }
}

impl Deref for SharedBytes {
    type Target = [u8];

    fn deref(&self) -> &Self::Target {
        &self.bytes
    }
}

impl AsRef<[u8]> for SharedBytes {
    fn as_ref(&self) -> &[u8] {
        &self.bytes
    }
}

impl From<Vec<u8>> for SharedBytes {
    fn from(bytes: Vec<u8>) -> Self {
        Self::new(bytes)
    }
}

impl From<Arc<[u8]>> for SharedBytes {
    fn from(bytes: Arc<[u8]>) -> Self {
        Self::new(bytes)
    }
}

impl From<&[u8]> for SharedBytes {
    fn from(bytes: &[u8]) -> Self {
        Self::new(bytes)
    }
}

impl PartialEq for SharedBytes {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.bytes, &other.bytes)
            || (self.fingerprint == other.fingerprint
                && self.bytes.len() == other.bytes.len()
                && *self.bytes == *other.bytes)
    }
}

impl Eq for SharedBytes {}

impl fmt::Debug for SharedBytes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "SharedBytes({} bytes, {:016x})",
            self.bytes.len(),
            self.fingerprint
        )
    }
}

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

// The compiler assigns each domain a distinct bit. The mask never crosses a process boundary.
enum SnapshotDomain {
    Auth,
    Connection,
    Profile,
    Dialogs,
    ActiveChat,
    Messages,
    Call,
    Recording,
    Banner,
    Export,
    Discussion,
    ChatInfo,
    AccountSettings,
    Expression,
    Scheduled,
    Downloads,
    Calendar,
    DeepLink,
    InstantView,
    TranscribeTranslate,
    Reactions,
    EphemeralMedia,
    EffectsDiceEmoji,
    ChatStats,
    CommunityDiscovery,
    AccountLifecycle,
    Stories,
    BotExtensions,
    EmojiSuggestions,
    DataUsage,
    ProxyDiagnostics,
    ComposerCard,
}

/// Bitmask identifying which domains of [`AppSnapshot`] changed on a client tick.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DirtySlices(u64);

impl DirtySlices {
    const fn only(domain: SnapshotDomain) -> Self {
        Self(1 << (domain as u8))
    }

    /// No slices changed.
    pub const NONE: Self = Self(0);
    /// Authentication, active DC/layer, or theme override changed.
    pub const AUTH: Self = Self::only(SnapshotDomain::Auth);
    /// Connection status changed.
    pub const CONNECTION: Self = Self::only(SnapshotDomain::Connection);
    /// Logged-in account profile or cache count changed.
    pub const PROFILE: Self = Self::only(SnapshotDomain::Profile);
    /// Dialog list, folders, contacts, or search results changed.
    pub const DIALOGS: Self = Self::only(SnapshotDomain::Dialogs);
    /// Currently open chat selection changed.
    pub const ACTIVE_CHAT: Self = Self::only(SnapshotDomain::ActiveChat);
    /// Active conversation timeline, history loading, or unread markers changed.
    pub const MESSAGES: Self = Self::only(SnapshotDomain::Messages);
    /// Active VoIP call state changed.
    pub const CALL: Self = Self::only(SnapshotDomain::Call);
    /// Voice-note recording state changed.
    pub const RECORDING: Self = Self::only(SnapshotDomain::Recording);
    /// Transient status banner changed.
    pub const BANNER: Self = Self::only(SnapshotDomain::Banner);
    /// Pending media export payload changed.
    pub const EXPORT: Self = Self::only(SnapshotDomain::Export);
    /// Open channel discussion or post comments thread changed.
    pub const DISCUSSION: Self = Self::only(SnapshotDomain::Discussion);
    /// Chat/user/channel info drawer changed.
    pub const CHAT_INFO: Self = Self::only(SnapshotDomain::ChatInfo);
    /// Account settings changed, including device sessions and blocked peers.
    pub const ACCOUNT_SETTINGS: Self = Self::only(SnapshotDomain::AccountSettings);
    /// Existing subscribers to device sessions receive account-setting changes.
    pub const SESSIONS: Self = Self::ACCOUNT_SETTINGS;
    /// Sticker sets and saved GIFs picker state changed.
    pub const EXPRESSION: Self = Self::only(SnapshotDomain::Expression);
    /// Scheduled message queue or delivery confirmation changed.
    pub const SCHEDULED: Self = Self::only(SnapshotDomain::Scheduled);
    /// A file loaded more of its parts, began or ended.
    pub const DOWNLOADS: Self = Self::only(SnapshotDomain::Downloads);
    /// History calendar markers changed.
    pub const CALENDAR: Self = Self::only(SnapshotDomain::Calendar);
    /// Deep-link or private-invitation preview modal state changed.
    pub const DEEP_LINK: Self = Self::only(SnapshotDomain::DeepLink);
    /// Instant View reader state changed.
    pub const INSTANT_VIEW: Self = Self::only(SnapshotDomain::InstantView);
    /// Voice/video transcription, message/caption translation, or translation preferences changed.
    pub const TRANSCRIBE_TRANSLATE: Self = Self::only(SnapshotDomain::TranscribeTranslate);
    /// Reaction catalog, chat reaction policy, or participant list changed.
    pub const REACTIONS: Self = Self::only(SnapshotDomain::Reactions);
    /// Active one-time / self-destructing media viewer state changed (`M21`).
    pub const EPHEMERAL_MEDIA: Self = Self::only(SnapshotDomain::EphemeralMedia);
    /// Custom emoji pack search, message effects, or animated effect/reaction bursts changed (`C08`).
    pub const EFFECTS_DICE_EMOJI: Self = Self::only(SnapshotDomain::EffectsDiceEmoji);
    /// Channel or supergroup statistics and post public forwards modal state changed (`G10`).
    pub const CHAT_STATS: Self = Self::only(SnapshotDomain::ChatStats);
    /// Similar channel recommendations, joined communities, and linked community state changed (`G11`).
    pub const COMMUNITY_DISCOVERY: Self = Self::only(SnapshotDomain::CommunityDiscovery);
    /// Phone number change or immediate account deletion state changed (`A10`).
    pub const ACCOUNT_LIFECYCLE: Self = Self::only(SnapshotDomain::AccountLifecycle);
    /// Telegram Stories tray, viewer, composer, archive, highlights, or viewers list changed (`B04`/`B05`).
    pub const STORIES: Self = Self::only(SnapshotDomain::Stories);
    /// Bot URL login confirmation, requested-peer picker, or Telegram Games state changed (`B03`).
    pub const BOT_EXTENSIONS: Self = Self::only(SnapshotDomain::BotExtensions);
    /// Extended emoji/sticker suggestions, keyword dictionaries, or categories changed (`B08`).
    pub const EMOJI_SUGGESTIONS: Self = Self::only(SnapshotDomain::EmojiSuggestions);
    /// Auto-download rules per network or local data usage totals changed (`M13`).
    pub const DATA_USAGE: Self = Self::only(SnapshotDomain::DataUsage);
    /// Proxy configuration, connection diagnostics, or stale access recovery changed (`X05`).
    pub const PROXY_DIAGNOSTICS: Self = Self::only(SnapshotDomain::ProxyDiagnostics);
    /// The selected link in the active composer changed.
    pub const COMPOSER_CARD: Self = Self::only(SnapshotDomain::ComposerCard);
    /// Every snapshot domain changed.
    pub const ALL: Self = Self(u64::MAX);

    /// Returns whether no bits are set.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Returns whether any bit in `other` is set in `self`.
    #[must_use]
    pub const fn intersects(self, other: Self) -> bool {
        (self.0 & other.0) != 0
    }

    /// Sets all bits in `other`.
    pub const fn insert(&mut self, other: Self) {
        self.0 |= other.0;
    }

    /// Returns the union of two masks.
    #[must_use]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}
/// Unified identifier for cloud users, groups, channels, and E2E secret chats.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ChatId {
    /// Direct cloud chat with a Telegram user.
    User(i64),
    /// Basic cloud group chat.
    Group(i64),
    /// Megagroup or broadcast channel.
    Channel(i64),
    /// End-to-end encrypted Telegram Secret Chat.
    Secret(i32),
}

impl ChatId {
    pub(crate) const CHANNEL_OFFSET: i64 = 1_000_000_000_000;

    /// Whether this chat uses client-client end-to-end encryption.
    pub const fn is_secret(self) -> bool {
        matches!(self, Self::Secret(_))
    }

    /// Whether this private conversation belongs to the current account.
    #[must_use]
    pub fn is_saved_messages(self, owner: Option<i64>) -> bool {
        matches!(self, Self::User(id) if owner == Some(id))
    }

    /// Whether this peer is a user other than the current account.
    #[must_use]
    pub fn is_other_user(self, owner: Option<i64>) -> bool {
        matches!(self, Self::User(_)) && !self.is_saved_messages(owner)
    }

    /// Stable numeric key for UI list keys and maps.
    pub const fn stable_key(self) -> i64 {
        match self {
            Self::User(id) => id,
            Self::Group(id) => -id,
            Self::Channel(id) => -(Self::CHANNEL_OFFSET + id),
            Self::Secret(id) => (1_i64 << 50) + id as i64,
        }
    }
}

/// Identity displayed in recent searches. A row carries no message or draft.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecentPeer {
    /// The conversation to open.
    pub id: ChatId,
    /// Current display name.
    pub title: String,
    /// Palette entry for the initials.
    pub avatar_color: u8,
    /// Profile photo when available.
    pub avatar_bytes: Option<SharedBytes>,
    /// The public name of a person, else the size of the group or the channel.
    pub detail: Option<String>,
    /// Whether this is the chat of the user with themselves.
    pub is_saved: bool,
}

impl From<&DialogSummary> for RecentPeer {
    fn from(dialog: &DialogSummary) -> Self {
        Self {
            id: dialog.id,
            title: dialog.title.clone(),
            avatar_color: dialog.avatar_color,
            avatar_bytes: dialog.avatar_bytes.clone(),
            detail: dialog.short_detail(),
            is_saved: dialog.is_saved_messages(),
        }
    }
}

/// Connection phase of the MTProto session pool.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConnectionStatus {
    /// No socket open yet.
    Disconnected,
    /// Opening TCP transport and running Obfuscated2 / auth key handshake.
    Connecting,
    /// Handshake complete; fetching initial dialogs and updates state.
    Syncing,
    /// Live connected session.
    Connected,
    /// Recoverable error; client will retry automatically.
    Error(String),
}

impl ConnectionStatus {
    /// Whether the primary link can take new requests during this phase.
    #[must_use]
    pub const fn can_submit_message(&self) -> bool {
        matches!(self, Self::Syncing | Self::Connected)
    }
}

/// Contact notification preference for new accounts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JoinNotification {
    /// Suppress the joined Telegram notification.
    Silent,
    /// Allow Telegram to notify contacts about this account.
    Notify,
}

/// The exact terms supplied by Telegram for this registration request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RegistrationTerms {
    /// Revision supplied by Telegram.
    pub id: String,
    /// Whether to open the prompt as soon as registration begins.
    pub popup: bool,
    /// The complete server-provided text.
    pub text: String,
    /// Text formatting and links in UTF-8 byte coordinates.
    pub entities: Vec<TextSpan>,
    /// Minimum age requiring an explicit confirmation, when present.
    pub min_age: Option<i32>,
}

/// Authentication state shown by the onboarding flow.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AuthStage {
    /// Waiting for user's `api_id` and `api_hash` from `my.telegram.org`.
    NeedsApiCredentials {
        /// Environment to connect to (production or Telegram test DCs).
        env: Environment,
    },
    /// Ready to enter phone number or switch to QR login.
    EnterPhone {
        /// Active environment.
        env: Environment,
    },
    /// Verification steps for this sign-in attempt.
    EnterCode {
        /// Phone number for this request.
        phone: String,
        /// Current delivery method or email configuration step.
        delivery: CodeDelivery,
        /// Optional next method and availability time.
        resend: Option<ResendOption>,
        /// Local revision to discard old input even when the method stays the same.
        revision: u64,
    },
    /// Telegram verified the phone but found no account.
    Register {
        /// Terms displayed before the user can request account creation.
        terms: Option<Arc<RegistrationTerms>>,
    },
    /// Two-step verification cloud password required (SRP-6a).
    EnterPassword {
        /// Optional password hint configured by the user.
        hint: String,
        /// Whether a recovery email is linked for forgotten-password recovery.
        has_recovery: bool,
    },
    /// Forgotten two-step password recovery via emailed code (`auth.recoverPassword`, `A03`).
    RecoverPassword {
        /// Optional password hint preserved if the user returns to password entry.
        hint: String,
        /// Masked email address pattern where Telegram sent the recovery code.
        email_pattern: String,
    },
    /// QR login token active; render `token_url` as a QR matrix.
    QrLogin {
        /// `tg://login?token=<base64url>` payload to encode in QR.
        token_url: String,
        /// Unix timestamp when the current QR token expires.
        expires_at: i32,
    },
    /// Signed in and syncing chats.
    Authorized,
}

/// Dialog list folder filter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderTab {
    /// Folder ID (`0` = All Chats, `1` = Archived, custom filter IDs otherwise).
    pub id: i32,
    /// Display title.
    pub title: String,
    /// Unread chat count badge inside this folder.
    pub unread_count: u32,
}

/// The chats of one folder, in the order of the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderPage {
    /// The folder that holds the chats.
    pub folder_id: i32,
    /// The chats, pinned ones first and then the newest.
    pub dialogs: Arc<[DialogSummary]>,
}

/// One row in the chat list pane.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DialogSummary {
    /// Chat identifier.
    pub id: ChatId,
    /// Display title (user name, group title, or channel name).
    pub title: String,
    /// Username without `@`, if available.
    pub username: Option<String>,
    /// Short preview of the latest message.
    pub preview: String,
    /// Small inline media thumbnail preview for the latest photo, video, GIF, or sticker.
    pub preview_thumb_bytes: Option<SharedBytes>,
    /// Formatted timestamp string (e.g. `14:32` or `Mon`).
    pub time_label: String,
    /// Unix timestamp of the last message for sorting.
    pub last_date: i32,
    /// Unread message count.
    pub unread_count: u32,
    /// Telegram's manual unread reminder, independent of the message count.
    pub unread_mark: bool,
    /// Unread mentions count reported by Telegram for this dialog.
    pub unread_mentions_count: u32,
    /// Unread reactions count reported by Telegram for this dialog.
    pub unread_reactions_count: u32,
    /// Whether this chat is pinned to the top.
    pub pinned: bool,
    /// Whether notifications are muted.
    pub muted: bool,
    /// Whether the peer is currently online.
    pub online: bool,
    /// Optional peer status or typing label (e.g. `"typing..."`).
    pub activity_label: Option<String>,
    /// Whether this is an E2E secret chat.
    pub is_secret: bool,
    /// Secret chat peer approval / active status label.
    pub secret_status: Option<String>,
    /// Whether this secret chat is an incoming request awaiting user Accept/Decline.
    pub pending_secret_request: bool,
    /// Unsent draft text saved for this chat, if any.
    pub draft: Option<String>,
    /// Local avatar color index (`0..=7`).
    pub avatar_color: u8,
    /// Cached avatar image bytes (optional, shared without copies).
    pub avatar_bytes: Option<SharedBytes>,
    /// Folder IDs this chat belongs to.
    pub folder_id: i32,
    /// Whether the peer can receive a 1:1 VoIP call.
    pub supports_calls: bool,
    /// Access hash needed for RPC calls (0 for secret chats handled internally).
    pub access_hash: i64,
    /// Whether this dialog is a broadcast channel (as opposed to a group or user chat).
    pub is_channel: bool,
    /// Whether the logged-in user can post messages into this dialog.
    pub can_post: bool,
    /// Whether Telegram marked this channel/bot/user as verified.
    pub verified: bool,
    /// Human-readable peer status subtitle (e.g. `"12.4K subscribers"`, `"last seen recently"`).
    pub status_subtitle: String,
}

impl DialogSummary {
    /// The title and the subtitle of the chat of the user with themselves.
    pub const SAVED: &str = "Saved Messages";

    /// Whether this is the chat of the user with themselves.
    #[must_use]
    pub fn is_saved_messages(&self) -> bool {
        matches!(self.id, ChatId::User(_)) && self.status_subtitle == Self::SAVED
    }

    fn short_detail(&self) -> Option<String> {
        if self.is_saved_messages() {
            return None;
        }
        match (&self.id, &self.username) {
            (ChatId::User(_), Some(name)) => Some(format!("@{name}")),
            _ => (!self.status_subtitle.is_empty()).then(|| self.status_subtitle.clone()),
        }
    }

    /// Whether this chat belongs in a folder that excludes read chats.
    pub const fn is_unread(&self) -> bool {
        self.unread_mark || self.unread_count > 0
    }

    /// Matches a lowercased search term against the title, last message or username.
    pub fn matches_search(&self, term: &str) -> bool {
        let username = term.trim_start_matches('@');
        self.title.to_lowercase().contains(term)
            || self.preview.to_lowercase().contains(term)
            || (!username.is_empty()
                && self
                    .username
                    .as_deref()
                    .is_some_and(|name| name.to_lowercase().contains(username)))
    }

    /// Whether this dialog can receive a cloud forward.
    #[must_use]
    pub const fn accepts_forwards(&self) -> bool {
        self.can_post && !self.id.is_secret() && !self.is_secret
    }
}

/// Formatting kind for a UTF-16/UTF-8 text entity span.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TextStyleKind {
    /// Bold text.
    Bold,
    /// Italic text.
    Italic,
    /// Underline text.
    Underline,
    /// Strikethrough text.
    Strike,
    /// Inline monospace code.
    Code,
    /// Fenced preformatted code block.
    Pre {
        /// Optional language tag.
        language: String,
    },
    /// Spoiler hidden span.
    Spoiler,
    /// Hyperlink URL.
    Link(String),
    /// `@username` mention.
    Mention,
    /// Peer-backed mention referencing a user by Telegram ID (`messageEntityMentionName`).
    MentionName(i64),
    /// `#hashtag`.
    Hashtag,
    /// A Telegram cashtag such as `$ACME`.
    Cashtag,
    /// Block quote.
    Blockquote,
    /// An expandable block quotation folded by default.
    ExpandableBlockquote,
    /// Telegram formatted date entity (`messageEntityFormattedDate` / `RichText::TextDate`).
    FormattedDate {
        /// Unix timestamp in seconds.
        date: i32,
        /// Display format flags.
        format: FormattedDateFormat,
    },
    /// Telegram inline custom emoji entity (`messageEntityCustomEmoji`).
    CustomEmoji {
        /// Telegram custom emoji sticker document ID.
        document_id: i64,
    },
}

/// Display format flags for [`TextStyleKind::FormattedDate`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FormattedDateFormat {
    /// Render as relative duration (e.g. `"in 2h"`, `"3d ago"`).
    pub relative: bool,
    /// Include short time (`HH:MM`).
    pub short_time: bool,
    /// Include long time (`HH:MM:SS`).
    pub long_time: bool,
    /// Include short date (`YYYY-MM-DD`).
    pub short_date: bool,
    /// Include long date (`Oct 10, 2026`).
    pub long_date: bool,
    /// Include day of week (`Mon`).
    pub day_of_week: bool,
}

impl FormattedDateFormat {
    /// Encodes the six format flags into a compact bitmask for persistence.
    #[must_use]
    pub const fn to_mask(self) -> u8 {
        (self.relative as u8)
            | ((self.short_time as u8) << 1)
            | ((self.long_time as u8) << 2)
            | ((self.short_date as u8) << 3)
            | ((self.long_date as u8) << 4)
            | ((self.day_of_week as u8) << 5)
    }

    /// Decodes a compact bitmask produced by [`to_mask`](Self::to_mask).
    #[must_use]
    pub const fn from_mask(mask: u8) -> Self {
        Self {
            relative: (mask & 1) != 0,
            short_time: (mask & (1 << 1)) != 0,
            long_time: (mask & (1 << 2)) != 0,
            short_date: (mask & (1 << 3)) != 0,
            long_date: (mask & (1 << 4)) != 0,
            day_of_week: (mask & (1 << 5)) != 0,
        }
    }
}

/// Styled range within a message body (byte offsets in UTF-8 `text`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextSpan {
    /// Inclusive UTF-8 start byte offset.
    pub start: usize,
    /// Exclusive UTF-8 end byte offset.
    pub end: usize,
    /// Visual style.
    pub kind: TextStyleKind,
}

/// The Telegram constructor for a displayed reaction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReactionSource {
    /// A free Unicode reaction.
    Emoji,
    /// A custom emoji document.
    CustomEmoji(i64),
    /// A channel contribution in Stars, separate from the free star emoji.
    PaidStars {
        /// The current account's contribution when Telegram supplies it.
        mine: Option<std::num::NonZeroU32>,
    },
}

impl ReactionSource {
    pub(crate) fn emoji(document_id: Option<i64>) -> Self {
        document_id.map_or(Self::Emoji, Self::CustomEmoji)
    }
}

/// Reaction pill shown below a message bubble.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MessageReaction {
    /// Visible emoji glyph (or resolved alt emoji for custom emoji reactions).
    pub emoji: String,
    /// Reaction identity independent of the displayed glyph.
    pub source: ReactionSource,
    /// Total reaction count.
    pub count: u32,
    /// Whether the current user reacted with this reaction.
    pub chosen: bool,
}

impl MessageReaction {
    /// Returns the document ID for a custom emoji reaction.
    #[must_use]
    pub fn custom_emoji_id(&self) -> Option<i64> {
        match self.source {
            ReactionSource::CustomEmoji(id) => Some(id),
            _ => None,
        }
    }

    /// Returns the identity for the ordinary emoji toggle and participant filter.
    /// Star contributions have their own Telegram API.
    #[must_use]
    pub fn reaction_kind(&self) -> Option<crate::ReactionKind> {
        match self.source {
            ReactionSource::Emoji => Some(crate::ReactionKind::Emoji(self.emoji.clone())),
            ReactionSource::CustomEmoji(id) => Some(crate::ReactionKind::CustomEmoji(id)),
            ReactionSource::PaidStars { .. } => None,
        }
    }

    pub(crate) fn matches_emoji(&self, reaction: &crate::ReactionKind) -> bool {
        match (self.source, reaction) {
            (ReactionSource::Emoji, crate::ReactionKind::Emoji(emoji)) => self.emoji == *emoji,
            (ReactionSource::CustomEmoji(id), crate::ReactionKind::CustomEmoji(other)) => {
                id == *other
            }
            _ => false,
        }
    }

    /// Whether this contribution belongs to the paid Stars total.
    #[must_use]
    pub fn is_paid(&self) -> bool {
        matches!(self.source, ReactionSource::PaidStars { .. })
    }
}

/// Media attached to a poll question, answer option, or quiz explanation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PollEmbeddedMedia {
    /// Human-readable media label (`"Photo"`, `"Video"`, `"Sticker"`, `"File"`, `"Location"`).
    pub kind_label: String,
    /// Original filename for document/video/audio media.
    pub file_name: Option<String>,
    /// MIME type when known.
    pub mime_type: Option<String>,
    /// Embedded thumbnail or cached preview image bytes, if available.
    pub preview_bytes: Option<SharedBytes>,
    /// Intrinsic width in pixels when known.
    pub width: u32,
    /// Intrinsic height in pixels when known.
    pub height: u32,
}

/// One selectable option inside a Telegram poll message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PollOptionView {
    /// Display option label.
    pub text: String,
    /// Rich formatting spans decoded from `PollAnswer.text.entities`.
    pub entities: Vec<TextSpan>,
    /// Opaque option bytes passed to `messages.sendVote`.
    pub option: Vec<u8>,
    /// Number of votes cast for this option, if results are visible.
    pub voters: Option<i32>,
    /// Whether the logged-in user voted for this option.
    pub chosen: bool,
    /// Whether this option is the correct answer in a quiz poll.
    pub correct: bool,
    /// Optional media attached directly to this answer option (`pollAnswer.media`).
    pub media: Option<PollEmbeddedMedia>,
}

/// Author's choice of presentation for a new attachment.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AttachmentKind {
    /// Let the media type choose a photo, video, audio or document bubble.
    #[default]
    Media,
    /// Keep the original bytes and filename as a document.
    File,
}

impl AttachmentKind {
    pub(crate) fn sends_photo(self, mime: &str) -> bool {
        self == Self::Media && matches!(mime, "image/jpeg" | "image/png" | "image/webp")
    }
}

/// The specific message and optional selection addressed by a draft or uploaded file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AttachmentReply {
    /// Message identifier in the destination thread.
    pub message_id: i64,
    /// Selected text with its Telegram UTF-16 offset.
    pub quote: Option<crate::MessageQuote>,
}

/// Choices that must survive a platform picker and an asynchronous read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AttachmentOptions {
    /// How Telegram should present the attachment.
    pub kind: AttachmentKind,
    /// Optional original message or excerpt.
    pub reply: Option<AttachmentReply>,
    /// Delivery choice captured before the picker opens.
    pub delivery: SendDeliveryMode,
}

/// Availability of an image, independent of any companion motion track.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PhotoStill {
    /// The full Telegram photo is available by explicit request.
    Deferred {
        /// Telegram photo ID for rejecting taps after a media replacement.
        photo_id: i64,
        /// Advertised size of the largest rendition in bytes.
        size: Option<u64>,
    },
    /// No full image is available. A stripped preview can still be displayed.
    Preview,
    /// The client requested the full image.
    Downloading,
    /// The bytes are from the uploaded photo or completed full-size download.
    Original,
}

/// Availability of the still in a Live Photo.
pub type LivePhotoStill = PhotoStill;

/// Account status for a giveaway in the open chat.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GiveawayStatus {
    /// The giveaway has not been checked.
    Idle,
    /// Telegram is checking this account.
    Checking,
    /// A Premium winner can request a separate gift review. The message stores no code.
    PremiumWon,
    /// A private result for this account.
    Answer(String),
    /// The check failed. The user can retry it.
    Unavailable,
}

/// Media attachment displayed inside a message bubble.
#[derive(Clone, Debug, PartialEq)]
pub enum MessageAttachment {
    /// Photo preview.
    Photo {
        /// Optional downloaded raw image bytes (JPEG/PNG/WebP).
        bytes: Option<SharedBytes>,
        /// Image width in pixels if known.
        width: i32,
        /// Image height in pixels if known.
        height: i32,
        /// Optional caption.
        caption: String,
        /// A preview may already be visible while the original is remote.
        still: PhotoStill,
        /// Whether Telegram marked this photo with a tap-to-reveal spoiler veil.
        spoiler: bool,
    },
    /// Live or Motion Photo carrying a still image and companion video clip (`L565`).
    LivePhoto {
        /// The largest available image. This can be an inline preview.
        bytes: Option<SharedBytes>,
        /// Source and availability of the still.
        still: LivePhotoStill,
        /// Image width in pixels if known.
        width: i32,
        /// Image height in pixels if known.
        height: i32,
        /// Optional companion motion video bytes (`video/mp4`).
        video_bytes: Option<SharedBytes>,
        /// Companion motion clip MIME type (for example `video/mp4`).
        video_mime_type: String,
        /// Motion clip duration in seconds.
        duration_secs: i32,
        /// Playback presentation mode (`Still`, `Motion`, or `Loop`).
        mode: crate::LivePhotoMode,
        /// Optional caption.
        caption: String,
        /// Whether the companion clip is currently downloading.
        downloading: bool,
        /// Whether Telegram marked this photo with a tap-to-reveal spoiler veil.
        spoiler: bool,
    },
    /// Video clip, round video note, or looping GIF animation preview.
    Video {
        /// Original filename or synthesized label.
        file_name: String,
        /// MIME type string.
        mime_type: String,
        /// Duration in seconds.
        duration_secs: i32,
        /// Video width in pixels if known.
        width: i32,
        /// Video height in pixels if known.
        height: i32,
        /// Whether this video is an animated GIF/looping clip.
        is_gif: bool,
        /// Whether this video is a circular Telegram video note (`round_message`).
        is_round: bool,
        /// Size in bytes.
        size_bytes: i64,
        /// Inline preview thumbnail bytes (stripped JPEG or downloaded thumb).
        thumb_bytes: Option<SharedBytes>,
        /// Whether the full video file is cached locally.
        downloaded: bool,
        /// Whether the full video file is currently downloading.
        downloading: bool,
        /// Whether Telegram marked this video/GIF with a tap-to-reveal spoiler veil.
        spoiler: bool,
    },
    /// Music or audio file attachment (distinct from voice notes).
    Audio {
        /// Track title or filename.
        title: String,
        /// Optional artist/performer name.
        performer: Option<String>,
        /// MIME type string.
        mime_type: String,
        /// Duration in seconds.
        duration_secs: i32,
        /// Size in bytes.
        size_bytes: i64,
        /// Whether the full audio file is cached locally.
        downloaded: bool,
        /// Whether the full audio file is currently downloading.
        downloading: bool,
    },
    /// Voice note (`.ogg` Opus with Telegram 5-bit waveform).
    VoiceNote {
        /// Duration in seconds.
        duration_secs: i32,
        /// Normalized waveform bars (`0.0..=1.0`).
        waveform: Vec<f32>,
        /// Whether this voice note is currently playing.
        playing: bool,
        /// Playback progress (`0.0..=1.0`).
        progress: f32,
        /// Cached raw `.ogg` bytes when downloaded.
        ogg_bytes: Option<SharedBytes>,
    },
    /// Generic document or file attachment.
    Document {
        /// Original filename.
        file_name: String,
        /// MIME type.
        mime_type: String,
        /// Size in bytes.
        size_bytes: i64,
        /// Optional downloaded bytes saved/cached.
        downloaded: bool,
        /// Whether the document is currently downloading.
        downloading: bool,
    },
    /// Sticker preview.
    Sticker {
        /// Fallback emoji glyph.
        alt: String,
        /// Whether the sticker is animated (TGS/WebM).
        animated: bool,
        /// Optional decoded static WebP/PNG sticker bytes when downloaded.
        bytes: Option<SharedBytes>,
    },
    /// Rich web page link preview card attached to a message.
    WebPage {
        /// Page identity for asynchronous preview updates.
        page_id: i64,
        /// Card position and illustration size.
        layout: crate::PreviewLayout,
        /// Canonical target URL.
        url: String,
        /// Site name (e.g. `"GitHub"`, `"Telegram"`).
        site_name: Option<String>,
        /// Preview headline.
        title: Option<String>,
        /// Preview excerpt.
        description: Option<String>,
        /// Optional preview thumbnail bytes.
        photo_bytes: Option<SharedBytes>,
        /// Playback target for timestamps in the message and direct replies.
        video: crate::PreviewVideo,
        /// Whether Telegram attached an Instant View `cached_page` to this preview.
        has_instant_view: bool,
    },
    /// Interactive Telegram poll or quiz.
    Poll {
        /// Telegram poll identifier.
        poll_id: i64,
        /// Poll question prompt.
        question: String,
        /// Rich formatting spans decoded from `Poll.question.entities`.
        question_entities: Vec<TextSpan>,
        /// Available voting choices and tallies.
        options: Vec<PollOptionView>,
        /// Total voters across all options.
        total_voters: i32,
        /// Whether voting is closed.
        closed: bool,
        /// Whether individual voters are publicly visible (`messages.getPollVotes`).
        public_voters: bool,
        /// Whether this poll is a quiz with one or more correct answers.
        quiz: bool,
        /// Whether multiple options may be chosen.
        multiple_choice: bool,
        /// Whether voters are prevented from retracting or changing their vote.
        revoting_disabled: bool,
        /// Whether vote counts and percentages remain hidden until the poll closes.
        hide_results_until_close: bool,
        /// Whether participants may add new answer choices after publication (`messages.addPollAnswer`).
        open_answers: bool,
        /// Whether the logged-in account created this poll.
        creator: bool,
        /// Server poll state hash passed to `messages.getPollResults`.
        poll_hash: i64,
        /// Optional quiz explanation revealed after answering.
        solution: Option<String>,
        /// Rich formatting spans decoded from `PollResults.solution_entities`.
        solution_entities: Vec<TextSpan>,
        /// Optional media attached to the poll question (`messageMediaPoll.attached_media`).
        attached_media: Option<Box<PollEmbeddedMedia>>,
        /// Optional media attached to the quiz explanation (`pollResults.solution_media`).
        solution_media: Option<Box<PollEmbeddedMedia>>,
    },
    /// Collaborative checklist (`messageMediaToDo`, `B06`).
    Checklist {
        /// Checklist title.
        title: String,
        /// Ordered checklist tasks with completion and assignee/completer attribution.
        items: Vec<crate::ChecklistItemView>,
        /// Whether other participants may append new tasks.
        others_can_append: bool,
        /// Whether other participants may toggle task completion.
        others_can_complete: bool,
    },
    /// Shared contact card.
    Contact {
        /// Contact full display name.
        name: String,
        /// Contact phone number.
        phone: String,
    },
    /// Geographic location pin.
    GeoPoint {
        /// Latitude degrees.
        lat: f64,
        /// Longitude degrees.
        lon: f64,
    },
    /// Named venue pin with street address and coordinates.
    Venue {
        /// Venue display name.
        title: String,
        /// Venue street address.
        address: String,
        /// Latitude degrees.
        lat: f64,
        /// Longitude degrees.
        lon: f64,
    },
    /// Live-updating geographic location share.
    GeoLive {
        /// Latitude degrees.
        lat: f64,
        /// Longitude degrees.
        lon: f64,
        /// Live sharing period in seconds.
        period_secs: i32,
        /// Active arrival / proximity alert radius in meters, if set.
        proximity_radius: Option<i32>,
    },
    /// Telegram requires a policy check before showing this message.
    Restricted,
    /// Message media from a newer Telegram schema requiring a client update (`L323`).
    Unsupported,
    /// Suggested profile photo sent by a contact (`messageActionSuggestProfilePhoto`, `L703`).
    SuggestedProfilePhoto {
        /// Telegram photo ID passed to `photos.updateProfilePhoto`.
        photo_id: i64,
        /// Telegram photo access hash.
        access_hash: i64,
        /// Telegram file reference bytes.
        file_reference: Vec<u8>,
        /// Whether the signed-in user already accepted this suggested photo.
        accepted: bool,
    },
    /// Private chat sharing-restriction request (`messageActionNoForwardsRequest`, `L166`).
    NoForwardsRequest {
        /// Previous sharing restriction state.
        prev_enabled: bool,
        /// Requested new sharing restriction state (`true` = disable sharing/forwarding).
        new_enabled: bool,
        /// Whether the request expired before acceptance.
        expired: bool,
    },
    /// Protected album containing originals for every item.
    PaidAlbum(crate::PaidAlbum),
    /// Paid post with server-supplied previews only. No original media is available.
    PaidPreview {
        /// Original integer amount from Telegram for server price verification.
        stars: i64,
        /// Total price for the post.
        price: String,
        /// Public previews in Telegram order.
        items: Vec<crate::PaidPreviewItem>,
    },
    /// Product image or locked content supplied by an invoice.
    IllustratedInvoice {
        /// Indicates invoice or receipt and test mode.
        badge: String,
        /// Product name.
        title: String,
        /// Price, shipping notice and description.
        subtitle: String,
        /// Optional seller image, independent of any paid content.
        photo: Option<crate::InvoicePhoto>,
        /// Legacy protected item, distinct from the public seller image.
        delivery: Option<crate::InvoiceDelivery>,
    },
    /// Structured summary card for specialized Telegram media (ToDo, Story, Giveaway, Game, Invoice, PaidMedia).
    InfoCard {
        /// Short category badge label (e.g. `"TODO"`, `"STORY"`, `"GIVEAWAY"`).
        badge: String,
        /// Primary card headline.
        title: String,
        /// Optional supporting detail text.
        subtitle: String,
    },
    /// View-once photo, one-time voice/video message, or self-destructing cloud media (`M21`).
    EphemeralMedia(crate::EphemeralMediaSummary),
    /// Telegram giveaway or giveaway winners message.
    Giveaway {
        /// Published prize or result.
        title: String,
        /// Public conditions.
        subtitle: String,
        /// Temporary account result. Never include this in a public preview.
        status: GiveawayStatus,
    },
    /// Interactive Telegram dice (`messageMediaDice`, `C08`).
    Dice {
        /// Dice game emoticon (`🎲`, `🎯`, `🏀`, `⚽`, `🎳`, `🎰`).
        emoticon: String,
        /// Server-rolled result (`0` while pending/rolling).
        value: i32,
    },
}

impl MessageAttachment {
    pub(crate) fn local_video(file_name: String, mime_type: String, size_bytes: i64) -> Self {
        let is_gif = mime_type == "image/gif";
        Self::Video {
            file_name,
            mime_type,
            duration_secs: 0,
            width: 0,
            height: 0,
            is_gif,
            is_round: false,
            size_bytes,
            thumb_bytes: None,
            downloaded: true,
            downloading: false,
            spoiler: false,
        }
    }

    // These ordinary uploads can be recreated from filename, type and original cached bytes.
    pub(crate) fn local_upload(&self) -> Option<(&str, &str, i64)> {
        match self {
            Self::VoiceNote {
                ogg_bytes: Some(bytes),
                ..
            } => Some((
                crate::media::VoiceEnvelope::NAME,
                crate::storage::OGG_MIME,
                i64::try_from(bytes.as_slice().len()).ok()?,
            )),
            Self::Document {
                file_name,
                mime_type,
                size_bytes,
                ..
            }
            | Self::Video {
                file_name,
                mime_type,
                size_bytes,
                spoiler: false,
                ..
            } => Some((file_name, mime_type, *size_bytes)),
            _ => None,
        }
    }

    pub(crate) fn local_upload_downloaded_mut(&mut self) -> Option<&mut bool> {
        match self {
            Self::Document { downloaded, .. }
            | Self::Video {
                is_round: false,
                spoiler: false,
                downloaded,
                ..
            } => Some(downloaded),
            _ => None,
        }
    }

    /// Returns a complete still for gallery export. The caller must also check message access.
    #[must_use]
    pub fn original_photo(&self) -> Option<&SharedBytes> {
        match self {
            Self::Photo {
                bytes,
                still: PhotoStill::Original,
                ..
            }
            | Self::LivePhoto {
                bytes,
                still: LivePhotoStill::Original,
                ..
            } => bytes.as_ref().filter(|image| !image.is_empty()),
            _ => None,
        }
    }

    /// Returns whether Telegram allows replacing this attachment in place via
    /// `messages.editMessage` (`media`). Photos, standard videos/GIFs, documents,
    /// and audio files are replaceable; voice notes, round video notes, stickers,
    /// polls, contacts, locations, checklists, dice, and webpages are not.
    #[must_use]
    pub const fn is_replaceable(&self) -> bool {
        matches!(
            self,
            Self::Photo { .. }
                | Self::LivePhoto { .. }
                | Self::Video {
                    is_round: false,
                    ..
                }
                | Self::Document { .. }
                | Self::Audio { .. }
        )
    }

    /// Returns whether this attachment currently carries a media spoiler veil.
    #[must_use]
    pub const fn has_spoiler(&self) -> bool {
        matches!(
            self,
            Self::Photo { spoiler: true, .. } | Self::Video { spoiler: true, .. }
        )
    }

    /// Default upload kind when replacing this attachment from the UI.
    #[must_use]
    pub const fn replacement_kind(&self) -> AttachmentKind {
        match self {
            Self::Photo { .. } | Self::Video { .. } => AttachmentKind::Media,
            _ => AttachmentKind::File,
        }
    }
}

/// Parameters for replacing the attachment on an existing outgoing cloud media message
/// (`messages.editMessage` with `media`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReplaceMessageMediaDraft {
    /// Target cloud chat.
    pub chat: ChatId,
    /// Server message ID to edit.
    pub message_id: i64,
    /// Optional updated caption (`None` preserves the existing caption on Telegram).
    pub caption: Option<String>,
    /// Whether to send an image as a compressed photo (`Media`) or keep it as a file (`File`).
    pub kind: AttachmentKind,
    /// Replacement filename.
    pub file_name: String,
    /// Replacement MIME type.
    pub mime_type: String,
    /// Raw replacement file bytes.
    pub bytes: Vec<u8>,
}

/// Delivery status indicator for outgoing messages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeliveryState {
    /// Queued locally while offline or sending.
    Pending,
    /// Accepted by Telegram server or peer secret chat.
    Sent,
    /// Read by the peer.
    Read,
    /// An incomplete document upload awaits an explicit resume or dismissal.
    UploadPaused,
    /// The cloud message lost its receipt. The original request can be retried.
    Unconfirmed,
    /// Failed to send.
    Failed,
}

impl DeliveryState {
    /// Whether the local outbox offers a retry or dismissal for this state.
    #[must_use]
    pub const fn can_recover(self) -> bool {
        matches!(self, Self::UploadPaused | Self::Unconfirmed)
    }
}

/// An ordinary cloud edit that needs review after a missing receipt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InterruptedEdit {
    /// Original message number in the active chat.
    pub message_id: i64,
    /// The author's entry with its original Markdown.
    pub text: Arc<str>,
    /// The pending link card choice.
    pub preview: crate::LinkPreview,
    /// The current message differs from the one the author edited.
    pub original_changed: bool,
}

/// An author decision after a cloud message lost its receipt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MessageRecovery {
    /// Resend the same request with its original Telegram random ID.
    Retry,
    /// Discard the local copy. This cannot revoke a message on Telegram.
    Dismiss,
}

/// One message rendered inside a conversation timeline.
#[derive(Clone, Debug, PartialEq)]
pub struct ChatMessage {
    /// Whether the source message or chat restricts forwarding.
    pub protected: bool,
    /// Comment section for a broadcast post.
    pub comments: Option<PostComments>,
    /// Server message ID (or `random_id` for secret chat / pending local messages).
    pub id: i64,
    /// Optional peer ID of the message sender (for tapping sender name/avatar to view profile).
    pub sender_id: Option<ChatId>,
    /// Sender display name.
    pub sender_name: String,
    /// Whether sent by the logged-in user.
    pub outgoing: bool,
    /// Message text body.
    pub text: String,
    /// Rich text entities covering `text`.
    pub entities: Vec<TextSpan>,
    /// Unix timestamp in seconds.
    pub date: i32,
    /// Formatted time string (e.g. `14:32`).
    pub time_label: String,
    /// Whether the message has been edited.
    pub edited: bool,
    /// Whether this message is pinned in the chat.
    pub pinned: bool,
    /// Optional sender name if forwarded.
    pub forwarded_from: Option<String>,
    /// Optional peer ID of the original author/channel if forwarded.
    pub forwarded_from_chat: Option<ChatId>,
    /// Parent message in this chat. Cross-chat replies carry a separate source.
    pub reply_to_id: Option<i64>,
    /// Excerpt and optional external attribution.
    pub reply_preview: Option<crate::ReplyExcerpt>,
    /// Delivery state for outgoing messages.
    pub delivery: DeliveryState,
    /// Reactions attached to this message.
    pub reactions: Vec<MessageReaction>,
    /// Optional media attachment.
    pub attachment: Option<MessageAttachment>,
    /// Secret-chat self-destruct timer in seconds (`0` = disabled).
    pub ttl_seconds: i32,
    /// Remaining self-destruct seconds (`Some(0)` means expired and pending purge).
    pub ttl_remaining_secs: Option<u32>,
    /// Whether this is a centered service notice (e.g. `"TTL set to 30s"`).
    pub is_service: bool,
    /// Optional broadcast channel view counter.
    pub views: Option<i32>,
    /// Optional broadcast channel post author signature.
    pub post_author: Option<String>,
    /// Optional Telegram media album group ID (`grouped_id`).
    pub grouped_id: Option<i64>,
    /// Fact-check note attached to this message, if any.
    pub fact_check: Option<crate::MessageFactCheck>,
}

/// Availability of a document that has no confirmed cloud message ID yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LocalDocument {
    /// The client can check the local file before retry or export.
    Available,
    /// The file was removed or no longer matches the original upload.
    Missing,
}

impl ChatMessage {
    /// The local source of an outgoing document until Telegram confirms its ID.
    #[must_use]
    pub fn local_document(&self) -> Option<LocalDocument> {
        if !self.outgoing
            || !matches!(
                self.delivery,
                DeliveryState::Pending | DeliveryState::UploadPaused | DeliveryState::Unconfirmed
            )
        {
            return None;
        }
        match self.attachment {
            Some(MessageAttachment::Document { downloaded, .. }) => Some(downloaded),
            Some(MessageAttachment::Video {
                downloaded,
                is_round: false,
                spoiler: false,
                ..
            }) if self.delivery != DeliveryState::Pending => Some(downloaded),
            _ => None,
        }
        .map(|available| {
            if available {
                LocalDocument::Available
            } else {
                LocalDocument::Missing
            }
        })
    }

    /// Whether this message allows saving a copy of its attachment.
    #[must_use]
    pub fn can_save_attachment(&self) -> bool {
        !self.protected
            && self.local_document() != Some(LocalDocument::Missing)
            && self.ttl_seconds == 0
            && self.ttl_remaining_secs.is_none()
            && !matches!(
                self.attachment,
                None | Some(MessageAttachment::EphemeralMedia(_))
            )
    }

    /// Clipboard text for a copyable message. Labels retain their destinations.
    #[must_use]
    pub fn clipboard_text(&self) -> Option<String> {
        (!self.protected && !self.text.is_empty())
            .then(|| crate::message_quote::expand_links(&self.text, &self.entities))
    }

    /// Returns the quote source ID for a shareable, non-expiring cloud message.
    #[must_use]
    pub fn external_quote_id(&self, source: ChatId) -> Option<i32> {
        self.forward_id(source).filter(|_| self.ttl_seconds == 0)
    }

    /// Returns a server ID only for cloud messages eligible for forwarding.
    #[must_use]
    pub fn forward_id(&self, source: ChatId) -> Option<i32> {
        if source.is_secret()
            || self.protected
            || self.is_service
            || !matches!(self.delivery, DeliveryState::Sent | DeliveryState::Read)
        {
            return None;
        }
        i32::try_from(self.id).ok().filter(|id| *id > 0)
    }

    /// Returns whether this message's attachment can be replaced in place via
    /// `messages.editMessage` (`media`).
    #[must_use]
    pub fn can_replace_media(&self, chat: ChatId) -> bool {
        self.outgoing
            && !chat.is_secret()
            && self.id > 0
            && i32::try_from(self.id).is_ok()
            && !self.is_service
            && self.ttl_seconds == 0
            && matches!(self.delivery, DeliveryState::Sent | DeliveryState::Read)
            && self
                .attachment
                .as_ref()
                .is_some_and(MessageAttachment::is_replaceable)
    }
}

/// Metadata shown in the Secret Chat verification & controls sheet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SecretChatInfo {
    /// Secret chat ID.
    pub chat_id: i32,
    /// Peer display name.
    pub peer_name: String,
    /// Current state label (`"Active"`, `"Waiting for peer"`, `"Discarded"`).
    pub state_label: String,
    /// Active protocol layer.
    pub layer: i32,
    /// Peer's advertised layer.
    pub peer_layer: i32,
    /// Current self-destruct timer in seconds (`0` = off).
    pub ttl_seconds: i32,
    /// Messages encrypted since the last PFS key rotation.
    pub messages_since_rekey: u32,
    /// Formatted hex fingerprint of the shared DH key.
    pub hex_fingerprint: String,
    /// 12×12 identicon shade grid (`0..=3`).
    pub identicon: Option<[[u8; 12]; 12]>,
    /// Whether this secret chat has an active verified key.
    pub is_active: bool,
}

/// Handle to decoded remote GPU video frames for an active VoIP video call.
#[derive(Clone, PartialEq)]
pub struct RemoteVideoStream {
    frames: DecodedFrames,
}

impl RemoteVideoStream {
    /// Wraps a Cranpose [`DecodedFrames`] queue for UI presentation.
    #[must_use]
    pub const fn new(frames: DecodedFrames) -> Self {
        Self { frames }
    }

    /// Returns the underlying [`DecodedFrames`] queue for `cranpose::PlayerSurface`.
    #[must_use]
    pub fn into_frames(self) -> DecodedFrames {
        self.frames
    }

    pub(crate) fn uses_frames(&self, frames: &DecodedFrames) -> bool {
        &self.frames == frames
    }

    /// Clones the underlying [`DecodedFrames`] queue handle.
    #[must_use]
    pub fn frames(&self) -> DecodedFrames {
        self.frames.clone()
    }
}

impl fmt::Debug for RemoteVideoStream {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("RemoteVideoStream(..)")
    }
}

/// Live VoIP call snapshot rendered by the Call overlay / full-screen view.
#[derive(Clone, Debug, PartialEq)]
pub struct VoipCallView {
    /// Stable system call identity, including the time before a server ID exists.
    pub visit: u64,
    /// Whether the system has placed this call on hold.
    pub held: bool,
    /// Telegram assigns this ID before ringing or when it acknowledges an outgoing call.
    pub call_id: Option<CallId>,
    /// Peer display name.
    pub peer_name: String,
    /// Peer user ID.
    pub peer_user_id: i64,
    /// Current call state.
    pub state: CallState,
    /// Audio-only or video call.
    pub media: CallMedia,
    /// Elapsed active duration in seconds.
    pub duration_secs: u32,
    /// Smoothed round-trip time in milliseconds.
    pub rtt_ms: f32,
    /// Packet loss ratio (`0.0..=1.0`).
    pub loss_rate: f32,
    /// Jitter estimate in milliseconds.
    pub jitter_ms: f32,
    /// Current adaptive Opus bitrate in bits per second.
    pub bitrate_bps: i32,
    /// Local mic RMS level (`0.0..=1.0`).
    pub mic_level: f32,
    /// Whether local mic is muted.
    pub muted: bool,
    /// Whether speakerphone output is active.
    pub speaker: bool,
    /// Whether the remote peer muted their microphone.
    pub peer_muted: bool,
    /// Whether local camera capture and H.264 transmission are active.
    pub local_video_active: bool,
    /// Availability and progress of screen sharing on this visit.
    pub local_screen_share: Option<crate::ScreenShareState>,
    /// Whether the remote peer signaled an active video stream.
    pub peer_video_active: bool,
    /// Clockwise rotation in degrees (`0`, `90`, `180`, `270`) reported by the remote peer.
    pub peer_video_rotation_deg: i32,
    /// Decoded remote H.264 video frame stream when hardware decoding is available.
    pub remote_video: Option<RemoteVideoStream>,
    /// 4-emoji MITM verification fingerprint once DH exchange completes.
    pub emojis: Option<[&'static str; 4]>,
    /// Active transport endpoint kind (`Reflector` or `PeerToPeer`).
    pub active_endpoint: Option<EndpointKind>,
    /// Selected audio output route (`Earpiece`, `Speaker`, `Headset`, or `Bluetooth`).
    pub audio_route: crate::CallAudioRoute,
    /// Live network handoff state (`Stable`, `Switching`, or `Reconnected`).
    pub handoff_state: crate::CallNetworkHandoffState,
    /// Number of network handoff recoveries triggered during this call.
    pub handoff_count: u32,
    /// Last termination reason when ended.
    pub end_reason: Option<CallEndReason>,
}

/// Logged-in account profile summary.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AccountProfile {
    /// Whether the signed-in user has an active Telegram Premium subscription.
    pub premium: bool,
    /// Telegram user ID.
    pub user_id: i64,
    /// First name.
    pub first_name: String,
    /// Last name.
    pub last_name: String,
    /// Username without `@`.
    pub username: Option<String>,
    /// Phone number.
    pub phone: Option<String>,
    /// Home DC ID.
    pub dc_id: i16,
    /// Current push notification platform description.
    pub push_status: String,
    /// Approximate cached blob count in `blob_store`.
    pub cached_blobs: usize,
    /// Number of active secret chats.
    pub secret_chat_count: usize,
    /// Environment name (`"Production"` or `"Test"`).
    pub environment: String,
    /// Cached avatar image bytes for the logged-in user, if available.
    pub avatar_bytes: Option<SharedBytes>,
}

/// Contact entry shown in the New Chat / New Secret Chat picker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContactSummary {
    /// Telegram user ID.
    pub user_id: i64,
    /// Access hash required for starting chats / calls.
    pub access_hash: i64,
    /// Full display name.
    pub name: String,
    /// Optional username.
    pub username: Option<String>,
    /// Optional phone number.
    pub phone: Option<String>,
    /// Whether online right now.
    pub online: bool,
}

/// Summary of a pinned message displayed in the conversation pinned banner.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PinnedMessageSummary {
    /// Server message ID of the pinned message.
    pub message_id: i64,
    /// Sender display name.
    pub sender_name: String,
    /// Single-line preview snippet.
    pub preview: String,
}

pub use crate::{
    deep_link::{TelegramDeepLink, parse_telegram_link},
    pinned::PinnedListState,
    reporting::{PeerReportReason, ReportFlow, ReportOption, ReportStep, ReportTarget},
    search::{DirectorySearch, SearchPhase},
    unread_alerts::{UnreadAlertKind, UnreadAlertsState},
};

/// One matching message returned by in-chat message search.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChatSearchHit {
    /// Matching message ID.
    pub message_id: i64,
    /// Sender display name.
    pub sender_name: String,
    /// Single-line preview snippet.
    pub preview: String,
    /// Formatted time label.
    pub time_label: String,
}

/// One entry in the group member search.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchMember {
    /// Stable author ID, independent of the display name.
    pub user_id: i64,
    /// Display name from Telegram.
    pub name: String,
    /// Public username, without its prefix.
    pub username: Option<String>,
}

/// Group members available to the sender filter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemberDirectory {
    /// Group or channel that hosts this search.
    pub chat: ChatId,
    /// The server query. Basic groups return the entire list.
    pub query: String,
    /// Status of the current page.
    pub phase: SearchPhase,
    /// Next participant offset, when Telegram has more results.
    pub next: Option<core::num::NonZeroI32>,
    /// Telegram limits this member list to administrators.
    pub restricted: bool,
    /// Current participants, with duplicates removed.
    pub members: Arc<Vec<SearchMember>>,
}

/// Live in-chat search state for the currently open conversation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InChatSearchState {
    /// Keyword and filters of this result set.
    pub query: crate::ChatQuery,
    /// Progress of the current request.
    pub phase: SearchPhase,
    /// Exclusive Telegram message offset for the next older page.
    pub next_offset: Option<core::num::NonZeroI32>,
    /// Matched messages ordered newest first.
    pub hits: Arc<Vec<ChatSearchHit>>,
    /// Total match count reported by Telegram (or local match count for secret chats).
    pub total_count: u32,
}

/// Action requested for pinning or unpinning a chat message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MessagePinAction {
    /// Pin the message to the top of the conversation.
    Pin,
    /// Unpin the message from the conversation.
    Unpin,
}

/// Shared content tab shown inside the chat info drawer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SharedMediaTab {
    /// Still images.
    Photos,
    /// Video clips other than round notes or animations.
    Videos,
    /// Recorded voice messages.
    Voice,
    /// Round video notes.
    VideoNotes,
    /// Animated clips.
    Gifs,
    /// Photos and videos.
    Media,
    /// Uploaded documents and files.
    Files,
    /// Shared URLs and web previews.
    Links,
    /// Shared audio tracks and music.
    Audio,
    /// Shared polls and quizzes.
    Polls,
}

/// One shared media/file/link/audio row displayed inside [`ChatInfoView`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SharedMediaItem {
    /// Server message ID when the source can be forwarded.
    pub forward_id: Option<i32>,
    /// Source message ID (tap jumps to this message in chat).
    pub message_id: i64,
    /// Unix timestamp in seconds when the message was posted (`0` if unknown).
    pub date: i32,
    /// Sender display name.
    pub sender_name: String,
    /// Primary row title or URL.
    pub title: String,
    /// Secondary detail line.
    pub subtitle: String,
    /// Formatted timestamp label.
    pub time_label: String,
    /// Optional preview thumbnail bytes.
    pub thumb_bytes: Option<SharedBytes>,
}

/// A member listed in a group or supergroup info drawer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChatMemberSummary {
    /// Member Telegram user ID.
    pub user_id: i64,
    /// Display name.
    pub name: String,
    /// Optional `@username` without leading `@`.
    pub username: Option<String>,
    /// Optional role label (`"Owner"`, `"Admin"`, or custom rank).
    pub role: Option<String>,
    /// Whether the user is currently online.
    pub online: bool,
    /// Optional cached avatar bytes.
    pub avatar_bytes: Option<SharedBytes>,
}

/// Full profile/channel/group info sheet state for an open conversation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChatInfoView {
    /// Target conversation identifier.
    pub chat: ChatId,
    /// Display title or full user name.
    pub title: String,
    /// Optional public `@username` (without leading `@`).
    pub username: Option<String>,
    /// Optional visible phone number.
    pub phone: Option<String>,
    /// User bio or group/channel description.
    pub bio: String,
    /// Subscriber or member count, when available.
    pub member_count: Option<i32>,
    /// Currently online member count, when available.
    pub online_count: Option<i32>,
    /// Number of groups in common (for users).
    pub common_chats_count: Option<i32>,
    /// Public or exported invite link, when available.
    pub invite_link: Option<String>,
    /// Linked discussion group (for a broadcast channel) or linked channel (for a discussion group).
    pub linked_chat_id: Option<ChatId>,
    /// Display title of `linked_chat_id`, when known.
    pub linked_chat_title: Option<String>,
    /// Loaded group/supergroup member summaries (tappable to view profiles).
    pub members: Vec<ChatMemberSummary>,
    /// Whether this user is currently blocked.
    pub blocked: bool,
    /// Whether this profile belongs to a broadcast channel. Supergroups show members.
    pub is_channel: bool,
    /// Whether the logged-in user is currently a member/subscriber.
    pub is_member: bool,
    /// Verified badge status.
    pub verified: bool,
    /// Whether full metadata RPC is currently loading.
    pub loading: bool,
    /// Active shared content tab.
    pub active_tab: SharedMediaTab,
    /// Whether the active shared content tab is loading from Telegram.
    pub shared_loading: bool,
    /// Exclusive message boundary for the next page of this tab.
    pub shared_older: Option<i32>,
    /// Show media through this UTC day, or all time.
    pub shared_through: Option<crate::HistoryDay>,
    /// Shared content items for `active_tab`.
    pub shared_items: Vec<SharedMediaItem>,
    /// Permission-aware history deletion and auto-delete timer capabilities for this chat.
    pub history_cleanup: crate::HistoryCleanupCapabilities,
    /// Optional avatar bytes.
    pub avatar_bytes: Option<SharedBytes>,
    /// Fallback avatar palette index.
    pub avatar_color: u8,
    /// Extended profile details, groups in common, saved music, and contact-photo state (`D07`).
    pub extended: crate::ExtendedProfileView,
}

/// A peer returned by Telegram's account block list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockedPeer {
    /// Telegram conversation identifier.
    pub chat: ChatId,
    /// Name resolved from the same page as the block.
    pub name: String,
}

/// Progress of the account block list.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BlockStatus {
    /// The last action finished.
    #[default]
    Ready,
    /// Fetching the first or next page.
    Loading,
    /// Waiting for Telegram to confirm a profile change.
    Updating(ChatId),
    /// Loading failed. The last successful page and cursor remain valid.
    LoadFailed,
    /// Fetching the next page failed. Retry the current cursor.
    NextFailed,
    /// Telegram did not confirm a change.
    ChangeFailed,
}

impl BlockStatus {
    /// Account block edits and paging share one server offset.
    #[must_use]
    pub const fn busy(self) -> bool {
        matches!(self, Self::Loading | Self::Updating(_))
    }
}

/// Blocked peers in server order. The server cursor counts raw entries before deduplication.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BlockedPeers {
    /// Pages loaded for the current account.
    pub peers: Vec<BlockedPeer>,
    /// Offset for the next page, if Telegram reported more.
    pub next: Option<i32>,
    /// Progress or retry state.
    pub status: BlockStatus,
}

/// User blocking action requested from the chat info drawer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockAction {
    /// Block the user.
    Block,
    /// Unblock the user.
    Unblock,
}

/// Channel membership action requested from the chat info drawer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChannelMembershipAction {
    /// Join or subscribe to the channel.
    Join,
    /// Leave or unsubscribe from the channel.
    Leave,
}

/// Delivery choice for outgoing text and individual attachments.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SendDeliveryMode {
    /// Standard delivery with notification sound.
    #[default]
    Normal,
    /// Silent delivery without notifying recipients.
    Silent,
    /// Scheduled delivery at the specified UNIX timestamp (seconds).
    Scheduled(i32),
    /// Telegram repeats a single message after the first scheduled delivery.
    Recurring {
        /// First delivery in UTC Unix seconds.
        at: i32,
        /// Fixed server interval after each delivery.
        every: crate::ScheduleRepeat,
    },
    /// Deliver when an eligible user next comes online.
    WhenOnline,
}

impl SendDeliveryMode {
    /// Schedule a single message at a fixed instant, optionally with server repeats.
    #[must_use]
    pub const fn scheduled(at: i32, every: Option<crate::ScheduleRepeat>) -> Self {
        match every {
            Some(every) => Self::Recurring { at, every },
            None => Self::Scheduled(at),
        }
    }

    /// The server interval for this message. Presence delivery never repeats.
    #[must_use]
    pub const fn repeat(self) -> Option<crate::ScheduleRepeat> {
        match self {
            Self::Recurring { every, .. } => Some(every),
            _ => None,
        }
    }

    /// The queue condition, if this mode requires server scheduling.
    #[must_use]
    pub const fn schedule_date(self) -> Option<crate::ScheduleDate> {
        match self {
            Self::Scheduled(at) | Self::Recurring { at, .. } => Some(crate::ScheduleDate::At(at)),
            Self::WhenOnline => Some(crate::ScheduleDate::WhenOnline),
            Self::Normal | Self::Silent => None,
        }
    }
}

/// Alternate forum topic navigation layouts (`L775`).
///
/// The classic vertical list remains always selectable alongside compact tab strips.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ForumTopicLayout {
    /// Classic full vertical list of forum topics.
    #[default]
    VerticalList,
    /// Compact horizontal topic tab bar anchored at the top of the forum pane.
    TopTabs,
    /// Compact horizontal topic strip anchored at the bottom for one-handed switching.
    BottomStrip,
}

impl ForumTopicLayout {
    /// Stable storage key used in local preferences.
    #[must_use]
    pub const fn as_key(self) -> &'static str {
        match self {
            Self::VerticalList => "vertical_list",
            Self::TopTabs => "top_tabs",
            Self::BottomStrip => "bottom_strip",
        }
    }

    /// Parses a storage key back into a [`ForumTopicLayout`].
    #[must_use]
    pub fn from_key(raw: &str) -> Option<Self> {
        match raw.trim() {
            "vertical_list" => Some(Self::VerticalList),
            "top_tabs" => Some(Self::TopTabs),
            "bottom_strip" => Some(Self::BottomStrip),
            _ => None,
        }
    }

    /// Human-readable label shown in the forum layout switcher.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::VerticalList => "Vertical List",
            Self::TopTabs => "Top Tabs",
            Self::BottomStrip => "Bottom Strip",
        }
    }
}

/// Private 1:1 chat sharing / forwarding restriction state (`UserFull.noforwards_*`, `L166`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PrivateNoForwardsState {
    /// Whether the signed-in user restricted forwarding in this private chat.
    pub my_enabled: bool,
    /// Whether the peer restricted forwarding in this private chat.
    pub peer_enabled: bool,
    /// Server message ID of an active pending sharing-restriction consent request, if any.
    pub pending_request_msg_id: Option<i32>,
}

impl PrivateNoForwardsState {
    /// Returns `true` when forwarding and saving are currently restricted by either side.
    #[must_use]
    pub const fn is_protected(self) -> bool {
        self.my_enabled || self.peer_enabled
    }
}

/// Active synchronized interactive emoji playback triggered by either participant (`L506`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InteractiveEmojiPlayback {
    /// Chat containing the interactive emoji message.
    pub chat: ChatId,
    /// Message ID of the standalone emoji message.
    pub message_id: i64,
    /// Emoji glyph playing its synchronized effect.
    pub emoticon: String,
    /// Monotonic tap counter incremented on each tap so repeated taps re-trigger playback.
    pub tap_count: u32,
    /// Whether the peer acknowledged watching the animation (`sendMessageEmojiInteractionSeen`).
    pub seen_by_peer: bool,
    /// Whether the latest trigger arrived remotely from the peer.
    pub from_peer: bool,
    /// Local monotonic timestamp in milliseconds when the effect last triggered.
    pub updated_at_ms: u64,
}

/// Returns `true` when `text` is a single standalone interactive Telegram emoji (`L506`).
#[must_use]
pub fn is_interactive_emoji(text: &str) -> bool {
    matches!(
        text.trim(),
        "🎉" | "❤️"
            | "❤"
            | "🔥"
            | "👍"
            | "👎"
            | "💩"
            | "🎆"
            | "🎈"
            | "❄️"
            | "❄"
            | "⚡"
            | "🏆"
            | "🍾"
            | "🎃"
            | "👻"
            | "🎅"
            | "🎄"
            | "💘"
            | "😍"
            | "😭"
            | "🤣"
            | "😱"
            | "🤯"
            | "🤩"
            | "🤬"
    )
}

/// Kind of group or channel to create from the New Chat dialog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CreateChatKind {
    /// Broadcast channel where admins post updates.
    Channel,
    /// Supergroup where members can chat.
    Supergroup,
}

/// One change to an active remote device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeviceSetting {
    /// Recognize a new login after reviewing the device.
    ConfirmLogin,
    /// Permit incoming calls on this device.
    Calls(bool),
    /// Permit new secret chats on this device.
    SecretChats(bool),
}

/// Summary of an active Telegram device session returned by `account.getAuthorizations`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActiveSessionSummary {
    /// Session authorization hash (`0` for the current session).
    pub hash: i64,
    /// Whether this entry represents the current device.
    pub current: bool,
    /// Telegram asks the user to review this login.
    pub unconfirmed: bool,
    /// The session may receive incoming calls.
    pub accepts_calls: bool,
    /// The session may receive new secret chats.
    pub accepts_secret_chats: bool,
    /// Device model label (e.g., `MacBook Pro`, `iPhone 15`).
    pub device_model: String,
    /// Operating system / platform label.
    pub platform: String,
    /// Client application name.
    pub app_name: String,
    /// Client application version string.
    pub app_version: String,
    /// Country or region string reported by Telegram.
    pub country: String,
    /// Masked or reported IP address string.
    pub ip: String,
    /// Last active UNIX timestamp in seconds.
    pub date_active: i32,
}

impl ActiveSessionSummary {
    /// Whether the device is eligible for this change.
    #[must_use]
    pub fn can_change(&self, setting: DeviceSetting) -> bool {
        !self.current
            && match setting {
                DeviceSetting::ConfirmLogin => self.unconfirmed,
                DeviceSetting::Calls(allow) => !self.unconfirmed && self.accepts_calls != allow,
                DeviceSetting::SecretChats(allow) => {
                    !self.unconfirmed && self.accepts_secret_chats != allow
                }
            }
    }
}

/// Installed sticker pack metadata for the expression picker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StickerSetSummary {
    /// Telegram sticker set ID.
    pub id: i64,
    /// Telegram sticker set access hash.
    pub access_hash: i64,
    /// Display pack title.
    pub title: String,
    /// Short slug name.
    pub short_name: String,
    /// Number of stickers in the pack.
    pub count: i32,
}

/// Single sticker item inside a loaded sticker set.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StickerItem {
    /// Telegram document ID.
    pub doc_id: i64,
    /// Telegram document access hash.
    pub access_hash: i64,
    /// Current file reference bytes required by `InputDocument`.
    pub file_reference: Vec<u8>,
    /// Associated emoji fallback label.
    pub emoji: String,
    /// MIME type (`image/webp`, `video/webm`, `application/x-tgsticker`).
    pub mime_type: String,
    /// Optional embedded stripped thumbnail bytes.
    pub thumb_bytes: Option<SharedBytes>,
}

/// Saved GIF entry returned by `messages.getSavedGifs`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedGifItem {
    /// Telegram document ID.
    pub doc_id: i64,
    /// Telegram document access hash.
    pub access_hash: i64,
    /// Current file reference bytes required by `InputDocument`.
    pub file_reference: Vec<u8>,
    /// Pixel width.
    pub width: u32,
    /// Pixel height.
    pub height: u32,
    /// MIME type (usually `video/mp4`).
    pub mime_type: String,
    /// Optional embedded stripped thumbnail bytes.
    pub thumb_bytes: Option<SharedBytes>,
}

/// Sticker packs and saved GIFs state for the composer expression picker.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExpressionPickerState {
    /// Installed sticker sets.
    pub sticker_sets: Vec<StickerSetSummary>,
    /// Currently selected sticker set ID.
    pub selected_set_id: Option<i64>,
    /// Stickers in the currently selected set.
    pub stickers: Vec<StickerItem>,
    /// Saved GIFs from Telegram.
    pub saved_gifs: Vec<SavedGifItem>,
    /// Whether sticker sets or a pack are currently loading.
    pub loading_stickers: bool,
    /// Whether saved GIFs are currently loading.
    pub loading_gifs: bool,
}

/// One group member who read an outgoing message (`messages.getMessageReadParticipants`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReadReceiptParticipant {
    /// Telegram user ID.
    pub user_id: i64,
    /// Display name.
    pub name: String,
    /// Formatted read time label.
    pub read_time_label: String,
}

/// Group read-by list for a selected outgoing message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MessageReadByState {
    /// Owning group or supergroup chat.
    pub chat: ChatId,
    /// Inspected message ID.
    pub message_id: i64,
    /// Whether the RPC is currently in flight.
    pub loading: bool,
    /// Users who have read the message.
    pub readers: Vec<ReadReceiptParticipant>,
}

/// A sound selection for a single forum topic.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TopicSound {
    /// Follow future changes to the group's sound.
    Inherit,
    /// Use the system notification sound.
    System,
    /// Deliver alerts without audio.
    Silent,
    /// Play the given saved Telegram ringtone.
    Ringtone(i64),
}

/// Actions that target one row on the forum page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TopicAction {
    /// Read through the latest message of this topic.
    MarkRead,
    /// Silence alerts for this topic.
    Mute,
    /// Silence only this topic for a preset interval.
    Snooze(crate::SnoozeDuration),
    /// Receive alerts even when the parent chat is muted.
    Unmute,
    /// Set a topic preview preference or restore inheritance.
    Previews(Option<bool>),
    /// Choose the sound for this topic without changing its mute timer.
    Sound(TopicSound),
    /// Remove the topic exception and follow future changes to the parent chat.
    UseGroupSettings,
}

/// A visible topic where the current sender may post a native share.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShareTopic {
    /// Server topic root, including General when visible.
    pub id: i32,
    /// Current display name used for confirmation.
    pub title: String,
}

/// Topics for the reviewed recipient, independent of the current chat.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShareForum {
    /// The recipient selected by the sender.
    pub chat: ChatId,
    /// Writable destinations without draft or message content.
    pub topics: Vec<ShareTopic>,
    /// Continuation or recovery action for this forum.
    pub paging: crate::ForumPaging,
}

/// Forum topic header in a Telegram forum supergroup (`messages.getForumTopics`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForumTopicSummary {
    /// Unsent text for this topic, independent of the chat composer.
    pub draft: Option<String>,
    /// Topic root message ID.
    pub id: i32,
    /// Topic display title.
    pub title: String,
    /// Latest message ID in the topic.
    pub top_message: i32,
    /// Unread message count in this topic.
    pub unread_count: u32,
    /// Unread mentions count in this topic.
    pub unread_mentions_count: u32,
    /// Unread reactions count in this topic.
    pub unread_reactions_count: u32,
    /// Effective notification setting, including the parent chat.
    pub muted: bool,
    /// The topic has its own mute setting, even if the parent currently matches it.
    pub mute_override: bool,
    /// The deadline of an active timed topic mute, excluding permanent and inherited settings.
    pub snooze_until: Option<i32>,
    /// Whether the topic is pinned.
    pub pinned: bool,
    /// Whether the topic is closed to new posts.
    pub closed: bool,
    /// Last message that was read in the topic.
    pub read_max_id: i32,
    /// Colour of the topic icon as `0xRRGGBB`.
    pub colour: u32,
    /// Author and first line of the last message.
    pub preview: String,
    /// When the last message came.
    pub time_label: String,
}

/// The exact photograph presented by a chat or comment viewer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GalleryPhoto {
    /// Peer that owns the message.
    pub chat: ChatId,
    /// Message ID within the peer.
    pub message_id: i64,
    /// Open comment thread, if the viewer belongs to a discussion.
    pub discussion: Option<DiscussionTarget>,
    /// Original visible at the time of the gesture. Clones share the buffer.
    pub original: SharedBytes,
}

/// Where to send the current photograph.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PhotoDestination {
    /// Platform document picker.
    Save,
    /// Platform share sheet.
    Share,
}

/// A file that waits for the platform Save dialog or share sheet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MediaExport {
    pub(crate) origin: crate::client::ExportOrigin,
    /// The name that the dialog suggests.
    pub file_name: String,
    /// The bytes or their place.
    pub content: ExportContent,
}

/// What the platform receives when the user exports media.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExportContent {
    /// The gallery checks the source again when the platform accepts the export.
    Gallery(GalleryPhoto, PhotoDestination),
    /// A photo, a voice note or a file of a secret chat.
    Bytes(SharedBytes),
    /// A whole file on the disk. It stays there at least as long as this handle.
    File(ProgressiveMedia),
}

/// State of a download in this account's queue.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DownloadStatus {
    /// The client is fetching the missing parts.
    Loading,
    /// The user stopped the transfer and can resume it.
    Paused,
    /// A previous run left this file unfinished. Resume checks the original message.
    Interrupted,
    /// The client is checking the source before requesting any file parts.
    Checking,
    /// The server or the storage provider could not finish the file.
    Failed,
}

/// An operation on the files visible in a download queue snapshot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DownloadBatch {
    /// Stop all running transfers.
    Pause,
    /// Resume paused transfers. Failed transfers still need an explicit retry.
    Resume,
}

impl DownloadBatch {
    /// Only files in this state qualify, both at display time and at execution.
    #[must_use]
    pub const fn includes(self, status: DownloadStatus) -> bool {
        matches!(
            (self, status),
            (Self::Pause, DownloadStatus::Loading)
                | (
                    Self::Resume,
                    DownloadStatus::Paused | DownloadStatus::Interrupted
                )
        )
    }
}

/// An action on a single item in the download queue.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DownloadAction {
    /// Stop requesting new parts until the user resumes.
    Pause,
    /// Fetch missing parts of a paused or failed transfer.
    Resume,
    /// Move this transfer to the front of the download queue so its parts fetch next.
    MoveToTop,
    /// Remove the transfer and any pending save request from the queue.
    Cancel,
}

/// A download in this account, including paused or failed transfers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileProgress {
    /// The Telegram document ID changes when an edit replaces a file.
    pub document_id: i64,
    /// Display name of the file or song.
    pub name: Arc<str>,
    /// Which actions the queue can offer.
    pub status: DownloadStatus,
    /// The chat of the message.
    pub chat: ChatId,
    /// The message that carries the file.
    pub message_id: i64,
    /// The part of the bytes that is here, in percent.
    pub percent: u8,
}

/// Read-only preview of a conversation's recent messages opened without marking it read.
#[derive(Clone, Debug, PartialEq)]
pub struct ChatPeekState {
    /// Conversation currently being previewed.
    pub chat: ChatId,
    /// Recent messages loaded for the preview, oldest to newest.
    pub messages: Vec<ChatMessage>,
    /// Whether the latest history slice is still loading from Telegram.
    pub loading: bool,
    /// Error message if loading the preview history failed.
    pub error: Option<String>,
}

/// Complete immutable snapshot published to Cranpose UI after each client tick.
#[derive(Clone, Debug, PartialEq)]
pub struct AppSnapshot {
    /// Whether the active channel has a linked discussion group.
    pub has_discussion: bool,
    /// Open channel discussion, if any.
    pub discussion: Option<Arc<Discussion>>,
    /// Visible scheduled messages for the active chat.
    pub outbox: Option<Arc<ScheduledOutbox>>,
    /// Latest scheduled submission in the active chat.
    pub scheduled_send: ScheduledSend,
    /// The current private chat has a visible last-seen time and is offline.
    pub can_send_when_online: bool,
    /// Connection status badge.
    pub connection: ConnectionStatus,
    /// Current authentication stage.
    pub auth: AuthStage,
    /// Logged-in profile if authorized.
    pub profile: Option<AccountProfile>,
    /// Folder tabs.
    pub folders: Vec<FolderTab>,
    /// Editable custom folder filter rules in account display order.
    pub folder_rules: Vec<crate::FolderRule>,
    /// Async status for folder creation, edits, deletion, and reordering.
    pub folder_editor: crate::FolderEditorState,
    /// Shared folder invitations, incoming invite previews, updates, and leave suggestions (`D02`).
    pub shared_folders: crate::SharedFoldersState,
    /// Active folder ID.
    pub active_folder_id: i32,
    /// Local launch override. None follows Telegram’s first folder and Some(0) selects All Chats.
    pub default_folder_id: Option<i32>,
    /// Selected forum topic navigation layout (`L775`).
    pub forum_topic_layout: ForumTopicLayout,
    /// Private 1:1 chat sharing restriction state for the currently open chat, if applicable (`L166`).
    pub active_private_no_forwards: Option<PrivateNoForwardsState>,
    /// Current private chat restrictions after Telegram resolves exceptions.
    pub active_contact_policy: crate::ContactPolicy,
    /// Approval and delivery state for one private text.
    pub private_text: crate::PrivateTextState,
    /// The current multi-recipient forwarding review, if any.
    pub forward_payment: Option<Arc<crate::ForwardPayment>>,
    /// Latest synchronized interactive emoji playback in the active chat (`L506`).
    pub interactive_emoji: Option<InteractiveEmojiPlayback>,
    /// The chats of the active folder, sorted.
    pub dialogs: Vec<DialogSummary>,
    /// The chats of the other folders. A swipe shows them before their folder is active.
    pub folder_pages: Vec<FolderPage>,
    /// Progress and partial-failure summary for the latest batch dialog operation.
    pub dialog_batch: Option<crate::DialogBatchSummary>,
    /// Currently open chat ID.
    pub active_chat: Option<ChatId>,
    /// Messages in the active chat (oldest to newest).
    pub active_messages: Vec<ChatMessage>,
    /// Active locked messages received before the last disconnect, in timeline order.
    pub stale_paid_previews: Vec<i64>,
    /// Link preview choice of the active chat or forum topic draft.
    pub active_draft_preview: crate::DraftPreviewPreference,
    /// Live metadata for the selected link in the active cloud composer.
    pub composer_card: Option<crate::ComposerCard>,
    /// Same-chat reply or selected excerpt in the open composer.
    pub active_draft_reply: Option<AttachmentReply>,
    /// A reply to an excerpt from a different cloud conversation.
    pub active_draft_external: Option<crate::SelectedQuote>,
    /// Edits that lost their receipt for messages in the current history.
    pub interrupted_edits: Arc<[InterruptedEdit]>,
    /// Info for the active secret chat, if one is open.
    pub active_secret_info: Option<SecretChatInfo>,
    /// Active or incoming VoIP call, if any.
    pub active_call: Option<VoipCallView>,
    /// 1:1 call history, missed-call filter, and post-call feedback prompt (`C03`).
    pub call_history: crate::CallHistoryState,
    /// Active group call / live broadcast room state (`C01`, `C02`).
    pub group_call: crate::GroupCallState,
    /// Contacts for starting new cloud/secret chats.
    pub contacts: Vec<ContactSummary>,
    /// Recently opened search results, newest first. Only resolved cloud peers appear.
    pub recent_searches: Arc<[RecentPeer]>,
    /// Request associated with the dialog results.
    pub dialog_search: crate::GlobalSearch,
    /// Request associated with the remote contact results.
    pub contact_search: DirectorySearch,
    /// Search results returned for the current search query.
    pub search_results: Vec<DialogSummary>,
    /// Whether a voice note is currently being recorded.
    pub recording_voice: bool,
    /// Elapsed voice-note recording duration in seconds.
    pub recording_secs: u32,
    /// Live mic level while recording (`0.0..=1.0`).
    pub recording_level: f32,
    /// Full voice recorder state including lock, pause/resume, preview playback, and waveform (`M14`).
    pub voice_recorder: crate::VoiceRecorderSnapshot,
    /// Transient status / toast message.
    pub status_banner: Option<String>,
    /// Optional configured API ID (hash is never exposed back).
    pub saved_api_id: Option<i32>,
    /// Whether an auth RPC (`SendCode`, `SignIn`, `CheckPassword`, QR fetch) is in flight.
    pub auth_busy: bool,
    /// Inline authentication error message displayed on the active auth form.
    pub auth_error: Option<String>,
    /// Active MTProto data center ID.
    pub active_dc_id: i16,
    /// Active Telegram API layer number.
    pub active_layer: i32,
    /// Whether older history is currently loading for the active chat.
    pub history_loading: bool,
    /// A failure scoped to the visible conversation and topic.
    pub history_error: Option<String>,
    /// Whether older cloud history may still exist on the server for the active chat.
    pub has_more_history: bool,
    /// ID of the first unread message when opening the active chat (for the unread divider).
    pub first_unread_id: Option<i64>,
    /// Highest message ID currently marked read in the active chat (`0` when unknown).
    pub read_inbox_max_id: i64,
    /// Active voice-note playback speed multiplier (`1.0`, `1.5`, or `2.0`).
    pub voice_playback_speed: f32,
    /// Pinned messages in the active conversation ordered newest first.
    pub pinned_messages: Vec<PinnedMessageSummary>,
    /// Paging, permissions, dismissal, and error state for the active pinned list.
    pub pinned_list: PinnedListState,
    /// Active in-chat message search state for the open conversation.
    pub in_chat_search: Option<InChatSearchState>,
    /// Saved Messages browser for the open conversation.
    pub saved_browser: Option<crate::SavedBrowser>,
    /// Member results scoped to the open sender picker.
    pub member_directory: Option<MemberDirectory>,
    /// Active chat participants available for `@` mention autocomplete (including users without usernames).
    pub active_chat_participants: Vec<crate::MentionCandidate>,
    /// Target message ID requested via [`ClientCommand::JumpToMessage`] once loaded.
    pub jump_target_message_id: Option<i64>,
    /// Start time of the pending message link, cleared with the jump.
    pub jump_media_time: Option<std::time::Duration>,
    /// Open chat/user/channel info sheet state, if any.
    pub chat_info: Option<ChatInfoView>,
    /// Boost allocation for the visible channel or supergroup profile.
    pub channel_boost: Option<crate::ChannelBoost>,
    /// Active interactive spam, message, or peer report flow, if open.
    pub report_flow: Option<ReportFlow>,
    /// Sponsored content for the current conversation, outside chat history.
    pub sponsored: Option<Arc<crate::SponsoredCard>>,
    /// Ordered channel offers with server-provided placement intervals.
    pub sponsored_history: Option<crate::SponsoredHistory>,
    /// Video-only text offers for the open fullscreen channel player.
    pub sponsored_video: Option<Arc<crate::VideoSchedule>>,
    /// Account lifetime after inactivity on every device.
    pub inactivity: crate::AccountInactivity,
    /// Phone number change and immediate account deletion state (`A10`).
    pub account_lifecycle: crate::AccountLifecycleState,
    /// Open group/channel editable settings dialog state.
    pub chat_settings: crate::ChatSettingsState,
    /// Open group/channel invite links and pending join requests state (`G06`).
    pub chat_invites: Option<crate::ChatInvitesState>,
    /// Open supergroup/channel admin event log and antispam dialog state (`G07`).
    pub admin_log: crate::AdminLogState,
    /// Open channel/supergroup statistics and post public forwards modal state (`G10`).
    pub chat_stats: crate::ChatStatsState,
    /// Similar channel recommendations, joined communities, and linked community modal state (`G11`).
    pub community_discovery: crate::CommunityDiscoveryState,
    /// Personalized Telegram channel feed (`feed.*`, `L836`).
    pub channel_feed: crate::ChannelFeedState,
    /// Delegated bot management, guest bot replies, and bot-to-bot settings (`L1128`-`L1131`).
    pub bot_management: crate::BotManagementState,
    /// AI text editing and post/article summarization state (`L1132`-`L1133`).
    pub ai_assist: crate::AiAssistState,
    /// Telegram Stories tray, viewer, composer, archive, highlights, and viewers list (`B04`/`B05`).
    pub stories: crate::StoriesState,
    /// Open group/channel moderation & permissions dialog state.
    pub group_moderation: crate::GroupModerationState,
    /// Open group/channel member search, invite, and removal dialog state (`G04`).
    pub member_actions: crate::MemberActionsState,
    /// Active Telegram sessions loaded for Settings -> Devices.
    pub active_sessions: Vec<ActiveSessionSummary>,
    /// Whether active sessions are currently being fetched from Telegram.
    pub sessions_loading: bool,
    /// Websites signed in through Telegram Login.
    pub websites: Arc<crate::WebsiteAccess>,
    /// Account block list, separate from story visibility.
    pub blocked: Arc<BlockedPeers>,
    /// Logged-in user's extended profile editor state (`D07`).
    pub self_extended_profile: crate::SelfExtendedProfileState,
    /// Account-wide default auto-delete timer for newly started chats.
    pub default_history_ttl: crate::DefaultHistoryTtlState,
    /// Account privacy rules and per-peer exceptions (`A06`).
    pub privacy_settings: crate::PrivacySettingsState,
    /// Notification category defaults, per-chat override, and custom exceptions (`C09`).
    pub notify_settings: crate::NotifySettingsState,
    /// Two-step verification password and recovery email state (`A03`).
    pub two_step: crate::TwoStepState,
    /// Account username and profile photo/video management state (`D06`).
    pub profile_media: crate::ProfileMediaState,
    /// Server-backed archive behavior settings (`GlobalPrivacySettings`, `D04`).
    pub archive_settings: crate::ArchiveSettingsState,
    /// Archived chats that currently have unread mentions (`D04`).
    pub archived_mentions: Vec<crate::ArchivedMentionSummary>,
    /// Active mute/snooze deadlines (`mute_until > now`) for dialogs (`D04`).
    pub dialog_snooze_deadlines: Vec<crate::DialogSnoozeDeadline>,
    /// Installed sticker sets and saved GIFs for the composer picker.
    pub expression_picker: ExpressionPickerState,
    /// Extended sticker discovery, favorites, recents, pack management, and GIF search (`C07`).
    pub sticker_gif_catalog: crate::StickerGifCatalogState,
    /// Group read-by receipts for the currently inspected outgoing message.
    pub message_read_by: Option<MessageReadByState>,
    /// Active public-poll voter list modal state, if open.
    pub poll_voters: Option<crate::PollVotersState>,
    /// Unread mention and unread reaction jump state for the active chat or topic.
    pub unread_alerts: UnreadAlertsState,
    /// Active extended deep-link or private-invite preview modal state (`D09`).
    pub deep_link_preview: crate::DeepLinkPreviewState,
    /// Active chat's posting identity options and selected default (`channels.getSendAs`).
    pub send_as: Option<crate::SendAsState>,
    /// Active Instant View article reader state (`B09`).
    pub instant_view: crate::InstantViewState,
    /// Topic choices for an incoming share while its recipient is under review.
    pub share_forum: Option<std::sync::Arc<ShareForum>>,
    /// Forum topics loaded for the active forum supergroup, if any.
    pub forum_topics: Vec<ForumTopicSummary>,
    /// Availability of the next page for the active forum.
    pub forum_paging: crate::ForumPaging,
    /// Forum management status (create/edit/pin/reorder/delete/hide General).
    pub forum_manage: crate::ForumManageState,
    /// Selected forum topic ID when filtering a forum supergroup (`None` = All topics).
    pub active_forum_topic_id: Option<i32>,
    /// Remote `@username` / contact search results for `NewChatDialog`.
    pub contact_search_results: Vec<ContactSummary>,
    /// The file that waits for the platform Save dialog.
    pub pending_export: Option<MediaExport>,
    /// Current downloads, including paused and failed files.
    pub downloads: Arc<[FileProgress]>,
    /// Day markers for the visible calendar.
    pub calendar: Option<Arc<crate::CalendarPage>>,
    /// Whether dark theme preference is enabled (`None` = follow OS).
    pub dark_theme_override: Option<bool>,
    /// Active chat's allowed reaction policy.
    pub active_chat_reactions: crate::AllowedReactions,
    /// Server permissions and the review of a channel Star reaction.
    pub star_reactions: crate::StarReactionState,
    /// Synchronized reaction catalog (default quick reaction, recent, and available emojis).
    pub reaction_catalog: crate::ReactionCatalogView,
    /// Active transient RAM-only viewer for an open one-time photo, voice, or video message (`M21`).
    pub ephemeral_viewer: Option<crate::EphemeralMediaViewer>,
    /// Custom emoji pack discovery/search, message effects, and animated bursts (`C08`).
    pub effects_dice_emoji: crate::EffectsDiceEmojiState,
    /// Loaded participant list for the inspected message's reactions, if open.
    pub message_reactions: Option<crate::MessageReactionsListView>,
    /// Whether more dialogs are available on the server past the loaded slice.
    pub has_more_dialogs: bool,
    /// Whether an additional page of dialogs is currently loading.
    pub dialogs_loading: bool,
    /// Contact management and opt-in address-book sync state (`D05`).
    pub contacts_sync: crate::ContactsSyncState,
    /// Synchronized frequent peers and opt-out state (`contacts.getTopPeers`).
    pub top_peers: crate::TopPeersState,
    /// Voice/video transcription and message/caption translation state (`C06`).
    pub transcribe_translate: crate::TranscribeTranslateState,
    /// Bot command discovery, menu button, reply keyboard, callback feedback, and inline query state (`B01`).
    pub bot_chat: crate::BotChatState,
    /// Inline button grids keyed by message ID for the active conversation (`B01`).
    pub bot_inline_keyboards: Vec<(i64, crate::MessageInlineKeyboard)>,
    /// Bot login confirmation, requested-peer picker, and Telegram Games state (`B03`).
    pub bot_extensions: crate::BotExtensionsState,
    /// Extended emoji and sticker suggestions by keyword, language, and category (`B08`).
    pub emoji_suggestions: crate::EmojiSuggestionsState,
    /// Automatic download rules per network and local data usage totals (`M13`).
    pub data_usage: crate::DataUsageSettingsState,
    /// Proxy configuration, per-network policy, connection diagnostics, and stale access recovery (`X05`).
    pub proxy_diagnostics: crate::ProxyDiagnosticsState,
    /// Account data export and Telegram message-history import state (`E10`).
    pub data_portability: crate::DataPortabilityState,
    /// Extended appearance preferences, per-chat wallpapers, text scale, and reduced motion/transparency (`X02`).
    pub appearance_prefs: crate::AppearancePrefsState,
    /// Application localization, Telegram language packs, pluralization, and RTL state (`X01`).
    pub localization: crate::LocalizationState,
    /// Telegram Mini Apps, permission prompts, close confirmation, and attach-menu bots (`B02`).
    pub mini_apps: crate::MiniAppsState,
    /// Telegram Passkey sign-in and account passkey management state (`A04`).
    pub passkeys: crate::PasskeysState,
    /// Telegram Passport encrypted identity vault and bot authorization review state (`README.md:1137`).
    pub passport: crate::PassportState,
    /// Inline rich documents, rich document editor, and editable message buttons (`B07`).
    pub rich_documents: crate::RichDocumentsState,
    /// Multi-photo/video album composer state (`M01`).
    pub album_composer: crate::AlbumComposerState,
    /// Channel direct messages (monoforum inbox), free suggested posts, and inbox permissions (`G09`).
    pub channel_direct_messages: crate::ChannelDirectMessagesState,
    /// Group welcome messages, temporary ephemeral posts, and interactive ephemeral buttons (`G12`).
    pub group_ephemeral: crate::GroupEphemeralState,
    /// Read-only conversation preview opened from the chat list without marking messages read.
    pub chat_peek: Option<ChatPeekState>,
    /// Nearby places lookup state for the location picker (`M11`).
    pub venue_search: crate::VenueSearchState,
    /// Multi-account registry and add-account onboarding state (`A05`).
    pub accounts: crate::AccountsState,
    /// Apple Watch / Wear OS companion pairing, sync, and quick-reply state.
    pub watch_companion: crate::WatchCompanionState,
}

impl AppSnapshot {
    /// True while call audio takes priority over message and playlist playback.
    #[must_use]
    pub fn call_owns_audio(&self) -> bool {
        self.active_call
            .as_ref()
            .is_some_and(|call| !matches!(call.state, CallState::Idle | CallState::Ended(_)))
            || self.group_call.owns_audio()
    }
}

/// User actions dispatched from `crangram-ui` into `TelegramClient`.
#[derive(Clone, Debug)]
pub enum ClientCommand {
    /// Resolve a conflict only if this exact remote version is still current.
    ResolveDraft {
        /// Server copy displayed in the review dialog.
        draft: Arc<crate::client::DraftConflict>,
        /// Current text in the editor.
        current: String,
        /// Which copy to use.
        choice: crate::client::DraftChoice,
    },
    /// Retry an offline draft only if the current field still matches the saved version.
    RetryDraft {
        /// Chat and optional topic shown in the composer.
        target: crate::client::DraftTarget,
        /// Current editor contents, including a pending deletion.
        text: String,
    },
    /// Reclaim temporary memory in response to a platform pressure signal.
    TrimMemory(cranpose_services::MemoryPressure),
    /// Cranpose reported a change to granted OS notification access.
    NotificationPermissionGranted,
    /// Cranpose reported that the OS no longer permits notifications.
    NotificationPermissionRevoked,
    /// App lock was enabled. Withdraw existing OS previews and retire pending quick actions.
    ProtectNotificationPreviews,
    /// The app lost foreground access. Interrupt private work without sending anything.
    Interrupted,
    /// The app returned to an unlocked foreground after a suspension or lock.
    RestoreForeground,
    /// Recheck a Premium prize and open its review without redeeming it.
    ReviewGiveawayGift {
        /// Original channel or supergroup.
        chat: ChatId,
        /// ID of the giveaway or winners message.
        source: i64,
    },
    /// Check eligibility or the result of a giveaway in the open channel.
    CheckGiveaway {
        /// Channel that published the giveaway.
        chat: ChatId,
        /// ID of the giveaway or winners message.
        source: i64,
    },
    /// Request only one selected URL, or cancel the preview for this composer.
    PreviewLink {
        /// Chat, topic or discussion that owns the link.
        target: crate::PreviewTarget,
        /// Removing a preview clears the URL.
        url: Option<String>,
    },
    /// Opens or retries a history calendar window.
    LoadCalendar(crate::CalendarWindow),
    /// Requests earlier days in the same window.
    MoreCalendar(crate::CalendarWindow),
    /// Drops the current window when its owner leaves.
    CloseCalendar(crate::CalendarSource),
    /// Opens the original comment for a server-delivered copy in the Replies inbox.
    OpenInboxReply {
        /// Replies conversation on the active account.
        chat: ChatId,
        /// Private inbox message ID, distinct from the group comment ID.
        message_id: i64,
    },
    /// Perform an action in a specific channel discussion.
    Discussion(DiscussionTarget, DiscussionAction),
    /// Act on a cloud chat's scheduled messages.
    Scheduled(ChatId, ScheduledAction),
    /// Saves Telegram developer API credentials and connects to the initial DC.
    SetApiCredentials {
        /// Numeric `api_id` from `my.telegram.org`.
        api_id: i32,
        /// `api_hash` string from `my.telegram.org`.
        api_hash: String,
        /// Target Telegram environment.
        env: Environment,
    },
    /// Requests a login code via SMS/Telegram.
    SubmitPhone {
        /// International phone number (e.g. `+15551234567`).
        phone: String,
    },
    /// Requests Telegram's next delivery method after the server deadline.
    ResendCode,
    /// Requests confirmation for a new login email.
    SubmitLoginEmail {
        /// Address entered for this phone challenge.
        email: String,
    },
    /// Returns to email entry to correct an address.
    ChangeLoginEmail,
    /// Confirms the reset shown for one existing login email challenge.
    ResetLoginEmail {
        /// Revision of the prompt the user confirmed.
        revision: u64,
        /// Exact server offer, including its deadline.
        reset: LoginEmailReset,
    },
    /// Submits the login verification code.
    SubmitCode {
        /// Code, word or phrase.
        code: String,
    },
    /// Creates a new account after the user explicitly confirms the registration form.
    RegisterAccount {
        /// Required display name.
        first_name: String,
        /// Optional family name.
        last_name: String,
        /// Whether contacts may receive a join notification.
        notify_contacts: JoinNotification,
        /// The exact terms and age prompt that the user accepted.
        accepted_terms: Option<Arc<RegistrationTerms>>,
    },
    /// Submits the 2FA cloud password for SRP-6a verification.
    SubmitPassword {
        /// Cloud password string.
        password: crate::SensitiveText,
    },
    /// Starts or refreshes QR code login (`auth.exportLoginToken`).
    StartQrLogin,
    /// Cancels a queued sign-in or returns from verification to the phone form.
    CancelSignIn,
    /// Returns to phone login from QR login.
    CancelQrLogin,
    /// Signs out and clears session credentials.
    LogOut,
    /// Selects a folder filter tab.
    SelectFolder(i32),
    /// Creates or updates a Telegram chat folder (`messages.updateDialogFilter`).
    SaveFolder(crate::FolderRule),
    /// Saves an edit only if Telegram's current filter still matches the opening snapshot.
    EditFolder {
        /// Original rule at the start of the edit.
        original: Arc<crate::FolderRule>,
        /// Updated rule for the same folder.
        rule: crate::FolderRule,
    },
    /// Shows or hides chat folder labels for this account.
    SetFolderTags(crate::FolderTagVisibility),
    /// Deletes a custom Telegram chat folder by ID (`messages.updateDialogFilter`).
    DeleteFolder(i32),
    /// Persists a new display order for custom chat folders (`messages.updateDialogFiltersOrder`).
    ReorderFolders(Vec<i32>),
    /// Opens a chat (or closes with `None` on mobile back).
    OpenChat(Option<ChatId>),
    /// Interact with the active channel or bot offer.
    Sponsored(crate::SponsoredKey, crate::SponsoredAction),
    /// Begin effective playback or leave a fullscreen channel session.
    SponsoredPlayback(Option<(ChatId, i64)>),
    /// Refreshes dialogs and contacts.
    RefreshDialogs,
    /// Fetches the next page of dialogs when scrolling near the end of the chat list.
    LoadMoreDialogs,
    /// Loads older messages for the active chat.
    LoadOlderHistory,
    /// Loads a protected photo while its page is visible.
    OpenPaidPhoto(crate::PaidPhoto),
    /// Cancels a photo load when that page leaves composition.
    ClosePaidPhoto(crate::PaidPhoto),
    /// Streams one protected video from the selected album.
    PlayPaidVideo {
        /// Current post and selected file.
        item: crate::PaidItem,
        /// Seekable media source for this player.
        stream: MediaStream,
    },
    /// Rechecks visible locked posts after reconnecting without starting a purchase.
    RefreshPaidPreviews {
        /// Conversation currently in view.
        chat: ChatId,
        /// Message IDs intersecting the viewport.
        visible: Vec<i64>,
    },
    /// Repeat the failed history request for the visible conversation.
    RetryHistory,
    /// Hide the visible conversation's history warning.
    DismissHistoryError,
    /// Runs a local + global search.
    Search(String),
    /// Search all messages with a fixed scope.
    SearchScoped {
        /// Text to find.
        query: String,
        /// Restrictions that apply to every page.
        filters: crate::GlobalFilters,
    },
    /// Spend one free public post search slot for this exact query.
    ConfirmPublicPostSearch(String),
    /// Continue the current result set at its exact server cursor.
    LoadMoreGlobal(crate::GlobalCursor),
    /// Open a chat picked by name or from recent search history.
    OpenSearchChat(ChatId),
    /// Remove one peer from this account's recent searches.
    ForgetRecentSearch(ChatId),
    /// Erase this account's recent searches on this device.
    ClearRecentSearches,
    /// Open one message from the current result set.
    OpenGlobalHit {
        /// Conversation containing the result.
        chat: ChatId,
        /// Target message within the conversation.
        message_id: i64,
    },
    /// Replies to a selected passage from another cloud chat without changing either draft.
    ReplyInChat {
        /// Source message and exact selection.
        selection: crate::SelectedQuote,
        /// Writable destination conversation.
        destination: ChatId,
        /// Reply typed in the recipient picker.
        response: crate::RichText,
    },
    /// Opens the destination composer with this selection and retains both text drafts.
    ComposeQuotedReply {
        /// Source message and exact selection.
        selection: crate::SelectedQuote,
        /// Writable cloud chat for the unsent reply.
        destination: ChatId,
    },
    /// Opens the original from a restored cross-chat quote banner.
    OpenDraftQuote {
        /// Composer that currently owns the draft.
        target: crate::client::DraftTarget,
        /// Selection shown when the banner was pressed.
        selection: crate::SelectedQuote,
    },
    /// Submits the current draft only if its external selection still matches.
    SendDraftQuote {
        /// Current chat or forum topic.
        target: crate::client::DraftTarget,
        /// Exact original shown in the composer.
        selection: crate::SelectedQuote,
        /// Edited text and formatting.
        response: crate::RichText,
        /// Link card selected by the author.
        preview: crate::LinkPreview,
        /// Normal, silent or scheduled delivery.
        delivery_mode: SendDeliveryMode,
    },
    /// Sends a text message (optionally with rich formatting entities and reply target).
    SendText {
        /// Target chat.
        chat: ChatId,
        /// Plain text body.
        text: String,
        /// Optional rich formatting spans indexed by UTF-8 byte offsets into `text`.
        entities: Vec<TextSpan>,
        /// Optional message ID being replied to.
        reply_to_id: Option<i64>,
        /// Selected excerpt of the original message.
        quote: Option<crate::MessageQuote>,
        /// Link card selected by the author.
        preview: crate::LinkPreview,
        /// Normal or silent notification delivery.
        delivery_mode: SendDeliveryMode,
    },
    /// Sends a text message from a detached popout window to a captured chat or forum topic
    /// without clearing the main composer's draft or consuming its armed message effect.
    SendPopoutText {
        /// Target chat captured when the popout window opened.
        chat: ChatId,
        /// Forum topic root captured when the popout window opened, if any.
        topic_id: Option<i32>,
        /// Plain or Markdown-formatted message body from the popout composer.
        text: String,
    },
    /// Resolves an unconfirmed local message after a lost receipt.
    RecoverMessage {
        /// Action selected by the author.
        action: MessageRecovery,
        /// Chat that owns the outgoing message.
        chat: ChatId,
        /// ID of the unconfirmed local bubble.
        random_id: i64,
    },
    /// Forwards one cloud message with its original attribution.
    ForwardMessage {
        /// Chat containing the original message.
        source: ChatId,
        /// Server ID in the source chat.
        message_id: i32,
        /// Writable cloud chat selected by the user.
        destination: ChatId,
    },
    /// Forwards multiple cloud messages in chronological order with original attribution.
    ForwardMessages {
        /// Chat containing the original messages.
        source: ChatId,
        /// Server IDs in the source chat.
        message_ids: Vec<i32>,
        /// Writable cloud chat selected by the user.
        destination: ChatId,
    },
    /// Forwards one or more cloud messages to one or more chats with options and optional comment.
    ForwardBatch(crate::ForwardBatch),
    /// Confirm one reviewed forward to the listed recipients.
    ConfirmForwardPayment(i64),
    /// Dismiss the current review without sending any part of the batch.
    CancelForwardPayment(i64),
    /// Remove a local edit without changing the message on Telegram.
    DiscardEdit {
        /// Conversation that owns the edit.
        chat: ChatId,
        /// Original message number.
        message_id: i64,
    },
    /// Edits an existing outgoing cloud message.
    EditMessage {
        /// Target chat.
        chat: ChatId,
        /// Message ID.
        message_id: i64,
        /// Updated text.
        text: String,
        /// Link card for the replacement text.
        preview: crate::LinkPreview,
    },
    /// Replaces the attachment on an existing outgoing cloud media message
    /// (`messages.editMessage` with `media`), optionally updating its caption.
    ReplaceMessageMedia(Box<ReplaceMessageMediaDraft>),
    /// Deletes a message for everyone where supported.
    DeleteMessage {
        /// Target chat.
        chat: ChatId,
        /// Message ID.
        message_id: i64,
    },
    /// Removes only this account's copies of the selected messages.
    DeleteMessagesForMe {
        /// Target chat.
        chat: ChatId,
        /// Message IDs from this conversation.
        message_ids: Vec<i64>,
    },
    /// Deletes multiple messages for everyone where supported.
    DeleteMessages {
        /// Target chat.
        chat: ChatId,
        /// Message IDs to delete.
        message_ids: Vec<i64>,
    },
    /// Refreshes an incomplete Telegram fact check attached to a message (`messages.getFactCheck`).
    RefreshFactCheck {
        /// Target chat.
        chat: ChatId,
        /// Message ID carrying the fact check.
        message_id: i64,
    },
    /// Review a paid reaction independently of emoji toggles.
    StarReaction(crate::StarAction),
    /// Toggles a standard or custom emoji reaction on a cloud message.
    ToggleReaction {
        /// Target chat.
        chat: ChatId,
        /// Message ID.
        message_id: i64,
        /// Reaction to toggle.
        reaction: crate::ReactionKind,
    },
    /// Loads Telegram's available reactions, recent choices, and active chat reaction policy.
    LoadReactionCatalog,
    /// Sets the account default quick reaction (`messages.setDefaultReaction`).
    SetDefaultReaction(crate::ReactionKind),
    /// Loads participants who reacted to a message (`messages.getMessageReactionsList`).
    LoadMessageReactions {
        /// Target chat.
        chat: ChatId,
        /// Target message ID.
        message_id: i64,
        /// Optional filter for a specific reaction.
        filter: Option<crate::ReactionKind>,
        /// Pagination offset returned by the previous page.
        offset: Option<String>,
    },
    /// Dismisses the open message reaction participant list.
    ClearMessageReactions,
    /// Sends a picked photo or file in reply to a quote from another chat.
    SendQuotedAttachment {
        /// Destination captured before the picker opened.
        target: crate::client::DraftTarget,
        /// Original chat, message and selected text.
        selection: crate::SelectedQuote,
        /// Photo or uncompressed file.
        kind: AttachmentKind,
        /// Delivery mode captured with the selection.
        delivery: SendDeliveryMode,
        /// Original filename.
        file_name: String,
        /// Original MIME type.
        mime_type: String,
        /// Picked content.
        bytes: Vec<u8>,
    },
    /// Sends a file or image attachment chosen via `cranpose_services` picker.
    SendAttachment {
        /// Destination captured when the user started the upload.
        target: crate::client::DraftTarget,
        /// Presentation and reply selected in the composer.
        options: AttachmentOptions,
        /// Filename.
        file_name: String,
        /// MIME type.
        mime_type: String,
        /// Raw bytes.
        bytes: Vec<u8>,
        /// Caption text.
        caption: String,
    },
    /// Sends media edited with crop, rotation, drawing, spoiler, caption placement, and quality (`M02`).
    SendEditedMedia {
        /// Destination captured when the editor opened.
        target: crate::client::DraftTarget,
        /// Edited media payload and edit specification.
        request: Box<crate::EditedMediaRequest>,
    },
    /// Sends an original Telegram animation with caption or spoiler edits.
    SendEditedGif {
        /// Destination captured when the editor opened.
        target: crate::client::DraftTarget,
        /// Options for the existing animation.
        request: crate::EditedGifRequest,
    },
    /// Starts recording a voice note through `cranpose_audio::open_microphone`.
    StartVoiceRecording,
    /// Stops recording and sends the `.ogg` Opus voice note.
    StopAndSendVoiceRecording {
        /// Target chat.
        chat: ChatId,
    },
    /// Sends the microphone recording with the composer's delivery and reply choices.
    SendVoiceRecording {
        /// Chat and topic selected when the user pressed Send.
        target: crate::client::DraftTarget,
        /// A full reply, a selected excerpt or a quote from another chat.
        reply: Option<crate::DraftReply>,
        /// Silent, scheduled or regular delivery.
        delivery: SendDeliveryMode,
    },
    /// Cancels an active voice-note recording.
    CancelVoiceRecording,
    /// Locks hands-free voice-note recording (`M14`).
    LockVoiceRecording,
    /// Pauses active voice-note capture or preview playback (`M14`).
    PauseVoiceRecording,
    /// Resumes microphone capture appending to the paused voice note (`M14`).
    ResumeVoiceRecording,
    /// Restores the original voice draft with every appended segment in capture order.
    ResetVoiceRecordingTrim,
    /// Toggles local playback preview of the staged voice recording (`M14`).
    ToggleVoiceRecordingPreview,
    /// Seeks the local voice recording preview to `fraction` (`0.0..=1.0`) (`M14`).
    SeekVoiceRecordingPreview {
        /// Normalized playback position (`0.0..=1.0`).
        fraction: f32,
    },
    /// Sets normalized start/end trim handles on the staged voice note (`L616`).
    SetVoiceRecordingTrim {
        /// Normalized start offset (`0.0..=1.0`, `< end`).
        start: f32,
        /// Normalized end offset (`0.0..=1.0`, `> start`).
        end: f32,
    },
    /// Sends a circular note as a reply to a selection from another chat.
    SendQuotedRoundVideo {
        /// Composer and topic selected before the picker or encoder opened.
        target: crate::client::DraftTarget,
        /// Selection to revalidate before upload.
        selection: crate::SelectedQuote,
        /// Encoded note with its delivery mode.
        video: Box<crate::RoundVideoUpload>,
    },
    /// Uploads and sends a circular Telegram round video note (`M14`).
    SendRoundVideo {
        /// Destination captured when the user chose the video note.
        target: crate::client::DraftTarget,
        /// Round video note bytes and metadata.
        video: Box<crate::RoundVideoUpload>,
    },
    /// Routes audio focus changes to voice capture, preview and playback.
    VoiceAudioFocus(cranpose_services::AudioFocus),
    /// Toggles playback of a voice note message.
    ToggleVoicePlayback {
        /// Target chat.
        chat: ChatId,
        /// Message ID.
        message_id: i64,
    },
    /// Notifies server/peer that the user is typing.
    SendTyping(ChatId),
    /// Sets a cloud chat reminder without changing message read receipts.
    MarkDialogUnread(ChatId),
    /// Clears the reminder and marks the whole dialog read.
    MarkDialogRead(ChatId),
    /// Marks messages up to `max_id` as read.
    MarkRead {
        /// Target chat.
        chat: ChatId,
        /// Highest read message ID.
        max_id: i64,
    },
    /// Requests a new E2E secret chat with a user.
    StartSecretChat {
        /// Target Telegram user ID.
        user_id: i64,
        /// Target user's access hash.
        access_hash: i64,
    },
    /// Sets self-destruct TTL timer (`0` disables) on a secret chat.
    SetSecretTtl {
        /// Secret chat ID.
        chat_id: i32,
        /// Timer in seconds.
        ttl_seconds: i32,
    },
    /// Triggers manual PFS key rotation on a secret chat.
    RekeySecretChat {
        /// Secret chat ID.
        chat_id: i32,
    },
    /// Discards and zeroizes a secret chat.
    DiscardSecretChat {
        /// Secret chat ID.
        chat_id: i32,
    },
    /// Reports a platform screenshot captured while viewing `chat` (e.g. secret chat).
    ReportScreenshot {
        /// Active chat visible when the screenshot occurred.
        chat: ChatId,
    },
    /// Places a 1:1 VoIP call.
    StartCall {
        /// Target Telegram user ID.
        user_id: i64,
        /// Target user's access hash.
        access_hash: i64,
        /// Display name of the peer.
        peer_name: String,
        /// Audio or video mode.
        media: CallMedia,
    },
    /// Accepts an incoming VoIP call.
    AcceptCall,
    /// Ends/declines the active or incoming VoIP call.
    HangupCall,
    /// Toggles local call microphone mute.
    ToggleCallMute,
    /// Applies an explicit microphone choice only to its original call.
    SetCallMuted {
        /// Local identity from the call controls.
        visit: u64,
        /// The microphone state requested by this control.
        state: CallMuteState,
    },
    /// Toggles call speakerphone route.
    ToggleCallSpeaker,
    /// Selects a specific call audio output route (`Earpiece`, `Speaker`, `Headset`, `Bluetooth`, `C03`).
    SetCallAudioRoute(crate::CallAudioRoute),
    /// Refresh the actual call route after the operating system reports an output change.
    CallOutputChanged,
    /// Rebinds call media transport and probes ICE/reflectors after a network change (`C03`).
    TriggerCallNetworkHandoff,
    /// Toggles local camera video transmission during an active call.
    ToggleCallVideo,
    /// Set screen capture for this private call only.
    SetCallScreenShare {
        /// Call identity shown during confirmation.
        visit: u64,
        /// A repeated Stop cannot start capture.
        action: crate::ScreenShareAction,
    },
    /// Applies an action received from the OS native call UI (CallKit / Android Telecom) (`README.md:868`).
    HandleCallUiEvent(cranpose_services::CallUiEvent),
    /// Loads 1:1 call history with `All` or `Missed` filter (`messages.search`, `C03`).
    LoadCallHistory {
        /// Whether to load all 1:1 calls or missed calls only.
        filter: crate::CallHistoryFilter,
        /// Whether to load the initial page or older entries.
        page: crate::CallHistoryPage,
    },
    /// Submits a 1..=5 star quality rating and optional transport debug log (`C03`).
    SubmitCallFeedback {
        /// Star rating from `1` to `5`.
        rating: u8,
        /// Optional user comment.
        comment: String,
        /// Explicit consent for attaching anonymized transport diagnostics.
        include_debug: crate::CallDebugConsent,
    },
    /// Dismisses the pending post-call feedback prompt without sending a rating (`C03`).
    DismissCallFeedback,
    /// Opens the group call / live broadcast room sheet for `chat` (`C01`, `C02`).
    OpenGroupCallSheet(ChatId),
    /// Closes the group call / live broadcast modal (stays joined in background if active).
    CloseGroupCallSheet,
    /// Starts or schedules a group call or live broadcast (`phone.createGroupCall`, `C01`, `C02`).
    CreateGroupCall {
        /// Target group or channel chat ID.
        chat: ChatId,
        /// Optional room title.
        title: String,
        /// Optional Unix timestamp to schedule the room in the future.
        schedule_date: Option<i32>,
        /// Voice chat vs RTMP/channel live broadcast.
        kind: crate::GroupCallKind,
    },
    /// Starts a standalone end-to-end encrypted conference call with a shareable `t.me/call/` link
    /// (`phone.createConferenceCall`).
    CreateConferenceCall,
    /// Opens a standalone conference call from a `t.me/call/<slug>`, `tg://call?slug=<slug>`,
    /// or bare slug (`phone.getGroupCall` with `InputGroupCallSlug`).
    OpenConferenceCallLink(String),
    /// Loads details and participants for an existing group call (`phone.getGroupCall`, `C01`).
    LoadGroupCall {
        /// Owning group or channel chat ID (`None` for standalone conference calls).
        chat: Option<ChatId>,
        /// Telegram group call reference.
        call_ref: crate::GroupCallRef,
    },
    /// Joins the loaded group call or live broadcast (`phone.joinGroupCall`, `C01`, `C02`).
    JoinGroupCall {
        /// Speaker vs listener/viewer broadcast mode.
        mode: crate::GroupCallJoinMode,
        /// Optional invitation hash from a `t.me` invite link.
        invite_hash: Option<String>,
    },
    /// Join the loaded conference for encrypted text with microphone and camera off.
    JoinConferenceChat,
    /// Join an encrypted conference with playback enabled and microphone off.
    JoinConferenceAudio,
    /// Change only this visit's microphone. Remote updates cannot grant consent.
    SetRoomMicrophone {
        /// Active audio visit.
        visit: u64,
        /// Request microphone capture.
        enabled: bool,
    },
    /// Change camera publishing on the current verified conference visit only.
    SetConferenceCamera {
        /// Join generation from the visible panel.
        visit: u64,
        /// Only a local action may request camera access.
        action: crate::ConferenceCameraAction,
    },
    /// Add a remote conference camera or presentation to the current selection.
    WatchConferenceVideo {
        /// Join generation from the visible panel.
        visit: u64,
        /// Clear all subscriptions with `None`. Selecting an active source is idempotent.
        source: Option<crate::ConferenceSource>,
    },
    /// Remove a single feed without interrupting other selected participants.
    UnwatchConferenceVideo {
        /// Join generation from the visible panel.
        visit: u64,
        /// Camera or screen to stop receiving.
        source: crate::ConferenceSource,
    },
    /// Fetch missing server blocks for the current authenticated visit.
    RefreshConference(u64),
    /// Send an end-to-end encrypted in-call text for the indicated visit.
    SendConferenceText {
        /// Current visit identifier.
        visit: u64,
        /// Conference editor text with inline markers. Never send it as a broadcast comment.
        text: String,
    },
    /// Send one catalogue reaction through the encrypted conference channel.
    SendConferenceReaction {
        /// Current conference visit.
        visit: u64,
        /// The client resolves the glyph and checks account access before encryption.
        reaction: crate::ReactionKind,
    },
    /// Leaves the currently joined group call or live broadcast (`phone.leaveGroupCall`).
    LeaveGroupCall,
    /// Discards/ends the room for all participants (`phone.discardGroupCall`, host action).
    DiscardGroupCall,
    /// Loads the next page of room participants (`phone.getGroupParticipants`).
    LoadMoreGroupCallParticipants,
    /// Applies a self or host moderation action to a participant (`phone.editGroupCallParticipant`).
    EditGroupCallParticipant {
        /// Target participant peer.
        peer: ChatId,
        /// Mute, unmute, allow-to-speak, raise/lower hand, or set volume.
        action: crate::GroupCallParticipantAction,
    },
    /// Starts or stops host audio/video recording (`phone.toggleGroupCallRecord`, `C02`).
    ToggleGroupCallRecord {
        /// Room visible when the host confirmed the action.
        call: crate::GroupCallRef,
        /// Recording start time visible on the control. None for a new recording.
        expected_start: Option<i32>,
        /// Audio, video or stop.
        action: crate::GroupCallRecordAction,
    },
    /// Starts or stops screen sharing (`phone.joinGroupCallPresentation` / `leaveGroupCallPresentation`, `C02`).
    ToggleGroupCallScreenShare {
        /// Join generation that displayed the control.
        visit: u64,
        /// Start after explicit consent or revoke local access immediately.
        action: crate::GroupCallScreenShareAction,
    },
    /// The operating system stopped the active presentation or refused access.
    ScreenCaptureEnded {
        /// Error reported by the platform, if any.
        reason: Option<String>,
    },
    /// Exports a listener or speaker invitation link (`phone.exportGroupCallInvite`, `C01`).
    ExportGroupCallInvite(crate::GroupCallInviteScope),
    /// Updates host room policies (`phone.toggleGroupCallSettings`, free settings only).
    UpdateGroupCallSettings(crate::GroupCallSettingsAction),
    /// Starts a scheduled room immediately (`phone.startScheduledGroupCall`).
    StartScheduledGroupCall,
    /// Subscribes or unsubscribes from a scheduled room start reminder (`phone.toggleGroupCallStartSubscription`).
    ToggleScheduledGroupCallReminder(crate::ScheduledReminderAction),
    /// Loads live/replay stream channels (`phone.getGroupCallStreamChannels`, `C02`).
    LoadGroupCallStreamChannels,
    /// Seeks broadcast replay timestamp in milliseconds (`None` returns to live edge, `C02`).
    SeekGroupCallReplay(Option<i64>),
    /// Play a joined broadcast at the selected replay position or live.
    WatchBroadcast(crate::GroupCallRef),
    /// Apply a player or viewer transport change to the active broadcast only.
    SetBroadcastIntent {
        /// Playback generation that emitted this action.
        generation: u64,
        /// Play or pause independently of buffering.
        intent: crate::BroadcastIntent,
    },
    /// Change the visible publishers for one broadcast session.
    ToggleBroadcastPublisher {
        /// Ignore taps from a prior visit.
        generation: u64,
        /// Room participant to pin or remove.
        peer: ChatId,
    },
    /// Replace the selected publishers' video rendition without seeking the mixed audio.
    SelectBroadcastQuality {
        /// Playback visit owning the control.
        generation: u64,
        /// Requested quality of each publisher.
        quality: crate::BroadcastQuality,
    },
    /// Change a scaled broadcast's video feed without interrupting its audio.
    SelectBroadcastSource {
        /// Playback visit owning the control.
        generation: u64,
        /// Desired publisher or audio-only selection.
        source: crate::BroadcastSource,
    },
    /// Remove the part that the player has finished.
    BroadcastPartEnded(u64),
    /// Retry an unavailable stream segment after Telegram’s prescribed delay.
    RetryBroadcastPart(u64),
    /// Release queued media for this playback session.
    StopBroadcast(u64),
    /// Sends a free comment to the active live stream (`phone.sendGroupCallMessage`, `L884`).
    SendGroupCallComment {
        /// Room in which the draft was composed.
        call: crate::GroupCallRef,
        /// Plain text comment body.
        text: String,
    },
    /// Removes the author's own live comments or moderates the room as an administrator.
    DeleteGroupCallComments {
        /// The room owns the comment IDs.
        call: crate::GroupCallRef,
        /// Comment IDs to delete.
        message_ids: Vec<i32>,
        /// Optional spam reporting flag.
        moderation: crate::GroupCallCommentModeration,
    },
    /// Applies a reviewed action to the same stream and participant.
    ModerateLiveComment(crate::LiveCommentRemoval),
    /// Fetches or rotates external RTMP stream credentials (`phone.getGroupCallStreamRtmpUrl`, `L885`).
    LoadGroupCallRtmpUrl {
        /// Original broadcast and current request.
        target: crate::RtmpTarget,
        /// Read or replace the stream key.
        action: crate::RtmpUrlAction,
    },
    /// Toggles local masked vs revealed visibility of the RTMP stream key (`L885`).
    SetGroupCallRtmpKeyVisibility {
        /// Original broadcast and credential revision.
        target: crate::RtmpTarget,
        /// Reveal or conceal the field.
        visibility: crate::RtmpKeyVisibility,
    },
    /// Clears only completed cloud media unique to the reviewed account and chat.
    ClearChatCache {
        /// Account that owned the storage report at confirmation.
        account: crate::AccountKey,
        /// Conversation selected in that report.
        chat: ChatId,
    },
    /// Removes the selected local copies after rechecking ownership and active transfers.
    ClearCachedItems(Vec<crate::client::storage_usage::CachedItem>),
    /// Updates chat and discussion download indicators after a disk budget change.
    RefreshCachedFiles,
    /// Clears cached downloaded media blobs.
    ClearCache,
    /// Saves or clears text for the original forum topic even after navigation.
    SaveTopicDraft {
        /// Parent forum chat.
        chat: ChatId,
        /// Root message of the topic.
        topic_id: i32,
        /// Exact composer text. An empty string clears this topic.
        text: String,
    },
    /// Saves or clears an unsent draft for a chat.
    SaveDraft {
        /// Target chat.
        chat: ChatId,
        /// Draft text (`empty` clears the draft).
        text: String,
    },
    /// Changes a pin in a custom folder without affecting the main or archived list.
    SetFolderPin {
        /// Server filter identifier.
        folder_id: i32,
        /// Chat visible in that filter.
        chat: ChatId,
        /// Desired pinned state.
        pinned: bool,
    },
    /// Pins or unpins a dialog in the chat list.
    PinDialog {
        /// Target chat.
        chat: ChatId,
        /// Whether to pin.
        pinned: bool,
    },
    /// Mutes or unmutes notifications for a dialog.
    MuteDialog {
        /// Target chat.
        chat: ChatId,
        /// Whether to mute.
        muted: bool,
    },
    /// Moves a dialog to or from the Archive folder.
    ArchiveDialog {
        /// Target chat.
        chat: ChatId,
        /// Whether to archive.
        archived: bool,
    },
    /// Searches users globally by `@username` or name for `NewChatDialog`.
    SearchContacts(String),
    /// Fetches chat participants for `@` mention autocomplete in a group or supergroup.
    LoadMentionCandidates {
        /// Active group or supergroup chat.
        chat: ChatId,
        /// Partial query typed after `@`.
        query: String,
    },
    /// Brings the bytes of a video or an audio file while its player reads the stream.
    StreamMedia(MediaStream),
    /// Opens only complete local video parts for muted playback. Never requests a missing part.
    PreviewCachedVideo(MediaStream),
    /// Recover an audio track after its history page has left memory.
    PlayQueueTrack {
        /// Player reader for the original message and size.
        stream: MediaStream,
        /// Expected duration of the original track.
        duration_secs: i32,
    },
    /// Requests the full image currently offered in a chat or discussion.
    DownloadPhoto {
        /// Chat that owns the image.
        chat: ChatId,
        /// ID of the containing message.
        message_id: i64,
        /// Telegram photo ID displayed at the time of the tap.
        photo_id: i64,
    },
    /// Loads the missing parts of a file attachment.
    DownloadDocument {
        /// Target chat.
        chat: ChatId,
        /// Message ID.
        message_id: i64,
    },
    /// Applies one action to the displayed transfers that still match.
    ManageDownloads {
        /// Queue at the instant the user selected the action.
        files: Arc<[FileProgress]>,
        /// Only running or paused files are eligible.
        action: DownloadBatch,
    },
    /// Acts on a specific file. The action expires when the message changes documents.
    ManageDownload {
        /// Chat that owns the message.
        chat: ChatId,
        /// Message inside the chat.
        message_id: i64,
        /// Document displayed when the action was invoked.
        document_id: i64,
        /// Requested queue operation.
        action: DownloadAction,
    },
    /// Stops the download of a file. The parts that are here stay.
    PauseDownload {
        /// Target chat.
        chat: ChatId,
        /// Message ID.
        message_id: i64,
    },
    /// Gives a file or a photo to the platform Save dialog after its missing parts load.
    RequestExportMedia {
        /// Target chat.
        chat: ChatId,
        /// Message ID.
        message_id: i64,
    },
    /// Exports the same original that the current chat or thread displays.
    RequestGalleryPhoto(GalleryPhoto, PhotoDestination),
    /// Clears `pending_export` after the platform Save dialog handled it.
    ClearPendingExport,
    /// Starts a voice note at an absolute position, even if it is already playing.
    PlayVoiceAt {
        /// Chat that owns the voice note.
        chat: ChatId,
        /// Voice note in the conversation or its discussion.
        message_id: i64,
        /// Absolute offset in the source recording.
        position: std::time::Duration,
    },
    /// Seeks playback of the currently active voice note (`0.0..=1.0`).
    SeekVoicePlayback {
        /// Target chat.
        chat: ChatId,
        /// Message ID.
        message_id: i64,
        /// Normalized target position (`0.0..=1.0`).
        fraction: f32,
    },
    /// Sets the voice-note playback speed multiplier (`1.0`, `1.5`, or `2.0`).
    SetVoicePlaybackSpeed(f32),
    /// Pins or unpins a cloud message in the given chat.
    UpdateMessagePin {
        /// Target chat.
        chat: ChatId,
        /// Server message ID.
        message_id: i64,
        /// Whether to pin or unpin.
        action: MessagePinAction,
    },
    /// Refreshes the pinned messages list for the active chat or topic.
    RefreshPinnedMessages {
        /// Target chat.
        chat: ChatId,
    },
    /// Loads the next older page of pinned messages for the active chat or topic.
    LoadOlderPinnedMessages {
        /// Target chat.
        chat: ChatId,
    },
    /// Unpins every pinned message in the active chat or topic when permitted.
    UnpinAllMessages {
        /// Target chat.
        chat: ChatId,
    },
    /// Locally hides the top pinned message banner until a newer message is pinned.
    DismissPinnedBanner {
        /// Target chat.
        chat: ChatId,
    },
    /// Restores a locally dismissed pinned message banner for the active chat or topic.
    RestorePinnedBanner {
        /// Target chat.
        chat: ChatId,
    },
    /// Requests the next page of matches for the visible query.
    LoadOlderSearchMatches {
        /// Currently displayed conversation.
        chat: ChatId,
        /// Query associated with the displayed page.
        query: crate::ChatQuery,
    },
    /// Browse Saved Messages by their original chat.
    Saved(crate::SavedAction),
    /// Loads matching group members for the sender filter.
    SearchMembers {
        /// The current group.
        chat: ChatId,
        /// Name or username. Basic groups filter locally.
        query: String,
    },
    /// Fetches additional matching members of the same group.
    MoreMembers {
        /// Group that owns the current page.
        chat: ChatId,
        /// Original filter text.
        query: String,
    },
    /// Releases the member list and cancels pending lookups for a group.
    CloseMemberSearch(ChatId),
    /// Searches messages within a single open conversation (empty query clears results).
    SearchChatMessages {
        /// Target chat.
        chat: ChatId,
        /// Search text and optional restrictions.
        query: crate::ChatQuery,
    },
    /// Drops a pending calendar or message jump when the user leaves the timeline.
    CancelHistoryJump(ChatId),
    /// Jumps to the last message on a selected UTC day in the current conversation or topic.
    JumpToDate {
        /// Chat owning the visible timeline.
        chat: ChatId,
        /// Day from the history calendar.
        day: crate::HistoryDay,
    },
    /// Opens the chat at a track in the audio player.
    OpenAudioSource {
        /// The conversation that owns the track.
        chat: ChatId,
        /// The message that contains the recording.
        message_id: i64,
    },
    /// Open the original message of a cross-chat quote.
    OpenQuotedMessage {
        /// Conversation that contains the reply.
        chat: ChatId,
        /// Message that contains the quote.
        message_id: i64,
    },
    /// Ensures the history window around `message_id` is loaded so the timeline can jump to it.
    JumpToMessage {
        /// Target chat.
        chat: ChatId,
        /// Target message ID.
        message_id: i64,
    },
    /// Jumps to the next unread mention or unread reaction and syncs read state across devices.
    JumpNextUnreadAlert {
        /// Target chat.
        chat: ChatId,
        /// Whether to jump to the next unread mention or unread reaction.
        kind: UnreadAlertKind,
    },
    /// Marks every unread mention or unread reaction read in the active chat or topic.
    ReadAllUnreadAlerts {
        /// Target chat.
        chat: ChatId,
        /// Whether to mark all unread mentions or all unread reactions read.
        kind: UnreadAlertKind,
    },
    /// Consumes a jump after the timeline locates the requested message.
    AcknowledgeJump {
        /// Chat containing the visible target.
        chat: ChatId,
        /// Message revealed by this jump.
        message_id: i64,
    },
    /// Opens the profile/group/channel info drawer for `chat` and loads full metadata.
    OpenChatInfo(ChatId),
    /// Review and assign one boost to the visible channel or supergroup.
    ChannelBoost(crate::BoostAction),
    /// Closes the chat info drawer.
    CloseChatInfo,
    /// Switches and loads a shared content tab inside the chat info drawer.
    LoadSharedMedia {
        /// Target chat.
        chat: ChatId,
        /// Selected shared content tab.
        tab: SharedMediaTab,
    },
    /// Restricts the active profile tab to items through a UTC day.
    SharedMediaThrough {
        /// Open profile.
        chat: ChatId,
        /// Tab that presented the calendar.
        tab: SharedMediaTab,
        /// Selected day, or all time.
        through: Option<crate::HistoryDay>,
    },
    /// Fetches an older page for the visible profile tab.
    LoadOlderSharedMedia {
        /// Profile with a visible page.
        chat: ChatId,
        /// Tab that owns the page.
        tab: SharedMediaTab,
    },
    /// Blocks or unblocks a user peer.
    UpdateUserBlock {
        /// Target user chat.
        chat: ChatId,
        /// Block or unblock action.
        action: BlockAction,
    },
    /// Joins or leaves a channel/supergroup.
    UpdateChannelMembership {
        /// Target channel chat.
        chat: ChatId,
        /// Join or leave action.
        action: ChannelMembershipAction,
    },
    /// Clears local and cloud history for `chat`.
    ClearChatHistory(ChatId),
    /// Starts reporting specific messages through Telegram's `messages.report` option tree.
    StartMessageReport {
        /// Chat containing the messages.
        chat: ChatId,
        /// Server message IDs to report.
        message_ids: Vec<i32>,
    },
    /// Opens the peer report flow for a user, group, or channel.
    StartPeerReport(ChatId),
    /// Picks one server-returned option token in the active message report flow.
    ChooseReportOption {
        /// Opaque option token returned by Telegram.
        option: Vec<u8>,
    },
    /// Submits the comment step of an active message report flow.
    SubmitMessageReportComment {
        /// Opaque option token from [`ReportStep::AddComment`].
        option: Vec<u8>,
        /// Additional details entered by the user.
        message: String,
    },
    /// Submits a peer report via `account.reportPeer`.
    SubmitPeerReport {
        /// Target cloud peer.
        chat: ChatId,
        /// Selected peer report category.
        reason: PeerReportReason,
        /// Optional details entered by the user.
        message: String,
    },
    /// Reports a peer directly as spam via `messages.reportSpam`.
    ReportPeerSpam(ChatId),
    /// Navigates back one level in a multi-step message report flow.
    ReportBack,
    /// Closes the active report flow and cancels any pending report request.
    CloseReport,
    /// Deletes full or UTC date-range chat history with permission-aware audience selection.
    DeleteChatHistory(crate::HistoryDeleteRequest),
    /// Updates the per-chat automatic message deletion timer (`messages.setHistoryTTL`, seconds; `0` = off).
    SetChatHistoryTtl {
        /// Target conversation.
        chat: ChatId,
        /// Auto-delete period in seconds (`0` disables auto-delete).
        period: i32,
    },
    /// Fetches the account-wide default auto-delete timer (`messages.getDefaultHistoryTTL`).
    LoadDefaultHistoryTtl,
    /// Saves the account-wide default auto-delete timer (`messages.setDefaultHistoryTTL`, seconds; `0` = off).
    SetDefaultHistoryTtl(i32),
    /// Creates a new cloud group chat with optional initial contacts.
    CreateGroup {
        /// Group title.
        title: String,
        /// Initial member Telegram user IDs.
        member_user_ids: Vec<i64>,
    },
    /// Creates a new Telegram broadcast channel or supergroup.
    CreateChannel {
        /// Channel or supergroup title.
        title: String,
        /// Channel or supergroup description.
        about: String,
        /// Broadcast channel or supergroup.
        kind: CreateChatKind,
    },
    /// Resolves and opens a `@username`, `t.me/` link, or `t.me/+invite` link in-app.
    OpenTelegramLink(String),
    /// Navigate to the local notification after verifying the active account.
    OpenNotification(crate::NotificationLink),
    /// Fetches all active Telegram device sessions (`account.getAuthorizations`).
    LoadActiveSessions,
    /// Update one permission or review a new login.
    ChangeDevice {
        /// Authorization identifier from the current device list.
        hash: i64,
        /// The sole setting to change.
        setting: DeviceSetting,
    },
    /// Fetch websites that have access through Telegram Login.
    LoadWebsites,
    /// Disconnect a website or all websites after explicit confirmation.
    RevokeWebsite(crate::WebsiteRevocation),
    /// Refreshes the account block list from its first page.
    LoadBlocked,
    /// Fetches the next page of the account block list.
    LoadMoreBlocked,
    /// Terminates one remote Telegram session by its authorization hash.
    TerminateSession(i64),
    /// Terminates all other active Telegram sessions except the current device.
    TerminateOtherSessions,
    /// Approves another Telegram session from a scanned `tg://login?token=…` QR code
    /// (`auth.acceptLoginToken`).
    AcceptLoginToken(String),
    /// Read the inactivity period from Telegram.
    LoadInactivity,
    /// Apply the change confirmed against a known account setting.
    SetInactivity {
        /// Period displayed during confirmation.
        current: crate::InactivityDays,
        /// Requested new period.
        requested: crate::InactivityDays,
    },
    /// Loads the user's installed sticker packs (`messages.getAllStickers`).
    LoadStickerSets,
    /// Loads all stickers belonging to a specific sticker set (`messages.getStickerSet`).
    SelectStickerSet {
        /// Sticker set ID.
        set_id: i64,
        /// Sticker set access hash.
        access_hash: i64,
    },
    /// Loads the user's saved GIFs (`messages.getSavedGifs`).
    LoadSavedGifs,
    /// Sends an existing Telegram document (sticker or saved GIF) by reference without re-uploading.
    SendExistingDocument {
        /// Target chat.
        chat: ChatId,
        /// Document ID.
        doc_id: i64,
        /// Document access hash.
        access_hash: i64,
        /// Current document file reference.
        file_reference: Vec<u8>,
        /// Optional message ID being replied to.
        reply_to_id: Option<i64>,
    },
    /// Fetches group members who read an outgoing message (`messages.getMessageReadParticipants`).
    LoadMessageReadBy {
        /// Target group or supergroup chat.
        chat: ChatId,
        /// Outgoing message ID.
        message_id: i64,
    },
    /// Clears the inspected read-by participant state.
    ClearMessageReadBy,
    /// Selects a forum topic filter in the active forum supergroup (`None` = All topics).
    SelectForumTopic {
        /// Target forum supergroup chat.
        chat: ChatId,
        /// Topic root ID (`None` shows all messages).
        topic_id: Option<i32>,
    },
    /// Applies a forum row action without navigating into the thread.
    TopicAction {
        /// The forum containing this topic.
        chat: ChatId,
        /// Topic root ID, including General.
        topic_id: i32,
        /// Operation on this topic.
        action: TopicAction,
    },
    /// Asks Telegram again for the topics of a forum supergroup.
    RefreshForumTopics(ChatId),
    /// Requests the next topic page or retries a failed request in the visible forum.
    LoadMoreForumTopics(ChatId),
    /// Creates a new forum topic (`messages.createForumTopic`).
    CreateForumTopic(crate::CreateTopicDraft),
    /// Edits a forum topic's title, icon, closed state, or General visibility (`messages.editForumTopic`).
    EditForumTopic(crate::EditTopicDraft),
    /// Pins or unpins a forum topic (`messages.updatePinnedForumTopic`).
    PinForumTopic {
        /// Target forum supergroup chat.
        chat: ChatId,
        /// Topic root ID.
        topic_id: i32,
        /// Pin or unpin action.
        action: crate::TopicPinAction,
    },
    /// Moves a pinned forum topic up or down in the pinned list (`messages.reorderPinnedForumTopics`).
    MovePinnedForumTopic {
        /// Target forum supergroup chat.
        chat: ChatId,
        /// Pinned topic root ID.
        topic_id: i32,
        /// Direction to swap in the pinned order.
        direction: crate::PinnedTopicMove,
    },
    /// Deletes a forum topic and its history (`messages.deleteTopicHistory`).
    DeleteForumTopic {
        /// Target forum supergroup chat.
        chat: ChatId,
        /// Non-General topic root ID.
        topic_id: i32,
    },
    /// Accepts a pending incoming Secret Chat request.
    AcceptSecretChat {
        /// Secret chat ID.
        chat_id: i32,
    },
    /// Updates the logged-in user's profile name and bio.
    UpdateProfile {
        /// New first name.
        first_name: String,
        /// New last name.
        last_name: String,
        /// New bio / about text.
        about: String,
    },
    /// Sets an explicit dark/light override (`None` = follow OS theme).
    SetThemeOverride(Option<bool>),
    /// Reports a rejected local clipboard, picker or drop operation in the chat banner.
    IncomingFileError(&'static str),
    /// Dismisses the current transient status banner.
    DismissBanner,
    /// Submits a vote for one or more options in a Telegram poll.
    VotePoll {
        /// Owning chat.
        chat: ChatId,
        /// Message ID containing the poll.
        message_id: i64,
        /// Selected opaque option byte vectors (empty retracts vote).
        options: Vec<Vec<u8>>,
    },
    /// Creates and sends a new poll or quiz message (`messages.sendMedia`).
    CreatePoll(Box<crate::PollDraft>),
    /// Closes an active poll (`messages.editMessage` with `Poll.closed = true`).
    ClosePoll {
        /// Owning chat.
        chat: ChatId,
        /// Message ID containing the poll.
        message_id: i64,
    },
    /// Appends a new answer choice to an open-answers poll (`messages.addPollAnswer`, `README.md:452`).
    AddPollAnswer {
        /// Owning chat.
        chat: ChatId,
        /// Message ID containing the poll.
        message_id: i64,
        /// Answer text (supports Telegram Markdown formatting).
        text: String,
    },
    /// Refreshes server-side poll tallies and quiz solution (`messages.getPollResults`).
    RefreshPollResults {
        /// Owning chat.
        chat: ChatId,
        /// Message ID containing the poll.
        message_id: i64,
    },
    /// Opens or filters the public voter list modal for a non-anonymous poll (`messages.getPollVotes`).
    OpenPollVoters {
        /// Owning chat.
        chat: ChatId,
        /// Message ID containing the poll.
        message_id: i64,
        /// Optional option token filter (`None` lists all voters).
        option: Option<Vec<u8>>,
    },
    /// Loads the next page of voters in the open voter list modal.
    LoadMorePollVoters,
    /// Closes the active voter list modal.
    ClosePollVoters,
    /// Sends a contact card attachment (`InputMediaContact`) (`M11`).
    SendContact(crate::ContactShareDraft),
    /// Searches nearby places around `(lat, lon)` via Telegram's configured venue bot (`M11`).
    SearchNearbyVenues {
        /// Chat where the location picker is open.
        chat: ChatId,
        /// Latitude in degrees.
        lat: f64,
        /// Longitude in degrees.
        lon: f64,
        /// Optional place search query (empty lists nearby places).
        query: String,
    },
    /// Clears cached nearby-place search results when the location picker closes (`M11`).
    ClearVenueSearch,
    /// Sends a named venue pin (`InputMediaVenue`) to a cloud chat (`M11`).
    SendVenue(crate::VenueShareDraft),
    /// Sends a static pin (`InputMediaGeoPoint`) or live location (`InputMediaGeoLive`) (`M11`).
    SendLocation(crate::LocationShareDraft),
    /// Publish a specific GPS sample only while this installation still owns the share.
    UploadDeviceLocation {
        /// Account under which the provider observed this fix.
        account: crate::AccountKey,
        /// Owning conversation.
        chat: ChatId,
        /// Server message ID from the send receipt.
        message_id: i64,
        /// Capture time of the current Cranpose fix. The queue holds no coordinates.
        captured_ms: u64,
    },
    /// Updates coordinates on or stops an active outgoing live-location message (`messages.editMessage`) (`M11`).
    UpdateLiveLocation {
        /// Account which displayed the controls for this message.
        account: crate::AccountKey,
        /// Owning conversation.
        chat: ChatId,
        /// Server message ID of the live-location message.
        message_id: i64,
        /// Coordinate update or immediate stop.
        action: crate::LiveLocationAction,
    },
    /// Review or authorize the displayed channel membership.
    DecideSubscription {
        /// One step, bound to the signed-in account and the recurring price.
        offer: crate::deep_link_preview::SubscriptionOffer,
        /// Action from the invitation sheet.
        decision: crate::deep_link_preview::SubscriptionDecision,
    },
    /// Confirms joining a previewed private invitation (`messages.importChatInvite`, `D09`).
    ConfirmPrivateInviteJoin {
        /// Private invitation hash previously inspected via `messages.checkChatInvite`.
        hash: String,
    },
    /// Confirms starting a previewed bot (`messages.startBot`, `D09`).
    ConfirmBotStart {
        /// Destination group/channel when `scope` is `Group` or `Channel` (`None` for direct).
        target_chat: Option<ChatId>,
    },
    /// Confirms installing a previewed sticker or custom emoji pack (`messages.installStickerSet`, `D09`).
    ConfirmInstallStickerPack {
        /// Pack short name.
        short_name: String,
    },
    /// Confirms adding a previewed shareable folder (`chatlists.joinChatlistInvite`, `D09`).
    ConfirmJoinFolderInvite {
        /// Folder invite slug.
        slug: String,
    },
    /// Adds the displayed business message to a draft without sending it.
    OpenBusinessDraft {
        /// Identity of the preview confirmed by the user.
        preview_id: u64,
    },
    /// Saves the active share-intent link/text as a draft in the chosen chat and opens it (`D09`).
    ApplyShareIntent {
        /// Destination chat chosen by the user.
        chat: ChatId,
    },
    /// Advances the selected Premium gift sheet by one step.
    DecideGift {
        /// Identifies the displayed step and account.
        offer: crate::deep_link_preview::GiftOffer,
        /// User intent for this step.
        decision: crate::deep_link_preview::GiftDecision,
    },
    /// Closes the active deep-link preview modal (`D09`).
    CloseDeepLinkPreview,
    /// Navigate or confirm a standard Star gift for the current profile.
    Gift(crate::GiftAction),
    /// Fetches only gifts displayed on the current user or channel profile.
    LoadProfileGifts {
        /// Peer whose profile is still open.
        chat: ChatId,
        /// A collection from this profile, or all public gifts.
        collection: Option<i32>,
        /// Start at the top or continue the current selection.
        page: crate::StarsPage,
    },
    /// Retries a failed collection list without changing the visible gifts.
    RetryGiftCollections(ChatId),
    /// Loads the first or next page of groups in common for the open user profile (`messages.getCommonChats`, `D07`).
    LoadCommonChats {
        /// Target user chat.
        chat: ChatId,
        /// Whether to load from the start or continue pagination.
        page: crate::CommonChatsPage,
    },
    /// Loads a user's saved profile music list (`users.getSavedMusic`, `D07`).
    LoadSavedMusic {
        /// Target user chat.
        chat: ChatId,
    },
    /// Saves or removes an audio document on your own profile (`account.saveMusic`, `D07`).
    UpdateSavedMusic {
        /// Audio document ID.
        doc_id: i64,
        /// Audio document access hash.
        access_hash: i64,
        /// Audio document file reference.
        file_reference: Vec<u8>,
        /// Whether to save or remove the track.
        action: crate::ProfileMusicAction,
    },
    /// Sets, suggests, or resets a contact-specific profile photo (`photos.uploadContactProfilePhoto`, `D07`).
    SetContactProfilePhoto {
        /// Target contact user ID.
        user_id: i64,
        /// Save personal photo, suggest photo, or reset personal photo.
        action: crate::ContactPhotoAction,
        /// Optional image filename when uploading.
        file_name: Option<String>,
        /// Optional image bytes when uploading.
        bytes: Option<Vec<u8>>,
    },
    /// Accepts a contact's suggested profile photo via `photos.updateProfilePhoto` (`L703`).
    AcceptSuggestedProfilePhoto {
        /// Chat containing the suggestion service message.
        chat: ChatId,
        /// Message ID of the suggestion bubble.
        message_id: i64,
        /// Telegram photo ID.
        photo_id: i64,
        /// Telegram photo access hash.
        access_hash: i64,
        /// Telegram file reference bytes.
        file_reference: Vec<u8>,
    },
    /// Manage or send Telegram Business quick replies.
    QuickReply(crate::QuickReplyAction),
    /// Change a greeting or away rule in the owner's Telegram Business settings.
    UpdateBusinessReply(crate::BusinessReplyChange),
    /// Load the time zones available for the business hours editor.
    LoadBusinessTimezones,
    /// Publish a reviewed schedule or remove the existing hours.
    UpdateBusinessHours {
        /// Published schedule at the time of review.
        previous: Option<crate::BusinessSchedule>,
        /// Replacement or explicit removal.
        hours: Option<crate::BusinessSchedule>,
    },
    /// Change the reviewed public location of the signed-in business.
    UpdateBusinessAddress {
        /// Address at the time of review.
        previous: Option<crate::BusinessAddress>,
        /// Replacement or an explicit removal.
        address: Option<crate::BusinessAddress>,
    },
    /// Changes an existing link if its contents still match the reviewed entry.
    ChangeBusinessLink {
        /// Link displayed to the owner before confirmation.
        original: crate::BusinessLink,
        /// Requested change.
        change: crate::BusinessLinkChange,
    },
    /// Change the account's business bot access for a single private chat.
    ChangeBotChat {
        /// Open private chat at the time of review.
        chat: ChatId,
        /// Revision of the grant visible in the profile.
        revision: u64,
        /// Requested change.
        action: crate::BotChatAction,
    },
    /// Find a business bot without authorizing it.
    FindBusinessBot {
        /// Name entered by the account owner.
        username: String,
        /// Revision of the reviewed empty connection list.
        revision: u64,
    },
    /// Submit the reviewed bot identity, audience and additional permissions.
    ConnectBusinessBot(crate::BusinessBotGrant),
    /// Changes the reviewed audience and permissions of an existing connection.
    UpdateBusinessBot(crate::BusinessBotGrant),
    /// Retrieve the bots with business access to this account.
    LoadBusinessBots,
    /// Remove a connection after reviewing the latest permission list.
    DisconnectBusinessBot {
        /// Telegram bot user ID.
        bot: i64,
        /// List revision visible at confirmation.
        revision: u64,
    },
    /// Fetches the current account's business chat links and view counts.
    LoadBusinessLinks,
    /// Creates a public link to a suggested private message.
    CreateBusinessLink {
        /// Private label for the owner.
        title: String,
        /// Optional formatted message shown to the visitor.
        message: String,
    },
    /// Requests the current account's read-only Telegram Stars balance.
    LoadStarsBalance,
    /// Retrieves Telegram's current standard and Premium limits.
    LoadAccountLimits,
    /// Requests one page of the current account's Telegram Stars transactions.
    LoadStarsHistory(crate::StarsPage),
    /// Request the current user's Stars subscriptions without changing their renewal state.
    LoadStarsSubscriptions(crate::StarsPage),
    /// Review and confirm changes to an existing Stars subscription.
    ManageSubscription(crate::SubscriptionIntent),
    /// Loads the logged-in user's extended profile settings (`D07`).
    LoadSelfExtendedProfile,
    /// Fetches Telegram's current offset for the visible business profile.
    LoadBusinessZone(ChatId),
    /// Requests selectable custom emoji for the profile status.
    LoadEmojiStatuses(crate::EmojiStatusList),
    /// Wear a collectible from the account's current status picker.
    SetCollectibleStatus {
        /// Gift ID returned by Telegram.
        id: i64,
        /// Revision of the list that supplied this ID.
        revision: u64,
        /// Optional future expiry in Unix seconds.
        until: Option<i32>,
    },
    /// Updates or clears the logged-in user's birthday (`account.updateBirthday`, `D07`).
    UpdateBirthday(Option<crate::ProfileBirthday>),
    /// Links or removes the logged-in user's personal channel (`account.updatePersonalChannel`, `D07`).
    UpdatePersonalChannel(Option<i64>),
    /// Updates the logged-in user's name or profile header color (`account.updateColor`, `D07`).
    UpdateAccountColor {
        /// Name accent vs. profile header target.
        target: crate::PeerColorTarget,
        /// Palette color index (`None` clears).
        color_id: Option<i32>,
        /// Optional background custom emoji document ID.
        background_emoji_id: Option<i64>,
    },
    /// Updates or clears the logged-in user's custom emoji status (`account.updateEmojiStatus`, `D07`).
    UpdateAccountEmojiStatus {
        /// Custom emoji document ID (`None` clears).
        document_id: Option<i64>,
        /// Optional expiration timestamp in Unix seconds.
        until: Option<i32>,
    },
    /// Reorders visible pins in the selected list without moving unloaded folder peers.
    ReorderPinnedDialogs {
        /// Main list, archive or custom filter ID.
        folder_id: i32,
        /// Desired top-to-bottom order of pinned chats in the folder.
        order: Vec<ChatId>,
    },
    /// Runs a batch action across selected dialogs with per-chat failure reporting.
    BatchDialogs {
        /// Batch operation to perform.
        action: crate::DialogBatchAction,
        /// Selected dialog IDs.
        chats: Vec<ChatId>,
    },
    /// Dismisses the latest batch dialog summary banner.
    DismissDialogBatchSummary,
    /// Creates a Telegram contact by phone number (`contacts.importContacts`).
    CreateContactByPhone {
        /// International phone number.
        phone: String,
        /// Contact first name.
        first_name: String,
        /// Optional contact last name.
        last_name: String,
    },
    /// Adds an existing Telegram user as a contact or renames an existing contact (`contacts.addContact`).
    SaveContact {
        /// Telegram user ID.
        user_id: i64,
        /// Optional access hash hint when the user is not yet in `users`.
        access_hash: i64,
        /// Contact first name.
        first_name: String,
        /// Optional contact last name.
        last_name: String,
        /// Optional phone number to store with the contact.
        phone: String,
        /// Whether to grant the contact an exception to view the caller's phone number.
        share_phone: bool,
    },
    /// Deletes a Telegram contact (`contacts.deleteContacts`).
    DeleteContact {
        /// Telegram user ID to remove from contacts.
        user_id: i64,
    },
    /// Applies a contacts setting to the account that opened the control.
    AddressBook {
        /// Reviewed owner of the address book.
        account: crate::AccountKey,
        /// Requested sync, import, export or removal.
        action: crate::AddressBookAction,
    },
    /// Loads all account privacy categories (`account.getPrivacy`).
    LoadPrivacySettings,
    /// Refreshes one account privacy category (`account.getPrivacy`).
    LoadPrivacySetting(crate::PrivacySettingKind),
    /// Updates one account privacy category and its per-peer exceptions (`account.setPrivacy`).
    SetPrivacySetting(crate::PrivacyRuleUpdate),
    /// Opens editable group/channel settings and fetches authoritative `ChatFull` metadata.
    OpenChatSettings(ChatId),
    /// Manage a broadcast channel's linked comment group from either profile.
    ManageDiscussion {
        /// Peer whose settings are being edited.
        chat: ChatId,
        /// Action for the current picker or confirmation.
        action: crate::discussion_link::DiscussionSettingAction,
    },
    /// Closes the group/channel settings modal.
    CloseChatSettings,
    /// Updates a group or channel's title and/or description (`editTitle`/`editChatTitle`/`editChatAbout`).
    UpdateChatIdentity {
        /// Target group or channel.
        chat: ChatId,
        /// New title (trimmed, non-empty).
        title: String,
        /// New description (`about`).
        about: String,
    },
    /// Checks public `@username` availability for a supergroup or channel (`channels.checkUsername`).
    CheckChatUsername {
        /// Target supergroup or channel.
        chat: ChatId,
        /// Candidate username (with or without leading `@`).
        username: String,
    },
    /// Sets or clears a supergroup/channel public `@username` (`channels.updateUsername`).
    UpdateChatUsername {
        /// Target supergroup or channel.
        chat: ChatId,
        /// New username, or empty string to make the chat private.
        username: String,
    },
    /// Toggles whether new supergroup members see pre-join history (`channels.togglePreHistoryHidden`).
    SetPreHistoryHidden {
        /// Target supergroup.
        chat: ChatId,
        /// `true` hides pre-join history for new members.
        hidden: bool,
    },
    /// Opens or closes a read-only conversation preview without marking the chat read.
    PeekChat(Option<ChatId>),
    /// Toggles author signatures and profile links on broadcast channel posts (`channels.toggleSignatures`).
    SetChannelSignatures {
        /// Target broadcast channel.
        chat: ChatId,
        /// Whether posts show author names.
        signatures_enabled: bool,
        /// Whether author signatures link to author profiles.
        profiles_enabled: bool,
    },
    /// Toggles content protection restricting forwarding and saving (`messages.toggleNoForwards`).
    SetContentProtection {
        /// Target group, supergroup, or channel.
        chat: ChatId,
        /// `true` restricts forwarding/saving content.
        protected: bool,
    },
    /// Migrates a legacy basic group into a supergroup (`messages.migrateChat`).
    MigrateGroupToSupergroup {
        /// Target basic group (`ChatId::Group`).
        chat: ChatId,
    },
    /// Creates and sends a collaborative checklist (`inputMediaTodo`, `B06`).
    CreateChecklist(crate::ChecklistDraft),
    /// Marks one checklist item complete or incomplete (`messages.toggleTodoCompleted`, `B06`).
    ToggleChecklistItem {
        /// Owning chat.
        chat: ChatId,
        /// Server message ID containing the checklist.
        message_id: i64,
        /// Target checklist task ID.
        item_id: i32,
        /// Target completion state (`true` = complete, `false` = incomplete).
        completed: bool,
    },
    /// Appends one or more tasks to a collaborative checklist (`messages.appendTodoList`, `B06`).
    AppendChecklistItems {
        /// Owning chat.
        chat: ChatId,
        /// Server message ID containing the checklist.
        message_id: i64,
        /// New task titles to append.
        items: Vec<String>,
    },
    /// Edits the title, tasks, or collaboration permissions of an outgoing checklist (`B06`).
    EditChecklist(crate::ChecklistEditDraft),
    /// Loads active/revoked invite links and pending join requests for a group or channel (`G06`).
    LoadChatInvites(ChatId),
    /// Loads the next cursor page of active or revoked invite links (`messages.getExportedChatInvites`).
    LoadMoreInviteLinks {
        /// Target group or channel.
        chat: ChatId,
        /// Whether to load the next page of revoked (`true`) or active (`false`) links.
        revoked: bool,
    },
    /// Searches Telegram's pending join requests. An empty query restores the full list.
    SearchJoinRequests {
        /// Group or channel in the open invite panel.
        chat: ChatId,
        /// Name or username to match.
        query: String,
    },
    /// Reviews requests for one invite or returns to the complete queue.
    ReviewInviteRequests {
        /// Group or channel in the open invite panel.
        chat: ChatId,
        /// An active invite from that panel. None restores all join requests.
        link: Option<String>,
    },
    /// Loads the next cursor page of pending join requests (`messages.getChatInviteImporters`).
    LoadMoreJoinRequests {
        /// Target group or channel.
        chat: ChatId,
    },
    /// Closes the active invite links and join requests modal.
    CloseChatInvites,
    /// Creates a new invite link with optional title, expiration, usage limit, or approval (`messages.exportChatInvite`).
    CreateInviteLink(crate::CreateInviteLinkSpec),
    /// Edits or revokes an existing invite link (`messages.editExportedChatInvite`).
    EditInviteLink(crate::EditInviteLinkSpec),
    /// Permanently deletes a revoked invite link (`messages.deleteExportedChatInvite`).
    DeleteRevokedInviteLink {
        /// Target group or channel.
        chat: ChatId,
        /// Exact revoked invite URL.
        link: String,
    },
    /// Approves or declines a single pending join request (`messages.hideChatJoinRequest`).
    DecideJoinRequest {
        /// Target group or channel.
        chat: ChatId,
        /// Requesting Telegram user ID.
        user_id: i64,
        /// Approve or decline decision.
        decision: crate::JoinRequestDecision,
    },
    /// Approves or declines all pending join requests, optionally scoped to one link (`messages.hideAllChatJoinRequests`).
    DecideAllJoinRequests {
        /// Queue and counts visible when the administrator confirmed.
        review: crate::JoinRequestReview,
        /// Target group or channel.
        chat: ChatId,
        /// Optional invite link filter (`None` applies to all pending requests).
        link: Option<String>,
        /// Approve or decline decision.
        decision: crate::JoinRequestDecision,
    },
    /// Refreshes synchronized frequent peers (`contacts.getTopPeers`).
    RefreshTopPeers,
    /// Requests the small photo of a frequent peer visible in empty search.
    LoadTopPeerAvatar(ChatId),
    /// Removes a single frequent peer from the server-backed ranking (`contacts.resetTopPeerRating`).
    RemoveTopPeer {
        /// Peer to remove.
        chat: ChatId,
        /// Top-peer category returned by Telegram for this entry.
        category: crate::TopPeerCategoryKind,
    },
    /// Resets every loaded frequent peer rating on the server.
    ClearAllTopPeers,
    /// Enables or disables Telegram frequent-peer suggestions (`contacts.toggleTopPeers`).
    SetTopPeersEnabled(bool),
    /// Selects and persists the default posting identity for an eligible group or channel.
    SelectSendAs {
        /// Target supergroup or channel.
        chat: ChatId,
        /// Peer identity to post as (personal account or channel).
        peer: ChatId,
    },
    /// Reloads eligible posting identities from Telegram (`channels.getSendAs`).
    RefreshSendAs(ChatId),
    /// Requests speech transcription for a voice message or round video note (`messages.transcribeAudio`).
    TranscribeAudio {
        /// Owning cloud chat.
        chat: ChatId,
        /// Target voice or round video message ID.
        message_id: i64,
    },
    /// Submits accuracy feedback for a completed transcription (`messages.rateTranscribedAudio`).
    RateTranscription {
        /// Owning cloud chat.
        chat: ChatId,
        /// Target message ID.
        message_id: i64,
        /// Positive or negative feedback.
        rating: crate::TranscriptionRating,
    },
    /// Hides the inline transcription card for a message.
    DismissTranscription {
        /// Owning chat.
        chat: ChatId,
        /// Target message ID.
        message_id: i64,
    },
    /// Translates a cloud message body or media caption (`messages.translateText`).
    TranslateMessage {
        /// Owning cloud chat.
        chat: ChatId,
        /// Target message ID.
        message_id: i64,
        /// Optional explicit target ISO language code (defaults to preference).
        to_lang: Option<String>,
    },
    /// Dismisses an active translation to restore the original message text or caption.
    DismissMessageTranslation {
        /// Owning chat.
        chat: ChatId,
        /// Target message ID.
        message_id: i64,
    },
    /// Sets the default target language code for translations.
    SetTranslationTargetLanguage(String),
    /// Adds or removes a language code from the "Do Not Translate" exclusion list.
    UpdateExcludedLanguage {
        /// ISO-639 language code (e.g. `"en"`, `"ru"`).
        lang: String,
        /// Exclude or include this language.
        action: crate::ExcludedLanguageAction,
    },
    /// Toggles whether translation actions appear in message context menus.
    SetShowTranslateButton(bool),
    /// Enables or disables translations for a specific peer (`messages.togglePeerTranslations`).
    TogglePeerTranslations {
        /// Target cloud chat.
        chat: ChatId,
        /// Enable or disable translations for this chat.
        action: crate::PeerTranslationAction,
    },
    /// Enables or disables whole-chat automatic translation for a cloud chat.
    SetChatAutoTranslate {
        /// Target cloud chat.
        chat: ChatId,
        /// Enable whole-chat live translation or restore original messages.
        mode: crate::ChatAutoTranslateMode,
    },
    /// Watches topics for a share recipient without opening or reading its history.
    /// None ends the review.
    ReviewShareForum(Option<ChatId>),
    /// Sends literal shared text without consuming the chat draft or an armed effect.
    SendSharedText {
        /// Chat and optional topic confirmed by the sender.
        target: crate::client::DraftTarget,
        /// Plain text body shared from the host OS.
        text: String,
    },
    /// Uploads a native share independently of the visible composer.
    SendSharedAttachment {
        /// Chat and optional topic confirmed by the sender.
        target: crate::client::DraftTarget,
        /// Filename reported by the content provider.
        file_name: String,
        /// MIME type of the shared content.
        mime_type: String,
        /// Bytes read from the shared file.
        bytes: Vec<u8>,
    },
    /// Batch-translates a bounded set of messages in a cloud chat (`messages.translateText`).
    TranslateChatMessages {
        /// Target cloud chat.
        chat: ChatId,
        /// Message IDs to translate together.
        message_ids: Vec<i64>,
        /// Optional explicit target ISO language code (defaults to preference).
        to_lang: Option<String>,
    },
    /// Loads exported invite links for a shareable folder (`chatlists.getExportedInvites`).
    LoadFolderInvites(i32),
    /// Creates a new shared invite link for a folder (`chatlists.exportChatlistInvite`).
    ExportFolderInvite {
        /// Target folder filter ID.
        filter_id: i32,
        /// Optional invite label (`<= 32` characters).
        title: String,
        /// Shareable chats included in the link.
        peers: Vec<ChatId>,
    },
    /// Edits an existing shared folder invite link (`chatlists.editExportedInvite`).
    EditFolderInvite {
        /// Target folder filter ID.
        filter_id: i32,
        /// Invite slug.
        slug: String,
        /// Optional replacement invite label.
        title: Option<String>,
        /// Optional replacement included chats.
        peers: Option<Vec<ChatId>>,
    },
    /// Revokes an exported folder invite link (`chatlists.deleteExportedInvite`).
    DeleteFolderInvite {
        /// Target folder filter ID.
        filter_id: i32,
        /// Invite slug to revoke.
        slug: String,
    },
    /// Previews an incoming shared folder link or slug (`chatlists.checkChatlistInvite`).
    PreviewFolderInvite(String),
    /// Joins selected chats from a previewed shared folder invite (`chatlists.joinChatlistInvite`).
    JoinFolderInvite {
        /// Invite slug.
        slug: String,
        /// Chats selected by the user to join.
        peers: Vec<ChatId>,
    },
    /// Dismisses the active shared folder invite preview modal.
    DismissFolderInvitePreview,
    /// Checks for new chats added to a joined shared folder (`chatlists.getChatlistUpdates`).
    CheckFolderUpdates(i32),
    /// Joins selected newly added chats from a shared folder update (`chatlists.joinChatlistUpdates`).
    JoinFolderUpdates {
        /// Joined shared folder filter ID.
        filter_id: i32,
        /// New chats chosen by the user to join.
        peers: Vec<ChatId>,
    },
    /// Dismisses pending updates for a joined shared folder (`chatlists.hideChatlistUpdates`).
    HideFolderUpdates(i32),
    /// Loads suggested chats to leave when leaving a shared folder (`chatlists.getLeaveChatlistSuggestions`).
    LoadLeaveFolderSuggestions(i32),
    /// Leaves a joined shared folder and optionally the selected chats (`chatlists.leaveChatlist`).
    LeaveSharedFolder {
        /// Joined shared folder filter ID.
        filter_id: i32,
        /// Selected chats to also leave.
        peers: Vec<ChatId>,
    },
    /// Loads all three account-wide notification category defaults (`Users`, `Chats`, `Broadcasts`).
    LoadAllNotifyCategories,
    /// Loads one account-wide notification category default (`account.getNotifySettings`).
    LoadNotifyCategory(crate::NotifyCategory),
    /// Opens and loads per-chat notification settings (`account.getNotifySettings`).
    LoadPeerNotifySettings(ChatId),
    /// Closes the per-chat notification settings modal.
    ClosePeerNotifySettings,
    /// Updates a loaded category default or per-chat notification override (`account.updateNotifySettings`).
    UpdateNotifySettings {
        /// Category default or specific chat.
        target: crate::NotifyTarget,
        /// Partial patch preserving untouched server fields.
        patch: crate::NotifySettingsPatch,
    },
    /// Loads custom per-chat notification exceptions for `category` (`account.getNotifyExceptions`).
    LoadNotifyExceptions(crate::NotifyCategory),
    /// Clears a single chat's custom notification exception back to its category default (`C10`).
    ResetPeerNotifyException(ChatId),
    /// Resets all notification settings and custom exceptions back to Telegram defaults (`account.resetNotifySettings`).
    ResetAllNotifySettings,
    /// Loads reaction and visible poll-vote notification settings (`account.getReactionsNotifySettings`).
    LoadReactionsNotifySettings,
    /// Updates reaction and visible poll-vote notification settings (`account.setReactionsNotifySettings`).
    UpdateReactionsNotifySettings(crate::ReactionsNotifyConfig),
    /// Loads saved custom notification sounds (`account.getSavedRingtones`, `C10`).
    LoadSavedRingtones,
    /// Request installation or a retry for a saved sound.
    InstallRingtone(i64),
    /// Return a device result to the session that requested it.
    RingtoneFinished {
        /// Original request.
        job: crate::notify_settings::RingtoneJob,
        /// Outcome from the platform.
        result: crate::notify_settings::RingtoneResult,
    },
    /// Uploads an audio clip as a custom Telegram notification sound (`account.uploadRingtone`, `C10`).
    UploadRingtone {
        /// Source audio filename.
        file_name: String,
        /// Audio MIME type (inferred from extension if empty).
        mime_type: String,
        /// Encoded audio payload bytes.
        bytes: Vec<u8>,
    },
    /// Saves or removes a custom notification sound (`account.saveRingtone`, `C10`).
    SaveRingtone {
        /// Telegram document ID.
        id: i64,
        /// Telegram document access hash.
        access_hash: i64,
        /// Telegram document file reference.
        file_reference: Vec<u8>,
        /// Whether to save or remove the ringtone.
        action: crate::RingtoneSaveAction,
    },
    /// Executes an inline reply, mark-read, or mute action triggered from a delivered OS notification (`C10`).
    HandleNotificationAction {
        /// Validated account-scoped notification destination.
        link: crate::NotificationLink,
        /// Quick action chosen by the user on the notification surface.
        action: crate::NotificationQuickAction,
    },
    /// Switches accounts for a native alert after the user confirms the destination.
    SwitchForNotificationAction {
        /// Account that displayed the confirmation.
        from: crate::AccountKey,
        /// Notification owned by a different registered account.
        link: crate::NotificationLink,
        /// Original system button or inline reply.
        action: crate::NotificationQuickAction,
    },
    /// Opens an Instant View article from cache or via `messages.getWebPage` (`B09`).
    OpenInstantView {
        /// Target article URL (may contain a `#anchor` fragment).
        url: String,
        /// Optional Telegram `WebPage.id` hint for instant cache lookup.
        page_id: Option<i64>,
        /// Optional explicit in-page anchor target to jump to.
        anchor: Option<String>,
    },
    /// Retry a failed article request without adding a second history entry.
    RetryInstantView {
        /// URL displayed on the error card. A stale action cannot reopen another article.
        url: String,
    },
    /// Navigates back to the previous article in the Instant View reader stack.
    InstantViewBack,
    /// Jumps to an in-page anchor target inside the open Instant View article.
    InstantViewJumpAnchor {
        /// Anchor name without leading `#`.
        anchor: String,
    },
    /// Closes the Instant View reader modal and clears navigation history.
    CloseInstantView,
    /// Requests a forgotten two-step password recovery email (`auth.requestPasswordRecovery`, `A03`).
    RequestPasswordRecovery,
    /// Submits a forgotten two-step password recovery code (`auth.recoverPassword`, `A03`).
    SubmitPasswordRecoveryCode {
        /// Recovery code emailed by Telegram.
        code: crate::SensitiveText,
    },
    /// Cancels forgotten password recovery and returns to password entry (`A03`).
    CancelPasswordRecovery,
    /// Loads current two-step verification settings (`account.getPassword`, `A03`).
    LoadTwoStepSettings,
    /// Creates or changes the account's two-step verification password (`A03`).
    SaveTwoStepPassword(crate::TwoStepPasswordDraft),
    /// Disables the account's two-step verification password (`A03`).
    DisableTwoStepPassword {
        /// Current two-step password required to turn off 2FA.
        current_password: crate::SensitiveText,
    },
    /// Sets or updates the two-step verification recovery email (`A03`).
    UpdateTwoStepRecoveryEmail {
        /// Current two-step password when a password is already enabled.
        current_password: Option<crate::SensitiveText>,
        /// New recovery email address.
        email: String,
    },
    /// Confirms a pending two-step recovery email (`account.confirmPasswordEmail`, `A03`).
    ConfirmTwoStepEmail {
        /// Verification code sent to the pending recovery email.
        code: crate::SensitiveText,
    },
    /// Resends the confirmation code for a pending recovery email (`account.resendPasswordEmail`, `A03`).
    ResendTwoStepEmail,
    /// Cancels a pending unconfirmed recovery email (`account.cancelPasswordEmail`, `A03`).
    CancelTwoStepEmail,
    /// Requests a verification code to move the account to a new phone number (`account.sendChangePhoneCode`, `A10`).
    SendChangePhoneCode {
        /// New phone number in international format.
        phone_number: String,
    },
    /// Resends the active phone-change verification code (`auth.resendCode`, `A10`).
    ResendChangePhoneCode,
    /// Cancels an active phone-change challenge (`auth.cancelCode`, `A10`).
    CancelChangePhoneCode,
    /// Confirms the phone number change with the delivered code (`account.changePhone`, `A10`).
    ConfirmChangePhone {
        /// Verification code entered by the user (redacted & zeroized).
        code: crate::SensitiveText,
    },
    /// Permanently deletes the Telegram account after explicit confirmation (`account.deleteAccount`, `A10`).
    DeleteAccount {
        /// Explicit confirmation phrase (`DELETE`).
        confirmation_phrase: String,
        /// Optional deletion reason sent to Telegram.
        reason: String,
        /// Optional two-step verification password (redacted & zeroized).
        password: Option<crate::SensitiveText>,
    },
    /// Opens or filters the channel/supergroup admin event log (`channels.getAdminLog`).
    OpenAdminLog {
        /// Target supergroup or broadcast channel.
        chat: ChatId,
        /// Optional text search query.
        query: String,
        /// Event category filter bitset.
        filter: crate::AdminLogFilter,
        /// Optional administrator user IDs to filter by (empty = all admins).
        admin_ids: Vec<i64>,
    },
    /// Loads the next older page of admin log events using `max_id` pagination.
    LoadMoreAdminLog {
        /// Target supergroup or broadcast channel.
        chat: ChatId,
    },
    /// Closes the admin event log modal.
    CloseAdminLog,
    /// Opens channel or supergroup statistics (`stats.getBroadcastStats` / `stats.getMegagroupStats`, `G10`).
    OpenChatStats {
        /// Target broadcast channel or supergroup.
        chat: ChatId,
    },
    /// Request read-only revenue balances for the open channel.
    LoadChannelRevenue(ChatId, crate::RevenueUnit),
    /// Closes the channel/supergroup statistics modal.
    CloseChatStats,
    /// Resolves a deferred statistics graph token (`stats.loadAsyncGraph`, `G10`).
    LoadStatsAsyncGraph {
        /// Target chart slot to populate.
        slot: crate::StatsGraphSlot,
        /// Opaque async graph token returned by Telegram.
        token: String,
    },
    /// Opens per-post statistics and public forwards (`stats.getMessageStats` + `stats.getMessagePublicForwards`, `G10`).
    OpenMessageStats {
        /// Broadcast channel containing the post.
        chat: ChatId,
        /// Server message ID of the post.
        message_id: i32,
    },
    /// Loads the next paginated slice of public forwards for the currently inspected post (`G10`).
    LoadMorePublicForwards {
        /// Broadcast channel containing the post.
        chat: ChatId,
        /// Server message ID of the post.
        message_id: i32,
    },
    /// Closes the post statistics drill-down while keeping the channel overview open.
    CloseMessageStats,
    /// Opens similar channel recommendations for a broadcast channel, or global recommended channels (`G11`).
    OpenSimilarChannels {
        /// Broadcast channel to find similar channels for, or `None` for account recommendations.
        channel: Option<ChatId>,
    },
    /// Opens the user's joined Telegram communities list (`communities.getJoinedCommunities`, `G11`).
    OpenJoinedCommunities,
    /// Opens a community detail panel and loads its linked channels, groups, and bots (`G11`).
    OpenCommunity {
        /// Target Telegram community ID.
        community_id: i64,
    },
    /// Joins or leaves a recommended channel, linked community peer, or community (`G11`).
    ToggleCommunityMembership {
        /// Target channel or community ID.
        channel_id: i64,
        /// Desired membership action (`Join` or `Leave`).
        action: ChannelMembershipAction,
    },
    /// Collapses or expands a joined community in the main dialog list (`G11`).
    SetCommunityCollapsed {
        /// Target community ID.
        community_id: i64,
        /// Desired collapse state (`Collapsed` or `Expanded`).
        state: crate::CommunityCollapseState,
    },
    /// Closes the community detail view while keeping the discovery modal open (`G11`).
    CloseCommunityDetail,
    /// Closes the similar channels & communities discovery modal (`G11`).
    CloseCommunityDiscovery,
    /// Opens the personalized channel feed on the requested tab (`feed.*`, `L836`).
    OpenChannelFeed(crate::ChannelFeedTab),
    /// Closes the personalized channel feed dialog (`L836`).
    CloseChannelFeed,
    /// Switches between My Channels and For You tabs (`feed.setSelectedTab`, `L836`).
    SelectChannelFeedTab(crate::ChannelFeedTab),
    /// Switches between Compact and Expanded post cards (`feed.setExpandedView`, `L836`).
    SetChannelFeedDensity(crate::ChannelFeedDensity),
    /// Records positive or negative feed post feedback (`feed.likePost` / `feed.dislikePost`, `L836`).
    SetFeedPostFeedback {
        /// Channel containing the post.
        chat: ChatId,
        /// Post message ID.
        msg_id: i32,
        /// Like or dislike preference.
        feedback: crate::FeedPostFeedback,
    },
    /// Toggles one personalized interest category (`feed.setInterestCategories`, `L836`).
    ToggleFeedInterestCategory(i32),
    /// Hides or restores a channel in the personalized feed (`feed.setChannelHidden`, `L836`).
    SetFeedChannelVisibility {
        /// Target broadcast channel.
        chat: ChatId,
        /// Desired visibility.
        visibility: crate::FeedChannelVisibility,
    },
    /// Loads or refreshes the active Telegram Stories tray (`stories.getAllStories`, `B04`).
    LoadStoriesTray {
        /// Whether to fetch hidden/muted stories instead of active tray stories.
        hidden: bool,
        /// Whether to paginate the next page using the cached state token.
        next_page: bool,
    },
    /// Opens the full-screen Story Viewer on a peer's stories, marking the active story read and viewed (`B04`).
    OpenStoryViewer {
        /// Peer whose stories should be opened.
        peer: ChatId,
        /// Specific story ID to focus, or `None` for the first unread story.
        story_id: Option<i32>,
    },
    /// Steps forward or backward inside the open Story Viewer (`B04`).
    StepStoryViewer {
        /// Step direction (`Previous` or `Next`).
        direction: crate::StoryStepDirection,
    },
    /// Closes the Story Viewer overlay (`B04`).
    CloseStoryViewer,
    /// Opens a live story preview. Only an explicit viewer join enters the call.
    OpenStoryBroadcast(crate::StoryBroadcast),
    /// Joins the live story shown on the preview as a listener.
    JoinStoryBroadcast(crate::StoryBroadcast),
    /// Sends or clears an emoji reaction on a story (`stories.sendReaction`, `B04`).
    ReactToStory {
        /// Story owner peer.
        peer: ChatId,
        /// Story ID.
        story_id: i32,
        /// Emoji reaction to apply, or `None` to remove reaction.
        emoji: Option<String>,
    },
    /// Replies directly to a story (`messages.sendMessage` with `InputReplyTo::Story`, `B04`).
    ReplyToStory {
        /// Story owner peer.
        peer: ChatId,
        /// Story ID.
        story_id: i32,
        /// Reply message text.
        text: String,
    },
    /// Mutes or unmutes a peer's stories (`stories.togglePeerStoriesHidden`, `B04`).
    SetPeerStoriesMuted {
        /// Target peer.
        peer: ChatId,
        /// Desired mute action (`Mute` or `Unmute`).
        action: crate::StoryMuteAction,
    },
    /// Reports a story to Telegram (`stories.report`, `B04`).
    ReportStory {
        /// Story owner peer.
        peer: ChatId,
        /// Story ID.
        story_id: i32,
        /// User-provided reason details.
        message: String,
    },
    /// Opens the Publish Story composer modal (`B05`).
    OpenStoryComposer,
    /// Opens the Story Composer targeted at a broadcast channel and checks its free quota (`G13`).
    OpenChannelStoryComposer {
        /// Target broadcast channel.
        channel: ChatId,
    },
    /// Closes the Publish Story composer modal (`B05`).
    CloseStoryComposer,
    /// Opens the Story Composer pre-populated to repost an eligible story (`L938`).
    OpenRepostStory {
        /// Original story peer.
        peer: ChatId,
        /// Original story ID.
        story_id: i32,
    },
    /// Opens the Story Composer pre-populated to repost an eligible channel post (`L938`).
    OpenRepostChannelPost {
        /// Source broadcast channel.
        chat: ChatId,
        /// Source channel post ID.
        msg_id: i32,
    },
    /// Opens the Live Story broadcast setup/active modal (`L939`).
    OpenLiveStory,
    /// Closes the Live Story broadcast modal (`L939`).
    CloseLiveStory,
    /// Starts broadcasting a live story (`stories.startLive`, `L939`).
    StartLiveStory(crate::StartLiveStoryRequest),
    /// Loads eligible comment authors for the visible live story.
    LoadLiveStoryAuthors(crate::LiveStoryTarget),
    /// Saves a sender on the selected live stream.
    SetLiveStoryAuthor {
        /// Story shown in the author picker.
        target: crate::LiveStoryTarget,
        /// Personal account or eligible channel.
        author: ChatId,
    },
    /// Posts a chat overlay comment during an active live story (`L939`).
    SendLiveStoryComment {
        /// Story shown when the author submitted the message.
        target: crate::LiveStoryTarget,
        /// Confirmed sender visible when Send was pressed.
        author: ChatId,
        /// Plain text chat overlay message.
        text: String,
    },
    /// Ends an active live story broadcast with replay preservation or discard (`L939`).
    EndLiveStory {
        /// Story shown when the broadcaster chose to end it.
        target: crate::LiveStoryTarget,
        /// Recording preference for this story only.
        action: crate::LiveStoryEndAction,
    },
    /// Uploads story media and publishes a new story (`stories.sendStory`, `B05`).
    PublishStory(Box<crate::StoryDraft>),
    /// Uploads story media and publishes a story on behalf of a broadcast channel (`G13`).
    PublishChannelStory {
        /// Target broadcast channel.
        channel: ChatId,
        /// Story media and options.
        draft: Box<crate::StoryDraft>,
    },
    /// Edits an existing story's caption and audience privacy rules (`stories.editStory`, `B05`).
    EditStory(Box<crate::StoryEditDraft>),
    /// Deletes an outgoing story (`stories.deleteStories`, `B05`).
    DeleteStory {
        /// Story owner peer.
        peer: ChatId,
        /// Story ID to delete.
        story_id: i32,
    },
    /// Pins or unpins a story in profile highlights (`stories.togglePinned`, `B05`).
    ToggleStoryHighlight {
        /// Story owner peer.
        peer: ChatId,
        /// Story ID.
        story_id: i32,
        /// Desired pin action (`Pin` or `Unpin`).
        action: crate::StoryPinAction,
    },
    /// Opens the personal Stories Archive or Profile Highlights browser (`B05`).
    OpenStoryCollection {
        /// Which collection to load (`Archive` or `Highlights`).
        kind: crate::StoryCollectionKind,
    },
    /// Closes the Stories Archive / Highlights browser (`B05`).
    CloseStoryCollection,
    /// Loads the first or next page of viewers for an outgoing story (`stories.getStoryViewsList`, `B05`).
    LoadStoryViewers {
        /// Story owner peer.
        peer: ChatId,
        /// Story ID.
        story_id: i32,
        /// Whether to load the initial page or append the next page.
        page: crate::StoryViewersPage,
    },
    /// Toggles Telegram Aggressive Anti-Spam (`channels.toggleAntiSpam`).
    SetChannelAntiSpam {
        /// Target supergroup.
        chat: ChatId,
        /// `true` enables Aggressive Anti-Spam.
        enabled: bool,
    },
    /// Reports an automated anti-spam message deletion as a false positive (`channels.reportAntiSpamFalsePositive`).
    ReportAntiSpamFalsePositive {
        /// Target supergroup.
        chat: ChatId,
        /// Deleted message ID from the admin log.
        msg_id: i32,
    },
    /// Opens group/channel moderation and loads authoritative permissions, slow mode, and participants (`G05`).
    OpenGroupModeration(ChatId),
    /// Closes the group/channel moderation modal.
    CloseGroupModeration,
    /// Loads the next paginated slice of admins, restricted, or banned participants.
    LoadMoreModerationParticipants {
        /// Target group or channel.
        chat: ChatId,
        /// Participant bucket to advance.
        kind: crate::ModerationParticipantKind,
    },
    /// Updates granular default member permissions (`messages.editChatDefaultBannedRights`).
    UpdateDefaultPermissions {
        /// Target group or supergroup.
        chat: ChatId,
        /// Complete default restriction bitset.
        restrictions: crate::MemberRestrictions,
    },
    /// Sets supergroup slow-mode interval in seconds (`channels.toggleSlowMode`).
    SetSlowMode {
        /// Target supergroup.
        chat: ChatId,
        /// Delay in seconds (`0, 10, 30, 60, 300, 900, 3600`).
        seconds: i32,
    },
    /// Promotes, edits rights/custom title, or demotes an administrator (`channels.editAdmin` / `messages.editChatAdmin`).
    EditAdminRole {
        /// Target group or channel.
        chat: ChatId,
        /// Target user ID.
        user_id: i64,
        /// Granular administrator permissions (all false demotes).
        rights: crate::AdminPermissions,
        /// Custom title shown beside the administrator's name (`0..=16` chars).
        rank: String,
    },
    /// Restricts, bans (`view_messages = true`), or unbans/unrestricts a member (`channels.editBanned`).
    EditMemberRestriction {
        /// Target supergroup or channel.
        chat: ChatId,
        /// Target user ID.
        user_id: i64,
        /// Restriction bitset and optional expiration timestamp.
        restrictions: crate::MemberRestrictions,
    },
    /// Updates a member's tag/rank (`messages.editChatParticipantRank`).
    EditMemberRank {
        /// Target group or supergroup.
        chat: ChatId,
        /// Target user ID.
        user_id: i64,
        /// Custom member tag (`0..=16` chars).
        rank: String,
    },
    /// Transfers group or channel ownership to an eligible administrator (`messages.editChatCreator`, `L798`).
    TransferGroupOwnership {
        /// Target group or channel.
        chat: ChatId,
        /// Destination administrator user ID.
        user_id: i64,
        /// Optional two-step verification password (required when account 2FA is enabled).
        password: Option<String>,
        /// Whether to remain in or leave the group after ownership transfer confirms.
        departure: crate::OwnershipTransferDeparture,
    },
    /// Checks whether a candidate account username is available (`account.checkUsername`, `D06`).
    CheckAccountUsername(String),
    /// Updates or clears the signed-in account's primary username (`account.updateUsername`, `D06`).
    UpdateAccountUsername(String),
    /// Activates or deactivates a public/collectible account username (`account.toggleUsername`, `D06`).
    TogglePublicUsername {
        /// Public username without `@`.
        username: String,
        /// Target active visibility state.
        active: bool,
    },
    /// Reorders the signed-in account's public usernames (`account.reorderUsernames`, `D06`).
    ReorderPublicUsernames(Vec<String>),
    /// Loads or paginates the signed-in account's profile photo/video history (`photos.getUserPhotos`, `D06`).
    LoadProfilePhotos {
        /// When true, fetches the next page after the currently loaded photos.
        load_more: bool,
    },
    /// Uploads a new profile photo or profile video (`photos.uploadProfilePhoto`, `D06`).
    UploadProfileMedia {
        /// Source file name.
        file_name: String,
        /// Source MIME type (image/* or video/*).
        mime_type: String,
        /// Raw image or video bytes.
        bytes: Vec<u8>,
        /// Primary avatar or public fallback avatar slot.
        visibility: crate::ProfilePhotoVisibility,
        /// Optional preview frame timestamp in seconds for profile videos.
        video_start_ts: Option<f64>,
    },
    /// Promotes an existing historical profile photo as main or public fallback (`photos.updateProfilePhoto`, `D06`).
    SetActiveProfilePhoto {
        /// Target photo ID from loaded profile photo history.
        photo_id: i64,
        /// Primary avatar or public fallback avatar slot.
        visibility: crate::ProfilePhotoVisibility,
    },
    /// Permanently deletes one or more historical profile photos (`photos.deletePhotos`, `D06`).
    DeleteProfilePhotos(Vec<i64>),
    /// Fetches authoritative archive behavior flags via `account.getGlobalPrivacySettings`.
    LoadArchiveSettings,
    /// Updates archive behavior flags via `account.setGlobalPrivacySettings` preserving untouched privacy fields.
    UpdateArchiveSettings(crate::ArchiveBehaviorPatch),
    /// Applies a timed mute snooze duration (`1h`, `8h`, `2d`, `Forever`, or `Off`) to a dialog.
    SnoozeDialog {
        /// Target cloud chat.
        chat: ChatId,
        /// Timed snooze preset.
        duration: crate::SnoozeDuration,
    },
    /// Opens or searches group/channel members and administrators with pagination (`G04`).
    SearchGroupMembers {
        /// Target group or channel.
        chat: ChatId,
        /// All members vs administrators filter.
        filter: crate::MemberSearchFilter,
        /// Search query (empty string lists default slice).
        query: String,
    },
    /// Loads the next paginated slice of members or administrators.
    LoadMoreGroupMembers {
        /// Target group or channel.
        chat: ChatId,
    },
    /// Closes the member management dialog.
    CloseGroupMembers,
    /// Invites one or more users into a group or channel (`channels.inviteToChannel` / `messages.addChatUser`).
    InviteGroupMembers {
        /// Target group or channel.
        chat: ChatId,
        /// User IDs to invite (resolved from cached `access_hash`).
        user_ids: Vec<i64>,
    },
    /// Removes a member from a group or channel (`messages.deleteChatUser` / `channels.editBanned`).
    RemoveGroupMember {
        /// Target group or channel.
        chat: ChatId,
        /// User ID to remove.
        user_id: i64,
        /// Whether to revoke message history in basic groups.
        revoke_history: bool,
    },
    /// Starts a bot with an optional deep-link `start_param` (`messages.startBot`).
    StartBot {
        /// Bot user ID.
        bot_user_id: i64,
        /// Optional bot access hash (`0` falls back to cached user record).
        bot_access_hash: i64,
        /// Target conversation (direct bot chat or group/channel).
        chat: ChatId,
        /// Optional `start_param` payload.
        start_param: String,
    },
    /// Presses an inline callback or HTML5 game button underneath a message (`messages.getBotCallbackAnswer`).
    InvokeInlineCallback {
        /// Owning chat.
        chat: ChatId,
        /// Message ID holding the inline button.
        message_id: i64,
        /// Opaque callback payload bytes (empty for game buttons).
        data: Vec<u8>,
        /// Whether this button launches a Telegram HTML5 game.
        is_game: bool,
    },
    /// Dismisses the active callback toast or modal alert.
    DismissBotCallbackFeedback,
    /// Load a receipt only for an invoice with a receipt button in the current chat.
    OpenPaymentReceipt {
        /// Chat containing the invoice.
        chat: ChatId,
        /// Invoice message ID.
        source: i64,
    },
    /// Discard the visible receipt and ignore any late response.
    ClosePaymentReceipt,
    /// Recheck the active recipient after a failed lookup or changed restriction.
    RefreshContactPolicy(ChatId),
    /// Sends a single paid text only for the reviewed recipient and amount.
    ConfirmPrivateText {
        /// Current one-use price for this chat.
        quote: crate::PrivateTextQuote,
        /// Text shown in the payment review.
        text: String,
    },
    /// Request a product photo from Telegram without opening an order.
    LoadInvoicePhoto {
        /// Current conversation.
        chat: ChatId,
        /// Message with the invoice or receipt.
        source: i64,
    },
    /// Fetch a form for an unpaid invoice after an explicit tap.
    ReviewInvoice {
        /// Invoice conversation.
        chat: ChatId,
        /// Invoice message identifier.
        source: i64,
    },
    /// Ask Telegram to validate only the fields requested by the invoice.
    CheckOrder {
        /// Review session that collected the values.
        session: u64,
        /// Values entered by the user for this request only.
        details: crate::OrderDetails,
    },
    /// Select one of the shipping options returned by the seller.
    ChooseShipping {
        /// Current review session.
        session: u64,
        /// Opaque shipping option identifier.
        id: String,
    },
    /// Clear a quote before changing order information.
    EditOrder(u64),
    /// Show the available masked payment methods for a validated order.
    ReviewSavedPayment(u64),
    /// Request a transition for one hosted payment form.
    PaymentGateway {
        /// Active checkout attempt.
        session: u64,
        /// Explicit buyer action or WebView response.
        action: crate::GatewayAction,
    },
    /// Prepare a new confirmation for this payment method.
    SelectSavedPayment {
        /// Active selection session.
        session: u64,
        /// Position in the displayed list of masked labels.
        method: usize,
    },
    /// Confirm the displayed price and payment method once.
    ConfirmSavedPayment {
        /// Fresh confirmation session for the chosen method.
        session: u64,
        /// Used only to compute the existing Telegram two-step check.
        password: crate::SensitiveText,
    },
    /// Show the final confirmation for a reviewed one-time Stars invoice.
    ReviewStarPayment(u64),
    /// Authorize the displayed Stars total for this confirmation session only.
    ConfirmStarPayment(u64),
    /// Remove an unresolved local reminder after the payer checks the provider's records.
    AcknowledgeGiveawayPayment {
        /// Currently displayed checkout generation.
        session: u64,
        /// Random ID of the reviewed giveaway order.
        order: i64,
    },
    /// Dismiss the invoice. Closing cannot cancel a submitted payment.
    CloseCheckout(u64),
    /// Dismisses the active custom reply keyboard for the given chat.
    DismissReplyKeyboard {
        /// Target chat.
        chat: ChatId,
    },
    /// Queries an inline bot (`@bot query`) for the active chat, optionally loading the next page.
    QueryInlineBot {
        /// Active chat where results will be sent.
        chat: ChatId,
        /// Target bot username (with or without leading `@`).
        bot_username: String,
        /// Inline search query text.
        query: String,
        /// Pagination offset (`""` for first page).
        offset: String,
    },
    /// Sends a chosen inline bot result into a chat (`messages.sendInlineBotResult`).
    SendInlineBotResult {
        /// Target chat.
        chat: ChatId,
        /// Query ID returned by `messages.getInlineBotResults`.
        query_id: i64,
        /// Chosen result ID.
        result_id: String,
        /// Optional message ID being replied to.
        reply_to_id: Option<i64>,
    },
    /// Clears the active inline bot query panel and drops in-flight replies.
    ClearInlineBotQuery,
    /// Loads favorite and recent stickers (`messages.getFavedStickers`, `messages.getRecentStickers`).
    LoadFavedAndRecentStickers,
    /// Adds or removes a sticker from Telegram favorites (`messages.faveSticker`).
    FaveSticker {
        /// Telegram document ID.
        doc_id: i64,
        /// Telegram document access hash.
        access_hash: i64,
        /// Current file reference bytes.
        file_reference: Vec<u8>,
        /// Favorite or unfavorite action.
        action: crate::StickerFavoriteAction,
    },
    /// Clears recent stickers on Telegram (`messages.clearRecentStickers`).
    ClearRecentStickers,
    /// Loads featured sticker packs (`messages.getFeaturedStickers`).
    LoadFeaturedStickers,
    /// Searches sticker packs by keyword (`messages.searchStickerSets`).
    SearchStickerSets(String),
    /// Installs a sticker pack (`messages.installStickerSet`).
    InstallStickerSet {
        /// Telegram sticker set ID (`0` to install by `short_name`).
        set_id: i64,
        /// Sticker set access hash.
        access_hash: i64,
        /// Fallback pack short name.
        short_name: String,
    },
    /// Uninstalls a sticker pack (`messages.uninstallStickerSet`).
    UninstallStickerSet {
        /// Telegram sticker set ID.
        set_id: i64,
        /// Sticker set access hash.
        access_hash: i64,
    },
    /// Moves an installed sticker pack up or down (`messages.reorderStickerSets`).
    MoveStickerSet {
        /// Installed sticker set ID.
        set_id: i64,
        /// Direction to move in the installed pack list.
        direction: crate::StickerSetMove,
    },
    /// Creates a new custom sticker pack (`messages.uploadMedia` + `stickers.createStickerSet`).
    CreateStickerPack(crate::CreateStickerPackDraft),
    /// Saves or removes a GIF in Telegram (`messages.saveGif`).
    SaveGif {
        /// Telegram document ID.
        doc_id: i64,
        /// Telegram document access hash.
        access_hash: i64,
        /// Current file reference bytes.
        file_reference: Vec<u8>,
        /// Save or remove action.
        action: crate::GifSaveAction,
    },
    /// Searches GIFs via `@gif` inline bot (`messages.getInlineBotResults`).
    SearchGifs {
        /// Target cloud chat context.
        chat: ChatId,
        /// Search query text.
        query: String,
        /// Pagination offset (`""` for first page).
        offset: String,
    },
    /// Sends a GIF from `@gif` inline results (`messages.sendInlineBotResult`).
    SendInlineGif {
        /// Target cloud chat.
        chat: ChatId,
        /// Inline bot query ID.
        query_id: i64,
        /// Inline result ID.
        result_id: String,
        /// Optional replied message ID.
        reply_to_id: Option<i64>,
    },
    /// Sends a view-once photo, one-time voice/video message, or timed self-destructing media (`M21`).
    SendEphemeralMedia(crate::EphemeralMediaSend),
    /// Stops voice recording and sends it as a one-time voice message without disk caching (`M21`).
    StopAndSendEphemeralVoiceRecording {
        /// Target private cloud chat.
        chat: ChatId,
        /// Expiry mode (`ViewOnce`).
        mode: crate::EphemeralMediaMode,
    },
    /// Opens an incoming view-once photo, voice, or video into the RAM-only viewer (`M21`).
    OpenEphemeralMedia {
        /// Owning chat.
        chat: ChatId,
        /// Server message ID.
        message_id: i64,
    },
    /// Closes the active ephemeral media viewer and expires it if already viewed (`M21`).
    CloseEphemeralMedia,
    /// Marks one-time voice or video playback finished, expiring and purging RAM bytes (`M21`).
    FinishEphemeralPlayback {
        /// Owning chat.
        chat: ChatId,
        /// Server message ID.
        message_id: i64,
    },
    /// Updates playback progress (`0.0..=1.0`) for an active one-time voice or video message (`M21`).
    UpdateEphemeralPlaybackProgress {
        /// Owning chat.
        chat: ChatId,
        /// Server message ID.
        message_id: i64,
        /// Normalized playback progress (`0.0..=1.0`).
        progress: f32,
    },
    /// Loads available message effects from Telegram (`messages.getAvailableEffects`, `C08`).
    LoadMessageEffects,
    /// Request a visible sticker from the current message effects catalog.
    LoadEffectPreview(i64),
    /// Request the animation for this playback when its chat is visible.
    LoadEffectAnimation(u64),
    /// Finish this playback if a newer request has not replaced it.
    FinishMessageEffect(u64),
    /// Arms or clears a free message effect for the next outgoing message in a private chat (`C08`).
    SelectMessageEffect(Option<i64>),
    /// Replays the animated effect burst on a message bubble (`C08`).
    ReplayMessageEffect {
        /// Owning chat.
        chat: ChatId,
        /// Message ID carrying the effect.
        message_id: i64,
        /// Server effect ID.
        effect_id: i64,
    },
    /// Sends an interactive Telegram dice message (`InputMediaDice`, `C08`).
    SendDice {
        /// Target cloud chat.
        chat: ChatId,
        /// Dice emoticon (`🎲`, `🎯`, `🏀`, `⚽`, `🎳`, `🎰`).
        emoticon: String,
        /// Optional replied message ID.
        reply_to_id: Option<i64>,
    },
    /// Resolve the custom emoji in a visible cloud message.
    LoadInlineEmoji {
        /// Chat that contains the message.
        chat: ChatId,
        /// Telegram document IDs from visible emoji spans.
        documents: Vec<i64>,
    },
    /// Loads installed and featured custom emoji packs (`C08`).
    LoadCustomEmojiPacks,
    /// Searches custom emoji packs by query (`messages.searchEmojiStickerSets`, `C08`).
    SearchCustomEmojiPacks {
        /// Search query text.
        query: String,
    },
    /// Searches custom emojis matching a base emoticon (`messages.searchCustomEmoji`, `C08`).
    SearchCustomEmojiByEmoticon {
        /// Base emoticon (e.g. `"🔥"`).
        emoticon: String,
    },
    /// Installs a discovered custom emoji pack (`messages.installStickerSet`, `C08`).
    InstallCustomEmojiPack {
        /// Sticker set ID (`0` to install by `short_name`).
        set_id: i64,
        /// Sticker set access hash.
        access_hash: i64,
        /// Public pack short name.
        short_name: String,
    },
    /// Removes an installed custom emoji pack (`messages.uninstallStickerSet`, `C08`).
    UninstallCustomEmojiPack {
        /// Sticker set ID.
        set_id: i64,
        /// Sticker set access hash.
        access_hash: i64,
    },
    /// Requests Telegram Website/Bot Login confirmation metadata (`messages.requestUrlAuth`).
    RequestBotUrlAuth(crate::UrlAuthTarget),
    /// Confirms and accepts an active bot login prompt (`messages.acceptUrlAuth`).
    AcceptBotUrlAuth(crate::UrlAuthDecision),
    /// Cancels and closes an active bot login prompt.
    CancelBotUrlAuth,
    /// Opens the requested-peer selection dialog for a bot keyboard button (`B03`).
    OpenBotRequestedPeerPicker(crate::RequestedPeerRequest),
    /// Submits explicitly confirmed peers to a bot (`messages.sendBotRequestedPeer`).
    SubmitBotRequestedPeers(Vec<ChatId>),
    /// Closes the requested-peer selection dialog without sharing any peer.
    CloseBotRequestedPeerPicker,
    /// Opens a Telegram Game modal, loading its high scores and launch URL (`B03`).
    OpenBotGame {
        /// Chat hosting the game message.
        chat: ChatId,
        /// Game message ID.
        message_id: i64,
    },
    /// Refreshes high scores for the currently open Telegram Game (`messages.getGameHighScores`).
    RefreshBotGameScores,
    /// Submits a score update for the currently open Telegram Game (`messages.setGameScore`).
    SubmitBotGameScore(crate::GameScoreUpdate),
    /// Shares the current Telegram Game score summary into `target_chat`.
    ShareBotGameScore {
        /// Destination chat to receive the shared score message.
        target_chat: ChatId,
    },
    /// Closes the active Telegram Game modal.
    CloseBotGame,
    /// Loads emoji keyword languages, emoji/sticker categories, and active language dictionary (`B08`).
    LoadEmojiSuggestionsCatalog {
        /// Preferred BCP-47 / Telegram language codes (e.g. `["en", "ru"]`).
        lang_codes: Vec<String>,
    },
    /// Switches the active emoji keyword dictionary language (`messages.getEmojiKeywords`).
    SelectEmojiSuggestionLanguage {
        /// Language code to activate.
        lang_code: String,
    },
    /// Searches emojis and matching stickers by keyword (`B08`).
    SearchEmojiAndStickers {
        /// Keyword or emoji query.
        query: String,
    },
    /// Selects a free emoji or sticker category and loads matching stickers (`B08`).
    SelectEmojiCategory {
        /// Whether this category comes from emoji or sticker groups.
        kind: crate::EmojiSuggestionCategoryKind,
        /// Category display title.
        title: String,
    },
    /// Clears active emoji/sticker suggestion filters.
    ClearEmojiSuggestionsFilter,
    /// Loads per-network automatic media download rules from Telegram (`account.getAutoDownloadSettings`).
    LoadAutoDownloadSettings,
    /// Selects the active network profile (`Wi-Fi`, `Cellular`, or `Roaming`) for auto-download gating.
    SetActiveNetwork(crate::NetworkKind),
    /// Changes one automatic playback choice for this account on this device.
    SetMediaAutoplay(crate::AutoplayMedia),
    /// Saves automatic download rules for one network profile (`account.saveAutoDownloadSettings`).
    SaveAutoDownloadRules {
        /// Target network profile.
        network: crate::NetworkKind,
        /// Updated size limits and preload toggles.
        rules: crate::AutoDownloadRuleSet,
    },
    /// Resets all persisted local data usage totals to zero.
    ResetDataUsage,
    /// Updates the automatic age-based eviction policy for locally cached media and prunes old blobs.
    SetCacheRetention(crate::CacheRetention),
    /// Sets or removes a category default or a single chat exception.
    SetCacheException {
        /// The cloud conversation or category whose cached media is affected.
        scope: crate::CacheScope,
        /// An explicit interval or none to inherit the parent interval.
        retention: Option<crate::CacheRetention>,
    },
    /// Immediately prunes locally cached media blobs older than the active retention window.
    PruneExpiredCache,
    /// Adds a validated MTProto or SOCKS5 proxy configuration (`X05`).
    AddProxy(crate::ProxyDraft),
    /// Removes a saved proxy configuration by local ID.
    RemoveProxy(u64),
    /// Selects a saved proxy as active.
    SelectProxy(u64),
    /// Enables or disables proxy routing globally.
    SetUseProxy(crate::ProxyEnableAction),
    /// Switches the active network profile (`Wi-Fi` / `Cellular` / `Roaming`) for per-network proxy rules.
    SetProxyNetworkProfile(crate::ProxyNetworkProfile),
    /// Runs a cooperative non-blocking TCP connectivity probe against a saved proxy.
    ProbeProxy(u64),
    /// Runs live connection diagnostics (`help.getNearestDc` RTT and DC info).
    RunConnectionDiagnostics,
    /// Resets stale DC authorization key and salt, reconnecting visibly via a fresh handshake.
    RecoverStaleAccess,
    /// Starts a cooperative local account data export (`JSON` or `HTML`, `E10`).
    StartAccountDataExport(crate::AccountExportOptions),
    /// Cancels an active local account data export job.
    CancelAccountDataExport,
    /// Applies the platform outcome only to the matching archive.
    FinishArchiveSave(crate::client::ArchiveSave, crate::client::ArchiveOutcome),
    /// Checks a chat transcript and destination peer for Telegram history import (`E10`).
    CheckHistoryImport(crate::HistoryImportDraft),
    /// Confirms and uploads a checked chat transcript to initialize and start import.
    ConfirmHistoryImport,
    /// Cancels an active or pending chat history import.
    CancelHistoryImport,
    /// Updates global accent theme, text scale, reduced motion, or reduced transparency (`X02`).
    UpdateAppearancePrefs(crate::AppearancePrefsUpdate),
    /// Loads Telegram's available cloud/gradient wallpaper catalog (`account.getWallPapers`).
    LoadWallpapersCatalog,
    /// Applies or reverts a per-chat local or Telegram server wallpaper (`messages.setChatWallPaper`).
    SetChatWallpaper {
        /// Target conversation.
        chat: ChatId,
        /// Local or cloud wallpaper update or revert action.
        action: crate::ChatWallpaperAction,
    },
    /// Sets or clears a chat's Telegram chat theme emoticon (`messages.setChatTheme`).
    SetChatThemeEmoticon {
        /// Target conversation.
        chat: ChatId,
        /// Theme emoticon (`None` clears the chat theme).
        emoticon: Option<String>,
    },
    /// Loads Telegram's available UI language list (`langpack.getLanguages`).
    LoadLanguages,
    /// Switches the active interface language and downloads its langpack (`langpack.getLangPack`).
    SelectLanguage {
        /// Telegram / BCP-47 language code (e.g. `"en"`, `"ru"`, `"ar"`).
        lang_code: String,
    },
    /// Refreshes the active language pack incrementally (`langpack.getDifference`).
    RefreshLangPack,
    /// Sets the preferred 24-hour or 12-hour clock format.
    SetClockFormat(crate::ClockFormat),
    /// Loads attachment-menu Mini App bots (`messages.getAttachMenuBots`).
    LoadAttachMenuBots,
    /// Installs or removes a bot in the chat attachment menu (`messages.toggleBotInAttachMenu`).
    ToggleAttachMenuBot {
        /// Target bot user ID.
        bot_id: i64,
        /// Install (with write-access consent) or remove action.
        action: crate::AttachMenuToggleAction,
    },
    /// Fetch Telegram's regional verification policy.
    CheckAgePolicy,
    /// Request a fresh policy and message for a user-selected spoiler.
    RevealRestricted {
        /// Source conversation.
        chat: ChatId,
        /// Source message.
        message_id: i64,
    },
    /// Continue from the displayed bot and minimum age.
    AcceptAgeCheck,
    /// Dismiss the verification prompt and retire pending launches.
    CancelAgeCheck,
    /// Reload server policy after the active verification bot signals completion.
    AgeCheckEvent(i64),
    /// Opens the explicit Mini App launch permission prompt (validating URL & free-only rules).
    PromptMiniAppLaunch(crate::MiniAppLaunchRequest),
    /// Confirms the active permission prompt and launches the Mini App via Telegram RPC.
    ConfirmMiniAppLaunch(crate::WriteAccessConsent),
    /// Cancels the active Mini App permission prompt without launching.
    CancelMiniAppPrompt,
    /// Requests closing the active Mini App (prompts for confirmation when close guard is enabled).
    RequestCloseMiniApp,
    /// Confirms closing the active Mini App and discards session state.
    ConfirmCloseMiniApp,
    /// Cancels a pending Mini App close confirmation prompt.
    CancelCloseMiniApp,
    /// Updates the close confirmation guard on the active Mini App session.
    SetMiniAppCloseGuard(crate::MiniAppCloseGuard),
    /// Extends the active Mini App session (`messages.prolongWebView`).
    ProlongMiniAppSession,
    /// Minimizes the active Mini App into the docked switcher without discarding its state.
    MinimizeMiniApp,
    /// Restores a minimized Mini App by index, minimizing any currently active Mini App first.
    RestoreMiniApp {
        /// Zero-based index inside [`crate::MiniAppsState::minimized_sessions`].
        index: usize,
    },
    /// Dismisses one minimized Mini App by index without affecting other open sessions.
    DismissMinimizedMiniApp {
        /// Zero-based index inside [`crate::MiniAppsState::minimized_sessions`].
        index: usize,
    },
    /// Loads the account's registered passkeys (`account.getPasskeys`).
    LoadPasskeys,
    /// Requests passkey registration options from Telegram (`account.initPasskeyRegistration`).
    InitPasskeyRegistration,
    /// Completes passkey registration with an authenticator credential (`account.registerPasskey`).
    RegisterPasskey(crate::PasskeyRegistrationCredential),
    /// Cancels an active passkey registration challenge without committing.
    CancelPasskeyRegistration,
    /// Deletes a registered passkey by credential ID (`account.deletePasskey`).
    DeletePasskey {
        /// Passkey credential identifier to remove.
        id: String,
    },
    /// Requests pre-auth passkey login options (`auth.initPasskeyLogin`).
    InitPasskeyLogin,
    /// Completes pre-auth passkey sign-in with an authenticator assertion (`auth.finishPasskeyLogin`).
    FinishPasskeyLogin(crate::PasskeyLoginAssertion),
    /// Cancels an active pre-auth passkey sign-in challenge.
    CancelPasskeyLogin,
    /// Opens the Telegram Passport secure document vault (`account.getAllSecureValues`).
    OpenPassport,
    /// Closes the Telegram Passport vault and request review dialog.
    ClosePassport,
    /// Unlocks the Telegram Passport master secret using the user's cloud password.
    UnlockPassport {
        /// User password used to derive/decrypt the Passport master secret.
        password: String,
    },
    /// Encrypts and saves one Telegram Passport document or detail entry (`account.saveSecureValue`).
    SavePassportValue {
        /// Category of the Passport record.
        kind: crate::PassportValueKind,
        /// Populated structured fields for the record.
        fields: Box<crate::PassportFieldValues>,
    },
    /// Deletes a stored Telegram Passport value (`account.deleteSecureValue`).
    DeletePassportValue {
        /// Category of the Passport record to remove.
        kind: crate::PassportValueKind,
    },
    /// Opens a Telegram Passport third-party bot authorization request (`account.getAuthorizationForm`).
    OpenPassportAuthRequest(Box<crate::PassportAuthRequest>),
    /// Encrypts credentials for the requesting bot and approves sharing (`account.acceptAuthorization`).
    AcceptPassportAuthorization,
    /// Dismisses the pending Telegram Passport bot authorization request without sharing data.
    DismissPassportAuthForm,
    /// Opens an inline rich document reader and fetches the full body via `messages.getRichMessage` if partial.
    OpenRichDocument {
        /// Chat containing the message.
        chat: ChatId,
        /// Target message ID.
        message_id: i64,
    },
    /// Closes the active inline rich document reader.
    CloseRichDocument,
    /// Opens the rich document & editable message buttons composer (for new or existing message).
    OpenRichComposer {
        /// Target cloud chat.
        chat: ChatId,
        /// Existing outgoing message ID to edit, or `None` to send a new rich document.
        edit_message_id: Option<i64>,
    },
    /// Closes the rich document composer without sending.
    CloseRichComposer,
    /// Sends a new Markdown rich document with plain-text fallback and optional inline buttons.
    SendRichDocument(crate::RichDocumentDraft),
    /// Edits an existing outgoing message's rich document content, entities, and inline buttons.
    EditRichDocument {
        /// Target cloud chat.
        chat: ChatId,
        /// Existing outgoing message ID to update.
        message_id: i64,
        /// Updated rich document & inline buttons draft.
        draft: crate::RichDocumentDraft,
    },
    /// Opens the multi-photo/video album composer for a cloud chat (`M01`).
    OpenAlbumComposer {
        /// Destination cloud chat.
        chat: ChatId,
    },
    /// Opens an album for the exact chat or topic shown in the composer.
    ComposeAlbum {
        /// Chat and optional topic at the time of the action.
        target: crate::client::DraftTarget,
        /// Original message or selected excerpt, independent of the text draft.
        reply: Option<crate::DraftReply>,
    },
    /// Detaches the displayed reply while retaining the album and the chat draft.
    ClearAlbumReply {
        /// Destination of the open composer.
        chat: ChatId,
        /// Reply shown when the user chose Remove.
        reply: crate::DraftReply,
    },
    /// Closes the album composer and discards queued items.
    CloseAlbumComposer,
    /// Saves changes to a paused album and returns to the conversation without sending.
    KeepAlbumForLater,
    /// Adds one photo or video item to the album composer (at most 10 items).
    AddAlbumItem {
        /// Destination cloud chat.
        chat: ChatId,
        /// Original filename.
        file_name: String,
        /// MIME type (`image/*` or `video/*`).
        mime_type: String,
        /// Raw media payload bytes.
        bytes: Vec<u8>,
        /// Optional per-item Markdown caption.
        caption: String,
        /// Spoiler cover setting for this item.
        spoiler: crate::AlbumSpoilerMode,
    },
    /// Keep an original document in the album editor until explicit approval.
    AddAlbumFile {
        /// Original picker destination.
        chat: ChatId,
        /// Original filename.
        file_name: String,
        /// File content type.
        mime_type: String,
        /// Unmodified content.
        bytes: Vec<u8>,
        /// Optional per-document caption.
        caption: String,
    },
    /// Reorders an item up or down inside the album preview.
    MoveAlbumItem {
        /// Composer item ID.
        item_id: u64,
        /// Target move direction.
        direction: crate::AlbumMoveDirection,
    },
    /// Removes an item from the album composer.
    RemoveAlbumItem {
        /// Composer item ID.
        item_id: u64,
    },
    /// Updates the Markdown caption of a specific album item.
    UpdateAlbumItemCaption {
        /// Composer item ID.
        item_id: u64,
        /// Updated caption string.
        caption: String,
    },
    /// Updates the spoiler overlay setting for a specific album item.
    SetAlbumItemSpoiler {
        /// Composer item ID.
        item_id: u64,
        /// Desired spoiler mode.
        spoiler: crate::AlbumSpoilerMode,
    },
    /// Sets caption placement above or below the album grid (`invert_media`).
    SetAlbumCaptionPosition(crate::AlbumCaptionPosition),
    /// Sets normal or silent album delivery (`silent`).
    SetAlbumSendSilence(crate::AlbumSendSilence),
    /// Changes delivery for the open album without starting an upload.
    SetAlbumSchedule {
        /// Destination that opened the picker.
        chat: ChatId,
        /// A date or presence condition. None restores immediate delivery.
        date: Option<crate::ScheduleDate>,
    },
    /// Selects or removes the effect on the current private album.
    SetAlbumEffect {
        /// Original picker destination. A late choice cannot change another chat.
        chat: ChatId,
        /// Catalog ID, or None for a plain album.
        effect_id: Option<i64>,
    },
    /// Uploads all queued items via `messages.uploadMedia` and sends them as one album (`messages.sendMultiMedia`).
    SendAlbum,
    /// Approve one current media review by its ID. Expired reviews cannot start an upload.
    ConfirmAlbumPayment(i64),
    /// Return to editing without uploading or clearing the selected items.
    CancelAlbumPayment(i64),
    /// Opens a broadcast channel's direct-messages monoforum inbox and loads its threads (`G09`).
    OpenChannelDirectInbox {
        /// Target broadcast channel.
        channel: ChatId,
    },
    /// Closes the channel direct-messages inbox modal.
    CloseChannelDirectInbox,
    /// Enables or disables free channel direct messages (`channels.updatePaidMessagesPrice` with 0 Stars).
    SetChannelInboxPermission {
        /// Target broadcast channel.
        channel: ChatId,
        /// Free inbox permission state.
        permission: crate::ChannelInboxPermission,
    },
    /// Opens a subscriber's thread inside the active channel direct-messages inbox.
    OpenChannelDirectThread {
        /// Subscriber or sender peer inside the monoforum.
        peer: ChatId,
    },
    /// Rechecks the signed-in subscriber's current price without sending.
    RefreshChannelMessagePrice,
    /// Sends exactly one subscriber message after explicit price confirmation.
    ConfirmChannelMessage {
        /// Original quote shown on the confirmation screen.
        quote: crate::ChannelMessageQuote,
        /// The reviewed message.
        text: String,
    },
    /// Sends a direct message or free suggested post into a channel inbox thread.
    SendChannelDirectMessage {
        /// Subscriber peer inside the monoforum.
        peer: ChatId,
        /// Markdown message or post body.
        text: String,
        /// Regular direct message or free suggested post.
        kind: crate::ChannelDirectMessageKind,
    },
    /// Approves or rejects a free pending suggested post (`messages.toggleSuggestedPostApproval`).
    ReviewSuggestedPost {
        /// Suggested post message ID in the monoforum.
        msg_id: i32,
        /// Approve (with optional schedule) or reject (with optional comment).
        decision: crate::SuggestedPostDecision,
    },
    /// Opens the group welcome messages & ephemeral posts panel and loads templates (`ephemeral.getWelcomeMessages`).
    OpenGroupEphemeralPanel {
        /// Target group or supergroup.
        chat: ChatId,
    },
    /// Closes the group welcome & ephemeral posts panel.
    CloseGroupEphemeralPanel,
    /// Sends a new group welcome template or temporary ephemeral post (`ephemeral.sendMessage`).
    SendEphemeralPost(crate::EphemeralPostDraft),
    /// Edits an existing welcome message or temporary ephemeral post (`ephemeral.editMessage`).
    EditEphemeralPost {
        /// Existing ephemeral message ID.
        msg_id: i32,
        /// Updated draft content and interactive buttons.
        draft: crate::EphemeralPostDraft,
    },
    /// Deletes a single group welcome message (`ephemeral.deleteWelcomeMessage`).
    DeleteWelcomeMessage {
        /// Target group.
        chat: ChatId,
        /// Welcome message ID.
        msg_id: i32,
    },
    /// Deletes all welcome messages for a group (`ephemeral.deleteAllWelcomeMessages`).
    DeleteAllWelcomeMessages {
        /// Target group.
        chat: ChatId,
    },
    /// Deletes a temporary ephemeral group post (`ephemeral.deleteMessage`).
    DeleteTemporaryEphemeralPost {
        /// Target group.
        chat: ChatId,
        /// Temporary post ID.
        msg_id: i32,
        /// Recipient user ID (defaults to self when `None`).
        receiver_user_id: Option<i64>,
    },
    /// Invokes an interactive callback button on an ephemeral group message (`ephemeral.getCallbackAnswer`).
    InvokeEphemeralCallback {
        /// Target group.
        chat: ChatId,
        /// Ephemeral message ID.
        msg_id: i32,
        /// Raw callback payload bytes.
        data: Vec<u8>,
    },
    /// Switches the active signed-in session to another locally stored account (`A05`).
    SwitchAccount(crate::AccountKey),
    /// Enters the cancelable "Add Account" onboarding flow without signing out active accounts (`A05`).
    StartAddAccount,
    /// Cancels an in-progress "Add Account" onboarding flow and returns to the prior account (`A05`).
    CancelAddAccount,
    /// Signs out one specific account independently and clears only its local stores (`A05`).
    SignOutAccount(crate::AccountKey),
    /// Selects or cancels a reply on the open cloud draft.
    SetDraftReply {
        /// Chat or forum topic that owns the draft.
        target: crate::client::DraftTarget,
        /// Parent message with the optional selected excerpt.
        reply: Option<AttachmentReply>,
    },
    /// Updates and syncs the link-preview preference (`no_webpage` / `invert_media`) for a draft (`M04`).
    SetDraftPreviewPreference {
        /// Target chat or forum topic draft.
        target: crate::client::DraftTarget,
        /// Desired link-preview preference.
        preference: crate::DraftPreviewPreference,
    },
    /// Records the discovered wearable companion link availability and connected watch peers.
    UpdateWatchCompanionPeers {
        /// Whether the platform provides a wearable companion transport.
        availability: crate::WatchLinkAvailability,
        /// Connected watch devices returned by `cranpose_services::wearable_peers`.
        peers: Vec<crate::WatchPeerSummary>,
    },
    /// Enables or pauses automatic phone-to-watch chat and unread syncing.
    SetWatchSyncMode(crate::WatchSyncMode),
    /// Replaces the customizable quick-reply presets synced to paired watches.
    SetWatchQuickReplies(Vec<String>),
    /// Builds and queues a fresh watch snapshot push for off-thread delivery.
    SyncWatchCompanion,
    /// Reports completion of an off-thread wearable sync push.
    CompleteWatchSync {
        /// Sequence number of the completed [`crate::WatchPushRequest`].
        seq: u64,
        /// Number of watch peers that accepted the sync packet.
        delivered_peers: usize,
        /// Transport error, if delivery failed.
        error: Option<String>,
    },
    /// Handles an incoming message sent from a paired watch companion.
    HandleWatchIncoming {
        /// Originating watch peer ID.
        peer: String,
        /// Wearable message path (`/crangram/watch/v1/...`).
        path: String,
        /// Raw wire payload bytes.
        data: Vec<u8>,
    },
    /// Sets the local launch tab or clears the override to follow Telegram’s order.
    SetDefaultLaunchFolder(Option<i32>),
    /// Switches the forum topic navigation layout (`L775`).
    SetForumTopicLayout(ForumTopicLayout),
    /// Requests, consents to, or reverses sharing restrictions in a 1:1 private chat (`messages.toggleNoForwards`, `L166`).
    TogglePrivateNoForwards {
        /// Private 1:1 user chat.
        chat: ChatId,
        /// Desired restriction state (`true` = disable sharing/forwarding, `false` = allow).
        enabled: bool,
        /// Optional pending consent request message ID being accepted or declined.
        request_msg_id: Option<i32>,
    },
    /// Assigns, reassigns, or unassigns a checklist task to a chat member (`L480`).
    AssignChecklistItem {
        /// Target cloud chat containing the checklist message.
        chat: ChatId,
        /// Server message ID of the checklist message.
        message_id: i64,
        /// Stable task item ID within the checklist.
        item_id: i32,
        /// Display name or `@username` of the assigned member (`None` to unassign).
        assignee_name: Option<String>,
    },
    /// Sends a reply anchored to a specific checklist task ID (`inputReplyToMessage.todo_item_id`, `L481`).
    SendChecklistItemReply {
        /// Target cloud chat.
        chat: ChatId,
        /// Server message ID of the parent checklist message.
        reply_to_msg_id: i64,
        /// Stable task item ID within the checklist.
        todo_item_id: i32,
        /// Reply message text.
        text: String,
        /// Delivery mode (Normal / Silent / Scheduled).
        delivery: SendDeliveryMode,
    },
    /// Triggers synchronized interactive emoji playback for both participants (`sendMessageEmojiInteraction`, `L506`).
    TriggerInteractiveEmoji {
        /// Target cloud chat.
        chat: ChatId,
        /// Standalone interactive emoji message ID.
        message_id: i64,
        /// Emoji string being tapped.
        emoticon: String,
    },
    /// Grants or revokes an independent Mini App file, location, or motion permission (`L912`).
    SetMiniAppDevicePermission {
        /// Target Mini App bot user ID.
        bot_id: i64,
        /// Device or attachment capability being updated.
        feature: crate::MiniAppDeviceFeature,
        /// Independent grant/revoke decision.
        decision: crate::MiniAppPermissionDecision,
    },
    /// Opens the delegated bot management dialog and loads `bots.getAdminedBots` (`L1130`).
    OpenBotManagement,
    /// Closes the delegated bot management dialog and re-masks revealed tokens (`L1130`).
    CloseBotManagement,
    /// Refreshes the list of owned and delegated bots (`bots.getAdminedBots`, `L1130`).
    LoadManagedBots,
    /// Creates a new delegated bot (`bots.createBot`, `L1130`).
    CreateDelegatedBot(crate::CreateDelegatedBotRequest),
    /// Edits a managed bot's display name, about bio, and description (`bots.setBotInfo`, `L1130`).
    UpdateBotProfile(crate::UpdateBotProfileRequest),
    /// Updates granular bot permissions including guest chat and bot-to-bot mode (`bots.setBotSettings`, `L1128`-`L1131`).
    UpdateBotPermissions(crate::UpdateBotPermissionsRequest),
    /// Reveals or revokes/rotates a managed bot API token (`bots.exportBotToken`, `L1130`).
    ManageBotToken {
        /// Target managed bot user ID.
        bot_id: i64,
        /// Whether to reveal or revoke and rotate the token.
        action: crate::BotTokenAction,
    },
    /// Re-masks a revealed bot token in memory (`L1130`).
    HideBotToken {
        /// Target managed bot user ID.
        bot_id: i64,
    },
    /// Assigns or clears an automated group moderator guard bot (`channels.toggleJoinRequest`, `L1131`).
    AssignGuardBot(crate::AssignGuardBotRequest),
    /// Opens the AI text editing dialog preloaded with selected/draft text (`L1132`).
    OpenAiTextEditor {
        /// Selected or full composer text to edit.
        text: String,
    },
    /// Closes the AI text editing dialog without modifying the composer draft (`L1132`).
    CloseAiTextEditor,
    /// Runs `messages.composeMessageWithAI` on the selected text (`L1132`).
    RunAiTextEdit(crate::AiEditRequest),
    /// Cancels an in-flight AI text edit request and preserves original text (`L1132`).
    CancelAiTextEdit,
    /// Opens the post or article summarization sheet with full original text retained (`L1133`).
    OpenTextSummary {
        /// Target channel post or article.
        target: crate::SummaryTarget,
        /// Original text retained locally for immediate fallback/toggle access.
        original_text: String,
    },
    /// Closes the post or article summarization sheet (`L1133`).
    CloseTextSummary,
    /// Dispatches `messages.summarizeText` after explicit user confirmation (`L1133`).
    RunTextSummary {
        /// Optional target ISO language code.
        to_lang: Option<String>,
        /// Optional tone hint.
        tone: Option<String>,
    },
    /// Switches the summary sheet between Summary and Original view (`L1133`).
    SetSummaryViewMode(crate::SummaryViewMode),
}
