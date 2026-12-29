//! Full pinned messages list modal with jump, pagination, local banner dismissal,
//! and permission-aware single/bulk unpinning.

use std::sync::Arc;

use crangram_client::model::{
    ChatId, MessagePinAction, PinnedListState, PinnedMessageSummary, SearchPhase,
};
use cranpose::{
    liquid::LiquidTheme,
    prelude::{
        Alignment, Box, BoxSpec, Color, Column, ColumnSpec, LazyColumn, LazyColumnSpec, LazyItems,
        LazyListScope, LinearArrangement, Modifier, Point, Row, RowSpec, Text, TextWithOptions,
        VerticalAlignment, composable, rememberLazyListState, rememberMutableStateOf,
    },
    text::FontWeight,
    widgets::{CircularProgressIndicator, FlowRow, FlowSpec},
};
use cranpose_coroflow::Handle;

use crate::{
    icons::{IconButtonSpec, IconKind, VectorIcon, VectorIconButtonWithModifier},
    presentation::ChatViewModel,
    theme::{CrangramPalette, text_style},
    widgets::{
        Callback, CrangramVerticalScrollbar, IdCallback, PillButton, glass_modal_modifier,
        single_line_options,
    },
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum RowAction {
    Unpin,
    ReadOnly,
}

#[composable]
pub(crate) fn PinnedMessagesDialog(
    chat_id: ChatId,
    pinned: Arc<[PinnedMessageSummary]>,
    state: PinnedListState,
    on_jump: IdCallback,
    on_dismiss: Callback,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    crate::list_actions::ActionDialog(on_dismiss.clone(), move |place| {
        let pinned = Arc::clone(&pinned);
        let state = state.clone();
        let on_jump = on_jump.clone();
        let on_dismiss = on_dismiss.clone();
        LiquidTheme(palette.liquid_theme(), move || {
            let confirm_unpin_all = rememberMutableStateOf(|| false);
            let list_state = rememberLazyListState();
            let loaded = pinned.len();
            let total = usize::try_from(state.total_count)
                .unwrap_or(loaded)
                .max(loaded);
            let subtitle = if total > 0 {
                if loaded < total {
                    format!("Showing {loaded} of {total}")
                } else if total == 1 {
                    "1 pinned message".to_owned()
                } else {
                    format!("{total} pinned messages")
                }
            } else if state.phase == SearchPhase::Loading {
                "Loading…".to_owned()
            } else {
                "No pinned messages".to_owned()
            };
            let error_line = state.error.clone().or_else(|| match state.phase {
                SearchPhase::Offline => Some("Reconnect to load pinned messages".to_owned()),
                SearchPhase::Failed => Some("Could not load pinned messages".to_owned()),
                SearchPhase::Ready | SearchPhase::Loading => None,
            });
            let can_retry = matches!(state.phase, SearchPhase::Failed | SearchPhase::Offline);
            let row_action = if state.can_pin && !state.unpinning_all {
                RowAction::Unpin
            } else {
                RowAction::ReadOnly
            };
            let has_more = state.next_offset.is_some();
            let is_loading = state.phase == SearchPhase::Loading;
            let can_pin = state.can_pin;
            let banner_dismissed = state.banner_dismissed;
            let unpinning_all = state.unpinning_all;
            let close_cb = on_dismiss.clone();
            let jump_cb = on_jump.clone();
            let rows = Arc::clone(&pinned);

            Column(
                glass_modal_modifier(
                    place.padding(10.0).width_in(0.0, 440.0).fill_max_width(),
                    22.0,
                    palette,
                )
                .padding(12.0)
                .test_tag("pinned-list-dialog"),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
                move || {
                    let header_subtitle = subtitle.clone();
                    let close_header = close_cb.clone();
                    Row(
                        Modifier::empty()
                            .fill_max_width()
                            .padding_each(4.0, 0.0, 0.0, 0.0),
                        RowSpec::new()
                            .horizontal_arrangement(LinearArrangement::SpacedBy(10.0))
                            .vertical_alignment(VerticalAlignment::CenterVertically),
                        move || {
                            VectorIcon(IconKind::Pin, palette.accent_text, 18.0);
                            let sub = header_subtitle.clone();
                            Column(
                                Modifier::empty().weight(1.0),
                                ColumnSpec::new()
                                    .vertical_arrangement(LinearArrangement::SpacedBy(1.5)),
                                move || {
                                    TextWithOptions(
                                        "Pinned messages".to_owned(),
                                        Modifier::empty(),
                                        text_style(
                                            17.0,
                                            FontWeight::SEMI_BOLD,
                                            palette.text_primary,
                                        ),
                                        single_line_options(),
                                    );
                                    TextWithOptions(
                                        sub.clone(),
                                        Modifier::empty(),
                                        text_style(
                                            12.0,
                                            FontWeight::MEDIUM,
                                            palette.text_secondary,
                                        ),
                                        single_line_options(),
                                    );
                                },
                            );
                            let close_btn = close_header.clone();
                            VectorIconButtonWithModifier(
                                IconKind::Close,
                                IconButtonSpec::round(
                                    palette.surface,
                                    palette.text_secondary,
                                    32.0,
                                ),
                                Modifier::empty().test_tag("pinned-list-close"),
                                move || close_btn.call(),
                            );
                        },
                    );

                    if let Some(error_text) = error_line.clone() {
                        Row(
                            Modifier::empty()
                                .fill_max_width()
                                .background(palette.danger_soft)
                                .rounded_corners(14.0)
                                .padding_symmetric(10.0, 8.0),
                            RowSpec::new()
                                .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                                .vertical_alignment(VerticalAlignment::CenterVertically),
                            move || {
                                VectorIcon(IconKind::Alert, palette.danger_red, 16.0);
                                Text(
                                    error_text.clone(),
                                    Modifier::empty().weight(1.0).test_tag("pinned-list-error"),
                                    text_style(12.5, FontWeight::MEDIUM, palette.text_primary),
                                );
                                if can_retry {
                                    PillButton(
                                        "Retry".into(),
                                        palette.surface,
                                        palette.accent_text,
                                        Modifier::empty().test_tag("pinned-list-retry"),
                                        move || vm.get().on_refresh_pinned_messages(chat_id),
                                    );
                                }
                            },
                        );
                    }

                    if rows.is_empty() {
                        Box(
                            Modifier::empty()
                                .fill_max_width()
                                .padding_symmetric(12.0, 20.0),
                            BoxSpec::new().content_alignment(Alignment::CENTER),
                            move || {
                                if is_loading {
                                    Row(
                                        Modifier::empty(),
                                        RowSpec::new()
                                            .horizontal_arrangement(LinearArrangement::SpacedBy(
                                                8.0,
                                            ))
                                            .vertical_alignment(
                                                VerticalAlignment::CenterVertically,
                                            ),
                                        move || {
                                            CircularProgressIndicator(
                                                Modifier::empty().size_points(16.0, 16.0),
                                                palette.accent,
                                                2.0,
                                            );
                                            Text(
                                                "Loading pinned messages…",
                                                Modifier::empty(),
                                                text_style(
                                                    13.5,
                                                    FontWeight::MEDIUM,
                                                    palette.text_secondary,
                                                ),
                                            );
                                        },
                                    );
                                } else {
                                    Text(
                                        "No pinned messages in this chat",
                                        Modifier::empty().test_tag("pinned-list-empty"),
                                        text_style(
                                            13.5,
                                            FontWeight::MEDIUM,
                                            palette.text_secondary,
                                        ),
                                    );
                                }
                            },
                        );
                    } else {
                        let list_items = Arc::clone(&rows);
                        let list_jump = jump_cb.clone();
                        let list_close = close_cb.clone();
                        let list_height = ((rows.len() as f32) * 66.0).clamp(66.0, 360.0);
                        Box(
                            Modifier::empty()
                                .weight_with_fill(1.0, false)
                                .height(list_height)
                                .fill_max_width()
                                .clip_to_bounds(),
                            BoxSpec::new(),
                            move || {
                                let keys = Arc::clone(&list_items);
                                let items = Arc::clone(&list_items);
                                let row_jump = list_jump.clone();
                                let row_close = list_close.clone();
                                LazyColumn(
                                    Modifier::empty().fill_max_size(),
                                    list_state,
                                    LazyColumnSpec::new(),
                                    move |scope| {
                                        let keys = Arc::clone(&keys);
                                        let items = Arc::clone(&items);
                                        let jump_item = row_jump.clone();
                                        let close_item = row_close.clone();
                                        scope.items(
                                            LazyItems::new(items.len())
                                                .key(move |i| keys[i].message_id.cast_unsigned())
                                                .content_type(|_| 0),
                                            move |i| {
                                                PinnedMessageRow(
                                                    chat_id,
                                                    items[i].clone(),
                                                    row_action,
                                                    jump_item.clone(),
                                                    close_item.clone(),
                                                    palette,
                                                    vm,
                                                );
                                            },
                                        );
                                    },
                                );
                                CrangramVerticalScrollbar(
                                    list_state,
                                    palette,
                                    Modifier::empty().align(Alignment::CENTER_END),
                                );
                            },
                        );

                        if is_loading {
                            Row(
                                Modifier::empty()
                                    .fill_max_width()
                                    .padding_symmetric(8.0, 4.0),
                                RowSpec::new()
                                    .horizontal_arrangement(LinearArrangement::SpacedByAligned {
                                        spacing: 8.0,
                                        bias: 0.0,
                                    })
                                    .vertical_alignment(VerticalAlignment::CenterVertically),
                                move || {
                                    CircularProgressIndicator(
                                        Modifier::empty().size_points(14.0, 14.0),
                                        palette.accent,
                                        2.0,
                                    );
                                    Text(
                                        "Loading older pinned…",
                                        Modifier::empty(),
                                        text_style(
                                            12.5,
                                            FontWeight::MEDIUM,
                                            palette.text_secondary,
                                        ),
                                    );
                                },
                            );
                        } else if has_more {
                            PillButton(
                                "Load older pinned".into(),
                                palette.surface,
                                palette.accent_text,
                                Modifier::empty()
                                    .fill_max_width()
                                    .test_tag("pinned-load-older"),
                                move || vm.get().on_load_older_pinned(chat_id),
                            );
                        }

                        FlowRow(
                            Modifier::empty().fill_max_width(),
                            FlowSpec::new()
                                .main_axis_spacing(8.0)
                                .cross_axis_spacing(8.0),
                            move || {
                                let (toggle_label, toggle_bg, toggle_fg) = if banner_dismissed {
                                    ("Show banner", palette.accent_soft, palette.accent_text)
                                } else {
                                    ("Hide banner", palette.surface, palette.text_secondary)
                                };
                                PillButton(
                                    toggle_label.into(),
                                    toggle_bg,
                                    toggle_fg,
                                    Modifier::empty().test_tag("pinned-toggle-banner-btn"),
                                    move || {
                                        if banner_dismissed {
                                            vm.get().on_restore_pinned_banner(chat_id);
                                        } else {
                                            vm.get().on_dismiss_pinned_banner(chat_id);
                                        }
                                    },
                                );
                                if can_pin {
                                    if unpinning_all {
                                        Row(
                                            Modifier::empty()
                                                .test_tag("pinned-unpinning-all")
                                                .padding_symmetric(8.0, 6.0),
                                            RowSpec::new()
                                                .horizontal_arrangement(
                                                    LinearArrangement::SpacedBy(8.0),
                                                )
                                                .vertical_alignment(
                                                    VerticalAlignment::CenterVertically,
                                                ),
                                            move || {
                                                CircularProgressIndicator(
                                                    Modifier::empty().size_points(14.0, 14.0),
                                                    palette.danger_red,
                                                    2.0,
                                                );
                                                Text(
                                                    "Unpinning all…",
                                                    Modifier::empty(),
                                                    text_style(
                                                        13.0,
                                                        FontWeight::MEDIUM,
                                                        palette.text_secondary,
                                                    ),
                                                );
                                            },
                                        );
                                    } else if confirm_unpin_all.get() {
                                        PillButton(
                                            "Cancel".into(),
                                            palette.surface,
                                            palette.text_secondary,
                                            Modifier::empty().test_tag("pinned-unpin-all-cancel"),
                                            move || confirm_unpin_all.set(false),
                                        );
                                        PillButton(
                                            "Confirm unpin all".into(),
                                            palette.danger_soft,
                                            palette.danger_red,
                                            Modifier::empty().test_tag("pinned-unpin-all-confirm"),
                                            move || {
                                                confirm_unpin_all.set(false);
                                                vm.get().on_unpin_all_messages(chat_id);
                                            },
                                        );
                                    } else {
                                        PillButton(
                                            "Unpin all".into(),
                                            palette.danger_soft,
                                            palette.danger_red,
                                            Modifier::empty().test_tag("pinned-unpin-all-btn"),
                                            move || confirm_unpin_all.set(true),
                                        );
                                    }
                                }
                            },
                        );
                    }
                },
            );
        });
    });
}

#[composable]
fn PinnedMessageRow(
    chat_id: ChatId,
    item: PinnedMessageSummary,
    action: RowAction,
    on_jump: IdCallback,
    on_dismiss: Callback,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    let msg_id = item.message_id;
    let sender = if item.sender_name.is_empty() {
        "Pinned message".to_owned()
    } else {
        item.sender_name
    };
    let preview = if item.preview.is_empty() {
        "Message".to_owned()
    } else {
        item.preview
    };
    Box(
        Modifier::empty()
            .fill_max_width()
            .padding_symmetric(0.0, 3.0),
        BoxSpec::new(),
        move || {
            let sender = sender.clone();
            let preview = preview.clone();
            let jump = on_jump.clone();
            let dismiss = on_dismiss.clone();
            Row(
                Modifier::empty()
                    .fill_max_width()
                    .height_in(56.0, f32::INFINITY)
                    .background(palette.surface)
                    .rounded_corners(14.0)
                    .padding_symmetric(10.0, 8.0)
                    .test_tag(format!("pinned-row-{msg_id}")),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    let sender_col = sender.clone();
                    let preview_col = preview.clone();
                    let jump_click = jump.clone();
                    let dismiss_click = dismiss.clone();
                    Column(
                        Modifier::empty()
                            .weight(1.0)
                            .test_tag(format!("pinned-row-jump-{msg_id}"))
                            .clickable(move |_: Point| {
                                dismiss_click.call();
                                jump_click.call(msg_id);
                            })
                            .padding_symmetric(2.0, 2.0),
                        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(2.0)),
                        move || {
                            TextWithOptions(
                                sender_col.clone(),
                                Modifier::empty(),
                                text_style(12.5, FontWeight::SEMI_BOLD, palette.accent_text),
                                single_line_options(),
                            );
                            TextWithOptions(
                                preview_col.clone(),
                                Modifier::empty(),
                                text_style(13.5, FontWeight::NORMAL, palette.text_primary),
                                single_line_options(),
                            );
                        },
                    );
                    if action == RowAction::Unpin {
                        VectorIconButtonWithModifier(
                            IconKind::Close,
                            IconButtonSpec::compact(Color::TRANSPARENT, palette.text_muted, 32.0),
                            Modifier::empty()
                                .test_tag(format!("pinned-row-unpin-{msg_id}"))
                                .content_description("Unpin message"),
                            move || {
                                vm.get().on_update_message_pin(
                                    chat_id,
                                    msg_id,
                                    MessagePinAction::Unpin,
                                );
                            },
                        );
                    }
                },
            );
        },
    );
}
