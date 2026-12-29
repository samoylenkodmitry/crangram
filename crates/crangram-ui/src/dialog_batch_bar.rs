// Multi-select batch action bar and partial-failure outcome banner for the dialog list (`D03`).

use std::{collections::BTreeSet, sync::Arc};

use crangram_client::{ChatId, DialogBatchAction, DialogBatchSummary, DialogSummary};
use cranpose::{
    MutableState,
    prelude::{
        Column, ColumnSpec, LinearArrangement, Modifier, Row, RowSpec, Text, TextWithOptions,
        VerticalAlignment, composable, rememberMutableStateOf,
    },
    text::FontWeight,
    widgets::{CircularProgressIndicator, FlowRow, FlowSpec},
};
use cranpose_coroflow::Handle;

use crate::{
    icons::{IconButtonSpec, IconKind, VectorIconButtonWithModifier},
    presentation::DialogListViewModel,
    theme::{CrangramPalette, text_style},
    widgets::{PillButton, PillButtonEnabled, single_line_options},
};

#[composable]
pub(crate) fn DialogBatchBar(
    selected_chats: MutableState<BTreeSet<ChatId>>,
    visible_dialogs: Arc<[DialogSummary]>,
    active_folder_id: i32,
    busy: bool,
    palette: CrangramPalette,
    vm: Handle<DialogListViewModel>,
) {
    let selected = selected_chats.get();
    if selected.is_empty() {
        return;
    }
    let confirmed_clear_for = rememberMutableStateOf(|| None::<BTreeSet<ChatId>>);
    let is_clear_confirmed = confirmed_clear_for.get().as_ref() == Some(&selected);
    let selected_for_confirm = selected.clone();
    let count = selected.len();
    let ordered: Vec<ChatId> = visible_dialogs
        .iter()
        .filter(|d| selected.contains(&d.id))
        .map(|d| d.id)
        .chain(
            selected
                .iter()
                .copied()
                .filter(|id| !visible_dialogs.iter().any(|d| d.id == *id)),
        )
        .collect();
    let all_muted = ordered.iter().all(|id| {
        visible_dialogs
            .iter()
            .find(|d| d.id == *id)
            .is_some_and(|d| d.muted)
    });
    let archive_action = if active_folder_id == 1 {
        DialogBatchAction::Unarchive
    } else {
        DialogBatchAction::Archive
    };
    let archive_label = if active_folder_id == 1 {
        "Unarchive"
    } else {
        "Archive"
    };
    let mute_action = if all_muted {
        DialogBatchAction::Unmute
    } else {
        DialogBatchAction::Mute
    };
    let mute_label = if all_muted { "Unmute" } else { "Mute" };

    let ordered_archive = ordered.clone();
    let ordered_mute = ordered.clone();
    let ordered_read = ordered.clone();
    let ordered_clear = ordered;

    Column(
        Modifier::empty()
            .fill_max_width()
            .padding_symmetric(10.0, 4.0)
            .background(palette.surface)
            .rounded_corners(14.0)
            .padding_symmetric(10.0, 8.0)
            .test_tag("dialog-batch-bar"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpaceBetween)
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    Text(
                        format!("{count} selected"),
                        Modifier::empty().test_tag("dialog-batch-count"),
                        text_style(13.0, FontWeight::SEMI_BOLD, palette.text_primary),
                    );
                    PillButton(
                        "Cancel".to_owned(),
                        palette.sidebar_bg,
                        palette.text_secondary,
                        Modifier::empty().test_tag("dialog-batch-cancel"),
                        move || {
                            confirmed_clear_for.set(None);
                            selected_chats.set(BTreeSet::new());
                        },
                    );
                },
            );

            let archive_chats = ordered_archive.clone();
            let mute_chats = ordered_mute.clone();
            let read_chats = ordered_read.clone();
            let clear_chats = ordered_clear.clone();
            let confirm_selection = selected_for_confirm.clone();
            FlowRow(
                Modifier::empty().fill_max_width(),
                FlowSpec::new()
                    .main_axis_spacing(6.0)
                    .cross_axis_spacing(6.0),
                move || {
                    let archive_click = archive_chats.clone();
                    PillButtonEnabled(
                        archive_label.to_owned(),
                        palette.reaction_bg,
                        palette.accent_text,
                        !busy,
                        Modifier::empty().test_tag("dialog-batch-archive"),
                        move || {
                            confirmed_clear_for.set(None);
                            vm.get()
                                .on_batch_dialogs(archive_action, archive_click.clone());
                            selected_chats.set(BTreeSet::new());
                        },
                    );
                    let mute_click = mute_chats.clone();
                    PillButtonEnabled(
                        mute_label.to_owned(),
                        palette.reaction_bg,
                        palette.accent_text,
                        !busy,
                        Modifier::empty().test_tag("dialog-batch-mute"),
                        move || {
                            confirmed_clear_for.set(None);
                            vm.get().on_batch_dialogs(mute_action, mute_click.clone());
                            selected_chats.set(BTreeSet::new());
                        },
                    );
                    let read_click = read_chats.clone();
                    PillButtonEnabled(
                        "Mark read".to_owned(),
                        palette.reaction_bg,
                        palette.accent_text,
                        !busy,
                        Modifier::empty().test_tag("dialog-batch-mark-read"),
                        move || {
                            confirmed_clear_for.set(None);
                            vm.get()
                                .on_batch_dialogs(DialogBatchAction::MarkRead, read_click.clone());
                            selected_chats.set(BTreeSet::new());
                        },
                    );
                    if is_clear_confirmed {
                        let clear_click = clear_chats.clone();
                        PillButtonEnabled(
                            format!("Confirm clear ({count})"),
                            palette.danger_red,
                            palette.text_on_accent,
                            !busy,
                            Modifier::empty().test_tag("dialog-batch-clear-confirm"),
                            move || {
                                confirmed_clear_for.set(None);
                                vm.get().on_batch_dialogs(
                                    DialogBatchAction::ClearHistory,
                                    clear_click.clone(),
                                );
                                selected_chats.set(BTreeSet::new());
                            },
                        );
                    } else {
                        let target_selection = confirm_selection.clone();
                        PillButtonEnabled(
                            "Clear".to_owned(),
                            palette.sidebar_bg,
                            palette.danger_red,
                            !busy,
                            Modifier::empty().test_tag("dialog-batch-clear"),
                            move || confirmed_clear_for.set(Some(target_selection.clone())),
                        );
                    }
                },
            );
        },
    );
}

#[composable]
pub(crate) fn DialogBatchSummaryBanner(
    summary: DialogBatchSummary,
    palette: CrangramPalette,
    vm: Handle<DialogListViewModel>,
) {
    let headline = summary.headline();
    let in_progress = summary.in_progress;
    let has_failures = !summary.failed.is_empty();
    let failure_lines: Vec<String> = summary
        .failed
        .iter()
        .take(3)
        .map(|f| format!("{}: {}", f.title, f.reason))
        .collect();
    let extra_failures = summary.failed.len().saturating_sub(failure_lines.len());

    Column(
        Modifier::empty()
            .fill_max_width()
            .padding_symmetric(10.0, 4.0)
            .background(palette.surface)
            .rounded_corners(12.0)
            .padding_symmetric(10.0, 8.0)
            .test_tag("dialog-batch-summary"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(4.0)),
        move || {
            let headline_row = headline.clone();
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    if in_progress {
                        CircularProgressIndicator(
                            Modifier::empty().size_points(14.0, 14.0),
                            palette.accent,
                            2.0,
                        );
                    }
                    TextWithOptions(
                        headline_row.clone(),
                        Modifier::empty().weight(1.0),
                        text_style(
                            12.5,
                            FontWeight::SEMI_BOLD,
                            if has_failures {
                                palette.danger_red
                            } else {
                                palette.text_primary
                            },
                        ),
                        single_line_options(),
                    );
                    if !in_progress {
                        VectorIconButtonWithModifier(
                            IconKind::Close,
                            IconButtonSpec::round(palette.sidebar_bg, palette.text_secondary, 26.0),
                            Modifier::empty().test_tag("dialog-batch-dismiss"),
                            move || vm.get().on_dismiss_batch_summary(),
                        );
                    }
                },
            );
            if !failure_lines.is_empty() {
                let lines = failure_lines.clone();
                Column(
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag("dialog-batch-failures"),
                    ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(2.0)),
                    move || {
                        for line in &lines {
                            TextWithOptions(
                                line.clone(),
                                Modifier::empty().fill_max_width(),
                                text_style(11.5, FontWeight::NORMAL, palette.text_secondary),
                                single_line_options(),
                            );
                        }
                        if extra_failures > 0 {
                            Text(
                                format!("…and {extra_failures} more"),
                                Modifier::empty(),
                                text_style(11.5, FontWeight::NORMAL, palette.text_muted),
                            );
                        }
                    },
                );
            }
        },
    );
}
