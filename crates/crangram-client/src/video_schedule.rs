//! Server-defined placements in a fullscreen channel player.
use std::{sync::Arc, time::Duration};

use crate::{ChatId, SponsoredCard, SponsoredKey};

/// A text offer in the order returned by Telegram.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VideoOffer {
    /// Display content and the opaque accounting key.
    pub card: Arc<SponsoredCard>,
    /// Minimum playback before dismissal.
    pub minimum: Duration,
    /// Total playback before automatic dismissal.
    pub maximum: Duration,
}

/// One fullscreen session. Times measure actual playback, excluding pauses and seeks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VideoSchedule {
    /// Source channel, stable across videos in one player.
    pub chat: ChatId,
    /// Delay before the first offer.
    pub start: Duration,
    /// Delay after either kind of dismissal.
    pub between: Duration,
    /// Offers in server order.
    pub offers: Vec<VideoOffer>,
}

/// Current content and the next event on the playback clock.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VideoWindow {
    /// A card can be absent during a gap or after the final offer.
    pub card: Option<Arc<SponsoredCard>>,
    /// Time until the next change, including the end of the mandatory display.
    pub next: Option<Duration>,
    /// Whether the viewer may dismiss this card.
    pub dismissible: bool,
}

impl VideoSchedule {
    /// Project accumulated playtime onto the schedule. A seek never changes this clock.
    #[must_use]
    pub fn window(&self, elapsed: Duration) -> VideoWindow {
        let mut start = self.start;
        for ad in &self.offers {
            if elapsed < start {
                return VideoWindow {
                    next: Some(start - elapsed),
                    ..VideoWindow::default()
                };
            }
            let shown = elapsed - start;
            if shown < ad.maximum {
                let dismissible = shown >= ad.minimum;
                let next = if dismissible {
                    ad.maximum
                } else {
                    ad.minimum.min(ad.maximum)
                };
                return VideoWindow {
                    card: Some(Arc::clone(&ad.card)),
                    next: Some(next - shown),
                    dismissible,
                };
            }
            start = start
                .saturating_add(ad.maximum)
                .saturating_add(self.between);
        }
        VideoWindow::default()
    }

    /// Advance only the unplayed remainder of this offer. The next delay starts now.
    #[must_use]
    pub fn dismiss(&self, elapsed: Duration, key: &SponsoredKey) -> Option<Duration> {
        let window = self.window(elapsed);
        if !window.dismissible || window.card.as_ref()?.key != *key {
            return None;
        }
        Some(elapsed.saturating_add(window.next?))
    }
}
