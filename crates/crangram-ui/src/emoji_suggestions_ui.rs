// Extended emoji and sticker suggestions UI: keyword search, language selector,
// category pills, suggested emoji insert grid, and matching sticker row (B08).

use std::sync::Arc;

use crangram_client::{
    ChatId, EmojiSuggestionCategoryKind, EmojiSuggestionsState, model::StickerItem,
};
use cranpose::{
    AsyncImage,
    prelude::{
        Alignment, Box, BoxSpec, Column, ColumnSpec, ContentScale, ImageRequest, LinearArrangement,
        Modifier, Point, Row, RowSpec, Text, TextFieldBuffer, TextFieldState, VerticalAlignment,
        composable,
    },
    text::FontWeight,
    widgets::{FlowRow, FlowSpec},
};
use cranpose_coroflow::Handle;

use crate::{
    presentation::ChatViewModel,
    theme::{CrangramPalette, text_style},
    widgets::{InputFieldSpec, PillButton, StyledTextField, content_image_key},
};

#[composable]
pub(crate) fn EmojiSuggestionsControls(
    chat_id: ChatId,
    kind: EmojiSuggestionCategoryKind,
    query_field: TextFieldState,
    composer_state: TextFieldState,
    suggestions: Arc<EmojiSuggestionsState>,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    let is_secret = chat_id.is_secret();
    let categories = match kind {
        EmojiSuggestionCategoryKind::Emoji => suggestions.emoji_categories.clone(),
        EmojiSuggestionCategoryKind::Stickers => suggestions.sticker_categories.clone(),
    };
    let langs = suggestions.available_languages.clone();
    let active_lang = suggestions.active_language.clone();
    let selected_cat = suggestions.selected_category.clone();
    let has_filter = !suggestions.query.is_empty() || selected_cat.is_some();

    Column(
        Modifier::empty()
            .fill_max_width()
            .test_tag("emoji-suggestions-controls"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(4.0)),
        move || {
            let lang_list = langs.clone();
            let current_lang = active_lang.clone();
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpacedBy(4.0))
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    StyledTextField(
                        query_field,
                        InputFieldSpec::single_line("Search emoji/sticker…"),
                        Modifier::empty()
                            .weight(1.0)
                            .test_tag("emoji-suggest-query"),
                        palette,
                    );
                    if lang_list.len() > 1 {
                        for code in lang_list.iter().take(3) {
                            let selected = *code == current_lang;
                            let code_clone = code.clone();
                            let tag = format!("emoji-lang-{code}");
                            PillButton(
                                code.to_ascii_uppercase(),
                                if selected {
                                    palette.accent
                                } else {
                                    palette.surface
                                },
                                if selected {
                                    palette.text_on_accent
                                } else {
                                    palette.text_secondary
                                },
                                Modifier::empty().test_tag(tag),
                                move || {
                                    vm.get()
                                        .on_select_emoji_suggestion_language(code_clone.clone());
                                },
                            );
                        }
                    }
                    PillButton(
                        "Search".to_owned(),
                        palette.accent_soft,
                        palette.accent_text,
                        Modifier::empty().test_tag("emoji-suggest-search-btn"),
                        move || vm.get().on_search_emoji_and_stickers(query_field.text()),
                    );
                    if has_filter {
                        PillButton(
                            "Clear".to_owned(),
                            palette.surface,
                            palette.text_secondary,
                            Modifier::empty().test_tag("emoji-suggest-clear-btn"),
                            move || {
                                query_field.edit(TextFieldBuffer::clear);
                                vm.get().on_clear_emoji_suggestions_filter();
                            },
                        );
                    }
                },
            );

            if !categories.is_empty() {
                let cats = categories.clone();
                let active_cat = selected_cat.clone();
                FlowRow(
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag("emoji-category-row"),
                    FlowSpec::new()
                        .main_axis_spacing(6.0)
                        .cross_axis_spacing(4.0),
                    move || {
                        for (idx, group) in cats.iter().enumerate() {
                            let selected = active_cat
                                .as_ref()
                                .is_some_and(|(k, t)| *k == kind && *t == group.title);
                            let title = group.title.clone();
                            let lead = group.emoticons.first().cloned().unwrap_or_default();
                            let label = if lead.is_empty() {
                                title.clone()
                            } else {
                                format!("{lead} {title}")
                            };
                            let prefix = match kind {
                                EmojiSuggestionCategoryKind::Emoji => "emoji",
                                EmojiSuggestionCategoryKind::Stickers => "sticker",
                            };
                            let tag = format!("emoji-cat-{prefix}-{idx}");
                            PillButton(
                                label,
                                if selected {
                                    palette.accent
                                } else {
                                    palette.surface
                                },
                                if selected {
                                    palette.text_on_accent
                                } else {
                                    palette.text_primary
                                },
                                Modifier::empty().test_tag(tag),
                                move || vm.get().on_select_emoji_category(kind, title.clone()),
                            );
                        }
                    },
                );
            }

            if let Some(err) = suggestions.error.clone() {
                Text(
                    err,
                    Modifier::empty().test_tag("emoji-suggest-error"),
                    text_style(12.0, FontWeight::MEDIUM, palette.danger_red),
                );
            }

            if !suggestions.suggested_emojis.is_empty()
                || (!is_secret && !suggestions.suggested_stickers.is_empty())
            {
                let glyphs = suggestions.suggested_emojis.clone();
                let stickers = if is_secret {
                    Vec::new()
                } else {
                    suggestions.suggested_stickers.clone()
                };
                FlowRow(
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag("emoji-suggest-results"),
                    FlowSpec::new()
                        .main_axis_spacing(4.0)
                        .cross_axis_spacing(4.0),
                    move || {
                        for (idx, glyph) in glyphs.iter().enumerate() {
                            let g = glyph.clone();
                            let tag = format!("emoji-suggest-glyph-{idx}");
                            PillButton(
                                g.clone(),
                                palette.surface_elevated,
                                palette.text_primary,
                                Modifier::empty().test_tag(tag),
                                move || {
                                    composer_state.edit(|buf| buf.insert(&g));
                                },
                            );
                        }
                        for item in &stickers {
                            SuggestedStickerTile(chat_id, item.clone(), palette, vm);
                        }
                    },
                );
            }
        },
    );
}

#[composable]
fn SuggestedStickerTile(
    chat_id: ChatId,
    item: StickerItem,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    let doc_id = item.doc_id;
    let access_hash = item.access_hash;
    let file_reference = item.file_reference;
    let emoji = item.emoji;
    let thumb = item.thumb_bytes;
    let tag = format!("emoji-suggest-sticker-{doc_id}");

    Box(
        Modifier::empty()
            .size_points(40.0, 40.0)
            .background(palette.surface)
            .rounded_corners(10.0)
            .clip_to_bounds()
            .clickable(move |_: Point| {
                vm.get().on_send_existing_document(
                    chat_id,
                    doc_id,
                    access_hash,
                    file_reference.clone(),
                );
            })
            .test_tag(tag),
        BoxSpec::new().content_alignment(Alignment::CENTER),
        move || {
            if let Some(bytes) = thumb.clone() {
                let key = content_image_key("suggest-sticker", &bytes);
                AsyncImage(
                    ImageRequest::bytes(key, bytes.to_arc()),
                    Some(emoji.clone()),
                    Modifier::empty().size_points(42.0, 42.0),
                    ContentScale::Fit,
                    || {},
                    |_| {},
                );
            } else {
                Text(
                    emoji.clone(),
                    Modifier::empty(),
                    text_style(24.0, FontWeight::NORMAL, palette.text_primary),
                );
            }
        },
    );
}
