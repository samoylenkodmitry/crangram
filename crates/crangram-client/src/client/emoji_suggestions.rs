// Client RPC orchestration for extended emoji and sticker suggestions by keyword,
// language, and category (B08).

use std::collections::HashMap;

use crangram_mtproto::RpcErrorInfo;
use crangram_tl::{
    TlDeserialize,
    api::{enums, functions, types},
};

use super::{
    PendingRpc, TelegramClient,
    expressions::{extract_doc_stripped_thumb, sticker_alt_emoji},
    format_rpc_error, tracked_rpc,
};
use crate::{
    BUILTIN_EMOJI_KEYWORDS, DirtySlices, EmojiCategoryGroup, EmojiKeywordEntry,
    EmojiSuggestionCategoryKind, EmojiSuggestionsState, MAX_EMOJI_QUERY_BYTES, StickerItem,
    apply_emoji_keyword_diff, match_emoji_keywords,
};

#[derive(Clone, Debug, Default)]
pub(crate) struct EmojiSuggestionsRuntime {
    pub(crate) state: EmojiSuggestionsState,
    pub(crate) dictionaries: HashMap<String, (i32, Vec<EmojiKeywordEntry>)>,
    pub(crate) emoji_groups_hash: i32,
    pub(crate) sticker_groups_hash: i32,
    pub(crate) catalog_seq: u64,
    pub(crate) keywords_seq: u64,
    pub(crate) stickers_seq: u64,
}

pub(crate) fn handle_load_catalog(c: &mut TelegramClient, lang_codes: Vec<String>) {
    if !c.link.is_ready() {
        return;
    }
    let normalized: Vec<String> = lang_codes
        .into_iter()
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    let req_langs = if normalized.is_empty() {
        vec![c.emoji_suggestions.state.active_language.clone()]
    } else {
        normalized
    };

    c.emoji_suggestions.catalog_seq = c.emoji_suggestions.catalog_seq.wrapping_add(1);
    let seq = c.emoji_suggestions.catalog_seq;
    c.emoji_suggestions.state.loading_catalog = true;
    c.emoji_suggestions.state.error = None;

    let _ = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &functions::messages::GetEmojiKeywordsLanguages {
            lang_codes: req_langs,
        },
        PendingRpc::GetEmojiKeywordsLanguages { seq },
    );
    let _ = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &functions::messages::GetEmojiGroups {
            hash: c.emoji_suggestions.emoji_groups_hash,
        },
        PendingRpc::GetEmojiGroups {
            seq,
            kind: EmojiSuggestionCategoryKind::Emoji,
        },
    );
    let _ = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &functions::messages::GetEmojiStickerGroups {
            hash: c.emoji_suggestions.sticker_groups_hash,
        },
        PendingRpc::GetEmojiGroups {
            seq,
            kind: EmojiSuggestionCategoryKind::Stickers,
        },
    );

    let active_lang = c.emoji_suggestions.state.active_language.clone();
    request_keywords_for_language(c, active_lang);
    c.mark_dirty_slices(DirtySlices::EMOJI_SUGGESTIONS);
}

pub(crate) fn on_keywords_languages(c: &mut TelegramClient, seq: u64, body: &[u8]) {
    if seq != c.emoji_suggestions.catalog_seq {
        return;
    }
    c.emoji_suggestions.state.loading_catalog = false;
    let Ok(langs) = Vec::<types::EmojiLanguage>::from_bytes(body) else {
        c.mark_dirty_slices(DirtySlices::EMOJI_SUGGESTIONS);
        return;
    };
    let mut codes = Vec::new();
    for item in langs {
        let code = item.lang_code.trim().to_ascii_lowercase();
        if !code.is_empty() && !codes.contains(&code) {
            codes.push(code);
        }
    }
    if !codes.is_empty() {
        c.emoji_suggestions.state.available_languages = codes;
    }
    c.mark_dirty_slices(DirtySlices::EMOJI_SUGGESTIONS);
}

pub(crate) fn on_emoji_groups(
    c: &mut TelegramClient,
    seq: u64,
    kind: EmojiSuggestionCategoryKind,
    body: &[u8],
) {
    if seq != c.emoji_suggestions.catalog_seq {
        return;
    }
    c.emoji_suggestions.state.loading_catalog = false;
    let Ok(resp) = enums::messages::EmojiGroups::from_bytes(body) else {
        c.mark_dirty_slices(DirtySlices::EMOJI_SUGGESTIONS);
        return;
    };
    if let enums::messages::EmojiGroups::EmojiGroups(groups) = resp {
        let decoded: Vec<EmojiCategoryGroup> = groups
            .groups
            .into_iter()
            .filter_map(|group| match group {
                enums::EmojiGroup::EmojiGroup(g) => Some(EmojiCategoryGroup {
                    title: g.title,
                    icon_emoji_id: g.icon_emoji_id,
                    emoticons: g.emoticons,
                    is_greeting: false,
                }),
                enums::EmojiGroup::Greeting(g) => Some(EmojiCategoryGroup {
                    title: g.title,
                    icon_emoji_id: g.icon_emoji_id,
                    emoticons: g.emoticons,
                    is_greeting: true,
                }),
                // Exclude paid Premium-only emoji groups from free feature parity.
                enums::EmojiGroup::Premium(_) => None,
            })
            .filter(|g| !g.emoticons.is_empty())
            .collect();
        match kind {
            EmojiSuggestionCategoryKind::Emoji => {
                c.emoji_suggestions.emoji_groups_hash = groups.hash;
                c.emoji_suggestions.state.emoji_categories = decoded;
            }
            EmojiSuggestionCategoryKind::Stickers => {
                c.emoji_suggestions.sticker_groups_hash = groups.hash;
                c.emoji_suggestions.state.sticker_categories = decoded;
            }
        }
    }
    c.mark_dirty_slices(DirtySlices::EMOJI_SUGGESTIONS);
}

pub(crate) fn handle_select_language(c: &mut TelegramClient, lang_code: String) {
    let clean = lang_code.trim().to_ascii_lowercase();
    if clean.is_empty() {
        return;
    }
    if !c
        .emoji_suggestions
        .state
        .available_languages
        .contains(&clean)
    {
        c.emoji_suggestions
            .state
            .available_languages
            .push(clean.clone());
    }
    c.emoji_suggestions.state.active_language.clone_from(&clean);
    c.emoji_suggestions.state.dictionary_version = c
        .emoji_suggestions
        .dictionaries
        .get(&clean)
        .map_or(0, |(v, _)| *v);
    c.emoji_suggestions.state.error = None;
    recompute_keyword_matches(c);
    if c.link.is_ready() {
        request_keywords_for_language(c, clean);
    }
    c.mark_dirty_slices(DirtySlices::EMOJI_SUGGESTIONS);
}

pub(crate) fn on_keywords_difference(c: &mut TelegramClient, seq: u64, body: &[u8]) {
    if seq != c.emoji_suggestions.keywords_seq {
        return;
    }
    c.emoji_suggestions.state.loading_keywords = false;
    let Ok(diff) = types::EmojiKeywordsDifference::from_bytes(body) else {
        set_error(
            c,
            "Unexpected emoji dictionary response from Telegram.".into(),
        );
        return;
    };
    let lang = diff.lang_code.trim().to_ascii_lowercase();
    let mut additions = Vec::new();
    let mut deletions = Vec::new();
    for kw in diff.keywords {
        match kw {
            enums::EmojiKeyword::EmojiKeyword(item) => {
                additions.push(EmojiKeywordEntry {
                    keyword: item.keyword,
                    emoticons: item.emoticons,
                });
            }
            enums::EmojiKeyword::Deleted(del) => {
                deletions.push((del.keyword, del.emoticons));
            }
        }
    }
    let entry = c
        .emoji_suggestions
        .dictionaries
        .entry(lang.clone())
        .or_insert_with(|| (0, Vec::new()));
    if diff.from_version == 0 {
        entry.1.clear();
    }
    apply_emoji_keyword_diff(&mut entry.1, additions, &deletions);
    entry.0 = diff.version;

    if c.emoji_suggestions.state.active_language == lang {
        c.emoji_suggestions.state.dictionary_version = diff.version;
        recompute_keyword_matches(c);
    }
    c.emoji_suggestions.state.error = None;
    c.mark_dirty_slices(DirtySlices::EMOJI_SUGGESTIONS);
}

pub(crate) fn handle_search_keyword(c: &mut TelegramClient, query: String) {
    let trimmed = query.trim();
    if trimmed.len() > MAX_EMOJI_QUERY_BYTES {
        set_error(c, "Emoji search query is too long.".into());
        return;
    }
    trimmed.clone_into(&mut c.emoji_suggestions.state.query);
    c.emoji_suggestions.state.selected_category = None;
    c.emoji_suggestions.state.error = None;

    if trimmed.is_empty() {
        c.emoji_suggestions.state.suggested_emojis.clear();
        c.emoji_suggestions.state.suggested_stickers.clear();
        c.emoji_suggestions.state.active_sticker_emoticon = None;
        c.emoji_suggestions.state.loading_stickers = false;
        c.mark_dirty_slices(DirtySlices::EMOJI_SUGGESTIONS);
        return;
    }

    recompute_keyword_matches(c);
    c.mark_dirty_slices(DirtySlices::EMOJI_SUGGESTIONS);
}

pub(crate) fn handle_select_category(
    c: &mut TelegramClient,
    kind: EmojiSuggestionCategoryKind,
    title: String,
) {
    let groups = match kind {
        EmojiSuggestionCategoryKind::Emoji => &c.emoji_suggestions.state.emoji_categories,
        EmojiSuggestionCategoryKind::Stickers => &c.emoji_suggestions.state.sticker_categories,
    };
    let Some(group) = groups.iter().find(|g| g.title == title).cloned() else {
        return;
    };
    c.emoji_suggestions.state.query.clear();
    c.emoji_suggestions.state.selected_category = Some((kind, group.title));
    c.emoji_suggestions.state.suggested_emojis = group.emoticons;
    c.emoji_suggestions.state.error = None;
    if let Some(lead) = c.emoji_suggestions.state.suggested_emojis.first().cloned() {
        request_stickers_for_emoticon(c, lead);
    } else {
        c.emoji_suggestions.state.suggested_stickers.clear();
        c.emoji_suggestions.state.active_sticker_emoticon = None;
    }
    c.mark_dirty_slices(DirtySlices::EMOJI_SUGGESTIONS);
}

pub(crate) fn handle_clear_filter(c: &mut TelegramClient) {
    c.emoji_suggestions.stickers_seq = c.emoji_suggestions.stickers_seq.wrapping_add(1);
    c.emoji_suggestions.state.query.clear();
    c.emoji_suggestions.state.selected_category = None;
    c.emoji_suggestions.state.suggested_emojis.clear();
    c.emoji_suggestions.state.suggested_stickers.clear();
    c.emoji_suggestions.state.active_sticker_emoticon = None;
    c.emoji_suggestions.state.loading_stickers = false;
    c.emoji_suggestions.state.error = None;
    c.mark_dirty_slices(DirtySlices::EMOJI_SUGGESTIONS);
}

pub(crate) fn on_stickers_by_emoticon(
    c: &mut TelegramClient,
    seq: u64,
    emoticon: &str,
    body: &[u8],
) {
    if seq != c.emoji_suggestions.stickers_seq {
        return;
    }
    c.emoji_suggestions.state.loading_stickers = false;
    let Ok(resp) = enums::messages::Stickers::from_bytes(body) else {
        c.mark_dirty_slices(DirtySlices::EMOJI_SUGGESTIONS);
        return;
    };
    if let enums::messages::Stickers::Stickers(found) = resp {
        c.emoji_suggestions.state.suggested_stickers = found
            .stickers
            .into_iter()
            .filter_map(|doc| {
                let enums::Document::Document(d) = doc else {
                    return None;
                };
                let emoji = sticker_alt_emoji(&d.attributes).unwrap_or_else(|| emoticon.to_owned());
                let thumb_bytes = extract_doc_stripped_thumb(d.thumbs.as_deref());
                Some(StickerItem {
                    doc_id: d.id,
                    access_hash: d.access_hash,
                    file_reference: d.file_reference,
                    emoji,
                    mime_type: d.mime_type,
                    thumb_bytes,
                })
            })
            .collect();
    }
    c.mark_dirty_slices(DirtySlices::EMOJI_SUGGESTIONS);
}

pub(crate) fn on_rpc_error(c: &mut TelegramClient, err: &RpcErrorInfo) {
    c.emoji_suggestions.state.loading_catalog = false;
    c.emoji_suggestions.state.loading_keywords = false;
    c.emoji_suggestions.state.loading_stickers = false;
    set_error(c, format_rpc_error(err));
}

pub(crate) fn on_disconnect(c: &mut TelegramClient) {
    let had_work = c.emoji_suggestions.state.loading_catalog
        || c.emoji_suggestions.state.loading_keywords
        || c.emoji_suggestions.state.loading_stickers;
    c.emoji_suggestions.catalog_seq = c.emoji_suggestions.catalog_seq.wrapping_add(1);
    c.emoji_suggestions.keywords_seq = c.emoji_suggestions.keywords_seq.wrapping_add(1);
    c.emoji_suggestions.stickers_seq = c.emoji_suggestions.stickers_seq.wrapping_add(1);
    c.emoji_suggestions.state.loading_catalog = false;
    c.emoji_suggestions.state.loading_keywords = false;
    c.emoji_suggestions.state.loading_stickers = false;
    if had_work {
        c.mark_dirty_slices(DirtySlices::EMOJI_SUGGESTIONS);
    }
}

pub(crate) fn clear_state(c: &mut TelegramClient) {
    c.emoji_suggestions = EmojiSuggestionsRuntime::default();
}

fn request_keywords_for_language(c: &mut TelegramClient, lang_code: String) {
    if !c.link.is_ready() {
        return;
    }
    c.emoji_suggestions.keywords_seq = c.emoji_suggestions.keywords_seq.wrapping_add(1);
    let seq = c.emoji_suggestions.keywords_seq;
    c.emoji_suggestions.state.loading_keywords = true;
    let existing_ver = c
        .emoji_suggestions
        .dictionaries
        .get(&lang_code)
        .map_or(0, |(v, _)| *v);
    let res = if existing_ver > 0 {
        tracked_rpc(
            &mut c.link,
            &mut c.pending_rpcs,
            &functions::messages::GetEmojiKeywordsDifference {
                lang_code,
                from_version: existing_ver,
            },
            PendingRpc::GetEmojiKeywords { seq },
        )
    } else {
        tracked_rpc(
            &mut c.link,
            &mut c.pending_rpcs,
            &functions::messages::GetEmojiKeywords { lang_code },
            PendingRpc::GetEmojiKeywords { seq },
        )
    };
    if let Err(err) = res {
        c.emoji_suggestions.state.loading_keywords = false;
        set_error(c, err);
    }
}

fn recompute_keyword_matches(c: &mut TelegramClient) {
    let query = c.emoji_suggestions.state.query.clone();
    if query.is_empty() {
        return;
    }
    let active_lang = c.emoji_suggestions.state.active_language.clone();
    let entries = c
        .emoji_suggestions
        .dictionaries
        .get(&active_lang)
        .map_or(&[][..], |(_, list)| list.as_slice());
    let mut matches = match_emoji_keywords(&query, entries, BUILTIN_EMOJI_KEYWORDS);
    if matches.is_empty() && !query.is_ascii() {
        matches.push(query);
    }
    let lead = matches.first().cloned();
    c.emoji_suggestions.state.suggested_emojis = matches;
    if let Some(emoticon) = lead {
        if c.emoji_suggestions.state.active_sticker_emoticon.as_deref() != Some(emoticon.as_str()) {
            request_stickers_for_emoticon(c, emoticon);
        }
    } else {
        c.emoji_suggestions.state.suggested_stickers.clear();
        c.emoji_suggestions.state.active_sticker_emoticon = None;
        c.emoji_suggestions.state.loading_stickers = false;
    }
}

fn request_stickers_for_emoticon(c: &mut TelegramClient, emoticon: String) {
    c.emoji_suggestions.state.active_sticker_emoticon = Some(emoticon.clone());
    if !c.link.is_ready() {
        c.emoji_suggestions.state.loading_stickers = false;
        return;
    }
    c.emoji_suggestions.stickers_seq = c.emoji_suggestions.stickers_seq.wrapping_add(1);
    let seq = c.emoji_suggestions.stickers_seq;
    c.emoji_suggestions.state.loading_stickers = true;
    let res = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &functions::messages::GetStickers {
            emoticon: emoticon.clone(),
            hash: 0,
        },
        PendingRpc::GetStickersByEmoticon { seq, emoticon },
    );
    if let Err(err) = res {
        c.emoji_suggestions.state.loading_stickers = false;
        set_error(c, err);
    }
}

fn set_error(c: &mut TelegramClient, message: String) {
    c.emoji_suggestions.state.error = Some(message);
    c.mark_dirty_slices(DirtySlices::EMOJI_SUGGESTIONS);
}
