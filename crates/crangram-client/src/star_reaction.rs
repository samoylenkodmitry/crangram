//! Paid channel reactions have a separate review and sender identity from emoji.
use std::{num::NonZeroU32, sync::Arc};

use crate::ChatId;

/// Identity visible in the post's Stars leaderboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StarSender {
    /// Hide the contributor's name.
    Anonymous,
    /// Show the signed-in account.
    Account,
    /// Show a channel returned for paid reactions.
    Channel(i64),
}

/// An eligible alternative sender.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StarChannel {
    /// Telegram channel ID.
    pub id: i64,
    /// Display title.
    pub title: String,
}

/// Options returned for this account and post.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StarOptions {
    /// Per-post server limit.
    pub maximum: NonZeroU32,
    /// Latest known Telegram preference, when the identity is available.
    pub preferred: Option<StarSender>,
    /// Channels allowed to appear in the leaderboard.
    pub channels: Vec<StarChannel>,
    /// Whether this account can change the visibility of a previous contribution.
    pub contributed: bool,
    /// Amount previously sent, when available.
    pub mine: Option<NonZeroU32>,
}

impl StarOptions {
    /// Remaining allowance on this post.
    #[must_use]
    pub fn remaining(&self) -> u32 {
        self.maximum
            .get()
            .saturating_sub(self.mine.map_or(0, NonZeroU32::get))
    }

    /// Whether the identity was offered to this account.
    #[must_use]
    pub fn allows(&self, sender: StarSender) -> bool {
        match sender {
            StarSender::Channel(id) => self.channels.iter().any(|c| c.id == id),
            StarSender::Account | StarSender::Anonymous => true,
        }
    }
}

/// The exact amount and identity approved for one post.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StarContribution {
    /// Review ID.
    pub review: u64,
    /// Stars authorized by the user.
    pub amount: NonZeroU32,
    /// Explicit leaderboard choice.
    pub sender: StarSender,
}

/// Current state of a Star reaction review.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StarStep {
    /// Waiting for the server limits and identities.
    Loading,
    /// Ready to choose an amount or change visibility.
    Choose(StarOptions),
    /// Waiting for Telegram after explicit confirmation.
    Submitting,
    /// Acknowledgement or failure. Closing never retries a payment.
    Result(String),
}

/// An account-scoped review for one channel post.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StarReview {
    /// Distinguishes successive openings of the same post.
    pub id: u64,
    /// Channel receiving the Stars.
    pub chat: ChatId,
    /// Post receiving the reaction.
    pub message: i32,
    /// Channel name displayed before approval.
    pub title: String,
    /// First visible line or the time label for a restricted or media-only post.
    pub preview: String,
    /// Current review stage.
    pub step: StarStep,
}

/// Paid reaction controls for the current channel.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StarReactionState {
    /// Channel for which Telegram permits paid reactions.
    pub available: Option<ChatId>,
    /// Open review.
    pub review: Option<Arc<StarReview>>,
}

/// Explicit user intents for a paid reaction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StarAction {
    /// Check the current channel before showing its menu action.
    Check(ChatId),
    /// Request a fresh review for a post.
    Open(ChatId, i64),
    /// Confirm a contribution once the undo window closes.
    Send(StarContribution),
    /// Change visibility without buying any Stars.
    Visibility(u64, StarSender),
    /// Dismiss one review.
    Close(u64),
}
