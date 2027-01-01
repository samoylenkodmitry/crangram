//! Sponsored content has no history message ID.
use std::sync::Arc;

use crate::{ChatId, SharedBytes, TextSpan};

/// Identity of one sponsored result or conversation offer.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SponsoredKey {
    /// Promoted search result or conversation where the offer appears.
    pub chat: ChatId,
    /// Opaque identifier for views, clicks and reports.
    pub random_id: Arc<[u8]>,
}

/// Disclosure for a promoted peer in global search.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SponsoredPeer {
    /// The displayed result and its opaque placement ID.
    pub key: SponsoredKey,
    /// Sponsor disclosure.
    pub sponsor: Option<String>,
    /// Further terms supplied by Telegram.
    pub additional: Option<String>,
}

/// Channel offers distributed among ordinary posts. These never become stored messages.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SponsoredHistory {
    /// Number of ordinary posts before the first placement.
    pub first_after_posts: std::num::NonZeroUsize,
    /// Minimum number of ordinary posts between placements.
    pub posts_between: std::num::NonZeroUsize,
    /// Offers in Telegram's display order.
    pub cards: Arc<[Arc<SponsoredCard>]>,
}

/// A sponsored channel post or bot banner.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SponsoredCard {
    /// Original request and peer.
    pub key: SponsoredKey,
    /// Telegram marks this offer as a recommendation.
    pub recommended: bool,
    /// Telegram accepts a report.
    pub can_report: bool,
    /// Display name.
    pub title: String,
    /// Message body.
    pub text: String,
    /// Formatting converted from Telegram offsets.
    pub entities: Vec<TextSpan>,
    /// Destination.
    pub url: String,
    /// Button label supplied by Telegram.
    pub button: String,
    /// Sponsor disclosure.
    pub sponsor: Option<String>,
    /// Further terms or disclosure.
    pub additional: Option<String>,
    /// Inline sponsor avatar.
    pub avatar: Option<SharedBytes>,
    /// Inline photo or video preview.
    pub preview: Option<SharedBytes>,
}

/// A user interaction with the current card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SponsoredAction {
    /// The full text became visible in the foreground.
    Viewed,
    /// The user activated the link or its media preview.
    Open(SponsoredTarget),
    /// Request Telegram's localized report options.
    Report,
}

/// Click origin for Telegram's sponsored click accounting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SponsoredTarget {
    /// A button, link or the card itself.
    Link,
    /// Photo or video preview.
    Media,
}
