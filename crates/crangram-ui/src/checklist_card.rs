//! Liquid Glass collaborative checklist card rendered inside chat message bubbles (`B06`).

use crangram_client::{ChatId, ChecklistEditDraft, ChecklistItemView};
use cranpose::{
    prelude::{
        Column, ColumnSpec, LinearArrangement, Modifier, Point, Row, RowSpec, Text,
        TextWithOptions, VerticalAlignment, composable, key, rememberMutableStateOf,
    },
    text::FontWeight,
};
use cranpose_coroflow::Handle;

use crate::{
    icons::{IconKind, VectorIcon},
    presentation::ChatViewModel,
    theme::{CrangramPalette, text_style},
    widgets::{Callback, PillButton, PillButtonEnabled, single_line_options},
};

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct ChecklistViewData {
    pub(crate) chat: ChatId,
    pub(crate) message_id: i64,
    pub(crate) title: String,
    pub(crate) items: Vec<ChecklistItemView>,
    pub(crate) others_can_append: bool,
    pub(crate) others_can_complete: bool,
    pub(crate) outgoing: bool,
}

#[composable]
pub(crate) fn ChecklistAttachment(
    data: ChecklistViewData,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    let chat = data.chat;
    let message_id = data.message_id;
    let can_complete = data.outgoing || data.others_can_complete;
    let can_append = data.outgoing || data.others_can_append;
    let can_edit = data.outgoing;
    let completed_count = data.items.iter().filter(|it| it.completed).count();
    let total_count = data.items.len();

    let editing = rememberMutableStateOf(|| false);
    let appending = rememberMutableStateOf(|| false);

    if editing.get() && can_edit {
        let initial_items: Vec<(i32, String)> = data
            .items
            .iter()
            .map(|it| (it.id, it.title.clone()))
            .collect();
        crate::checklist_dialogs::ChecklistEditDialog(
            ChecklistEditDraft {
                chat,
                message_id,
                title: data.title.clone(),
                base_items: initial_items.clone(),
                items: initial_items,
                others_can_append: data.others_can_append,
                others_can_complete: data.others_can_complete,
            },
            vm,
            palette,
            Callback::new(move || editing.set(false)),
        );
    }
    if appending.get() && can_append {
        crate::checklist_dialogs::ChecklistAppendDialog(
            chat,
            message_id,
            data.title.clone(),
            vm,
            palette,
            Callback::new(move || appending.set(false)),
        );
    }

    let title_text = data.title.clone();
    let items = data.items;
    Column(
        Modifier::empty()
            .width_in(220.0, 320.0)
            .background(palette.surface_elevated)
            .rounded_corners(14.0)
            .padding(10.0)
            .test_tag(format!("checklist-card-{message_id}")),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            let hdr_title = title_text.clone();
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpaceBetween)
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    let hdr_title_inner = hdr_title.clone();
                    Row(
                        Modifier::empty().weight(1.0),
                        RowSpec::new()
                            .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
                            .vertical_alignment(VerticalAlignment::CenterVertically),
                        move || {
                            VectorIcon(IconKind::Check, palette.accent_text, 15.0);
                            TextWithOptions(
                                hdr_title_inner.clone(),
                                Modifier::empty().weight(1.0),
                                text_style(14.0, FontWeight::BOLD, palette.text_primary),
                                single_line_options(),
                            );
                        },
                    );
                    if can_edit {
                        PillButton(
                            "Edit".to_owned(),
                            palette.surface,
                            palette.accent_text,
                            Modifier::empty().test_tag(format!("checklist-edit-{message_id}")),
                            move || editing.set(true),
                        );
                    }
                },
            );

            Text(
                format!("{completed_count} of {total_count} completed"),
                Modifier::empty().test_tag(format!("checklist-progress-{message_id}")),
                text_style(11.5, FontWeight::MEDIUM, palette.text_secondary),
            );

            for item in items.iter().cloned() {
                let item_id = item.id;
                let completed = item.completed;
                let label = item.title.clone();
                let completer = item.completed_by_name;
                key(item_id, move || {
                    let row_label = label.clone();
                    let row_completer = completer.clone();
                    let mut row_mod = Modifier::empty()
                        .fill_max_width()
                        .background(palette.surface)
                        .rounded_corners(10.0)
                        .padding_symmetric(8.0, 6.0)
                        .test_tag(format!("checklist-item-{message_id}-{item_id}"));
                    if can_complete {
                        row_mod = row_mod.clickable(move |_: Point| {
                            if completed {
                                vm.get()
                                    .on_uncomplete_checklist_item(chat, message_id, item_id);
                            } else {
                                vm.get()
                                    .on_complete_checklist_item(chat, message_id, item_id);
                            }
                        });
                    }
                    Row(
                        row_mod,
                        RowSpec::new()
                            .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                            .vertical_alignment(VerticalAlignment::CenterVertically),
                        move || {
                            PillButtonEnabled(
                                if completed { "✓" } else { "○" }.to_owned(),
                                if completed {
                                    palette.accent
                                } else {
                                    palette.surface_elevated
                                },
                                if completed {
                                    palette.text_on_accent
                                } else {
                                    palette.text_secondary
                                },
                                can_complete,
                                Modifier::empty()
                                    .test_tag(format!("checklist-toggle-{message_id}-{item_id}")),
                                move || {
                                    if completed {
                                        vm.get().on_uncomplete_checklist_item(
                                            chat, message_id, item_id,
                                        );
                                    } else {
                                        vm.get()
                                            .on_complete_checklist_item(chat, message_id, item_id);
                                    }
                                },
                            );
                            let txt = row_label.clone();
                            let done_by = row_completer.clone();
                            Column(
                                Modifier::empty().weight(1.0),
                                ColumnSpec::new()
                                    .vertical_arrangement(LinearArrangement::SpacedBy(2.0)),
                                move || {
                                    Text(
                                        txt.clone(),
                                        Modifier::empty(),
                                        text_style(
                                            13.0,
                                            if completed {
                                                FontWeight::NORMAL
                                            } else {
                                                FontWeight::MEDIUM
                                            },
                                            if completed {
                                                palette.text_muted
                                            } else {
                                                palette.text_primary
                                            },
                                        ),
                                    );
                                    if let Some(name) = done_by.clone() {
                                        Text(
                                            format!("Done by {name}"),
                                            Modifier::empty().test_tag(format!(
                                                "checklist-completer-{message_id}-{item_id}"
                                            )),
                                            text_style(
                                                11.0,
                                                FontWeight::MEDIUM,
                                                palette.accent_text,
                                            ),
                                        );
                                    }
                                },
                            );
                        },
                    );
                });
            }

            if can_append {
                PillButton(
                    "+ Add Task".to_owned(),
                    palette.surface,
                    palette.accent_text,
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag(format!("checklist-append-open-{message_id}")),
                    move || appending.set(true),
                );
            }
        },
    );
}
