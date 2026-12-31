use std::sync::Arc;

use crangram_client::{
    ChatId, ChatMessage, MentionCandidate, MessageAttachment, SendDeliveryMode,
    parse_checklist_task_assignee,
};
use cranpose::{
    prelude::{
        Alignment, Box, BoxSpec, Column, ColumnSpec, LinearArrangement, Modifier, Point, Row,
        RowSpec, ScrollState, Text, TextFieldState, VerticalAlignment, composable, remember,
    },
    text::FontWeight,
};
use cranpose_coroflow::Handle;

use crate::{
    list_actions::ActionDialog,
    presentation::ChatViewModel,
    theme::{CrangramPalette, text_style},
    widgets::{
        Callback, CrangramVerticalScrollbar, InputFieldSpec, PillButton, StyledTextField,
        glass_modal_modifier,
    },
};

/// Resolves the live checklist task label by stable `todo_item_id` even after another member reorders tasks (`L481`).
pub(crate) fn resolve_checklist_reply_label(
    messages: &[ChatMessage],
    reply_to_msg_id: Option<i64>,
    todo_item_id: i32,
    fallback: &str,
) -> String {
    let target_msg = reply_to_msg_id.and_then(|mid| messages.iter().find(|m| m.id == mid));
    if let Some(msg) = target_msg
        && let Some(MessageAttachment::Checklist { items, .. }) = msg.attachment.as_ref()
        && let Some(item) = items.iter().find(|it| it.id == todo_item_id)
    {
        let (clean, assignee) = parse_checklist_task_assignee(&item.title);
        return match assignee {
            Some(who) => format!("Task #{todo_item_id}: {clean} ({who})"),
            None => format!("Task #{todo_item_id}: {clean}"),
        };
    }
    format!("Task #{todo_item_id}: {fallback}")
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct ChecklistAssignTarget {
    pub(crate) chat: ChatId,
    pub(crate) message_id: i64,
    pub(crate) item_id: i32,
    pub(crate) task_title: String,
    pub(crate) current_assignee: Option<String>,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct ChecklistReplyTarget {
    pub(crate) chat: ChatId,
    pub(crate) message_id: i64,
    pub(crate) item_id: i32,
    pub(crate) task_title: String,
}

#[composable]
pub(crate) fn ChecklistAssignDialog(
    target: ChecklistAssignTarget,
    participants: Arc<[MentionCandidate]>,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
    on_dismiss: Callback,
) {
    let custom_field = remember(|| TextFieldState::new("")).with(|s| *s);
    let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);
    let dismiss_outer = on_dismiss.clone();

    ActionDialog(on_dismiss, move |place| {
        let target = target.clone();
        let participants = Arc::clone(&participants);
        let close_cb = dismiss_outer.clone();
        Box(
            glass_modal_modifier(
                place
                    .padding(14.0)
                    .width_in(280.0, 380.0)
                    .height_in(220.0, 480.0)
                    .test_tag("checklist-assign-dialog"),
                20.0,
                palette,
            )
            .clip_to_bounds()
            .clickable(|_: Point| {}),
            BoxSpec::new(),
            move || {
                let target = target.clone();
                let participants = Arc::clone(&participants);
                let close_col = close_cb.clone();
                Column(
                    Modifier::empty()
                        .fill_max_width()
                        .vertical_scroll(scroll, false)
                        .padding(16.0),
                    ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
                    move || {
                        let chat = target.chat;
                        let msg_id = target.message_id;
                        let item_id = target.item_id;
                        let heading = if target.current_assignee.is_some() {
                            "Reassign Task"
                        } else {
                            "Assign Task"
                        };
                        let close_hdr = close_col.clone();
                        Row(
                            Modifier::empty().fill_max_width(),
                            RowSpec::new()
                                .horizontal_arrangement(LinearArrangement::SpaceBetween)
                                .vertical_alignment(VerticalAlignment::CenterVertically),
                            move || {
                                Text(
                                    heading,
                                    Modifier::empty(),
                                    text_style(16.0, FontWeight::BOLD, palette.text_primary),
                                );
                                let close_btn = close_hdr.clone();
                                PillButton(
                                    "Close".to_owned(),
                                    palette.surface,
                                    palette.text_secondary,
                                    Modifier::empty().test_tag("checklist-assign-close"),
                                    move || close_btn.call(),
                                );
                            },
                        );

                        Text(
                            target.task_title.clone(),
                            Modifier::empty().test_tag("checklist-assign-task-title"),
                            text_style(13.0, FontWeight::SEMI_BOLD, palette.text_primary),
                        );

                        if let Some(current) = target.current_assignee.clone() {
                            let close_unassign = close_col.clone();
                            Row(
                                Modifier::empty().fill_max_width(),
                                RowSpec::new()
                                    .horizontal_arrangement(LinearArrangement::SpaceBetween)
                                    .vertical_alignment(VerticalAlignment::CenterVertically),
                                move || {
                                    Text(
                                        format!("Currently assigned to {current}"),
                                        Modifier::empty().test_tag("checklist-assign-current"),
                                        text_style(
                                            12.0,
                                            FontWeight::NORMAL,
                                            palette.text_secondary,
                                        ),
                                    );
                                    let close_u = close_unassign.clone();
                                    PillButton(
                                        "Unassign".to_owned(),
                                        palette.danger_soft,
                                        palette.danger_red,
                                        Modifier::empty().test_tag("checklist-unassign-btn"),
                                        move || {
                                            vm.get().on_assign_checklist_item(
                                                chat, msg_id, item_id, None,
                                            );
                                            close_u.call();
                                        },
                                    );
                                },
                            );
                        }

                        for member in participants.iter() {
                            let uid = member.user_id;
                            let name = member
                                .username
                                .as_deref()
                                .filter(|u| !u.is_empty())
                                .map_or_else(|| member.display_name.clone(), |u| format!("@{u}"));
                            let label = if let Some(u) = &member.username {
                                format!("{} (@{u})", member.display_name)
                            } else {
                                member.display_name.clone()
                            };
                            let close_pick = close_col.clone();
                            PillButton(
                                label,
                                palette.surface,
                                palette.text_primary,
                                Modifier::empty()
                                    .fill_max_width()
                                    .test_tag(format!("checklist-assign-member-{uid}")),
                                move || {
                                    vm.get().on_assign_checklist_item(
                                        chat,
                                        msg_id,
                                        item_id,
                                        Some(name.clone()),
                                    );
                                    close_pick.call();
                                },
                            );
                        }

                        StyledTextField(
                            custom_field,
                            InputFieldSpec::single_line("Or enter assignee name or @username"),
                            Modifier::empty()
                                .fill_max_width()
                                .test_tag("checklist-assign-custom-input"),
                            palette,
                        );
                        let close_custom = close_col.clone();
                        PillButton(
                            "Save Assignee".to_owned(),
                            palette.accent,
                            palette.text_on_accent,
                            Modifier::empty()
                                .fill_max_width()
                                .test_tag("checklist-assign-custom-submit"),
                            move || {
                                let raw = custom_field.text().trim().to_owned();
                                if !raw.is_empty() {
                                    vm.get().on_assign_checklist_item(
                                        chat,
                                        msg_id,
                                        item_id,
                                        Some(raw),
                                    );
                                    close_custom.call();
                                }
                            },
                        );
                    },
                );
                CrangramVerticalScrollbar(
                    scroll,
                    palette,
                    Modifier::empty().align(Alignment::CENTER_END),
                );
            },
        );
    });
}

#[composable]
pub(crate) fn ChecklistTaskReplyDialog(
    target: ChecklistReplyTarget,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
    on_dismiss: Callback,
) {
    let reply_field = remember(|| TextFieldState::new("")).with(|s| *s);
    let dismiss_outer = on_dismiss.clone();

    ActionDialog(on_dismiss, move |place| {
        let target = target.clone();
        let close_cb = dismiss_outer.clone();
        Column(
            glass_modal_modifier(
                place
                    .padding(14.0)
                    .width_in(280.0, 400.0)
                    .test_tag("checklist-task-reply-dialog"),
                20.0,
                palette,
            )
            .clickable(|_: Point| {})
            .padding(16.0),
            ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
            move || {
                let chat = target.chat;
                let msg_id = target.message_id;
                let item_id = target.item_id;
                let close_hdr = close_cb.clone();
                Row(
                    Modifier::empty().fill_max_width(),
                    RowSpec::new()
                        .horizontal_arrangement(LinearArrangement::SpaceBetween)
                        .vertical_alignment(VerticalAlignment::CenterVertically),
                    move || {
                        Text(
                            format!("Reply to Task #{item_id}"),
                            Modifier::empty(),
                            text_style(15.5, FontWeight::BOLD, palette.text_primary),
                        );
                        let close_btn = close_hdr.clone();
                        PillButton(
                            "Cancel".to_owned(),
                            palette.surface,
                            palette.text_secondary,
                            Modifier::empty().test_tag("checklist-task-reply-cancel"),
                            move || close_btn.call(),
                        );
                    },
                );

                Text(
                    target.task_title.clone(),
                    Modifier::empty().test_tag("checklist-task-reply-preview"),
                    text_style(12.5, FontWeight::MEDIUM, palette.accent_text),
                );

                StyledTextField(
                    reply_field,
                    InputFieldSpec::single_line("Write a reply to this task…"),
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag("checklist-task-reply-input"),
                    palette,
                );

                let close_send = close_cb.clone();
                PillButton(
                    "Send Task Reply".to_owned(),
                    palette.accent,
                    palette.text_on_accent,
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag("checklist-task-reply-send"),
                    move || {
                        let text = reply_field.text().trim().to_owned();
                        if !text.is_empty() {
                            vm.get().on_send_checklist_item_reply(
                                chat,
                                msg_id,
                                item_id,
                                text,
                                SendDeliveryMode::Normal,
                            );
                            close_send.call();
                        }
                    },
                );
            },
        );
    });
}
