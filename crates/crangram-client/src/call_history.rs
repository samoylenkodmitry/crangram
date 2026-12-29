//! 1:1 VoIP call history (`messages.search` with `InputMessagesFilterPhoneCalls`),
//! missed-call filtering, post-call quality rating and debug log upload
//! (`phone.setCallRating`, `phone.saveCallDebug`), audio output routes, and network handoff (`C03`).

use crangram_voip::protocol::CallEndReason;

use crate::ChatId;

/// Maximum characters allowed in a post-call feedback comment.
pub const MAX_CALL_FEEDBACK_COMMENT_CHARS: usize = 512;

/// Filter applied to the 1:1 call history list.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum CallHistoryFilter {
    /// Show all incoming, outgoing, and missed 1:1 calls.
    #[default]
    All,
    /// Show only missed 1:1 calls (`InputMessagesFilterPhoneCalls { missed: true }`).
    Missed,
}

impl CallHistoryFilter {
    /// Human-readable tab label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::All => "All Calls",
            Self::Missed => "Missed",
        }
    }

    /// Stable kebab-case identifier for test tags.
    #[must_use]
    pub const fn slug(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Missed => "missed",
        }
    }
}

/// Pagination mode when requesting 1:1 call history.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallHistoryPage {
    /// Fetch the first page from the newest call.
    Initial,
    /// Fetch an older page starting before the oldest loaded entry.
    Older,
}

/// Direction and completion kind of a recorded 1:1 call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallDirectionKind {
    /// Answered incoming call.
    Incoming,
    /// Outgoing call initiated by this account.
    Outgoing,
    /// Unanswered / missed call.
    Missed,
}

impl CallDirectionKind {
    /// Human-readable call direction label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Incoming => "Incoming",
            Self::Outgoing => "Outgoing",
            Self::Missed => "Missed",
        }
    }
}

/// Active audio output route during a 1:1 VoIP call.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CallAudioRoute {
    /// Internal handset earpiece or default desktop output.
    #[default]
    Earpiece,
    /// Hands-free loudspeaker.
    Speaker,
    /// Wired headphones or headset.
    Headset,
    /// Bluetooth headset / hands-free audio profile.
    Bluetooth,
}

impl CallAudioRoute {
    /// All selectable audio routes in display order.
    pub const ALL: [Self; 4] = [
        Self::Earpiece,
        Self::Speaker,
        Self::Headset,
        Self::Bluetooth,
    ];

    /// Human-readable label for call controls.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Earpiece => "Earpiece",
            Self::Speaker => "Speaker",
            Self::Headset => "Headset",
            Self::Bluetooth => "Bluetooth",
        }
    }

    /// Stable kebab-case identifier for test tags.
    #[must_use]
    pub const fn slug(self) -> &'static str {
        match self {
            Self::Earpiece => "earpiece",
            Self::Speaker => "speaker",
            Self::Headset => "headset",
            Self::Bluetooth => "bluetooth",
        }
    }
}

/// Live network handoff state for an active 1:1 call.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CallNetworkHandoffState {
    /// Transport socket and path are stable.
    #[default]
    Stable,
    /// Rebinding UDP transport and re-probing ICE/reflectors after a network change.
    Switching,
    /// Transport recovered on the new network path.
    Reconnected,
}

impl CallNetworkHandoffState {
    /// Short status label shown in the active call metrics bar when non-stable.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Stable => "Connected",
            Self::Switching => "Switching network…",
            Self::Reconnected => "Network switched",
        }
    }
}

/// Explicit user consent for attaching anonymized call transport debug data (`phone.saveCallDebug`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallDebugConsent {
    /// Do not send call debug metrics.
    Omit,
    /// Upload anonymized transport diagnostics alongside the quality rating.
    Include,
}

/// One 1:1 voice or video call entry returned from Telegram call history.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CallHistoryEntry {
    /// Telegram service message ID in the peer's history.
    pub message_id: i32,
    /// Telegram call ID from `MessageActionPhoneCall`.
    pub call_id: i64,
    /// Peer chat identifier (`ChatId::User`).
    pub peer_chat: ChatId,
    /// Resolved peer display name.
    pub peer_name: String,
    /// Incoming, outgoing, or missed direction.
    pub direction: CallDirectionKind,
    /// Whether this was a video call.
    pub is_video: bool,
    /// Call duration in seconds when answered.
    pub duration_secs: Option<u32>,
    /// Unix timestamp in seconds when the call occurred.
    pub date: i32,
    /// Formatted display timestamp label.
    pub time_label: String,
    /// Discard reason reported by Telegram.
    pub reason: CallEndReason,
}

/// Post-call quality rating and optional debug log upload prompt (`phone.setCallRating`, `phone.saveCallDebug`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingCallFeedback {
    /// Telegram call ID.
    pub call_id: i64,
    /// Telegram call access hash required for `InputPhoneCall`.
    pub access_hash: i64,
    /// Peer display name for the prompt header.
    pub peer_name: String,
    /// Whether the ended call was a video call.
    pub is_video: bool,
    /// Ended call duration in seconds.
    pub duration_secs: u32,
    /// Whether Telegram requested a quality rating (`PhoneCallDiscarded.need_rating`).
    pub need_rating: bool,
    /// Whether Telegram requested anonymized transport diagnostics (`PhoneCallDiscarded.need_debug`).
    pub need_debug: bool,
    /// Sanitized JSON transport diagnostics (RTT, jitter, loss, relay, handoff count; never keys).
    pub debug_json: Option<String>,
    /// Whether feedback submission RPCs are currently in flight.
    pub submitting: bool,
    /// Whether feedback submission was acknowledged by Telegram.
    pub submitted: bool,
    /// Latest validation or RPC error while submitting feedback.
    pub error: Option<String>,
}

/// Combined 1:1 call history and post-call feedback state (`C03`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CallHistoryState {
    /// Active call history filter (`All` or `Missed`).
    pub filter: CallHistoryFilter,
    /// Whether a `messages.search` call-history request is in flight.
    pub loading: bool,
    /// Whether call history has completed loading at least once for `filter`.
    pub loaded: bool,
    /// Whether older call history pages may exist on Telegram.
    pub has_more: bool,
    /// Loaded 1:1 call history entries ordered newest first.
    pub entries: Vec<CallHistoryEntry>,
    /// Pending post-call rating / debug feedback prompt, if any.
    pub pending_feedback: Option<PendingCallFeedback>,
    /// Latest call history load error, if any.
    pub error: Option<String>,
}
