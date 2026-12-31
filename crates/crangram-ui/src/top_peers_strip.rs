// Horizontal frequent-peers strip for empty search and Settings management card (`D10`).

use std::sync::Arc;

use crangram_client::{TopPeerEntry, TopPeersState};
use cranpose::{
    LaunchedEffect,
    prelude::{
        Column, ColumnSpec, LazyItems, LazyListScope, LazyRow, LazyRowSpec, LinearArrangement,
        Modifier, Row, RowSpec, Text, TextWithOptions, VerticalAlignment, composable,
        rememberLazyListState, rememberMutableStateOf,
    },
    text::FontWeight,
};
use cranpose_coroflow::Handle;

use crate::{
    icons::{IconButtonSpec, IconKind, VectorIconButtonWithModifier},
    presentation::{DialogListViewModel, SettingsViewModel},
    theme::{CrangramPalette, text_style},
    widgets::{Avatar, AvatarSpec, ConfirmActionRow, PillButton, single_line_options},
};

#[composable]
pub(crate) fn TopPeersStrip(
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
            .padding_each(6.0, 2.0, 6.0, 6.0)
            .test_tag("top-peers-strip"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            let err_hdr = error.clone();
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpaceBetween)
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    Text(
                        "Frequent",
                        Modifier::empty(),
                        text_style(11.5, FontWeight::SEMI_BOLD, palette.text_muted),
                    );
                    if let Some(err) = err_hdr.clone() {
                        TextWithOptions(
                            err,
                            Modifier::empty().test_tag("top-peers-strip-error"),
                            text_style(11.0, FontWeight::MEDIUM, palette.danger_red),
                            single_line_options(),
                        );
                    }
                },
            );
            let row_peers = Arc::clone(&peers);
            LazyRow(
                Modifier::empty().fill_max_width(),
                scroll,
                LazyRowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(8.0)),
                move |scope| {
                    let keys = Arc::clone(&row_peers);
                    let items = Arc::clone(&row_peers);
                    scope.items(
                        LazyItems::new(items.len())
                            .key(move |i| keys[i].chat_id.stable_key().cast_unsigned()),
                        move |i| TopPeerChip(items[i].clone(), palette, vm),
                    );
                },
            );
        },
    );
}

#[composable]
fn TopPeerChip(entry: TopPeerEntry, palette: CrangramPalette, vm: Handle<DialogListViewModel>) {
    let key = entry.chat_id.stable_key();
    let chat_id = entry.chat_id;
    let category = entry.category;
    let title = entry.title;
    let avatar_color = entry.avatar_color;
    let avatar_bytes = entry.avatar_bytes;
    if avatar_bytes.is_none() {
        LaunchedEffect(chat_id, async move |_| {
            vm.get().on_top_peer_visible(chat_id);
        });
    }

    Row(
        crate::glass::pill(Modifier::empty(), palette.surface)
            .padding_each(8.0, 5.0, 6.0, 5.0)
            .test_tag(format!("top-peer-{key}")),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            let open_title = title.clone();
            let open_bytes = avatar_bytes.clone();
            Row(
                Modifier::empty()
                    .content_description(format!("Open {title}"))
                    .clickable(move |_| vm.get().on_open_search_chat(chat_id))
                    .test_tag(format!("top-peer-open-{key}"))
                    .minimum_interactive_component_size(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    Avatar(
                        open_title.clone(),
                        AvatarSpec {
                            color_index: avatar_color,
                            size: 26.0,
                            online: false,
                            is_secret: false,
                            ring_color: palette.surface,
                            cache_key: Some(format!("avatar-top-{key}")),
                            image_bytes: open_bytes.clone(),
                        },
                        palette,
                    );
                    TextWithOptions(
                        open_title.clone(),
                        Modifier::empty().width_in(0.0, 96.0),
                        text_style(12.5, FontWeight::MEDIUM, palette.text_primary),
                        single_line_options(),
                    );
                },
            );
            VectorIconButtonWithModifier(
                IconKind::Close,
                IconButtonSpec::round(palette.surface, palette.text_secondary, 30.0),
                Modifier::empty()
                    .test_tag(format!("top-peer-remove-{key}"))
                    .content_description(format!("Remove {title} from frequent contacts")),
                move || vm.get().on_remove_top_peer(chat_id, category),
            );
        },
    );
}

#[composable]
pub(crate) fn TopPeersSettingsCard(
    top_peers: TopPeersState,
    palette: CrangramPalette,
    vm: Handle<SettingsViewModel>,
) {
    let confirm_clear = rememberMutableStateOf(|| false);
    let enabled = top_peers.enabled;
    let peer_count = top_peers.peers.len();
    let busy = top_peers.busy;
    let error = top_peers.error;

    Column(
        crate::glass::card(Modifier::empty().fill_max_width(), 14.0, palette)
            .padding(14.0)
            .test_tag("settings-top-peers-section"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpaceBetween)
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    Text(
                        "Frequent Peers",
                        Modifier::empty(),
                        text_style(14.5, FontWeight::SEMI_BOLD, palette.text_primary),
                    );
                    Text(
                        if enabled {
                            format!("{peer_count} synced")
                        } else {
                            "Off".to_owned()
                        },
                        Modifier::empty().test_tag("settings-top-peers-status"),
                        text_style(12.0, FontWeight::MEDIUM, palette.text_muted),
                    );
                },
            );
            Text(
                "Show frequently contacted people, groups, and channels synced with Telegram.",
                Modifier::empty(),
                text_style(12.0, FontWeight::NORMAL, palette.text_secondary),
            );
            PillButton(
                if enabled {
                    "Suggest Frequent Contacts: On".to_owned()
                } else {
                    "Suggest Frequent Contacts: Off".to_owned()
                },
                if enabled {
                    palette.accent_soft
                } else {
                    palette.surface
                },
                palette.accent_text,
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("settings-top-peers-toggle"),
                move || {
                    if !busy {
                        confirm_clear.set(false);
                        vm.get().on_set_top_peers_enabled(!enabled);
                    }
                },
            );
            if enabled && peer_count > 0 {
                if confirm_clear.get() {
                    ConfirmActionRow(
                        "Clear all frequent peer suggestions?",
                        "Confirm Clear",
                        palette,
                        move || {
                            vm.get().on_clear_all_top_peers();
                            confirm_clear.set(false);
                        },
                        move || confirm_clear.set(false),
                    );
                } else {
                    PillButton(
                        format!("Clear Frequent Peers ({peer_count})"),
                        palette.surface,
                        palette.danger_red,
                        Modifier::empty()
                            .fill_max_width()
                            .test_tag("settings-top-peers-clear"),
                        move || {
                            if !busy {
                                confirm_clear.set(true);
                            }
                        },
                    );
                }
            }
            if let Some(err) = error.clone() {
                Row(
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag("settings-top-peers-error"),
                    RowSpec::new()
                        .horizontal_arrangement(LinearArrangement::SpaceBetween)
                        .vertical_alignment(VerticalAlignment::CenterVertically),
                    move || {
                        Text(
                            err.clone(),
                            Modifier::empty().weight(1.0),
                            text_style(11.5, FontWeight::MEDIUM, palette.danger_red),
                        );
                        Text(
                            "Retry",
                            Modifier::empty()
                                .clickable(move |_| vm.get().on_refresh_top_peers())
                                .padding_each(8.0, 4.0, 4.0, 4.0)
                                .test_tag("settings-top-peers-retry"),
                            text_style(12.0, FontWeight::SEMI_BOLD, palette.accent_text),
                        );
                    },
                );
            }
        },
    );
}
