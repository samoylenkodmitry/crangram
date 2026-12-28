// Composer expression picker panel: Emoji grid, installed Telegram Sticker sets, and Saved GIFs.

use std::sync::Arc;

use crangram_client::model::{ChatId, ExpressionPickerState, SavedGifItem, StickerItem};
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
use cranpose_coroflow::Handle;

use crate::{
    motion::rememberTouch,
    presentation::ChatViewModel,
    theme::{CrangramPalette, text_style},
    widgets::{CrangramVerticalScrollbar, PillButton, content_image_key, single_line_options},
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

#[composable]
pub(crate) fn ExpressionPickerPanel(
    chat_id: ChatId,
    composer_state: TextFieldState,
    picker: Arc<ExpressionPickerState>,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    let tab = rememberMutableStateOf(|| ExpressionTab::Emoji);
    let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);
    let sets_list_state = rememberLazyListState();
    let active_tab = tab.get();
    let is_secret = chat_id.is_secret();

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
                },
            );

            let picker_body = Arc::clone(&picker);
            Box(
                Modifier::empty()
                    .fill_max_width()
                    .weight(1.0)
                    .clip_to_bounds(),
                BoxSpec::new(),
                move || {
                    let picker_col = Arc::clone(&picker_body);
                    Column(
                        Modifier::empty()
                            .fill_max_width()
                            .vertical_scroll(scroll, false)
                            .padding_each(0.0, 2.0, 10.0, 4.0),
                        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
                        move || match active_tab {
                            ExpressionTab::Emoji => {
                                EmojiGrid(composer_state, palette);
                            }
                            ExpressionTab::Stickers => {
                                StickersGrid(
                                    chat_id,
                                    Arc::clone(&picker_col),
                                    sets_list_state,
                                    palette,
                                    vm,
                                );
                            }
                            ExpressionTab::Gifs => {
                                GifsGrid(chat_id, Arc::clone(&picker_col), palette, vm);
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
fn EmojiKey(glyph: &'static str, composer_state: TextFieldState, palette: CrangramPalette) {
    let touch = rememberTouch();
    let key = touch.wash(
        Modifier::empty().size_points(38.0, 38.0),
        12.0,
        palette.accent_soft,
    );
    Box(
        touch.clickable(key, move |_: Point| {
            composer_state.edit(|buf| buf.insert(glyph));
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
fn EmojiGrid(composer_state: TextFieldState, palette: CrangramPalette) {
    FlowRow(
        Modifier::empty().fill_max_width(),
        FlowSpec::new()
            .main_axis_spacing(4.0)
            .cross_axis_spacing(4.0),
        move || {
            for glyph in QUICK_EMOJIS {
                EmojiKey(glyph, composer_state, palette);
            }
        },
    );
}

#[composable]
fn StickersGrid(
    chat_id: ChatId,
    picker: Arc<ExpressionPickerState>,
    sets_list_state: cranpose::prelude::LazyListState,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    let sets = picker.sticker_sets.clone();
    let selected_id = picker.selected_set_id;
    let stickers = picker.stickers.clone();
    let loading = picker.loading_stickers;

    if !sets.is_empty() {
        let sets_row: Arc<[_]> = Arc::from(sets);
        LazyRow(
            Modifier::empty().fill_max_width().height(34.0),
            sets_list_state,
            LazyRowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(6.0)),
            move |scope| {
                let count = sets_row.len();
                let keys = Arc::clone(&sets_row);
                let list = Arc::clone(&sets_row);
                scope.items(
                    LazyItems::new(count)
                        .key(move |idx| keys[idx].id.cast_unsigned())
                        .content_type(|_| 0),
                    move |idx| {
                        let set = &list[idx];
                        let set_id = set.id;
                        let hash = set.access_hash;
                        let active = selected_id == Some(set_id);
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
                            move || vm.get().on_select_sticker_set(set_id, hash),
                        );
                    },
                );
            },
        );
    }

    if loading && stickers.is_empty() {
        PickerLoadingRow("Loading stickers…", palette);
        return;
    }
    if stickers.is_empty() {
        Text(
            "No installed sticker packs found on this account.",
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
            for item in stickers.iter().cloned() {
                StickerTile(chat_id, item, palette, vm);
            }
        },
    );
}

#[composable]
fn StickerTile(
    chat_id: ChatId,
    item: StickerItem,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    let doc_id = item.doc_id;
    let hash = item.access_hash;
    let file_ref = item.file_reference;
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
        },
    );
}

#[composable]
fn GifsGrid(
    chat_id: ChatId,
    picker: Arc<ExpressionPickerState>,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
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
fn GifTile(
    chat_id: ChatId,
    gif: SavedGifItem,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    let doc_id = gif.doc_id;
    let hash = gif.access_hash;
    let file_ref = gif.file_reference;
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
