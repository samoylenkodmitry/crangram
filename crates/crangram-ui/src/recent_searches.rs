//! Frequent contacts and recent chats in the empty, expanded search field.
use std::sync::Arc;

use crangram_client::{RecentPeer, TopPeersState};
use cranpose::{
    prelude::{
        Alignment, Box, BoxSpec, Column, ColumnSpec, LazyColumn, LazyColumnSpec, LazyItems,
        LazyListScope, LinearArrangement, Modifier, PaddingValues, Point, Row, RowSpec, State,
        Text, TextWithOptions, VerticalAlignment, composable, rememberLazyListState,
        rememberMutableStateOf,
    },
    text::FontWeight,
};
use cranpose_coroflow::Handle;

use crate::{
    bubble_avatar::SavedAvatar,
    dialog_rows::DialogRowsContext,
    frequent_row::FrequentRow,
    header_blur::{HeaderWords, ListGrows, ListVeil},
    icons::{IconKind, VectorIcon},
    line_icons::LineIcon,
    presentation::DialogListViewModel,
    theme::{CrangramPalette, text_style},
    widgets::{
        Avatar, AvatarSpec, Callback, ConfirmActionRow, CrangramVerticalScrollbar, GlassHairline,
        single_line_options,
    },
};

// The titles of the page start here, the rows start at `EDGE` as in the list of chats.
const SIDE: f32 = 28.0;
const EDGE: f32 = 16.0;
const PHOTO: f32 = 46.0;
const NAMES_AT: f32 = 72.0;
// The size of the button that forgets a chat.
const PRESS: f32 = 44.0;
// A finger needs more room than the words of a button.
const PRESS_ROOM: f32 = 10.0;

#[composable]
pub(crate) fn RecentSearches(
    peers: Arc<[RecentPeer]>,
    frequent: Option<State<TopPeersState>>,
    ctx: DialogRowsContext,
) {
    let list = rememberLazyListState();
    let palette = ctx.palette;
    let vm = ctx.vm;
    let confirming = rememberMutableStateOf(|| false);
    Box(
        Modifier::empty().fill_max_size(),
        BoxSpec::new(),
        move || {
            let rows = Arc::clone(&peers);
            LazyColumn(
                Modifier::empty().fill_max_size(),
                list,
                LazyColumnSpec::new().content_padding(PaddingValues::new(
                    0.0,
                    ctx.top + 6.0,
                    0.0,
                    ctx.bottom + 8.0,
                )),
                move |scope| {
                    if let Some(peers) = frequent {
                        scope.item(move || {
                            FrequentRow(peers.get(), palette, vm);
                        });
                    }
                    if rows.is_empty() {
                        return;
                    }
                    scope.item(move || {
                        if confirming.get() {
                            Box(
                                Modifier::empty().padding_symmetric(EDGE, 4.0),
                                BoxSpec::new(),
                                move || {
                                    ConfirmActionRow(
                                        "Remove recent searches?",
                                        "Clear",
                                        palette,
                                        move || {
                                            confirming.set(false);
                                            vm.get().on_clear_recent_searches();
                                        },
                                        move || confirming.set(false),
                                    );
                                },
                            );
                        } else {
                            RecentHeader(palette, Callback::new(move || confirming.set(true)));
                        }
                    });
                    let keys = Arc::clone(&rows);
                    let display = Arc::clone(&rows);
                    scope.items(
                        LazyItems::new(rows.len())
                            .key(move |i| keys[i].id.stable_key().cast_unsigned()),
                        move |i| {
                            RecentRow(display[i].clone(), palette, vm);
                            if i + 1 < display.len() {
                                GlassHairline(palette, NAMES_AT, EDGE);
                            }
                        },
                    );
                },
            );
            ListVeil(
                list,
                ListGrows::Down,
                HeaderWords::line(ctx.safe_top),
                palette,
            );
            CrangramVerticalScrollbar(
                list,
                palette,
                Modifier::empty()
                    .align(Alignment::CENTER_END)
                    .padding_each(0.0, ctx.top, 0.0, ctx.bottom),
            );
        },
    );
}

#[composable]
fn RecentHeader(palette: CrangramPalette, on_clear: Callback) {
    let row = RowSpec::new().vertical_alignment(VerticalAlignment::CenterVertically);
    Row(
        Modifier::empty()
            .fill_max_width()
            .padding_each(SIDE, 4.0, SIDE - PRESS_ROOM, 2.0),
        row,
        move || {
            Text(
                "Recent",
                Modifier::empty().weight(1.0),
                text_style(21.0, FontWeight::SEMI_BOLD, palette.text_primary),
            );
            let on_clear = on_clear.clone();
            Text(
                "Clear all",
                Modifier::empty()
                    .test_tag("clear-recent-searches")
                    .clickable(move |_: Point| on_clear.call())
                    .padding_symmetric(PRESS_ROOM, 11.0),
                text_style(17.0, FontWeight::MEDIUM, palette.accent_text),
            );
        },
    );
}

#[composable]
fn RecentRow(peer: RecentPeer, palette: CrangramPalette, vm: Handle<DialogListViewModel>) {
    let chat = peer.id;
    let id = chat.stable_key();
    let row = RowSpec::new().vertical_alignment(VerticalAlignment::CenterVertically);
    Row(Modifier::empty().fill_max_width(), row, move || {
        let name = peer.title.clone();
        let image = peer.avatar_bytes.clone();
        let detail = peer.detail.clone();
        Row(
            Modifier::empty()
                .weight(1.0)
                .test_tag(format!("recent-search-{id}"))
                .content_description(format!("Open {name}"))
                .clickable(move |_: Point| vm.get().on_open_search_chat(chat))
                .padding_each(EDGE, 9.0, 0.0, 9.0),
            RowSpec::new()
                .horizontal_arrangement(LinearArrangement::SpacedBy(NAMES_AT - EDGE - PHOTO))
                .vertical_alignment(VerticalAlignment::CenterVertically),
            move || {
                if peer.is_saved {
                    SavedAvatar(PHOTO);
                } else {
                    Avatar(
                        name.clone(),
                        AvatarSpec {
                            color_index: peer.avatar_color,
                            size: PHOTO,
                            online: false,
                            is_secret: false,
                            ring_color: palette.sidebar_bg,
                            cache_key: Some(format!("avatar-chat-{id}")),
                            image_bytes: image.clone(),
                        },
                        palette,
                    );
                }
                let name = name.clone();
                let detail = detail.clone();
                Column(
                    Modifier::empty().weight(1.0),
                    ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(2.0)),
                    move || {
                        TextWithOptions(
                            name.clone(),
                            Modifier::empty().fill_max_width(),
                            text_style(17.0, FontWeight::SEMI_BOLD, palette.text_primary),
                            single_line_options(),
                        );
                        if let Some(detail) = detail.clone() {
                            TextWithOptions(
                                detail,
                                Modifier::empty().fill_max_width(),
                                text_style(14.0, FontWeight::MEDIUM, palette.text_secondary),
                                single_line_options(),
                            );
                        }
                    },
                );
            },
        );
        Box(
            Modifier::empty()
                .size_points(PRESS, PRESS)
                .test_tag(format!("forget-search-{id}"))
                .content_description(format!("Remove {} from recent searches", peer.title))
                .clickable(move |_: Point| vm.get().on_forget_search(chat)),
            BoxSpec::new().content_alignment(Alignment::CENTER),
            move || {
                VectorIcon(
                    IconKind::Line(LineIcon::Cross),
                    palette.text_secondary,
                    14.0,
                );
            },
        );
    });
}
