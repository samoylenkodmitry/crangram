//! Floating unread mentions (`@`) and unread reactions (`♥`) jump controls
//! with long-press / secondary-click bulk clear actions.

use crangram_client::model::{ChatId, UnreadAlertKind, UnreadAlertsState};
use cranpose::{
    prelude::{
        Alignment, Box, BoxSpec, Color, Column, ColumnSpec, HorizontalAlignment, LinearArrangement,
        Modifier, Point, Row, RowSpec, Text, TextWithOptions, VerticalAlignment, composable,
        rememberMutableStateOf,
    },
    text::FontWeight,
    widgets::CircularProgressIndicator,
};
use cranpose_coroflow::Handle;

use crate::{
    icons::{IconKind, VectorIcon},
    list_actions::{QuickMenu, QuickMenuItem, context_actions},
    motion::{Entrance, entering, popping},
    presentation::ChatViewModel,
    theme::{CrangramPalette, text_style},
    widgets::{Callback, format_compact_u32, single_line_options},
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum BusyState {
    Idle,
    Loading,
}

#[composable]
pub(crate) fn UnreadAlertsOverlay(
    chat_id: ChatId,
    alerts: UnreadAlertsState,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    if alerts.unread_mentions == 0 && alerts.unread_reactions == 0 && alerts.error.is_none() {
        return;
    }
    let menu_kind = rememberMutableStateOf(|| None::<UnreadAlertKind>);
    if let Some(kind) = menu_kind.get() {
        let (title, jump_label, read_all_label, icon) = match kind {
            UnreadAlertKind::Mentions => (
                "Unread mentions",
                "Jump to next mention",
                "Mark all mentions read",
                IconKind::At,
            ),
            UnreadAlertKind::Reactions => (
                "Unread reactions",
                "Jump to next reaction",
                "Mark all reactions read",
                IconKind::Heart,
            ),
        };
        QuickMenu(
            title.to_owned(),
            palette,
            Callback::new(move || menu_kind.set(None)),
            move || {
                QuickMenuItem(icon, jump_label, palette, move || {
                    menu_kind.set(None);
                    vm.get().on_jump_next_unread_alert(chat_id, kind);
                });
                QuickMenuItem(IconKind::DoubleCheck, read_all_label, palette, move || {
                    menu_kind.set(None);
                    vm.get().on_read_all_unread_alerts(chat_id, kind);
                });
            },
        );
    }

    let mentions = alerts.unread_mentions;
    let reactions = alerts.unread_reactions;
    let mentions_busy = if alerts.mentions_busy {
        BusyState::Loading
    } else {
        BusyState::Idle
    };
    let reactions_busy = if alerts.reactions_busy {
        BusyState::Loading
    } else {
        BusyState::Idle
    };
    let error = alerts.error;

    Column(
        Modifier::empty().padding_each(0.0, 0.0, 14.0, 6.0),
        ColumnSpec::new()
            .vertical_arrangement(LinearArrangement::SpacedBy(6.0))
            .horizontal_alignment(HorizontalAlignment::End),
        move || {
            if let Some(err) = error.clone() {
                Row(
                    crate::glass::panel(
                        Modifier::empty()
                            .width_in(0.0, 260.0)
                            .test_tag("unread-alerts-error"),
                        14.0,
                        palette.danger_soft,
                    )
                    .padding_symmetric(10.0, 6.0),
                    RowSpec::new()
                        .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
                        .vertical_alignment(VerticalAlignment::CenterVertically),
                    move || {
                        VectorIcon(IconKind::Alert, palette.danger_red, 14.0);
                        TextWithOptions(
                            err.clone(),
                            Modifier::empty().weight(1.0),
                            text_style(12.0, FontWeight::MEDIUM, palette.text_primary),
                            single_line_options(),
                        );
                    },
                );
            }
            if reactions > 0 {
                AlertJumpFab(
                    chat_id,
                    UnreadAlertKind::Reactions,
                    reactions,
                    reactions_busy,
                    palette.danger_red,
                    palette,
                    move || menu_kind.set(Some(UnreadAlertKind::Reactions)),
                    vm,
                );
            }
            if mentions > 0 {
                AlertJumpFab(
                    chat_id,
                    UnreadAlertKind::Mentions,
                    mentions,
                    mentions_busy,
                    palette.accent,
                    palette,
                    move || menu_kind.set(Some(UnreadAlertKind::Mentions)),
                    vm,
                );
            }
        },
    );
}

#[composable]
#[expect(
    clippy::too_many_arguments,
    reason = "alert FAB binds scope, count, busy state, palette, menu callback, and view model"
)]
fn AlertJumpFab(
    chat_id: ChatId,
    kind: UnreadAlertKind,
    count: u32,
    busy: BusyState,
    badge_bg: Color,
    palette: CrangramPalette,
    on_menu: impl Fn() + Copy + 'static,
    vm: Handle<ChatViewModel>,
) {
    let (tag, label, icon, icon_color) = match kind {
        UnreadAlertKind::Mentions => (
            "unread-mentions-fab",
            "Unread mentions",
            IconKind::At,
            palette.accent_text,
        ),
        UnreadAlertKind::Reactions => (
            "unread-reactions-fab",
            "Unread reactions",
            IconKind::Heart,
            palette.danger_red,
        ),
    };
    Box(
        Modifier::empty().size_points(48.0, 54.0),
        BoxSpec::new().content_alignment(Alignment::BOTTOM_CENTER),
        move || {
            let fab_mod = context_actions(
                crate::glass::panel(
                    Modifier::empty()
                        .size_points(44.0, 44.0)
                        .test_tag(tag)
                        .content_description(format!("{label}, {count} unread")),
                    22.0,
                    palette.sidebar_bg,
                ),
                (chat_id, kind),
                label,
                on_menu,
            )
            .clickable(move |_: Point| {
                vm.get().on_jump_next_unread_alert(chat_id, kind);
            });
            Box(
                fab_mod,
                BoxSpec::new().content_alignment(Alignment::CENTER),
                move || {
                    if busy == BusyState::Loading {
                        CircularProgressIndicator(
                            Modifier::empty().size_points(18.0, 18.0),
                            icon_color,
                            2.0,
                        );
                    } else {
                        VectorIcon(icon, icon_color, 19.0);
                    }
                },
            );
            Box(
                popping(
                    entering(
                        Modifier::empty().align(Alignment::TOP_CENTER),
                        Entrance::Pop,
                    ),
                    count,
                )
                .background(badge_bg)
                .rounded_corners(10.0)
                .padding_symmetric(6.0, 1.0),
                BoxSpec::new().content_alignment(Alignment::CENTER),
                move || {
                    Text(
                        format_compact_u32(count),
                        Modifier::empty(),
                        text_style(10.5, FontWeight::BOLD, palette.text_on_accent),
                    );
                },
            );
        },
    );
}
