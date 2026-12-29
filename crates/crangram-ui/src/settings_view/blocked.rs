//! Paged account block list inside Settings.

use std::sync::Arc;

use crangram_client::model::{BlockStatus, BlockedPeer};
use cranpose::{
    prelude::{
        Column, ColumnSpec, LazyColumn, LazyColumnSpec, LazyItems, LazyListScope,
        LinearArrangement, Modifier, Row, RowSpec, Text, TextWithOptions, VerticalAlignment,
        composable, rememberLazyListState, window_insets,
    },
    text::FontWeight,
    widgets::DialogSpec,
};
use cranpose_coroflow::{Handle, StateFlowCollect};

use crate::{
    presentation::SettingsViewModel,
    theme::{CrangramPalette, text_style},
    widgets::{
        Avatar, AvatarSpec, GlassHairline, PillButton, PillButtonEnabled, glass_modal_modifier,
        single_line_options,
    },
};

#[composable]
pub(super) fn BlockedDialog(vm: Handle<SettingsViewModel>, palette: CrangramPalette) {
    let list = vm.get().blocked().collectAsStateWithLifecycle().get();
    let scroll = rememberLazyListState();
    crate::glass::GlassDialog(
        DialogSpec::default().with_window_insets(false),
        move |_| vm.get().on_close_blocked(),
        move || {
            let list = Arc::clone(&list);
            let insets = window_insets().safe_area;
            crate::app::AppPage(palette, move || {
                let list = Arc::clone(&list);
                Column(
                    Modifier::empty()
                        .width_in(0.0, 600.0)
                        .fill_max_size()
                        .padding_each(
                            insets.left + 12.0,
                            insets.top + 8.0,
                            insets.right + 12.0,
                            insets.bottom + 8.0,
                        ),
                    ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
                    move || {
                        Row(
                            crate::glass::panel(
                                Modifier::empty().fill_max_width(),
                                28.0,
                                palette.surface,
                            )
                            .padding_each(16.0, 6.0, 6.0, 6.0),
                            RowSpec::new().vertical_alignment(VerticalAlignment::CenterVertically),
                            move || {
                                Text(
                                    "Blocked users",
                                    Modifier::empty().weight(1.0),
                                    text_style(18.0, FontWeight::BOLD, palette.text_primary),
                                );
                                PillButton(
                                    "Back".into(),
                                    palette.surface,
                                    palette.accent_text,
                                    Modifier::empty().test_tag("blocked-back"),
                                    move || vm.get().on_close_blocked(),
                                );
                            },
                        );
                        let status = list.status;
                        if status == BlockStatus::ChangeFailed {
                            Text(
                                "Telegram could not confirm this change. Try again.",
                                Modifier::empty(),
                                text_style(14.0, FontWeight::NORMAL, palette.text_primary),
                            );
                        }
                        let rows = Arc::clone(&list);
                        LazyColumn(
                            glass_modal_modifier(
                                Modifier::empty().fill_max_width().weight(1.0),
                                24.0,
                                palette,
                            )
                            .padding(10.0)
                            .clip_to_bounds(),
                            scroll,
                            LazyColumnSpec::new(),
                            move |scope| {
                                let keys = Arc::clone(&rows);
                                let items = Arc::clone(&rows);
                                scope.items(
                                    LazyItems::new(rows.peers.len()).key(move |i| {
                                        keys.peers[i].chat.stable_key().cast_unsigned()
                                    }),
                                    move |i| {
                                        let peer = items.peers[i].clone();
                                        let divider = i + 1 < items.peers.len();
                                        Column(
                                            Modifier::empty().fill_max_width(),
                                            ColumnSpec::new(),
                                            move || {
                                                BlockedRow(peer.clone(), status, vm, palette);
                                                if divider {
                                                    GlassHairline(palette, 42.0, 0.0);
                                                }
                                            },
                                        );
                                    },
                                );
                                if rows.peers.is_empty() && status == BlockStatus::Ready {
                                    scope.items(LazyItems::new(1), move |_| {
                                        Text(
                                            "No blocked users",
                                            Modifier::empty(),
                                            text_style(
                                                15.0,
                                                FontWeight::NORMAL,
                                                palette.text_secondary,
                                            ),
                                        );
                                    });
                                }
                                let more = rows.next.is_some();
                                scope.items(LazyItems::new(1), move |_| {
                                    let (label, refresh) = match status {
                                        BlockStatus::Loading => ("Loading…", false),
                                        BlockStatus::LoadFailed => ("Retry", true),
                                        BlockStatus::NextFailed => ("Retry", false),
                                        _ if more => ("Show more", false),
                                        _ => ("Refresh", true),
                                    };
                                    PillButtonEnabled(
                                        label.into(),
                                        palette.surface,
                                        palette.accent_text,
                                        !status.busy(),
                                        Modifier::empty().fill_max_width().test_tag("blocked-page"),
                                        move || {
                                            if refresh {
                                                vm.get().on_refresh_blocked();
                                            } else {
                                                vm.get().on_more_blocked();
                                            }
                                        },
                                    );
                                });
                            },
                        );
                    },
                );
            });
        },
    );
}

#[composable]
fn BlockedRow(
    peer: BlockedPeer,
    status: BlockStatus,
    vm: Handle<SettingsViewModel>,
    palette: CrangramPalette,
) {
    let chat = peer.chat;
    Row(
        Modifier::empty()
            .fill_max_width()
            .padding_symmetric(0.0, 6.0),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            Avatar(
                peer.name.clone(),
                AvatarSpec {
                    color_index: (chat.stable_key().unsigned_abs() % 8) as u8,
                    size: 34.0,
                    online: false,
                    is_secret: false,
                    ring_color: palette.surface,
                    cache_key: None,
                    image_bytes: None,
                },
                palette,
            );
            TextWithOptions(
                peer.name.clone(),
                Modifier::empty().weight(1.0),
                text_style(15.0, FontWeight::MEDIUM, palette.text_primary),
                single_line_options(),
            );
            let label = if status == BlockStatus::Updating(chat) {
                "Unblocking…"
            } else {
                "Unblock"
            };
            PillButtonEnabled(
                label.into(),
                palette.surface,
                palette.accent_text,
                !status.busy(),
                Modifier::empty()
                    .test_tag(format!("unblock-{}", chat.stable_key()))
                    .content_description(format!("Unblock {}", peer.name)),
                move || vm.get().on_unblock(chat),
            );
        },
    );
}
