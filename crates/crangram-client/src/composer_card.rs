//! A transient Telegram preview belongs to one composer. It is never part of a saved draft.

use crate::{DiscussionTarget, SharedBytes, client::DraftTarget};

/// The cloud destination that owns the current link selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreviewTarget {
    /// A chat or forum topic.
    Chat(DraftTarget),
    /// A channel discussion or one post's comments.
    Discussion(DiscussionTarget),
}

/// Metadata returned by Telegram for a link before the author sends it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageSummary {
    /// Website name supplied by Telegram.
    pub site: Option<String>,
    /// Page title, if available.
    pub title: Option<String>,
    /// Short description of the page.
    pub description: Option<String>,
    /// Inline photo or document thumbnail. The client never contacts the site.
    pub thumbnail: Option<SharedBytes>,
    /// Telegram permits the author to change the size of the preview media.
    pub large_media: bool,
}

/// Progress of the request for a selected link.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CardContent {
    /// The request is in flight.
    Loading,
    /// Telegram is preparing this page and will send a page update.
    Pending(i64),
    /// The composer can show this page.
    Ready(PageSummary),
    /// The page could not be resolved. Text can still be sent.
    Unavailable,
}

/// A preview keyed by the original link even when Telegram follows a redirect.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComposerCard {
    /// Destination that requested the preview.
    pub target: PreviewTarget,
    /// Exact link chosen by the author.
    pub url: String,
    /// Current state of this preview.
    pub content: CardContent,
}
