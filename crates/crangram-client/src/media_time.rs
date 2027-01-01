//! Time links in a video or voice note caption and direct replies.

use std::{ops::Range, time::Duration};

use crate::{TextSpan, TextStyleKind};

/// Whether an interaction can use the text inside a spoiler.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpoilerVisibility {
    /// The first tap reveals the text.
    Hidden,
    /// The user has already revealed the text.
    Revealed,
}

/// A playable timestamp and the UTF-8 bytes of its label in the original text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MediaTime {
    /// Half-open byte range for text rendering.
    pub range: Range<usize>,
    /// Absolute playback position.
    pub position: Duration,
}

impl MediaTime {
    /// Finds whole m:ss or h:mm:ss labels. A known playback duration bounds the range.
    /// Formatted text stays intact. Code and existing links keep their own behavior.
    pub fn in_text<'a>(
        text: &'a str,
        entities: &'a [TextSpan],
        duration: impl Into<Option<Duration>> + 'a,
        spoilers: SpoilerVisibility,
    ) -> impl Iterator<Item = Self> + 'a {
        let duration = duration.into();
        let mut cursor = 0;
        std::iter::from_fn(move || {
            while let Some(relative) =
                text[cursor..].find(|ch: char| ch.is_ascii_digit() || ch == ':')
            {
                let start = cursor + relative;
                cursor = text[start..]
                    .find(|ch: char| !ch.is_ascii_digit() && ch != ':')
                    .map_or(text.len(), |end| start + end);
                let range = start..cursor;
                let Some(position) = parse(&text[range.clone()]) else {
                    continue;
                };
                if duration.is_some_and(|end| position >= end)
                    || text[..start].ends_with(in_word)
                    || text[cursor..].starts_with(in_word)
                    || entities.iter().any(|span| {
                        span.start < cursor
                            && span.end > start
                            && match span.kind {
                                TextStyleKind::Bold
                                | TextStyleKind::Italic
                                | TextStyleKind::Underline
                                | TextStyleKind::Strike
                                | TextStyleKind::Blockquote
                                | TextStyleKind::ExpandableBlockquote => false,
                                TextStyleKind::Spoiler => spoilers == SpoilerVisibility::Hidden,
                                _ => true,
                            }
                    })
                {
                    continue;
                }
                return Some(Self { range, position });
            }
            None
        })
    }
}

fn in_word(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '/' | '=' | '#' | '@')
}

fn parse(token: &str) -> Option<Duration> {
    let (prefix, seconds) = token.rsplit_once(':')?;
    let (hours, minutes) = match prefix.split_once(':') {
        Some((hours, minutes)) => (hours.parse::<u64>().ok()?, pair(minutes)?),
        None => (0, prefix.parse::<u64>().ok()?),
    };
    let total = hours
        .checked_mul(60)?
        .checked_add(minutes)?
        .checked_mul(60)?
        .checked_add(pair(seconds)?)?;
    Some(Duration::from_secs(total))
}

fn pair(value: &str) -> Option<u64> {
    (value.len() == 2).then_some(())?;
    value.parse().ok().filter(|n| *n < 60)
}
