//! Frequent contacts and recent chats in the empty, expanded search field.
use std::sync::Arc;

use crangram_client::{RecentPeer, TopPeersState};
use cranpose::{
    prelude::{
        Alignment, Box, BoxSpec, LazyColumn, LazyColumnSpec, LazyItems, LazyListScope,
        LinearArrangement, Modifier, PaddingValues, Point, Row, RowSpec, State, Text,
        TextWithOptions, VerticalAlignment, composable, rememberLazyListState,
        rememberMutableStateOf,
    },
    text::FontWeight,
};
use cranpose_coroflow::Handle;

use crate::{
    dialog_rows::DialogRowsContext,
    icons::{IconButtonSpec, IconKind, VectorIconButtonWithModifier},
    list_pane::ListPane,
    presentation::DialogListViewModel,
    theme::{CrangramPalette, text_style},
    widgets::{
        Avatar, AvatarSpec, ConfirmActionRow, CrangramVerticalScrollbar, GlassHairline, PillButton,
        single_line_options,
    },
};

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
            if !rows.is_empty() {
                ListPane(list, usize::from(frequent.is_some()), palette);
            }
            LazyColumn(
                Modifier::empty().fill_max_size(),
                list,
                LazyColumnSpec::new().content_padding(PaddingValues::new(
                    12.0,
                    ctx.top + 6.0,
                    12.0,
                    ctx.bottom + 8.0,
                )),
                move |scope| {
                    if let Some(peers) = frequent {
                        scope.item(move || {
                            crate::top_peers_strip::TopPeersStrip(peers.get(), palette, vm);
                        });
                    }
                    if rows.is_empty() {
                        return;
                    }
                    scope.item(move || {
                        if confirming.get() {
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
                        } else {
                            Row(
                                Modifier::empty()
                                    .fill_max_width()
                                    .padding_symmetric(6.0, 4.0),
                                RowSpec::new()
                                    .vertical_alignment(VerticalAlignment::CenterVertically),
                                move || {
                                    Text(
                                        "Recent",
                                        Modifier::empty().weight(1.0),
                                        text_style(
                                            17.0,
                                            FontWeight::SEMI_BOLD,
                                            palette.text_primary,
                                        ),
                                    );
                                    PillButton(
                                        "Clear all".into(),
                                        palette.surface,
                                        palette.accent_text,
                                        Modifier::empty().test_tag("clear-recent-searches"),
                                        move || confirming.set(true),
                                    );
                                },
                            );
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
                                GlassHairline(palette, 58.0, 12.0);
                            }
                        },
                    );
                },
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
fn RecentRow(peer: RecentPeer, palette: CrangramPalette, vm: Handle<DialogListViewModel>) {
    let chat = peer.id;
    let id = chat.stable_key();
    let row = RowSpec::new().vertical_alignment(VerticalAlignment::CenterVertically);
    Row(Modifier::empty().fill_max_width(), row, move || {
        let name = peer.title.clone();
        let image = peer.avatar_bytes.clone();
        Row(
            Modifier::empty()
                .weight(1.0)
                .test_tag(format!("recent-search-{id}"))
                .content_description(format!("Open {name}"))
                .clickable(move |_: Point| vm.get().on_open_search_chat(chat))
                .padding_symmetric(6.0, 8.0),
            RowSpec::new()
                .horizontal_arrangement(LinearArrangement::SpacedBy(10.0))
                .vertical_alignment(VerticalAlignment::CenterVertically),
            move || {
                Avatar(
                    name.clone(),
                    AvatarSpec {
                        color_index: peer.avatar_color,
                        size: 40.0,
                        online: false,
                        is_secret: false,
                        ring_color: palette.sidebar_bg,
                        cache_key: Some(format!("avatar-chat-{id}")),
                        image_bytes: image.clone(),
                    },
                    palette,
                );
                TextWithOptions(
                    name.clone(),
                    Modifier::empty().weight(1.0),
                    text_style(16.0, FontWeight::SEMI_BOLD, palette.text_primary),
                    single_line_options(),
                );
            },
        );
        VectorIconButtonWithModifier(
            IconKind::Close,
            IconButtonSpec::round(palette.surface, palette.text_secondary, 30.0),
            Modifier::empty()
                .test_tag(format!("forget-search-{id}"))
                .content_description(format!("Remove {} from recent searches", peer.title)),
            move || vm.get().on_forget_search(chat),
        );
    });
}
