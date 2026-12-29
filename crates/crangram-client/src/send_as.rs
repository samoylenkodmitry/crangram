//! Posting identity (`channels.getSendAs` / `messages.saveDefaultSendAs`) view models.

use crate::model::{ChatId, SharedBytes};

/// One candidate posting identity returned by `channels.getSendAs`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SendAsOption {
    /// Peer identity to post as (personal user account or owned public channel).
    pub peer: ChatId,
    /// Display title (user name or channel title).
    pub title: String,
    /// Optional public `@username` without leading `@`.
    pub username: Option<String>,
    /// Short descriptor (e.g. `"Personal account"` or subscriber count).
    pub subtitle: String,
    /// Whether Telegram requires Premium to post as this peer.
    pub premium_required: bool,
    /// Fallback avatar palette index.
    pub avatar_color: u8,
    /// Cached avatar image bytes if available.
    pub avatar_bytes: Option<SharedBytes>,
}

/// Active chat's posting identity options and currently selected default.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SendAsState {
    /// Eligible supergroup or channel where messages are being composed.
    pub chat: ChatId,
    /// Candidate identities returned by Telegram, ordered as returned by `channels.getSendAs`.
    pub peers: Vec<SendAsOption>,
    /// Active posting identity for `chat`, if chosen or provided by `default_send_as`.
    pub selected: Option<ChatId>,
    /// Whether `channels.getSendAs` is currently in flight.
    pub loading: bool,
    /// Whether `messages.saveDefaultSendAs` is currently in flight.
    pub saving: bool,
    /// Last recoverable RPC error for loading or saving the posting identity.
    pub error: Option<String>,
}

impl SendAsState {
    /// Returns the currently selected option if it exists in `peers`.
    #[must_use]
    pub fn selected_option(&self) -> Option<&SendAsOption> {
        let target = self.selected?;
        self.peers.iter().find(|opt| opt.peer == target)
    }

    /// Returns whether the user has at least two selectable choices (or one choice plus another option).
    #[must_use]
    pub fn has_choices(&self) -> bool {
        self.peers.len() > 1
    }
}
