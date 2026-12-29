//! Peer-backed user mentions (`inputMessageEntityMentionName` / `messageEntityMentionName`)
//! and `@` autocomplete candidates spanning contacts and active chat participants.

use crate::model::{TextSpan, TextStyleKind};

/// One `@` mention suggestion for a user (with or without public `@username`) or public channel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MentionCandidate {
    /// Telegram user ID (`0` only for public channels addressed by `@username`).
    pub user_id: i64,
    /// Public `@username` without a leading `@`, when set on Telegram.
    pub username: Option<String>,
    /// Display name shown in suggestions and used as the visible mention text.
    pub display_name: String,
    /// Whether this candidate participates in the currently open conversation.
    pub in_active_chat: bool,
}

/// Extracts a positive Telegram user ID from a `tg://user?id=<uid>` mention link.
#[must_use]
pub fn parse_user_mention_url(url: &str) -> Option<i64> {
    let query = url.trim().strip_prefix("tg://user?")?;
    for pair in query.split('&') {
        if let Some(val) = pair.strip_prefix("id=") {
            let uid = val.parse::<i64>().ok()?;
            return (uid > 0).then_some(uid);
        }
    }
    None
}

/// Formats a peer-backed mention into lossless Markdown (`[Name](tg://user?id=<uid>)`).
#[must_use]
pub fn format_mention_markdown(display_name: &str, user_id: i64) -> String {
    let safe: String = display_name
        .chars()
        .filter(|&c| !matches!(c, '[' | ']' | '\r' | '\n'))
        .collect();
    let label = safe.trim();
    let label = if label.is_empty() { "User" } else { label };
    format!("[{label}](tg://user?id={user_id})")
}

/// Rewrites `TextStyleKind::MentionName` spans inside `text` as `[label](tg://user?id=<uid>)`
/// so peer-backed mentions round-trip cleanly through message edits and saved drafts.
#[must_use]
pub fn format_mentions_as_markdown(text: &str, entities: &[TextSpan]) -> String {
    let mut mentions: Vec<(usize, usize, i64)> = entities
        .iter()
        .filter_map(|span| match span.kind {
            TextStyleKind::MentionName(uid)
                if uid > 0
                    && span.start < span.end
                    && span.end <= text.len()
                    && text.is_char_boundary(span.start)
                    && text.is_char_boundary(span.end) =>
            {
                Some((span.start, span.end, uid))
            }
            _ => None,
        })
        .collect();
    if mentions.is_empty() {
        return text.to_owned();
    }
    mentions.sort_by_key(|&(start, _, _)| start);
    let mut out = String::with_capacity(text.len() + mentions.len() * 24);
    let mut cursor = 0usize;
    for (start, end, uid) in mentions {
        if start < cursor {
            continue;
        }
        out.push_str(&text[cursor..start]);
        out.push_str(&format_mention_markdown(&text[start..end], uid));
        cursor = end;
    }
    out.push_str(&text[cursor..]);
    out
}
