//! Configurable per-row chat list swipe actions (`D03`, `README.md:199`) powered by Cranpose's
//! `SwipeToDismiss` and persisted in `AppearanceRepository`.

use crangram_client::model::DialogSummary;
use cranpose::{
    prelude::{
        Alignment, Box, BoxSpec, Color, Column, ColumnSpec, LinearArrangement, Modifier, Point,
        Row, RowSpec, SwipeDismissDirection, SwipeDismissSide, Text, VerticalAlignment, composable,
    },
    text::FontWeight,
    widgets::{FlowRow, FlowSpec},
};
use cranpose_coroflow::{Handle, StateFlowCollect};

use crate::{
    data::{AppServices, Appearance, ChatSwipeAction},
    icons::{IconKind, VectorIcon},
    presentation::DialogListViewModel,
    theme::{CrangramPalette, text_style},
};

/// Resolves which `SwipeDismissDirection` a chat row should accept given the surrounding folder
/// pager boundaries (`available`) and the user's configured swipe actions.
pub(crate) fn effective_row_swipe_direction(
    available: Option<SwipeDismissDirection>,
    swipe_right: ChatSwipeAction,
    swipe_left: ChatSwipeAction,
) -> Option<SwipeDismissDirection> {
    let available = available?;
    let allow_right = matches!(
        available,
        SwipeDismissDirection::StartToEnd | SwipeDismissDirection::Both
    ) && swipe_right.moves_row();
    let allow_left = matches!(
        available,
        SwipeDismissDirection::EndToStart | SwipeDismissDirection::Both
    ) && swipe_left.moves_row();
    match (allow_right, allow_left) {
        (true, true) => Some(SwipeDismissDirection::Both),
        (true, false) => Some(SwipeDismissDirection::StartToEnd),
        (false, true) => Some(SwipeDismissDirection::EndToStart),
        (false, false) => None,
    }
}

/// Dispatches the configured quick action for a swiped chat row without dismissing the row itself.
pub(crate) fn run_chat_swipe_action(
    side: SwipeDismissSide,
    swipe_right: ChatSwipeAction,
    swipe_left: ChatSwipeAction,
    dialog: &DialogSummary,
    vm: Handle<DialogListViewModel>,
) {
    let action = match side {
        SwipeDismissSide::Start => swipe_right,
        SwipeDismissSide::End => swipe_left,
    };
    let vm = vm.get();
    match action {
        ChatSwipeAction::ReadUnread => {
            if dialog.is_unread() {
                vm.on_mark_read(dialog.id);
            } else {
                vm.on_mark_unread(dialog.id);
            }
        }
        ChatSwipeAction::Archive => vm.on_toggle_archive(dialog.id),
        ChatSwipeAction::Mute => vm.on_toggle_mute(dialog.id),
        ChatSwipeAction::Pin => vm.on_toggle_pin(dialog.id),
        ChatSwipeAction::Menu | ChatSwipeAction::Off => {}
    }
}

/// Liquid Glass action pill revealed behind a swiped chat row.
#[composable]
pub(crate) fn ChatSwipeBackground(
    side: SwipeDismissSide,
    dialog: DialogSummary,
    swipe_right: ChatSwipeAction,
    swipe_left: ChatSwipeAction,
    palette: CrangramPalette,
) {
    let action = match side {
        SwipeDismissSide::Start => swipe_right,
        SwipeDismissSide::End => swipe_left,
    };
    let (label, icon, bg) = match action {
        ChatSwipeAction::ReadUnread => (
            if dialog.is_unread() { "Read" } else { "Unread" },
            IconKind::Check,
            palette.accent,
        ),
        ChatSwipeAction::Archive => (
            if dialog.folder_id == 1 {
                "Unarchive"
            } else {
                "Archive"
            },
            IconKind::Archive,
            palette.badge_muted,
        ),
        ChatSwipeAction::Mute => (
            if dialog.muted { "Unmute" } else { "Mute" },
            IconKind::Muted,
            palette.warning_amber,
        ),
        ChatSwipeAction::Pin => (
            if dialog.pinned { "Unpin" } else { "Pin" },
            IconKind::Pin,
            palette.accent,
        ),
        ChatSwipeAction::Menu | ChatSwipeAction::Off => return,
    };
    let alignment = match side {
        SwipeDismissSide::Start => Alignment::CENTER_START,
        SwipeDismissSide::End => Alignment::CENTER_END,
    };
    Box(
        Modifier::empty()
            .fill_max_size()
            .padding_symmetric(14.0, 2.0),
        BoxSpec::new().content_alignment(alignment),
        move || {
            Row(
                Modifier::empty()
                    .background(Color(bg.0, bg.1, bg.2, 0.90))
                    .rounded_corners(14.0)
                    .padding_symmetric(12.0, 7.0),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    VectorIcon(icon, palette.text_on_accent, 14.0);
                    Text(
                        label,
                        Modifier::empty(),
                        text_style(12.5, FontWeight::SEMI_BOLD, palette.text_on_accent),
                    );
                },
            );
        },
    );
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SwipeAxis {
    Right,
    Left,
}

/// Settings controls for configuring chat-row swipe-right and swipe-left quick actions.
#[composable]
pub(crate) fn ChatSwipeSettingsSection(services: Handle<AppServices>, palette: CrangramPalette) {
    let appearance = services.get().appearance.clone();
    let look = appearance.look().collectAsStateWithLifecycle().get();
    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface)
            .rounded_corners(14.0)
            .padding(14.0)
            .test_tag("chat-swipe-settings-section"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
        move || {
            Text(
                "Chat List Swipe Actions",
                Modifier::empty(),
                text_style(14.0, FontWeight::SEMI_BOLD, palette.text_primary),
            );
            Text(
                "Choose what swiping a chat row right or left triggers when no adjacent folder sits in that direction.",
                Modifier::empty(),
                text_style(12.0, FontWeight::NORMAL, palette.text_secondary),
            );
            SwipeDirectionPicker("Swipe right", SwipeAxis::Right, look, services, palette);
            SwipeDirectionPicker("Swipe left", SwipeAxis::Left, look, services, palette);
        },
    );
}

#[composable]
fn SwipeDirectionPicker(
    heading: &'static str,
    axis: SwipeAxis,
    look: Appearance,
    services: Handle<AppServices>,
    palette: CrangramPalette,
) {
    let current = match axis {
        SwipeAxis::Right => look.swipe_right,
        SwipeAxis::Left => look.swipe_left,
    };
    let prefix = match axis {
        SwipeAxis::Right => "chat-swipe-right",
        SwipeAxis::Left => "chat-swipe-left",
    };
    let choices: &'static [ChatSwipeAction] = match axis {
        SwipeAxis::Right => &ChatSwipeAction::RIGHT,
        SwipeAxis::Left => &ChatSwipeAction::LEFT,
    };
    Column(
        Modifier::empty().fill_max_width(),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            Text(
                heading,
                Modifier::empty(),
                text_style(12.5, FontWeight::MEDIUM, palette.text_secondary),
            );
            FlowRow(
                Modifier::empty().fill_max_width(),
                FlowSpec::new()
                    .main_axis_spacing(6.0)
                    .cross_axis_spacing(6.0),
                move || {
                    for action in choices.iter().copied() {
                        let selected = action == current;
                        let bg = if selected {
                            palette.accent
                        } else {
                            palette.surface_elevated
                        };
                        let fg = if selected {
                            palette.text_on_accent
                        } else {
                            palette.text_primary
                        };
                        let tag = format!("{prefix}-{}", action.key());
                        Box(
                            Modifier::empty()
                                .background(bg)
                                .rounded_corners(12.0)
                                .clickable(move |_: Point| {
                                    let updated = match axis {
                                        SwipeAxis::Right => Appearance {
                                            swipe_right: action,
                                            ..look
                                        },
                                        SwipeAxis::Left => Appearance {
                                            swipe_left: action,
                                            ..look
                                        },
                                    };
                                    services.get().appearance.choose(updated);
                                })
                                .padding_symmetric(10.0, 6.0)
                                .test_tag(tag),
                            BoxSpec::new(),
                            move || {
                                Text(
                                    action.label(),
                                    Modifier::empty(),
                                    text_style(12.0, FontWeight::MEDIUM, fg),
                                );
                            },
                        );
                    }
                },
            );
        },
    );
}
