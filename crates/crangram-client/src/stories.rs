//! Telegram Stories tray, full-screen viewer, replies/reactions/read/mute/reporting (`B04`),
//! plus publishing, editing, audience controls, expiration, archive, highlights, and viewer lists (`B05`).

use crate::{ChatId, SharedBytes};

/// Supported story expiration durations `(seconds, short_label)`.
pub const STORY_EXPIRATION_PRESETS: &[(i32, &str)] = &[
    (21_600, "6h"),
    (43_200, "12h"),
    (86_400, "24h"),
    (172_800, "48h"),
];

/// Default expiration duration for free accounts (24 hours).
pub const DEFAULT_STORY_PERIOD_SECS: i32 = 86_400;

/// Default page size for `stories.getStoryViewsList`.
pub const STORY_VIEWS_PAGE_LIMIT: i32 = 30;

/// Default page size for `stories.getStoriesArchive` and `stories.getPinnedStories`.
pub const STORY_COLLECTION_PAGE_LIMIT: i32 = 30;

/// Maximum story media upload size accepted by the client (32 MiB).
pub const MAX_STORY_MEDIA_BYTES: usize = 32 * 1024 * 1024;

/// Audience visibility rule for publishing or editing a story.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum StoryAudience {
    /// Visible to everyone (`inputPrivacyValueAllowAll`).
    #[default]
    Everyone,
    /// Visible to contacts only (`inputPrivacyValueAllowContacts`).
    Contacts,
    /// Visible to close friends only (`inputPrivacyValueAllowCloseFriends`).
    CloseFriends,
    /// Visible to explicitly selected user IDs (`inputPrivacyValueAllowUsers`).
    SelectedContacts(Vec<i64>),
}

/// Kind of media attached to a story item.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StoryMediaKind {
    /// Still photo story.
    #[default]
    Photo,
    /// Video story.
    Video,
    /// A live stream linked to this story, independent of the publisher's regular call.
    Live(crate::GroupCallRef),
    /// Other or unsupported media kind.
    Other,
}

/// Navigation direction inside the active story viewer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StoryStepDirection {
    /// Move to the previous story (or previous peer in the tray).
    Previous,
    /// Move to the next story (or next peer in the tray, closing at the end).
    Next,
}

/// Desired mute/hide state for a peer's stories (`stories.togglePeerStoriesHidden`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StoryMuteAction {
    /// Hide/mute this peer's stories from the main tray.
    Mute,
    /// Restore this peer's stories to the main tray.
    Unmute,
}

impl StoryMuteAction {
    /// Returns whether this action hides the peer's stories.
    #[must_use]
    pub const fn is_hidden(self) -> bool {
        matches!(self, Self::Mute)
    }
}

/// Desired highlight pin state for a story (`stories.togglePinned`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StoryPinAction {
    /// Pin the story to profile highlights.
    Pin,
    /// Remove the story from profile highlights.
    Unpin,
}

impl StoryPinAction {
    /// Returns whether this action pins the story.
    #[must_use]
    pub const fn is_pinned(self) -> bool {
        matches!(self, Self::Pin)
    }
}

/// Story collection browser mode (`B05`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StoryCollectionKind {
    /// Expired and active personal stories archive (`stories.getStoriesArchive`).
    Archive,
    /// Profile pinned highlights (`stories.getPinnedStories`).
    Highlights,
}

/// Pagination mode for `stories.getStoryViewsList`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StoryViewersPage {
    /// Fetch the first page of viewers, replacing existing rows.
    FirstPage,
    /// Fetch the next page using `next_offset`, appending unique rows.
    NextPage,
}

/// Normalized movable caption placement on a story canvas (`0..=1000`, `L937`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StoryCaptionPosition {
    /// Horizontal center in permille (`50..=950`, default `500`).
    pub x_permille: u16,
    /// Vertical center in permille (`50..=950`, default `820`).
    pub y_permille: u16,
}

impl Default for StoryCaptionPosition {
    fn default() -> Self {
        Self {
            x_permille: 500,
            y_permille: 820,
        }
    }
}

impl StoryCaptionPosition {
    /// Moves the caption by `(dx, dy)` permille, clamped inside safe story bounds.
    #[must_use]
    pub fn nudged(self, dx: i16, dy: i16) -> Self {
        let next_x = (i32::from(self.x_permille) + i32::from(dx)).clamp(50, 950) as u16;
        let next_y = (i32::from(self.y_permille) + i32::from(dy)).clamp(50, 950) as u16;
        Self {
            x_permille: next_x,
            y_permille: next_y,
        }
    }
}

/// Interactive URL sticker overlay (`mediaAreaUrl`, `L937`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoryLinkOverlay {
    /// Target HTTPS/HTTP URL.
    pub url: String,
    /// Horizontal center in permille (`0..=1000`).
    pub x_permille: u16,
    /// Vertical center in permille (`0..=1000`).
    pub y_permille: u16,
}

/// Suggested reaction sticker overlay (`mediaAreaSuggestedReaction`, `L937`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoryReactionOverlay {
    /// Standard emoji reaction (for example `🔥` or `❤️`).
    pub emoji: String,
    /// Dark badge styling flag (`mediaAreaSuggestedReaction.dark`).
    pub dark: bool,
    /// Flipped sticker orientation (`mediaAreaSuggestedReaction.flipped`).
    pub flipped: bool,
    /// Horizontal center in permille (`0..=1000`).
    pub x_permille: u16,
    /// Vertical center in permille (`0..=1000`).
    pub y_permille: u16,
}

/// Background music track attached to a story (`stories.sendStory.music`, `L937`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoryMusicOverlay {
    /// Track title.
    pub title: String,
    /// Artist / performer display name.
    pub performer: String,
    /// Optional Telegram audio document ID when sourced from a cloud audio track.
    pub document_id: Option<i64>,
    /// Telegram document access hash when `document_id` is present.
    pub access_hash: i64,
    /// Telegram document file reference when `document_id` is present.
    pub file_reference: Vec<u8>,
}

/// Editable story overlays: movable caption, URL link, music, and reaction sticker (`L937`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StoryOverlays {
    /// Movable caption placement on the story frame.
    pub caption_pos: StoryCaptionPosition,
    /// Optional clickable URL link overlay (`mediaAreaUrl`).
    pub link: Option<StoryLinkOverlay>,
    /// Optional reaction sticker overlay (`mediaAreaSuggestedReaction`).
    pub reaction: Option<StoryReactionOverlay>,
    /// Optional music track overlay (`music`).
    pub music: Option<StoryMusicOverlay>,
}

/// Source attribution for a reposted story or channel post (`L938`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StoryRepostSource {
    /// Reposted from another user's or channel's story (`fwd_from_id` + `fwd_from_story`).
    Story {
        /// Original author peer.
        peer: ChatId,
        /// Original story ID.
        story_id: i32,
        /// Display name of the original story author.
        author_name: String,
        /// Whether the original story was marked protected (`noforwards`).
        noforwards: bool,
    },
    /// Reposted from a broadcast channel post (`inputMediaAreaChannelPost`).
    ChannelPost {
        /// Source broadcast channel peer.
        channel: ChatId,
        /// Source post message ID.
        msg_id: i32,
        /// Source channel display title.
        channel_title: String,
        /// Short excerpt of the channel post.
        excerpt: String,
        /// Whether the channel or post had content protection (`noforwards`) enabled.
        protected: bool,
    },
}

impl StoryRepostSource {
    /// Human-readable source attribution displayed in composer and viewer.
    #[must_use]
    pub fn attribution_label(&self) -> String {
        match self {
            Self::Story {
                author_name,
                story_id,
                ..
            } => format!("Reposted from {author_name} (Story #{story_id})"),
            Self::ChannelPost {
                channel_title,
                msg_id,
                ..
            } => format!("Reposted from {channel_title} (Post #{msg_id})"),
        }
    }

    /// Returns `true` when source protection blocks reposting.
    #[must_use]
    pub const fn is_protected(&self) -> bool {
        match self {
            Self::Story { noforwards, .. } => *noforwards,
            Self::ChannelPost { protected, .. } => *protected,
        }
    }
}

/// End behavior when closing an active live story broadcast (`L939`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LiveStoryEndAction {
    /// End the live broadcast and keep a replay story on the profile.
    SaveReplay,
    /// End and remove the live broadcast without keeping a replay.
    Discard,
}

/// Parameters for launching a live story broadcast (`stories.startLive`, `L939`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StartLiveStoryRequest {
    /// Optional caption shown on the live story card.
    pub caption: String,
    /// Audience visibility rules (`Everyone`, `Contacts`, `CloseFriends`, `SelectedContacts`).
    pub audience: StoryAudience,
    /// Whether viewers may post live chat overlay comments.
    pub messages_enabled: bool,
    /// Whether to stream via external RTMP software (`rtmp_stream: true`).
    pub rtmp_stream: bool,
    /// Whether to pin the replay to profile highlights.
    pub pinned: bool,
    /// Whether to protect the broadcast from forwarding/saving.
    pub noforwards: bool,
}

/// Telegram identifies a live story by its story ID and its own video stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct LiveStoryTarget {
    /// Story ID in the publishing account.
    pub id: i32,
    /// Stream from the story's video media.
    pub call: crate::GroupCallRef,
}

/// Server-confirmed state of a live story and its recording.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LiveStoryPhase {
    /// Waiting for the owner's video stream.
    Starting,
    /// The story has a stream for messages and end actions.
    Live,
    /// Telegram has yet to confirm the stop request.
    Ending,
    /// The call ended. The recording has yet to arrive.
    Processing,
    /// Telegram replaced the stream with a recording.
    Replay,
    /// The stream ended. Telegram has yet to confirm removal.
    Removing,
    /// Telegram removed the story.
    Removed,
}

/// Active live story broadcast session with audience, chat overlay, and replay state (`L939`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LiveStorySession {
    /// Author choices and confirmed identity for this stream only.
    pub authors: crate::SendAsState,
    /// Free comment limits shared with public video chats.
    pub comment_policy: crate::LiveCommentPolicy,
    /// Owning peer (`Self` user or managed channel).
    pub peer: ChatId,
    /// Original story and stream. A room open in another view cannot supply these.
    pub target: Option<LiveStoryTarget>,
    /// Live story caption.
    pub caption: String,
    /// Audience visibility rules.
    pub audience: StoryAudience,
    /// Whether viewer chat overlay comments are enabled.
    pub messages_enabled: bool,
    /// Whether the broadcast uses RTMP ingest.
    pub rtmp_stream: bool,
    /// Current broadcast or recording state.
    pub phase: LiveStoryPhase,
    /// Whether Telegram has yet to respond to a moderator action.
    pub moderating: bool,
    /// Whether a comment is awaiting acknowledgement.
    pub sending: bool,
    /// Last confirmed comment submission in this story.
    pub sent: Option<i64>,
    /// Viewer chat overlay messages shown during the live story.
    pub comments: Vec<crate::GroupCallCommentItem>,
}

/// One decoded Telegram story (`StoryItem`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoryEntry {
    /// Story ID unique within `peer`.
    pub id: i32,
    /// Owning user or channel peer.
    pub peer: ChatId,
    /// Publish timestamp (Unix seconds).
    pub date: i32,
    /// Expiration timestamp (Unix seconds).
    pub expire_date: i32,
    /// Optional caption text.
    pub caption: String,
    /// Media category, including a call reference while live.
    pub media_kind: StoryMediaKind,
    /// Short media description shown when full bytes are unavailable.
    pub media_summary: String,
    /// Inline stripped JPEG thumbnail bytes when available.
    pub thumbnail: Option<SharedBytes>,
    /// Whether this story is pinned to profile highlights.
    pub pinned: bool,
    /// Whether content protection (no forwarding/saving) is enabled.
    pub noforwards: bool,
    /// Whether this story was edited after publishing.
    pub edited: bool,
    /// Whether this story was published by the logged-in user.
    pub outgoing: bool,
    /// Audience visibility category.
    pub audience: StoryAudience,
    /// Total view count, when reported.
    pub views_count: i32,
    /// Total forward count, when reported.
    pub forwards_count: i32,
    /// Total reaction count, when reported.
    pub reactions_count: i32,
    /// Emoji reaction currently sent by the logged-in user, if any.
    pub sent_reaction: Option<String>,
    /// Editable story overlays (movable caption, link, music, reaction sticker, `L937`).
    pub overlays: StoryOverlays,
    /// Original attribution when reposted from another story or channel post (`L938`).
    pub repost_source: Option<StoryRepostSource>,
}

/// Exact stream displayed by an incoming story card.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct StoryBroadcast {
    /// Story publisher, independent of the viewer identity.
    pub peer: ChatId,
    /// Story and call selected together.
    pub target: LiveStoryTarget,
    /// Telegram's expiration time for this story in Unix seconds.
    pub expires: i32,
}

impl StoryEntry {
    /// Returns a listener destination only for incoming live media.
    #[must_use]
    pub fn broadcast(&self) -> Option<StoryBroadcast> {
        let StoryMediaKind::Live(call) = self.media_kind else {
            return None;
        };
        if self.outgoing
            || self.id <= 0
            || !matches!(self.peer, ChatId::User(_) | ChatId::Channel(_))
        {
            return None;
        }
        Some(StoryBroadcast {
            peer: self.peer,
            target: LiveStoryTarget { id: self.id, call },
            expires: self.expire_date,
        })
    }
}

/// One peer ring in the horizontal Stories tray.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PeerStoriesTrayItem {
    /// Owning user or channel ID.
    pub peer: ChatId,
    /// Display name of the peer.
    pub title: String,
    /// Optional public username without `@`.
    pub username: Option<String>,
    /// Deterministic avatar palette bucket (`0..8`).
    pub avatar_color: u8,
    /// Highest story ID already read by the logged-in user.
    pub max_read_id: i32,
    /// Whether this peer's stories are muted/hidden.
    pub muted: bool,
    /// Whether this peer is the logged-in user.
    pub is_self: bool,
    /// Ordered list of active stories for this peer.
    pub stories: Vec<StoryEntry>,
}

impl PeerStoriesTrayItem {
    /// The current incoming stream, even when earlier photos remain unread.
    /// Opening the card is separate from joining the broadcast.
    #[must_use]
    pub fn live_story(&self) -> Option<StoryBroadcast> {
        if self.is_self {
            return None;
        }
        self.stories
            .iter()
            .filter_map(StoryEntry::broadcast)
            .filter(|story| story.peer == self.peer)
            .max_by_key(|story| story.target.id)
    }

    /// Returns whether this peer has at least one unread story.
    #[must_use]
    pub fn has_unread(&self) -> bool {
        self.stories.iter().any(|s| s.id > self.max_read_id)
    }
}

/// One viewer row returned by `stories.getStoryViewsList`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoryViewerRow {
    /// Viewer's Telegram user ID.
    pub user_id: i64,
    /// Resolved viewer display name.
    pub display_name: String,
    /// View timestamp (Unix seconds).
    pub viewed_at: i32,
    /// Emoji reaction left by this viewer, if any.
    pub reaction: Option<String>,
    /// Whether this viewer is blocked.
    pub blocked: bool,
}

/// Paginated viewer list state for an outgoing story (`B05`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoryViewersState {
    /// Owning peer.
    pub peer: ChatId,
    /// Inspected story ID.
    pub story_id: i32,
    /// True while loading the initial page.
    pub loading: bool,
    /// True while loading a subsequent page.
    pub loading_more: bool,
    /// Optional error message.
    pub error: Option<String>,
    /// Total views reported by Telegram.
    pub views_count: i32,
    /// Total forwards reported by Telegram.
    pub forwards_count: i32,
    /// Total reactions reported by Telegram.
    pub reactions_count: i32,
    /// Loaded viewer entries across fetched pages.
    pub viewers: Vec<StoryViewerRow>,
    /// Pagination cursor for loading more viewers.
    pub next_offset: Option<String>,
}

/// Payload for publishing a new personal story (`stories.sendStory`, `B05`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoryDraft {
    /// Raw photo or video bytes to upload.
    pub media_bytes: Vec<u8>,
    /// Filename with extension (e.g. `"story.jpg"` or `"clip.mp4"`).
    pub file_name: String,
    /// MIME type (e.g. `"image/jpeg"` or `"video/mp4"`).
    pub mime_type: String,
    /// Optional caption text (supports Markdown formatting).
    pub caption: String,
    /// Audience privacy rule.
    pub audience: StoryAudience,
    /// Expiration lifetime in seconds (`21600`, `43200`, `86400`, `172800`).
    pub period_secs: i32,
    /// Pin immediately to profile highlights.
    pub pinned: bool,
    /// Protect story content from forwarding and saving.
    pub noforwards: bool,
    /// Movable caption, URL link, music, and reaction sticker overlays (`L937`).
    pub overlays: StoryOverlays,
    /// Optional eligible story or channel message being reposted (`L938`).
    pub repost_source: Option<StoryRepostSource>,
}

/// Read-only channel story publishing quota and boost level status (`G13`).
///
/// Paid boosts and giveaway purchases are never initiated by CranGram; this structure surfaces
/// existing server permissions, remaining free story slots, and boost status read-only.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChannelStoryQuota {
    /// Target broadcast channel.
    pub channel: ChatId,
    /// Display title of the target channel.
    pub channel_title: String,
    /// True while `stories.canSendStory` / `premium.getBoostsStatus` are in flight.
    pub loading: bool,
    /// Whether the logged-in admin has permission and remaining story slots to publish.
    pub can_post: bool,
    /// Remaining story slots reported by `stories.canSendStory` (`0` when exhausted or unknown).
    pub remaining_count: i32,
    /// Current channel boost level reported by `premium.getBoostsStatus`.
    pub level: i32,
    /// Current channel boost count.
    pub boosts: i32,
    /// Boost count required for the next level, if any.
    pub next_level_boosts: Option<i32>,
    /// Public `t.me/boost/...` link that members can use in official clients (read-only).
    pub boost_url: Option<String>,
    /// Optional permission or server error explanation.
    pub error: Option<String>,
}

/// Internal upload metadata kept on [`crate::media::UploadPayload::StoryMedia`] until upload finishes.
#[derive(Clone, Debug)]
pub struct StoryPublishUpload {
    /// Sequence guard for cancellation/disconnect.
    pub seq: u64,
    /// Target broadcast channel (`None` publishes to the user's own profile).
    pub target_peer: Option<ChatId>,
    /// Whether uploaded file is a video rather than a still photo.
    pub is_video: bool,
    /// MIME type for video document upload.
    pub mime_type: String,
    /// File name.
    pub file_name: String,
    /// Caption text.
    pub caption: String,
    /// Audience rule.
    pub audience: StoryAudience,
    /// Expiration period in seconds.
    pub period_secs: i32,
    /// Pin to highlights.
    pub pinned: bool,
    /// Protect story content from forwarding and saving.
    pub noforwards: bool,
    /// Movable caption, link, music, and reaction overlays (`L937`).
    pub overlays: StoryOverlays,
    /// Optional eligible story or channel post being reposted (`L938`).
    pub repost_source: Option<StoryRepostSource>,
    /// Client correlation random ID.
    pub random_id: i64,
}

/// Payload for editing an existing story's caption, audience, and overlays (`stories.editStory`, `B05`, `L937`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoryEditDraft {
    /// Owning peer (`ChatId::User(self_id)` or managed channel).
    pub peer: ChatId,
    /// Story ID to edit.
    pub story_id: i32,
    /// Updated caption text.
    pub caption: String,
    /// Updated audience visibility.
    pub audience: StoryAudience,
    /// Updated story overlays (caption position, link, music, reaction sticker).
    pub overlays: StoryOverlays,
}

/// State of the full-screen Story Viewer overlay (`B04` + `B05`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActiveStoryViewer {
    /// A saved profile or archive entry opened independently of the active tray.
    pub saved: Option<PeerStoriesTrayItem>,
    /// Peer whose stories are currently shown.
    pub peer: ChatId,
    /// Index into that peer's `stories` vector.
    pub story_index: usize,
    /// True while a direct reply to this story is in flight.
    pub reply_sending: bool,
    /// True after a report for this story was confirmed.
    pub report_submitted: bool,
    /// Optional open viewer list for an outgoing story.
    pub viewers: Option<StoryViewersState>,
}

impl ActiveStoryViewer {
    /// Resolves the displayed row without mixing saved stories into the unread tray.
    #[must_use]
    pub fn source<'a>(
        &'a self,
        peers: &'a [PeerStoriesTrayItem],
    ) -> Option<&'a PeerStoriesTrayItem> {
        self.saved
            .as_ref()
            .or_else(|| peers.iter().find(|row| row.peer == self.peer))
    }
}

/// Complete snapshot slice for Telegram Stories (`B04` + `B05`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StoriesState {
    /// True while `stories.getAllStories` is in flight.
    pub tray_loading: bool,
    /// Optional tray loading error.
    pub tray_error: Option<String>,
    /// Pagination state token returned by Telegram.
    pub tray_state_token: Option<String>,
    /// Whether more tray pages are available.
    pub has_more_tray: bool,
    /// Peers currently shown in the Stories tray.
    pub peers: Vec<PeerStoriesTrayItem>,
    /// Active full-screen viewer overlay, if open.
    pub viewer: Option<ActiveStoryViewer>,
    /// Whether the Publish Story composer modal is open.
    pub composer_open: bool,
    /// Broadcast channel targeted by the open Story Composer, or `None` for personal stories (`G13`).
    pub composer_target: Option<ChatId>,
    /// Checked story quota & read-only boost status for `composer_target` (`G13`).
    pub channel_quota: Option<ChannelStoryQuota>,
    /// True while uploading media or awaiting `stories.sendStory`.
    pub publishing: bool,
    /// Optional error message while publishing or editing a story.
    pub publish_error: Option<String>,
    /// Monotonic counter bumped on successful story publish so UI resets draft fields.
    pub publish_completed_seq: u64,
    /// Open Archive or Highlights collection sheet, if any.
    pub collection_open: Option<StoryCollectionKind>,
    /// True while loading Archive or Highlights.
    pub collection_loading: bool,
    /// Optional error loading Archive or Highlights.
    pub collection_error: Option<String>,
    /// Loaded archived stories (`stories.getStoriesArchive`).
    pub archive_stories: Vec<StoryEntry>,
    /// Loaded profile highlight stories (`stories.getPinnedStories`).
    pub highlight_stories: Vec<StoryEntry>,
    /// True while a story edit/delete/pin/mute/report mutation is in flight.
    pub action_busy: bool,
    /// Transient confirmation banner for story operations.
    pub status_message: Option<String>,
    /// Pending repost source attached to the open Story Composer (`L938`).
    pub pending_repost: Option<StoryRepostSource>,
    /// Whether the Live Story broadcast modal is open (`L939`).
    pub live_story_open: bool,
    /// Active or recently ended live story broadcast session (`L939`).
    pub live_story: Option<LiveStorySession>,
}

/// Validates a story draft before uploading media (`B05`).
///
/// # Errors
///
/// Returns a static message if media bytes are empty, exceed [`MAX_STORY_MEDIA_BYTES`], or use an
/// unsupported expiration period.
pub fn validate_story_draft(draft: &StoryDraft) -> Result<(), &'static str> {
    if draft.media_bytes.is_empty() {
        return Err("Select a photo or video before publishing a story");
    }
    if draft.media_bytes.len() > MAX_STORY_MEDIA_BYTES {
        return Err("Story media exceeds the 32 MiB limit");
    }
    if !STORY_EXPIRATION_PRESETS
        .iter()
        .any(|(secs, _)| *secs == draft.period_secs)
    {
        return Err("Choose a valid story expiration duration (6h, 12h, 24h, or 48h)");
    }
    Ok(())
}
