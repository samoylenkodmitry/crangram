//! The pictures of frequent contacts over the recent chats.

use std::sync::Arc;

use crangram_client::{ChatId, TopPeerEntry, TopPeersState};
use cranpose::{LaunchedEffect, prelude::*, text::FontWeight};
use cranpose_coroflow::Handle;

use crate::{
    bubble_avatar::BubbleAvatar,
    icons::IconKind,
    list_actions::{QuickMenu, QuickMenuItem},
    presentation::DialogListViewModel,
    theme::{CrangramPalette, centered_text_style, on_background, text_style},
    widgets::{AvatarSpec, Callback, single_line_options},
};

const PHOTO: f32 = 80.0;
const STEP: f32 = 103.0;
const SIDE: f32 = 28.0;

#[composable]
pub(crate) fn FrequentRow(
    top_peers: TopPeersState,
    palette: CrangramPalette,
    vm: Handle<DialogListViewModel>,
) {
    let scroll = rememberLazyListState();
    let peers: Arc<[TopPeerEntry]> = top_peers.peers.into();
    let error = top_peers.error;
    Column(
        Modifier::empty()
            .fill_max_width()
            .padding_each(0.0, 0.0, 0.0, 12.0)
            .test_tag("top-peers-strip"),
        ColumnSpec::new(),
        move || {
            Text(
                "Frequent",
                Modifier::empty().padding_each(SIDE, 2.0, SIDE, 17.0),
                on_background(
                    text_style(21.0, FontWeight::SEMI_BOLD, palette.text_primary),
                    palette,
                ),
            );
            if let Some(error) = error.clone() {
                TextWithOptions(
                    error,
                    Modifier::empty()
                        .test_tag("top-peers-strip-error")
                        .padding_each(SIDE, 0.0, SIDE, 10.0),
                    text_style(14.0, FontWeight::MEDIUM, palette.danger_red),
                    single_line_options(),
                );
            }
            let row_peers = Arc::clone(&peers);
            let edge = SIDE - (STEP - PHOTO) * 0.5;
            LazyRow(
                Modifier::empty().fill_max_width(),
                scroll,
                LazyRowSpec::new().content_padding(PaddingValues::new(edge, 0.0, edge, 0.0)),
                move |scope| {
                    let keys = Arc::clone(&row_peers);
                    let items = Arc::clone(&row_peers);
                    scope.items(
                        LazyItems::new(items.len())
                            .key(move |i| keys[i].chat_id.stable_key().cast_unsigned()),
                        move |i| FrequentPeer(items[i].clone(), palette, vm),
                    );
                },
            );
        },
    );
}

#[composable]
fn FrequentPeer(entry: TopPeerEntry, palette: CrangramPalette, vm: Handle<DialogListViewModel>) {
    let chat = entry.chat_id;
    let key = chat.stable_key();
    let menu = rememberMutableStateOf(|| false);
    if entry.avatar_bytes.is_none() {
        LaunchedEffect(chat, async move |_| {
            vm.get().on_top_peer_visible(chat);
        });
    }
    if menu.get() {
        let category = entry.category;
        QuickMenu(
            entry.title.clone(),
            palette,
            Callback::new(move || menu.set(false)),
            move || {
                QuickMenuItem(
                    IconKind::Close,
                    "Remove from frequent contacts",
                    palette,
                    move || {
                        menu.set(false);
                        vm.get().on_remove_top_peer(chat, category);
                    },
                );
            },
        );
    }
    Column(
        Modifier::empty()
            .width(STEP)
            .test_tag(format!("top-peer-open-{key}"))
            .content_description(format!("Open {}", entry.title))
            .on_long_press("Show actions", move || menu.set(true))
            .clickable(move |_: Point| vm.get().on_open_search_chat(chat)),
        ColumnSpec::new().horizontal_alignment(HorizontalAlignment::CenterHorizontally),
        move || {
            BubbleAvatar(
                entry.title.clone(),
                AvatarSpec {
                    color_index: entry.avatar_color,
                    size: PHOTO,
                    online: entry.online,
                    is_secret: false,
                    ring_color: palette.window_bg,
                    cache_key: Some(format!("avatar-top-{key}")),
                    image_bytes: entry.avatar_bytes.clone(),
                },
                palette,
            );
            TextWithOptions(
                short_name(chat, &entry.title),
                Modifier::empty()
                    .padding_each(4.0, 5.0, 4.0, 0.0)
                    .fill_max_width(),
                on_background(
                    centered_text_style(16.5, FontWeight::MEDIUM, palette.text_primary),
                    palette,
                ),
                single_line_options(),
            );
        },
    );
}

// The first name is enough beside the picture of a person.
fn short_name(chat: ChatId, title: &str) -> String {
    let name = match chat {
        ChatId::User(_) => title.split_whitespace().next(),
        _ => None,
    };
    name.unwrap_or(title).to_owned()
}
