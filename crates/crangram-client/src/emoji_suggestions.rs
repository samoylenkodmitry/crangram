//! Extended sticker and emoji suggestions with search by keyword, language,
//! and category (`B08`).

use std::collections::HashSet;

use crate::model::StickerItem;

/// Maximum number of emoji suggestions surfaced for a single keyword query.
pub const MAX_EMOJI_SUGGESTIONS: usize = 32;

/// Maximum UTF-8 byte length for an emoji/sticker keyword query.
pub const MAX_EMOJI_QUERY_BYTES: usize = 64;

/// Built-in offline fallback keywords used before Telegram's server dictionary arrives.
pub const BUILTIN_EMOJI_KEYWORDS: &[(&str, &str)] = &[
    ("smile", "😀"),
    ("happy", "😊"),
    ("laugh", "😂"),
    ("love", "❤️"),
    ("heart", "❤️"),
    ("fire", "🔥"),
    ("thumbs", "👍"),
    ("clap", "👏"),
    ("wave", "👋"),
    ("party", "🥳"),
    ("rocket", "🚀"),
    ("star", "⭐"),
    ("check", "✅"),
    ("crab", "🦀"),
    ("rust", "🦀"),
    ("coffee", "☕"),
    ("cat", "🐱"),
    ("dog", "🐶"),
    ("sun", "☀️"),
    ("moon", "🌙"),
    ("thinking", "🤔"),
    ("cool", "😎"),
    ("cry", "😭"),
    ("eyes", "👀"),
];

/// Whether a category group applies to the emoji or sticker suggestion picker.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EmojiSuggestionCategoryKind {
    /// Categories returned by `messages.getEmojiGroups`.
    Emoji,
    /// Categories returned by `messages.getEmojiStickerGroups`.
    Stickers,
}

/// One free emoji or sticker category group returned by Telegram.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EmojiCategoryGroup {
    /// Localized category title (e.g. `"Love"`, `"Greetings"`).
    pub title: String,
    /// Custom emoji document ID used as Telegram's category icon.
    pub icon_emoji_id: i64,
    /// Representative Unicode emoticons belonging to this category.
    pub emoticons: Vec<String>,
    /// Whether Telegram marked this group as a quick greeting category (`EmojiGroupGreeting`).
    pub is_greeting: bool,
}

/// One keyword-to-emoticons dictionary entry returned by `messages.getEmojiKeywords`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EmojiKeywordEntry {
    /// Lowercased searchable keyword in the active language.
    pub keyword: String,
    /// Ordered candidate emoticons for this keyword.
    pub emoticons: Vec<String>,
}

/// Applies an incremental or full keyword delta from `EmojiKeywordsDifference` in place.
pub fn apply_emoji_keyword_diff(
    entries: &mut Vec<EmojiKeywordEntry>,
    additions: Vec<EmojiKeywordEntry>,
    deletions: &[(String, Vec<String>)],
) {
    for (del_kw, del_emoticons) in deletions {
        let lower = del_kw.to_lowercase();
        for entry in entries.iter_mut() {
            if entry.keyword == lower {
                if del_emoticons.is_empty() {
                    entry.emoticons.clear();
                } else {
                    entry.emoticons.retain(|e| !del_emoticons.contains(e));
                }
            }
        }
    }
    entries.retain(|e| !e.emoticons.is_empty());

    for add in additions {
        let lower = add.keyword.trim().to_lowercase();
        if lower.is_empty() || add.emoticons.is_empty() {
            continue;
        }
        if let Some(existing) = entries.iter_mut().find(|e| e.keyword == lower) {
            for emo in add.emoticons {
                if !existing.emoticons.contains(&emo) {
                    existing.emoticons.push(emo);
                }
            }
        } else {
            entries.push(EmojiKeywordEntry {
                keyword: lower,
                emoticons: add.emoticons,
            });
        }
    }
}

/// Matches a keyword query against server keyword entries and a fallback table,
/// ranking exact and prefix matches ahead of substring matches.
#[must_use]
pub fn match_emoji_keywords(
    query: &str,
    entries: &[EmojiKeywordEntry],
    fallback: &[(&str, &str)],
) -> Vec<String> {
    let clean = query.trim().trim_start_matches(':').to_lowercase();
    if clean.is_empty() {
        return Vec::new();
    }

    let mut exact = Vec::new();
    let mut prefix = Vec::new();
    let mut contains = Vec::new();

    for entry in entries {
        if entry.keyword == clean {
            exact.extend(entry.emoticons.iter().cloned());
        } else if entry.keyword.starts_with(&clean) {
            prefix.extend(entry.emoticons.iter().cloned());
        } else if entry.keyword.contains(&clean) {
            contains.extend(entry.emoticons.iter().cloned());
        }
    }

    for &(kw, glyph) in fallback {
        if kw == clean {
            exact.push(glyph.to_owned());
        } else if kw.starts_with(&clean) {
            prefix.push(glyph.to_owned());
        } else if kw.contains(&clean) {
            contains.push(glyph.to_owned());
        }
    }

    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for glyph in exact.into_iter().chain(prefix).chain(contains) {
        if seen.insert(glyph.clone()) {
            out.push(glyph);
            if out.len() >= MAX_EMOJI_SUGGESTIONS {
                break;
            }
        }
    }
    out
}

/// Public snapshot slice for extended emoji and sticker suggestions (`B08`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EmojiSuggestionsState {
    /// Available keyword dictionary language codes (`messages.getEmojiKeywordsLanguages`).
    pub available_languages: Vec<String>,
    /// Currently selected language code (e.g. `"en"`, `"ru"`, `"es"`).
    pub active_language: String,
    /// Current server keyword dictionary version for `active_language`.
    pub dictionary_version: i32,
    /// Current keyword search query entered by the user.
    pub query: String,
    /// Active selected category `(kind, title)`, if any.
    pub selected_category: Option<(EmojiSuggestionCategoryKind, String)>,
    /// Free emoji categories returned by `messages.getEmojiGroups`.
    pub emoji_categories: Vec<EmojiCategoryGroup>,
    /// Free sticker categories returned by `messages.getEmojiStickerGroups`.
    pub sticker_categories: Vec<EmojiCategoryGroup>,
    /// Matching emoji glyphs for the active keyword query or selected category.
    pub suggested_emojis: Vec<String>,
    /// Matching stickers returned by `messages.getStickers` for the active emoticon.
    pub suggested_stickers: Vec<StickerItem>,
    /// Emoticon currently driving `suggested_stickers`, if any.
    pub active_sticker_emoticon: Option<String>,
    /// Whether languages or category groups are currently loading.
    pub loading_catalog: bool,
    /// Whether the active language's keyword dictionary is currently loading.
    pub loading_keywords: bool,
    /// Whether matching stickers for an emoticon are currently loading.
    pub loading_stickers: bool,
    /// Inline error message for failed suggestion RPCs.
    pub error: Option<String>,
}

impl Default for EmojiSuggestionsState {
    fn default() -> Self {
        Self {
            available_languages: vec!["en".to_owned()],
            active_language: "en".to_owned(),
            dictionary_version: 0,
            query: String::new(),
            selected_category: None,
            emoji_categories: Vec::new(),
            sticker_categories: Vec::new(),
            suggested_emojis: Vec::new(),
            suggested_stickers: Vec::new(),
            active_sticker_emoticon: None,
            loading_catalog: false,
            loading_keywords: false,
            loading_stickers: false,
            error: None,
        }
    }
}
