//! Link preview choices travel with a single outgoing message.

use crangram_tl::api::{enums, types};
use linkify::{LinkFinder, LinkKind};

use crate::{TextSpan, TextStyleKind};

/// Requested size of a web page's illustration.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PreviewSize {
    /// Telegram selects the size.
    #[default]
    Automatic,
    /// Thumbnail next to the text.
    Small,
    /// Full-width illustration.
    Large,
}

/// Presentation shared by an outgoing preview and a received web page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PreviewLayout {
    /// Place the card above the message body.
    pub above: bool,
    /// Requested size of the illustration.
    pub size: PreviewSize,
}

/// The preview policy for one text, comment or edit.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum LinkPreview {
    /// Let Telegram choose the preview.
    #[default]
    Automatic,
    /// Send the text without a card.
    Hidden,
    /// Use the selected URL from the message.
    Selected {
        /// Exact target, including the destination of a labeled link.
        url: String,
        /// Placement and image size.
        layout: PreviewLayout,
    },
}

impl LinkPreview {
    pub(crate) fn above(&self) -> bool {
        self.layout().is_some_and(|layout| layout.above)
    }

    pub(crate) fn layout(&self) -> Option<PreviewLayout> {
        match self {
            Self::Selected { layout, .. } => Some(*layout),
            Self::Hidden | Self::Automatic => None,
        }
    }

    pub(crate) fn into_media(self) -> Option<enums::InputMedia> {
        let Self::Selected { url, layout } = self else {
            return None;
        };
        Some(enums::InputMedia::WebPage(types::InputMediaWebPage {
            url,
            force_large_media: layout.size == PreviewSize::Large,
            force_small_media: layout.size == PreviewSize::Small,
            // Telegram should still deliver the text if the page cannot be resolved.
            optional: true,
        }))
    }

    /// Drop a stale selection after the author changes the message.
    #[must_use]
    pub fn for_links(self, links: &[String]) -> Self {
        if links.is_empty() || matches!(&self, Self::Selected { url, .. } if !links.contains(url)) {
            Self::Automatic
        } else {
            self
        }
    }

    pub(crate) fn checked(self, text: &str, spans: &[TextSpan]) -> Self {
        if matches!(self, Self::Selected { .. }) {
            self.for_links(&preview_links(text, spans))
        } else {
            self
        }
    }
}

/// Returns distinct web targets in reading order without contacting a host.
/// An explicit entity takes precedence over any URL in its visible label.
#[must_use]
pub fn preview_links(text: &str, spans: &[TextSpan]) -> Vec<String> {
    let mut finder = LinkFinder::new();
    finder.url_must_have_scheme(false);
    let masked = |start: usize, end: usize, label: bool| {
        spans.iter().any(|span| {
            span.start < end
                && start < span.end
                && (matches!(
                    span.kind,
                    TextStyleKind::Code | TextStyleKind::Pre { .. } | TextStyleKind::Spoiler
                ) || (!label && matches!(span.kind, TextStyleKind::Link(_))))
        })
    };
    let mut items: Vec<_> = finder
        .links(text)
        .filter(|link| *link.kind() == LinkKind::Url && !masked(link.start(), link.end(), false))
        .map(|link| {
            let value = link.as_str();
            let closing = match text[..link.start()].chars().next_back() {
                Some('«') => Some('»'),
                Some('“') => Some('”'),
                Some('‘') => Some('’'),
                _ => None,
            };
            (
                link.start(),
                closing
                    .and_then(|ch| value.strip_suffix(ch))
                    .unwrap_or(value),
            )
        })
        .collect();
    for span in spans {
        if let TextStyleKind::Link(target) = &span.kind
            && text
                .get(span.start..span.end)
                .is_some_and(|s| !s.is_empty())
            && !masked(span.start, span.end, true)
            && finder
                .links(target)
                .any(|link| *link.kind() == LinkKind::Url && link.as_str() == target)
        {
            items.push((span.start, target.as_str()));
        }
    }
    items.sort_by_key(|(start, _)| *start);
    let mut urls = Vec::new();
    for (_, target) in items {
        if let Some((scheme, _)) = target.split_once("://")
            && !scheme.eq_ignore_ascii_case("https")
            && !scheme.eq_ignore_ascii_case("http")
        {
            continue;
        }
        if !target.chars().any(char::is_control) && !urls.iter().any(|url| url == target) {
            urls.push(target.to_owned());
        }
    }
    urls
}
