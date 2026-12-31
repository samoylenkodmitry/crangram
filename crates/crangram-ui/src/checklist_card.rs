//! Liquid Glass collaborative checklist card rendered inside chat message bubbles (`B06`).

use crangram_client::{
    ChatId, ChecklistEditDraft, ChecklistItemView, parse_checklist_task_assignee,
};
use cranpose::{
    prelude::{
        Column, ColumnSpec, LinearArrangement, Modifier, PointerEventKind, Row, RowSpec, Text,
        TextWithOptions, VerticalAlignment, composable, key, rememberMutableStateOf,
    },
    text::FontWeight,
};
use cranpose_coroflow::{Handle, StateFlowCollect};

use crate::{
    checklist_item_actions::{
        ChecklistAssignDialog, ChecklistAssignTarget, ChecklistReplyTarget,
        ChecklistTaskReplyDialog,
    },
    icons::{IconKind, VectorIcon},
    presentation::ChatViewModel,
    theme::{CrangramPalette, text_style},
    widgets::{Callback, PillButton, single_line_options},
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
    let assigning = rememberMutableStateOf(|| None::<ChecklistAssignTarget>);
    let replying = rememberMutableStateOf(|| None::<ChecklistReplyTarget>);

    if let Some(target) = assigning.get() {
        let participants = vm
            .get()
            .ui_state()
            .collectAsStateWithLifecycle()
            .read(|st| std::sync::Arc::clone(&st.messages.active_chat_participants));
        ChecklistAssignDialog(
            target,
            participants,
            palette,
            vm,
            Callback::new(move || assigning.set(None)),
        );
    }
    if let Some(target) = replying.get() {
        ChecklistTaskReplyDialog(
            target,
            palette,
            vm,
            Callback::new(move || replying.set(None)),
        );
    }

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
                    let row_mod = Modifier::empty()
                        .fill_max_width()
                        .height_in(44.0, f32::INFINITY)
                        .background(palette.surface)
                        .rounded_corners(10.0)
                        .test_tag(format!("checklist-toggle-{message_id}-{item_id}"));
                    let row_mod = if can_complete {
                        row_mod.toggleable(
                            completed,
                            Some(row_label.clone()),
                            Some(cranpose::SemanticsWidgetRole::Checkbox),
                            move |next| {
                                if next {
                                    vm.get()
                                        .on_complete_checklist_item(chat, message_id, item_id);
                                } else {
                                    vm.get()
                                        .on_uncomplete_checklist_item(chat, message_id, item_id);
                                }
                            },
                        )
                    } else {
                        // Disabled rows own the tap. The timeline still receives movement for scrolling.
                        row_mod
                            .pointer_input((), |scope| async move {
                                scope
                                    .await_pointer_event_scope(|events| async move {
                                        loop {
                                            let event = events.await_pointer_event().await;
                                            if event.kind == PointerEventKind::Up {
                                                event.consume();
                                            }
                                        }
                                    })
                                    .await;
                            })
                            .content_description(row_label.clone())
                            .semantics(move |config| {
                                config.role = Some(cranpose::SemanticsWidgetRole::Checkbox);
                                config.enabled = false;
                                config.toggled = Some(completed.into());
                            })
                    };
                    let (parsed_title, parsed_assignee) = parse_checklist_task_assignee(&row_label);
                    let assignee_for_actions = parsed_assignee.map(str::to_owned);
                    let task_for_assign_btn = parsed_title.to_owned();
                    let task_for_reply_btn = parsed_title.to_owned();
                    Column(
                        Modifier::empty()
                            .fill_max_width()
                            .background(palette.surface)
                            .rounded_corners(10.0)
                            .padding_symmetric(8.0, 6.0),
                        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(4.0)),
                        move || {
                            let row_label_inner = row_label.clone();
                            let row_completer_inner = row_completer.clone();
                            let (clean_t, assignee_r) =
                                parse_checklist_task_assignee(&row_label_inner);
                            let clean_owned = clean_t.to_owned();
                            let assignee_owned = assignee_r.map(str::to_owned);
                            Row(
                                row_mod.clone(),
                                RowSpec::new()
                                    .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                                    .vertical_alignment(VerticalAlignment::CenterVertically),
                                move || {
                                    crate::widgets::CheckMark(
                                        completed,
                                        if completed {
                                            palette.accent_text
                                        } else {
                                            palette.text_secondary
                                        },
                                    );
                                    let clean_col = clean_owned.clone();
                                    let assignee_col = assignee_owned.clone();
                                    let done_by = row_completer_inner.clone();
                                    Column(
                                        Modifier::empty().weight(1.0).test_tag(format!(
                                            "checklist-item-{message_id}-{item_id}"
                                        )),
                                        ColumnSpec::new()
                                            .vertical_arrangement(LinearArrangement::SpacedBy(2.0)),
                                        move || {
                                            Text(
                                                clean_col.clone(),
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
                                            if let Some(who) = assignee_col.clone() {
                                                Text(
                                                    format!("Assigned to {who}"),
                                                    Modifier::empty().test_tag(format!(
                                                        "checklist-assignee-{message_id}-{item_id}"
                                                    )),
                                                    text_style(
                                                        11.0,
                                                        FontWeight::MEDIUM,
                                                        palette.accent_text,
                                                    ),
                                                );
                                            }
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
                            let cur_assignee = assignee_for_actions.clone();
                            let t_assign = task_for_assign_btn.clone();
                            let t_reply = task_for_reply_btn.clone();
                            Row(
                                Modifier::empty().fill_max_width(),
                                RowSpec::new()
                                    .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
                                    .vertical_alignment(VerticalAlignment::CenterVertically),
                                move || {
                                    if can_edit {
                                        let ca = cur_assignee.clone();
                                        let ta = t_assign.clone();
                                        PillButton(
                                            if ca.is_some() { "Reassign" } else { "Assign" }
                                                .to_owned(),
                                            palette.surface_elevated,
                                            palette.accent_text,
                                            Modifier::empty().test_tag(format!(
                                                "checklist-assign-btn-{message_id}-{item_id}"
                                            )),
                                            move || {
                                                assigning.set(Some(ChecklistAssignTarget {
                                                    chat,
                                                    message_id,
                                                    item_id,
                                                    task_title: ta.clone(),
                                                    current_assignee: ca.clone(),
                                                }));
                                            },
                                        );
                                    }
                                    let tr = t_reply.clone();
                                    PillButton(
                                        "Reply".to_owned(),
                                        palette.surface_elevated,
                                        palette.text_secondary,
                                        Modifier::empty().test_tag(format!(
                                            "checklist-reply-btn-{message_id}-{item_id}"
                                        )),
                                        move || {
                                            replying.set(Some(ChecklistReplyTarget {
                                                chat,
                                                message_id,
                                                item_id,
                                                task_title: tr.clone(),
                                            }));
                                        },
                                    );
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
