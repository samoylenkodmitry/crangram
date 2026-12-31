// Composer expression picker panel: Emoji grid, Stickers (Favorites, Recents, installed packs,
// discovery & pack management), and GIFs (saved + inline @gif search).

use std::sync::Arc;

use crangram_client::{
    EmojiSuggestionCategoryKind, GifSaveAction, GifSearchResultItem, StickerFavoriteAction,
    StickerGifCatalogState,
    model::{ChatId, ExpressionPickerState, SavedGifItem, StickerItem},
};
use cranpose::{
    AsyncImage,
    prelude::{
        Alignment, Box, BoxSpec, Column, ColumnSpec, ContentScale, ImageRequest, LazyItems,
        LazyListScope, LazyRow, LazyRowSpec, LinearArrangement, Modifier, Point, Row, RowSpec,
        ScrollState, Text, TextFieldState, TextWithOptions, VerticalAlignment, composable,
        remember, rememberLazyListState, rememberMutableStateOf,
    },
    text::FontWeight,
    widgets::{CircularProgressIndicator, FlowRow, FlowSpec},
};
use cranpose_coroflow::{Handle, StateFlowCollect};

use crate::{
    motion::rememberTouch,
    presentation::ChatViewModel,
    stickers_gifs_ui::StickerPackManagerDialog,
    theme::{CrangramPalette, text_style},
    widgets::{
        Callback, CrangramVerticalScrollbar, InputFieldSpec, PillButton, StyledTextField,
        content_image_key, single_line_options,
    },
};

const QUICK_EMOJIS: [&str; 36] = [
    "😀", "😁", "😂", "🤣", "😉", "😊", "🥰", "😍", "😎", "🤔", "🥳", "🤯", "😭", "🫠", "🫡", "🤷",
    "❤️", "🔥", "👍", "👎", "👏", "👋", "🙏", "👌", "💪", "👀", "🧠", "🎉", "✨", "⭐", "💯", "✅",
    "🚀", "⚡", "🦀", "☕",
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum ExpressionTab {
    Emoji,
    Stickers,
    Gifs,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum StickerShelf {
    Pack,
    Favorites,
    Recents,
}

#[composable]
pub(crate) fn ExpressionPickerPanel(
    chat_id: ChatId,
    composer_state: TextFieldState,
    picker: Arc<ExpressionPickerState>,
    catalog: Arc<StickerGifCatalogState>,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    let tab = rememberMutableStateOf(|| ExpressionTab::Emoji);
    let shelf = rememberMutableStateOf(|| StickerShelf::Pack);
    let show_packs = rememberMutableStateOf(|| false);
    let gif_query_state = remember(|| TextFieldState::new("")).with(|s| *s);
    let suggest_query_state = remember(|| TextFieldState::new("")).with(|s| *s);
    let suggestions = vm
        .get()
        .emoji_suggestions()
        .collectAsStateWithLifecycle()
        .get();
    let catalog_requested = rememberMutableStateOf(|| false);
    if !catalog_requested.get()
        && suggestions.emoji_categories.is_empty()
        && !suggestions.loading_catalog
    {
        catalog_requested.set(true);
        vm.get()
            .on_load_emoji_suggestions_catalog(suggestions.available_languages.clone());
    }
    let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);
    let sets_list_state = rememberLazyListState();
    let active_tab = tab.get();
    let is_secret = chat_id.is_secret();

    if show_packs.get() && !is_secret {
        StickerPackManagerDialog(
            Arc::clone(&picker),
            Arc::clone(&catalog),
            palette,
            vm,
            Callback::new(move || show_packs.set(false)),
        );
    }

    Column(
        crate::glass::panel(
            Modifier::empty()
                .fill_max_width()
                .height(236.0)
                .padding_symmetric(8.0, 3.0),
            24.0,
            palette.sidebar_bg,
        )
        .clip_to_bounds()
        .padding_symmetric(12.0, 10.0)
        .test_tag("expression-picker"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    for (kind, label, tag) in [
                        (ExpressionTab::Emoji, "Emoji", "expr-tab-emoji"),
                        (ExpressionTab::Stickers, "Stickers", "expr-tab-stickers"),
                        (ExpressionTab::Gifs, "GIFs", "expr-tab-gifs"),
                    ] {
                        if is_secret && kind != ExpressionTab::Emoji {
                            continue;
                        }
                        let selected = active_tab == kind;
                        PillButton(
                            label.to_string(),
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
                                tab.set(kind);
                                match kind {
                                    ExpressionTab::Emoji => {}
                                    ExpressionTab::Stickers => vm.get().on_load_sticker_sets(),
                                    ExpressionTab::Gifs => vm.get().on_load_saved_gifs(),
                                }
                            },
                        );
                    }
                    if !is_secret {
                        PillButton(
                            "Packs".into(),
                            palette.surface,
                            palette.accent_text,
                            Modifier::empty().test_tag("sticker-manage-packs-btn"),
                            move || {
                                vm.get().on_load_sticker_sets();
                                vm.get().on_load_featured_stickers();
                                show_packs.set(true);
                            },
                        );
                    }
                },
            );

            let picker_body = Arc::clone(&picker);
            let catalog_body = Arc::clone(&catalog);
            let suggestions_body = Arc::clone(&suggestions);
            Box(
                Modifier::empty()
                    .fill_max_width()
                    .weight(1.0)
                    .clip_to_bounds(),
                BoxSpec::new(),
                move || {
                    let picker_col = Arc::clone(&picker_body);
                    let catalog_col = Arc::clone(&catalog_body);
                    let suggestions_col = Arc::clone(&suggestions_body);
                    Column(
                        Modifier::empty()
                            .fill_max_width()
                            .vertical_scroll(scroll, false)
                            .padding_each(0.0, 2.0, 10.0, 4.0),
                        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
                        move || match active_tab {
                            ExpressionTab::Emoji => {
                                crate::emoji_suggestions_ui::EmojiSuggestionsControls(
                                    chat_id,
                                    EmojiSuggestionCategoryKind::Emoji,
                                    suggest_query_state,
                                    composer_state,
                                    Arc::clone(&suggestions_col),
                                    palette,
                                    vm,
                                );
                                EmojiGrid(palette, move |glyph| {
                                    composer_state.edit(|buffer| buffer.insert(glyph));
                                });
                            }
                            ExpressionTab::Stickers => {
                                crate::emoji_suggestions_ui::EmojiSuggestionsControls(
                                    chat_id,
                                    EmojiSuggestionCategoryKind::Stickers,
                                    suggest_query_state,
                                    composer_state,
                                    Arc::clone(&suggestions_col),
                                    palette,
                                    vm,
                                );
                                StickersGrid(
                                    chat_id,
                                    Arc::clone(&picker_col),
                                    Arc::clone(&catalog_col),
                                    shelf,
                                    sets_list_state,
                                    palette,
                                    vm,
                                );
                            }
                            ExpressionTab::Gifs => {
                                GifsGrid(
                                    chat_id,
                                    Arc::clone(&picker_col),
                                    Arc::clone(&catalog_col),
                                    gif_query_state,
                                    palette,
                                    vm,
                                );
                            }
                        },
                    );
                    CrangramVerticalScrollbar(
                        scroll,
                        palette,
                        Modifier::empty().align(Alignment::CENTER_END),
                    );
                },
            );
        },
    );
}

#[composable]
fn EmojiKey(
    glyph: &'static str,
    palette: CrangramPalette,
    choose: impl Fn(&'static str) + 'static,
) {
    let touch = rememberTouch();
    let key = touch.wash(
        Modifier::empty().size_points(38.0, 38.0),
        12.0,
        palette.accent_soft,
    );
    Box(
        touch.clickable(key.content_description(glyph), move |_: Point| {
            choose(glyph);
        }),
        BoxSpec::new().content_alignment(Alignment::CENTER),
        move || {
            Text(
                glyph,
                touch.lift(Modifier::empty(), 0.3),
                text_style(24.0, FontWeight::NORMAL, palette.text_primary),
            );
        },
    );
}

#[composable]
pub(crate) fn EmojiGrid(palette: CrangramPalette, choose: impl Fn(&'static str) + Copy + 'static) {
    FlowRow(
        Modifier::empty().fill_max_width(),
        FlowSpec::new()
            .main_axis_spacing(4.0)
            .cross_axis_spacing(4.0),
        move || {
            for glyph in QUICK_EMOJIS {
                EmojiKey(glyph, palette, choose);
            }
        },
    );
}

#[composable]
fn StickersGrid(
    chat_id: ChatId,
    picker: Arc<ExpressionPickerState>,
    catalog: Arc<StickerGifCatalogState>,
    shelf: cranpose::prelude::MutableState<StickerShelf>,
    sets_list_state: cranpose::prelude::LazyListState,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    let active_shelf = shelf.get();
    let sets = picker.sticker_sets.clone();
    let selected_id = picker.selected_set_id;
    let loading = picker.loading_stickers || catalog.loading_discovery;
    let faved_ids: Arc<[i64]> = Arc::from(
        catalog
            .faved_stickers
            .iter()
            .map(|s| s.doc_id)
            .collect::<Vec<_>>(),
    );

    let sets_row: Arc<[_]> = Arc::from(sets);
    LazyRow(
        Modifier::empty().fill_max_width().height(34.0),
        sets_list_state,
        LazyRowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(6.0)),
        move |scope| {
            scope.item(move || {
                let active = active_shelf == StickerShelf::Favorites;
                PillButton(
                    "★ Fav".into(),
                    if active {
                        palette.accent_soft
                    } else {
                        palette.surface
                    },
                    if active {
                        palette.accent_text
                    } else {
                        palette.text_secondary
                    },
                    Modifier::empty().test_tag("sticker-tab-favorites"),
                    move || shelf.set(StickerShelf::Favorites),
                );
            });
            scope.item(move || {
                let active = active_shelf == StickerShelf::Recents;
                PillButton(
                    "Recent".into(),
                    if active {
                        palette.accent_soft
                    } else {
                        palette.surface
                    },
                    if active {
                        palette.accent_text
                    } else {
                        palette.text_secondary
                    },
                    Modifier::empty().test_tag("sticker-tab-recents"),
                    move || shelf.set(StickerShelf::Recents),
                );
            });
            let count = sets_row.len();
            let keys = Arc::clone(&sets_row);
            let list = Arc::clone(&sets_row);
            scope.items(
                LazyItems::new(count)
                    .key(move |idx| keys[idx].id.cast_unsigned() + 2)
                    .content_type(|_| 1),
                move |idx| {
                    let set = &list[idx];
                    let set_id = set.id;
                    let hash = set.access_hash;
                    let active = active_shelf == StickerShelf::Pack && selected_id == Some(set_id);
                    PillButton(
                        set.title.clone(),
                        if active {
                            palette.accent_soft
                        } else {
                            palette.surface
                        },
                        if active {
                            palette.accent_text
                        } else {
                            palette.text_secondary
                        },
                        Modifier::empty().test_tag(format!("sticker-set-{set_id}")),
                        move || {
                            shelf.set(StickerShelf::Pack);
                            vm.get().on_select_sticker_set(set_id, hash);
                        },
                    );
                },
            );
        },
    );

    if active_shelf == StickerShelf::Recents && !catalog.recent_stickers.is_empty() {
        Row(
            Modifier::empty().fill_max_width(),
            RowSpec::new()
                .horizontal_arrangement(LinearArrangement::SpaceBetween)
                .vertical_alignment(VerticalAlignment::CenterVertically),
            move || {
                Text(
                    "Recently used",
                    Modifier::empty(),
                    text_style(12.0, FontWeight::SEMI_BOLD, palette.text_muted),
                );
                PillButton(
                    "Clear Recents".into(),
                    palette.surface,
                    palette.danger_red,
                    Modifier::empty().test_tag("sticker-clear-recents-btn"),
                    move || vm.get().on_clear_recent_stickers(),
                );
            },
        );
    }

    let items: Vec<StickerItem> = match active_shelf {
        StickerShelf::Pack => picker.stickers.clone(),
        StickerShelf::Favorites => catalog.faved_stickers.clone(),
        StickerShelf::Recents => catalog.recent_stickers.clone(),
    };

    if loading && items.is_empty() {
        PickerLoadingRow("Loading stickers…", palette);
        return;
    }
    if items.is_empty() {
        let empty_msg = match active_shelf {
            StickerShelf::Pack => "No installed sticker packs found on this account.",
            StickerShelf::Favorites => "No favorite stickers yet.",
            StickerShelf::Recents => "No recent stickers yet.",
        };
        Text(
            empty_msg,
            Modifier::empty().padding_vertical(12.0),
            text_style(12.5, FontWeight::NORMAL, palette.text_muted),
        );
        return;
    }

    FlowRow(
        Modifier::empty().fill_max_width(),
        FlowSpec::new()
            .main_axis_spacing(8.0)
            .cross_axis_spacing(8.0),
        move || {
            for item in items.iter().cloned() {
                let is_faved = faved_ids.contains(&item.doc_id);
                StickerTile(chat_id, item, is_faved, palette, vm);
            }
        },
    );
}

#[composable]
fn StickerTile(
    chat_id: ChatId,
    item: StickerItem,
    is_faved: bool,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    let doc_id = item.doc_id;
    let hash = item.access_hash;
    let file_ref = item.file_reference;
    let fave_ref = file_ref.clone();
    let emoji = item.emoji;
    let thumb = item.thumb_bytes;
    Box(
        Modifier::empty()
            .size_points(62.0, 62.0)
            .background(palette.surface)
            .rounded_corners(12.0)
            .clip_to_bounds()
            .clickable(move |_: Point| {
                vm.get()
                    .on_send_existing_document(chat_id, doc_id, hash, file_ref.clone());
            })
            .test_tag(format!("sticker-tile-{doc_id}")),
        BoxSpec::new().content_alignment(Alignment::CENTER),
        move || {
            if let Some(bytes) = thumb.as_ref() {
                let key = content_image_key("sticker-thumb", bytes);
                AsyncImage(
                    ImageRequest::bytes(key, bytes.to_arc()),
                    None::<String>,
                    Modifier::empty().size_points(54.0, 54.0),
                    ContentScale::Fit,
                    || {},
                    |_| {},
                );
            } else {
                Text(
                    emoji.clone(),
                    Modifier::empty(),
                    text_style(28.0, FontWeight::NORMAL, palette.text_primary),
                );
            }
            let star_ref = fave_ref.clone();
            Box(
                Modifier::empty()
                    .align(Alignment::TOP_END)
                    .padding(2.0)
                    .background(palette.scrim)
                    .rounded_corners(6.0)
                    .padding_symmetric(4.0, 1.0)
                    .clickable(move |_: Point| {
                        let action = if is_faved {
                            StickerFavoriteAction::Remove
                        } else {
                            StickerFavoriteAction::Add
                        };
                        vm.get()
                            .on_fave_sticker(doc_id, hash, star_ref.clone(), action);
                    })
                    .test_tag(format!("sticker-fave-toggle-{doc_id}")),
                BoxSpec::new(),
                move || {
                    Text(
                        if is_faved { "★" } else { "☆" },
                        Modifier::empty(),
                        text_style(10.0, FontWeight::BOLD, palette.text_on_accent),
                    );
                },
            );
        },
    );
}

#[composable]
fn GifsGrid(
    chat_id: ChatId,
    picker: Arc<ExpressionPickerState>,
    catalog: Arc<StickerGifCatalogState>,
    query_state: TextFieldState,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    Row(
        Modifier::empty().fill_max_width(),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            StyledTextField(
                query_state,
                InputFieldSpec::single_line("Search @gif…").with_submit(Callback::new(move || {
                    vm.get()
                        .on_search_gifs(chat_id, query_state.text(), String::new());
                })),
                Modifier::empty().weight(1.0).test_tag("gif-search-input"),
                palette,
            );
            PillButton(
                "Search".into(),
                palette.accent,
                palette.text_on_accent,
                Modifier::empty().test_tag("gif-search-btn"),
                move || {
                    vm.get()
                        .on_search_gifs(chat_id, query_state.text(), String::new());
                },
            );
        },
    );

    if !catalog.gif_search_query.is_empty() || !catalog.gif_search_results.is_empty() {
        if catalog.loading_gif_search && catalog.gif_search_results.is_empty() {
            PickerLoadingRow("Searching GIFs…", palette);
            return;
        }
        if catalog.gif_search_results.is_empty() {
            Text(
                "No GIFs found for that search.",
                Modifier::empty().padding_vertical(8.0),
                text_style(12.5, FontWeight::NORMAL, palette.text_muted),
            );
            return;
        }
        let results = catalog.gif_search_results.clone();
        let query_id = catalog.gif_query_id.unwrap_or(0);
        let saved_ids: Arc<[i64]> = Arc::from(
            picker
                .saved_gifs
                .iter()
                .map(|g| g.doc_id)
                .collect::<Vec<_>>(),
        );
        FlowRow(
            Modifier::empty().fill_max_width(),
            FlowSpec::new()
                .main_axis_spacing(8.0)
                .cross_axis_spacing(8.0),
            move || {
                for item in results.iter().cloned() {
                    let is_saved = item
                        .doc
                        .as_ref()
                        .is_some_and(|d| saved_ids.contains(&d.doc_id));
                    GifSearchTile(chat_id, query_id, item, is_saved, palette, vm);
                }
            },
        );
        if let Some(next_offset) = catalog.gif_next_offset.clone() {
            let active_query = catalog.gif_search_query.clone();
            PillButton(
                "Load More GIFs".into(),
                palette.surface,
                palette.accent_text,
                Modifier::empty().test_tag("gif-search-more-btn"),
                move || {
                    vm.get()
                        .on_search_gifs(chat_id, active_query.clone(), next_offset.clone());
                },
            );
        }
        return;
    }

    if picker.loading_gifs && picker.saved_gifs.is_empty() {
        PickerLoadingRow("Loading saved GIFs…", palette);
        return;
    }
    if picker.saved_gifs.is_empty() {
        Text(
            "No saved GIFs yet.",
            Modifier::empty().padding_vertical(12.0),
            text_style(12.5, FontWeight::NORMAL, palette.text_muted),
        );
        return;
    }
    let gifs = picker.saved_gifs.clone();
    FlowRow(
        Modifier::empty().fill_max_width(),
        FlowSpec::new()
            .main_axis_spacing(8.0)
            .cross_axis_spacing(8.0),
        move || {
            for gif in gifs.iter().cloned() {
                GifTile(chat_id, gif, palette, vm);
            }
        },
    );
}

#[composable]
fn GifSearchTile(
    chat_id: ChatId,
    query_id: i64,
    item: GifSearchResultItem,
    is_saved: bool,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    let result_id = item.id.clone();
    let tag_id = item.id.clone();
    let thumb = item.thumb_bytes.clone();
    let doc = item.doc.clone();
    Box(
        Modifier::empty()
            .size_points(96.0, 68.0)
            .background(palette.surface)
            .rounded_corners(10.0)
            .clip_to_bounds()
            .clickable(move |_: Point| {
                vm.get()
                    .on_send_inline_gif(chat_id, query_id, result_id.clone());
            })
            .test_tag(format!("gif-search-tile-{tag_id}")),
        BoxSpec::new().content_alignment(Alignment::CENTER),
        move || {
            if let Some(bytes) = thumb.as_ref() {
                let key = content_image_key("gif-search-thumb", bytes);
                AsyncImage(
                    ImageRequest::bytes(key, bytes.to_arc()),
                    None::<String>,
                    Modifier::empty().fill_max_size(),
                    ContentScale::Crop,
                    || {},
                    |_| {},
                );
            } else {
                TextWithOptions(
                    item.title.clone(),
                    Modifier::empty().padding_horizontal(6.0),
                    text_style(11.0, FontWeight::MEDIUM, palette.text_secondary),
                    single_line_options(),
                );
            }
            if let Some(doc_meta) = doc.clone() {
                let doc_id = doc_meta.doc_id;
                let access_hash = doc_meta.access_hash;
                let file_ref = doc_meta.file_reference;
                Box(
                    Modifier::empty()
                        .align(Alignment::TOP_END)
                        .padding(3.0)
                        .background(palette.scrim)
                        .rounded_corners(5.0)
                        .padding_symmetric(5.0, 2.0)
                        .clickable(move |_: Point| {
                            let action = if is_saved {
                                GifSaveAction::Remove
                            } else {
                                GifSaveAction::Save
                            };
                            vm.get()
                                .on_save_gif(doc_id, access_hash, file_ref.clone(), action);
                        })
                        .test_tag(format!("gif-save-toggle-{doc_id}")),
                    BoxSpec::new(),
                    move || {
                        Text(
                            if is_saved { "Saved" } else { "Save" },
                            Modifier::empty(),
                            text_style(9.5, FontWeight::BOLD, palette.text_on_accent),
                        );
                    },
                );
            }
            let edit_thumb = thumb.as_ref().map(|b| b.as_slice().to_vec());
            let edit_tag = tag_id.clone();
            Box(
                Modifier::empty()
                    .align(Alignment::BOTTOM_END)
                    .padding(3.0)
                    .background(palette.scrim)
                    .rounded_corners(5.0)
                    .padding_symmetric(5.0, 2.0)
                    .clickable(move |_: Point| {
                        vm.get().on_edit_gif(
                            chat_id,
                            format!("gif_{edit_tag}.png"),
                            edit_thumb.clone(),
                        );
                    })
                    .test_tag(format!("gif-search-edit-{tag_id}")),
                BoxSpec::new(),
                move || {
                    Text(
                        "Edit",
                        Modifier::empty(),
                        text_style(9.5, FontWeight::BOLD, palette.text_on_accent),
                    );
                },
            );
        },
    );
}

#[composable]
fn GifTile(
    chat_id: ChatId,
    gif: SavedGifItem,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    let doc_id = gif.doc_id;
    let hash = gif.access_hash;
    let file_ref = gif.file_reference;
    let unsave_ref = file_ref.clone();
    let thumb = gif.thumb_bytes;
    Box(
        Modifier::empty()
            .size_points(96.0, 68.0)
            .background(palette.surface)
            .rounded_corners(10.0)
            .clip_to_bounds()
            .clickable(move |_: Point| {
                vm.get()
                    .on_send_existing_document(chat_id, doc_id, hash, file_ref.clone());
            })
            .test_tag(format!("gif-tile-{doc_id}")),
        BoxSpec::new().content_alignment(Alignment::CENTER),
        move || {
            if let Some(bytes) = thumb.as_ref() {
                let key = content_image_key("gif-thumb", bytes);
                AsyncImage(
                    ImageRequest::bytes(key, bytes.to_arc()),
                    None::<String>,
                    Modifier::empty().fill_max_size(),
                    ContentScale::Crop,
                    || {},
                    |_| {},
                );
            }
            Box(
                Modifier::empty()
                    .align(Alignment::TOP_START)
                    .padding(4.0)
                    .background(palette.scrim)
                    .rounded_corners(5.0)
                    .padding_symmetric(5.0, 2.0),
                BoxSpec::new(),
                move || {
                    TextWithOptions(
                        "GIF",
                        Modifier::empty(),
                        text_style(10.0, FontWeight::BOLD, palette.text_on_accent),
                        single_line_options(),
                    );
                },
            );
            let edit_thumb = thumb.as_ref().map(|b| b.as_slice().to_vec());
            Box(
                Modifier::empty()
                    .align(Alignment::BOTTOM_END)
                    .padding(4.0)
                    .background(palette.scrim)
                    .rounded_corners(5.0)
                    .padding_symmetric(5.0, 2.0)
                    .clickable(move |_: Point| {
                        vm.get().on_edit_gif(
                            chat_id,
                            format!("gif_{doc_id}.png"),
                            edit_thumb.clone(),
                        );
                    })
                    .test_tag(format!("gif-edit-{doc_id}")),
                BoxSpec::new(),
                move || {
                    Text(
                        "Edit",
                        Modifier::empty(),
                        text_style(9.5, FontWeight::BOLD, palette.text_on_accent),
                    );
                },
            );
            let remove_ref = unsave_ref.clone();
            Box(
                Modifier::empty()
                    .align(Alignment::TOP_END)
                    .padding(4.0)
                    .background(palette.scrim)
                    .rounded_corners(5.0)
                    .padding_symmetric(5.0, 1.0)
                    .clickable(move |_: Point| {
                        vm.get().on_save_gif(
                            doc_id,
                            hash,
                            remove_ref.clone(),
                            GifSaveAction::Remove,
                        );
                    })
                    .test_tag(format!("gif-unsave-{doc_id}")),
                BoxSpec::new(),
                move || {
                    Text(
                        "×",
                        Modifier::empty(),
                        text_style(10.0, FontWeight::BOLD, palette.text_on_accent),
                    );
                },
            );
        },
    );
}

#[composable]
fn PickerLoadingRow(label: &'static str, palette: CrangramPalette) {
    Row(
        Modifier::empty().fill_max_width().padding_vertical(12.0),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            CircularProgressIndicator(
                Modifier::empty().size_points(14.0, 14.0),
                palette.accent,
                2.0,
            );
            Text(
                label,
                Modifier::empty(),
                text_style(12.5, FontWeight::NORMAL, palette.text_secondary),
            );
        },
    );
}
