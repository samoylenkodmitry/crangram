//! Group calls, voice chats, invitation links, scheduled rooms, raise hand, host moderation (`C01`),
//! and live broadcasts with viewer mode, screen sharing, recording indicators, and stream replay (`C02`).

use crate::ChatId;

/// Telegram group call / live broadcast handle (`inputGroupCall`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct GroupCallRef {
    /// Telegram group call ID.
    pub id: i64,
    /// Telegram group call access hash.
    pub access_hash: i64,
}

/// Room kind distinguishing interactive group calls from channel live broadcasts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GroupCallKind {
    /// Interactive group voice/video chat.
    #[default]
    VoiceChat,
    /// Channel live broadcast (RTMP or audience livestream).
    LiveStream,
    /// Viewer of a single-publisher live story.
    LiveStory,
    /// Standalone end-to-end encrypted conference call created via a shareable link.
    Conference,
}

impl GroupCallKind {
    /// Human-readable badge label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::VoiceChat => "Voice Chat",
            Self::LiveStream => "Live Broadcast",
            Self::LiveStory => "Live Story",
            Self::Conference => "Encrypted Conference",
        }
    }
}

/// Role chosen when joining an active group call or live broadcast.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GroupCallJoinMode {
    /// Join as a speaking participant (respecting room `join_muted` policy).
    #[default]
    Speaker,
    /// Join in listen-only / broadcast viewer mode (muted, camera stopped).
    ListenerViewer,
}

/// Media path selected for this participant by the main connection update.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GroupCallMediaMode {
    /// Interactive audio and video.
    WebRtc,
    /// Telegram sends individual participant streams.
    ParticipantStreams,
    /// Telegram sends one combined program.
    Rtmp,
}

/// Host or self moderation action applied to a participant (`phone.editGroupCallParticipant`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GroupCallParticipantAction {
    /// Mute this participant (or self).
    Mute,
    /// Unmute self (when permitted).
    Unmute,
    /// Allow a listener/raised-hand participant to unmute themselves (host action).
    AllowSelfUnmute,
    /// Raise local hand to request speaking permission.
    RaiseHand,
    /// Lower local hand.
    LowerHand,
    /// Adjust participant playback volume percentage (`0..=200`, where `100` is normal).
    SetVolume(i32),
}

/// Orientation selected for recorded video streams in `phone.toggleGroupCallRecord`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VideoOrientation {
    /// Landscape video recording.
    Landscape,
    /// Portrait video recording.
    Portrait,
}

/// Recording start/stop command (`phone.toggleGroupCallRecord`, `C02`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GroupCallRecordAction {
    /// Start recording audio only with an optional recording title.
    StartAudio {
        /// Optional title shown for the saved recording.
        title: Option<String>,
    },
    /// Start recording video + audio with explicit orientation.
    StartVideo {
        /// Optional title shown for the saved recording.
        title: Option<String>,
        /// Video aspect orientation.
        orientation: VideoOrientation,
    },
    /// Stop active recording.
    Stop,
}

/// Screen sharing action for one call visit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GroupCallScreenShareAction {
    /// Ask the OS for permission to share the screen.
    Start,
    /// Stop sharing screen presentation stream.
    Stop,
}

/// Whether new joiners start muted (`phone.toggleGroupCallSettings`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JoinMutedPolicy {
    /// New joiners may speak immediately.
    SpeakFreely,
    /// New joiners enter muted until approved by a host.
    JoinMuted,
}

/// Whether in-room messages are allowed (`phone.toggleGroupCallSettings`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoomMessagesPolicy {
    /// Allow room text messages.
    Enabled,
    /// Disable room text messages.
    Disabled,
}

/// Host room settings update (`phone.toggleGroupCallSettings`, free settings only).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GroupCallSettingsAction {
    /// Toggle whether new participants join muted.
    SetJoinMuted(JoinMutedPolicy),
    /// Toggle whether room text messages are enabled.
    SetMessagesEnabled(RoomMessagesPolicy),
    /// Revoke and regenerate the room's invite hash.
    ResetInviteLink,
}

/// Permission level encoded into an exported group call invite link (`phone.exportGroupCallInvite`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GroupCallInviteScope {
    /// Invite link for listeners / viewers.
    Listeners,
    /// Invite link granting speaker self-unmute permission.
    Speakers,
}

/// Reminder subscription toggle for a scheduled group call (`phone.toggleGroupCallStartSubscription`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScheduledReminderAction {
    /// Subscribe to a start notification when the scheduled room begins.
    Subscribe,
    /// Unsubscribe from the start notification.
    Unsubscribe,
}

/// Participant row inside an active group call or live broadcast.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GroupCallParticipantView {
    /// Participant peer identifier.
    pub peer: ChatId,
    /// Resolved participant display name.
    pub display_name: String,
    /// Telegram WebRTC SSRC identifier.
    pub source: i32,
    /// Whether this row represents the signed-in account.
    pub is_self: bool,
    /// Whether the participant is currently muted.
    pub muted: bool,
    /// Whether the participant is permitted to unmute themselves.
    pub can_self_unmute: bool,
    /// Whether the local user muted this participant locally.
    pub muted_by_you: bool,
    /// Raise-hand priority timestamp/rating when hand is raised.
    pub raise_hand_rating: Option<i64>,
    /// Playback volume percentage (`0..=200`; `100` is 100%).
    pub volume_percent: i32,
    /// Whether the participant has an active camera video stream.
    pub has_video: bool,
    /// Publisher endpoint for an unpaused camera in a scaled broadcast.
    pub camera_endpoint: Option<String>,
    /// Publisher endpoint for an unpaused screen presentation.
    pub presentation_endpoint: Option<String>,
    /// Whether the participant is sharing their screen (`presentation`).
    pub is_screen_sharing: bool,
    /// Unix timestamp of last detected speech activity.
    pub active_date: Option<i32>,
}

/// Telegram's active limits for public video chat and live story overlays.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LiveCommentPolicy {
    /// Maximum Unicode scalar count in a free comment, if supplied by Telegram.
    pub characters: Option<u32>,
    /// Time from the server message date until the overlay disappears.
    pub lifetime_secs: Option<u32>,
}

impl LiveCommentPolicy {
    /// Reports the current and permitted lengths when a trimmed draft exceeds the limit.
    #[must_use]
    pub fn overflow(self, text: &str) -> Option<(usize, u32)> {
        let limit = self.characters?;
        let length = text.trim().chars().count();
        (length > limit as usize).then_some((length, limit))
    }
}

/// Live stream comment message (`groupCallMessage`, `L884`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GroupCallCommentItem {
    /// Telegram group call message ID.
    pub id: i32,
    /// Author peer identifier.
    pub sender_peer: ChatId,
    /// Resolved display name of the author.
    pub sender_name: String,
    /// Unix timestamp in seconds.
    pub date: i32,
    /// Comment text body.
    pub text: String,
    /// Whether the comment was sent by a room administrator.
    pub from_admin: bool,
    /// Optional Telegram Stars highlight amount shown read-only when sent by another viewer.
    pub paid_stars: Option<i64>,
}

impl GroupCallCommentItem {
    /// The author may remove this comment without administrator privileges.
    #[must_use]
    pub fn is_by(&self, viewer: Option<ChatId>) -> bool {
        viewer == Some(self.sender_peer)
    }
}

/// Stream which displayed a comment when moderation was requested.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LiveCommentSource {
    /// Public video chat or broadcast.
    Room(GroupCallRef),
    /// The publisher's live story.
    Story(crate::LiveStoryTarget),
}

/// Scope explicitly selected in the moderation review.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LiveCommentScope {
    /// Only the reviewed comment.
    Single,
    /// All comments from that participant in the same stream.
    Participant,
}

/// Review bound to the message and participant the moderator saw.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LiveCommentRemoval {
    /// Original stream, including the story ID where applicable.
    pub source: LiveCommentSource,
    /// Comment that opened the review.
    pub message_id: i32,
    /// Original author, checked again when the request is submitted.
    pub author: ChatId,
    /// One message or every message from the participant.
    pub scope: LiveCommentScope,
    /// Whether the moderator also requested a spam report.
    pub moderation: GroupCallCommentModeration,
}

/// Moderation scope applied when deleting live stream comments (`phone.deleteGroupCallMessages`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GroupCallCommentModeration {
    /// Remove the selected comments from the room overlay.
    #[default]
    DeleteOnly,
    /// Remove the selected comments and report them as spam.
    DeleteAndReportSpam,
}

impl GroupCallCommentModeration {
    /// Returns whether `report_spam` should be set on `phone.deleteGroupCallMessages`.
    #[must_use]
    pub const fn report_spam(self) -> bool {
        matches!(self, Self::DeleteAndReportSpam)
    }
}

/// Action requested for `phone.getGroupCallStreamRtmpUrl` (`L885`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RtmpUrlAction {
    /// Fetch the current RTMP ingest server URL and stream key.
    #[default]
    Fetch,
    /// Revoke the active stream key and issue a fresh key.
    Revoke,
}

impl RtmpUrlAction {
    /// Returns whether `revoke` should be set on `phone.getGroupCallStreamRtmpUrl`.
    #[must_use]
    pub const fn revoke(self) -> bool {
        matches!(self, Self::Revoke)
    }
}

/// Visibility state of an RTMP stream key inside the external broadcast panel (`L885`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RtmpKeyVisibility {
    /// Mask the stream key in UI text so screen shares and screenshots never expose it.
    #[default]
    Masked,
    /// Explicitly show the plaintext stream key to the broadcaster.
    Revealed,
}

/// External RTMP broadcast configuration returned by `phone.getGroupCallStreamRtmpUrl` (`L885`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GroupCallRtmpConfig {
    /// RTMP server URL (for example `rtmps://dc4-1.rtmp.t.me/s/`).
    pub url: String,
    /// Identifies the current request across refreshes and panel visits.
    pub revision: u64,
    /// True after Telegram has provided a key. Snapshots never contain the key.
    pub key_ready: bool,
    /// Current visibility setting (`Masked` by default).
    pub visibility: RtmpKeyVisibility,
    /// Whether `phone.getGroupCallStreamRtmpUrl` is currently in flight.
    pub loading: bool,
    /// Number of times the broadcaster revoked/rotated the stream key in this session.
    pub revoked_count: u32,
}

/// The room and request from which a broadcast control was opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RtmpTarget {
    /// Telegram call reference.
    pub call: GroupCallRef,
    /// Owner of the broadcast.
    pub chat: ChatId,
    /// Current credentials, absent until the first request.
    pub revision: Option<u64>,
}

/// Purpose of a current-host lookup.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RtmpField {
    /// Copy the server URL.
    Server,
    /// Copy on an explicit tap while the field remains masked.
    CopyKey,
    /// Read for display only after a successful Reveal action.
    VisibleKey,
}

/// Live broadcast / replay stream channel metadata (`groupCallStreamChannel`, `C02`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GroupCallStreamChannelView {
    /// Telegram stream channel ID.
    pub channel: i32,
    /// Telegram chunk time scale (`1000 / 2^scale` ms per segment).
    pub scale: i32,
    /// Latest available segment timestamp in milliseconds.
    pub last_timestamp_ms: i64,
}

/// Active or scheduled group call / live broadcast room snapshot (`C01`, `C02`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActiveGroupCall {
    /// Owning group or channel chat ID (`None` for standalone conference links).
    pub chat: Option<ChatId>,
    /// Owning chat display title.
    pub chat_title: String,
    /// Telegram `InputGroupCall` handle.
    pub call_ref: GroupCallRef,
    /// Voice chat vs live broadcast.
    pub kind: GroupCallKind,
    /// Optional room title (defaults to chat title when empty).
    pub title: String,
    /// Total participant/viewer count reported by Telegram.
    pub participants_count: i32,
    /// Whether the signed-in user has joined this room.
    pub joined: bool,
    /// Mode used when joining (`Speaker` vs `ListenerViewer`).
    pub join_mode: GroupCallJoinMode,
    /// Selected by the server for the joined session, independent of host settings.
    pub media_mode: Option<GroupCallMediaMode>,
    /// Local WebRTC source ID used for `leaveGroupCall`.
    pub self_source: i32,
    /// Whether local microphone is currently muted.
    pub self_muted: bool,
    /// Whether local hand is raised.
    pub self_hand_raised: bool,
    /// Whether new joiners enter muted.
    pub join_muted: bool,
    /// Whether this account can moderate/manage the room.
    pub can_manage: bool,
    /// Whether in-room messages are enabled.
    pub messages_enabled: bool,
    /// Scheduled start Unix timestamp when the room has not started yet.
    pub schedule_date: Option<i32>,
    /// Whether this account subscribed to the scheduled start alert.
    pub schedule_subscribed: bool,
    /// Unix timestamp when host recording began (`Some` shows the live REC indicator).
    pub record_start_date: Option<i32>,
    /// Whether active recording includes video.
    pub record_video_active: bool,
    /// Whether this broadcast uses an external RTMP stream.
    pub rtmp_stream: bool,
    /// Whether listeners are hidden (broadcast viewer mode).
    pub listeners_hidden: bool,
    /// Exported invite link (`t.me/...`), if loaded or exported.
    pub invite_link: Option<String>,
    /// Loaded participant list.
    pub participants: Vec<GroupCallParticipantView>,
    /// Pagination cursor for `phone.getGroupParticipants`.
    pub participants_next_offset: String,
    /// Telegram data center that serves the stream of the current room.
    pub stream_dc_id: Option<i16>,
    /// Available live/replay stream channels from `phone.getGroupCallStreamChannels`.
    pub stream_channels: Vec<GroupCallStreamChannelView>,
    /// Selected replay timestamp in milliseconds (`None` = live edge).
    pub replay_timestamp_ms: Option<i64>,
    /// Live stream comments displayed in the room overlay (`L884`).
    pub comments: Vec<GroupCallCommentItem>,
    /// External RTMP broadcaster configuration (`L885`).
    pub rtmp: Option<GroupCallRtmpConfig>,
    /// Latest participant list version reported by Telegram.
    pub version: i32,
}

impl ActiveGroupCall {
    /// Returns the current RTMP controls for hosts of an eligible broadcast.
    #[must_use]
    pub fn rtmp_target(&self) -> Option<RtmpTarget> {
        if !self.can_manage
            || matches!(
                self.kind,
                GroupCallKind::Conference | GroupCallKind::LiveStory
            )
            || (self.kind != GroupCallKind::LiveStream && !self.rtmp_stream)
        {
            return None;
        }
        let chat = self.chat?;
        if !matches!(chat, ChatId::Group(_) | ChatId::Channel(_)) {
            return None;
        }
        Some(RtmpTarget {
            call: self.call_ref,
            chat,
            revision: self.rtmp.as_ref().map(|cfg| cfg.revision),
        })
    }

    /// Whether a joined viewer can start playback from this room.
    #[must_use]
    pub fn can_watch_broadcast(&self) -> bool {
        self.joined
            && self.schedule_date.is_none()
            && self.stream_dc_id.is_some()
            && match self.media_mode {
                Some(GroupCallMediaMode::Rtmp) => self.live_edge_ms().is_some(),
                Some(GroupCallMediaMode::ParticipantStreams) => true,
                Some(GroupCallMediaMode::WebRtc) | None => false,
            }
    }

    /// Whether stream discovery or replay applies to this connection.
    #[must_use]
    pub fn has_broadcast_timeline(&self) -> bool {
        match self.media_mode {
            Some(GroupCallMediaMode::Rtmp) => true,
            Some(GroupCallMediaMode::ParticipantStreams | GroupCallMediaMode::WebRtc) => false,
            None => self.rtmp_stream || !self.stream_channels.is_empty(),
        }
    }

    /// End of the available broadcast. Telegram uses channel 1 for unified RTMP.
    /// Other broadcasts may advertise multiple video sources.
    #[must_use]
    pub fn live_edge_ms(&self) -> Option<i64> {
        if !self.has_broadcast_timeline() {
            return None;
        }
        let unified = self.media_mode == Some(GroupCallMediaMode::Rtmp) || self.rtmp_stream;
        self.stream_channels
            .iter()
            .filter(|ch| !unified || ch.channel == 1)
            .map(|ch| ch.last_timestamp_ms)
            .filter(|at| *at > 0)
            .max()
    }

    /// Returns the selected timestamp or the live edge when a seek catches up.
    #[must_use]
    pub fn replay_position(&self, requested: Option<i64>) -> Option<i64> {
        let end = self.live_edge_ms()?;
        requested.filter(|at| (0..end).contains(at))
    }
}

/// Viewer preference for a broadcast with individually published video.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum BroadcastSource {
    /// Follow the active presentation or the most recently active camera.
    #[default]
    Auto,
    /// Show the active presentation or speaker next to a second participant.
    Pair,
    /// Follow the selected participants in order. A shared screen takes priority over their camera.
    Grid(std::sync::Arc<[ChatId]>),
    /// Only fetch the mixed room audio.
    AudioOnly,
    /// Follow this participant's camera.
    Camera(ChatId),
    /// Follow this participant's shared screen.
    Screen(ChatId),
}

/// One selected participant. The tile stays in place while a video part arrives.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BroadcastTile {
    /// Participant selected by the viewer.
    pub peer: ChatId,
    /// Display name for this room.
    pub name: String,
    /// Current video on the shared audio clock.
    pub video: Option<BroadcastVideo>,
}

/// Telegram's video renditions for separately published cameras and screens.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BroadcastQuality {
    /// Lowest bandwidth.
    Low,
    /// Intermediate quality.
    Medium,
    /// Best available video. Unified RTMP always uses this rendition.
    #[default]
    High,
}

impl BroadcastQuality {
    pub(crate) const fn wire(self) -> i32 {
        match self {
            Self::Low => 0,
            Self::Medium => 1,
            Self::High => 2,
        }
    }
}

/// Optional video synchronized to a specific mixed audio segment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BroadcastVideo {
    /// Requested rendition of this specific video segment.
    pub quality: BroadcastQuality,
    /// Unique request ID for replacing a track while its audio keeps playing.
    pub id: u64,
    /// Camera or screen selected for this part.
    pub source: BroadcastSource,
    /// Publisher endpoint at the time of decoding.
    pub(crate) endpoint: String,
    /// Container type passed to the player.
    pub mime: &'static str,
    /// Clockwise rotation declared by the stream event.
    pub rotation: i32,
    /// Video packet without the stream envelope.
    pub media: crate::SharedBytes,
}

/// One second of combined RTMP media or mixed audio with optional video.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BroadcastPart {
    /// Unique request ID. Stale player events must not consume another part.
    pub id: u64,
    /// Segment start on the Telegram media clock.
    pub at_ms: i64,
    /// Container type passed to the Cranpose player.
    pub mime: &'static str,
    /// Rotation from Telegram's stream event.
    pub rotation: i32,
    /// Combined audio and video or the room's mixed Opus audio.
    pub media: crate::SharedBytes,
    /// Publisher video for this timestamp, if available.
    pub video: Option<BroadcastVideo>,
    /// Second publisher for the split view, on the same audio clock.
    pub companion: Option<BroadcastVideo>,
    /// Pinned participants on the same room clock, in selection order.
    pub grid: Vec<BroadcastTile>,
    /// Room-specific channel assignment for this second only.
    pub(crate) channels: Option<crangram_voip::audio::BroadcastChannels>,
}

/// A stream segment that the publisher has not made available yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BroadcastRetry {
    /// Request whose retry is still valid.
    pub request_id: u64,
    /// Original position on the publisher's clock.
    pub at_ms: i64,
}

impl BroadcastRetry {
    /// Telegram specifies this delay for stream chunks, independently of normal RPC limits.
    /// See <https://core.telegram.org/api/group-calls>.
    pub const DELAY: std::time::Duration = std::time::Duration::from_millis(100);
}

/// The viewer's choice survives buffering and a replacement player.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BroadcastIntent {
    /// Start playback as soon as the segment is ready.
    Play,
    /// Prepare the selected position without starting audio or video.
    Pause,
}

/// At most one part can wait ahead of the player.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BroadcastPlayback {
    /// Transport intent for this visit. A seek changes the generation but keeps this choice.
    pub intent: BroadcastIntent,
    /// Quality requested from each selected publisher for the current visit.
    pub quality: BroadcastQuality,
    /// A seek creates a new playback session.
    pub generation: u64,
    /// Camera, presentation or audio-only preference for this visit.
    pub source: BroadcastSource,
    /// Pending retry for this playback only.
    pub retry: Option<BroadcastRetry>,
    /// Current part or a pending first load.
    pub current: Option<BroadcastPart>,
    /// Part to play after the current one.
    pub next: Option<BroadcastPart>,
}

/// One authenticated, temporary text message. No server text history exists.
#[derive(Clone, PartialEq, Eq)]
pub struct ConferenceMessage {
    /// Verified Telegram user ID.
    pub sender: i64,
    /// Sender's per-message random identifier.
    pub random_id: i64,
    /// Display name resolved from the account's contact cache.
    pub name: String,
    /// Decrypted text, retained only for this visit.
    pub text: String,
    /// Checked spans in UTF-8 byte offsets.
    pub entities: Vec<crate::TextSpan>,
    /// The local receipt time in Unix seconds.
    pub received_at: i64,
}

impl ConferenceMessage {
    /// Telegram encodes reactions as one available glyph or a single full-span custom emoji.
    #[must_use]
    pub fn reaction(&self, available: &[crate::ReactionOption]) -> Option<crate::ReactionKind> {
        match self.entities.as_slice() {
            [] => available
                .iter()
                .find(|option| option.reaction.as_emoji() == Some(self.text.as_str()))
                .map(|option| option.reaction.clone()),
            [
                crate::TextSpan {
                    start: 0,
                    end,
                    kind: crate::TextStyleKind::CustomEmoji { document_id },
                },
            ] if *end == self.text.len() && *document_id != 0 => {
                Some(crate::ReactionKind::CustomEmoji(*document_id))
            }
            _ => None,
        }
    }
}

impl std::fmt::Debug for ConferenceMessage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ConferenceMessage").finish_non_exhaustive()
    }
}

/// The authenticated state of one encrypted conference visit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConferenceChat {
    /// Call whose membership Telegram confirmed for this visit.
    pub call_ref: GroupCallRef,
    /// Current verification phase and participant response count, if pending.
    pub verification: Option<crate::ConferenceVerification>,
    /// A scheduled refresh has yet to recover from a temporary server error.
    pub refresh_delayed: bool,
    /// Identifies the visit across asynchronous refresh and send actions.
    pub visit: u64,
    /// Number of identities in the signed membership.
    pub participants: usize,
    /// The symbols to compare with participants after every membership change.
    pub emojis: Option<[&'static str; 4]>,
    /// Active Telegram reactions and resolved recent custom emoji.
    pub reactions: std::sync::Arc<Vec<crate::ReactionOption>>,
    /// Recent authenticated messages in arrival order.
    pub messages: std::sync::Arc<Vec<ConferenceMessage>>,
    /// Whether a send awaits confirmation.
    pub sending: bool,
    /// The ID of the most recently confirmed draft. Reactions never acknowledge drafts.
    pub sent: Option<i64>,
}

/// A camera may only start on a local request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConferenceCameraAction {
    /// Ask Telegram to enable video, then open the camera.
    Share,
    /// Cancel immediately, including during startup.
    Stop,
}

/// The camera is optional even when the conference has audio.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConferenceCamera {
    /// No local camera session.
    Off,
    /// Waiting for Telegram or the platform. A stop action cancels this request.
    Starting,
    /// The camera has opened for this visit.
    On,
    /// Local capture has ended. The server update is still pending.
    Stopping,
}

/// Screen publication state for one local WebRTC visit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GroupScreenShare {
    /// The platform supports capture. The user has not requested it.
    Off,
    /// The connection, OS approval or first outgoing frame is pending.
    Starting,
    /// Screen frames are available to the active media connection.
    Sharing,
    /// Local capture has ended. Telegram has not acknowledged the stop yet.
    Stopping,
}

/// Live state for one request to join room audio.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GroupAudioState {
    /// Join generation. A reconnect invalidates all previous wake signals.
    pub visit: u64,
    /// True once the media peer and any encrypted membership are verified.
    pub ready: bool,
    /// Telegram is processing the microphone change.
    pub changing: bool,
    /// True only after local consent and server confirmation.
    pub microphone: bool,
    /// Present only for an encrypted visit with a negotiated camera format.
    pub camera: Option<ConferenceCamera>,
    /// None for unsupported devices and RTMP broadcasts.
    pub screen: Option<GroupScreenShare>,
    /// The conference negotiated an incoming video format.
    pub can_watch: bool,
}

/// Remote track selected in an encrypted conference.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ConferenceSource {
    /// The participant's camera feed.
    Camera(ChatId),
    /// The participant's screen presentation.
    Screen(ChatId),
}

/// A single subscription tied to the current room visit.
#[derive(Clone, Debug, PartialEq)]
pub struct ConferenceVideo {
    /// Participant and track requested by the user.
    pub source: ConferenceSource,
    /// Populated once the decoder accepts an authenticated picture.
    pub stream: Option<crate::model::RemoteVideoStream>,
}

// Cranpose frame queues compare by stable identity, independent of frame contents.
impl Eq for ConferenceVideo {}

/// Complete group call & live broadcast UI/client state (`C01`, `C02`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GroupCallState {
    /// Live story currently being previewed or watched, separate from a chat's own call.
    pub watching_story: Option<crate::StoryBroadcast>,
    /// Limits for public call comments from the signed-in account's configuration.
    pub comment_policy: LiveCommentPolicy,
    /// Present only during an audio connection.
    pub audio: Option<GroupAudioState>,
    /// Selected conference cameras and screen shares in the order requested.
    pub conference_videos: Vec<ConferenceVideo>,
    /// Original visit that owns the in-memory input field. An automatic rejoin
    /// keeps this identity. Only `ConferenceChat::visit` authorizes a send.
    pub conference_draft_visit: Option<u64>,
    /// Available only after Telegram confirms a signed conference join.
    pub conference: Option<ConferenceChat>,
    /// Whether the group call / livestream modal sheet is currently open.
    pub open: bool,
    /// Chat currently targeted for creating or inspecting a room when `room` is `None`.
    pub target_chat: Option<ChatId>,
    /// Active or scheduled room known for the currently open chat, if any.
    pub active_chat_call: Option<(ChatId, GroupCallRef)>,
    /// Loaded room snapshot, if open or joined.
    pub room: Option<ActiveGroupCall>,
    /// Whether `phone.getGroupCall` or `phone.createGroupCall` is in flight.
    pub loading: bool,
    /// Whether a room mutation (join, leave, moderate, record, export invite) is in flight.
    pub busy: bool,
    /// Whether `phone.getGroupParticipants` pagination is in flight.
    pub participants_loading: bool,
    /// Whether `phone.getGroupCallStreamChannels` is in flight.
    pub stream_channels_loading: bool,
    /// Playback only starts after an explicit request in a joined broadcast.
    pub broadcast: Option<BroadcastPlayback>,
    /// Room and random ID of the most recently confirmed free in-call comment.
    pub comment_sent: Option<(GroupCallRef, i64)>,
    /// Room whose recording stop Telegram confirmed for this host.
    pub recording_stopped: Option<GroupCallRef>,
    /// Latest validation or RPC error message.
    pub error: Option<String>,
    /// Latest confirmed status message.
    pub status_message: Option<String>,
}

impl GroupCallState {
    /// An audio visit reserves its devices through connection and mute. A text-only
    /// visit or a paused broadcast leaves the local player available.
    #[must_use]
    pub fn owns_audio(&self) -> bool {
        self.audio.is_some()
            || self
                .broadcast
                .as_ref()
                .is_some_and(|p| p.intent == BroadcastIntent::Play)
    }

    /// Returns the current signed visit only while this room is joined.
    #[must_use]
    pub fn joined_conference(&self) -> Option<&ConferenceChat> {
        let room = self.room.as_ref()?;
        self.conference.as_ref().filter(|chat| {
            room.joined && room.kind == GroupCallKind::Conference && room.call_ref == chat.call_ref
        })
    }
}
