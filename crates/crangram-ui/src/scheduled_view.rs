//! The active cloud chat's schedule. Queue IDs never enter the conversation list.

use std::sync::Arc;

use crangram_client::{
    ForumTopicSummary, OutboxStatus, ScheduleDate, ScheduleRepeat, ScheduledField,
    ScheduledMessage, ScheduledOutbox, ScheduledRecovery, ScheduledUpload, TopicHistory,
    client::DraftTarget,
};
use cranpose::{
    prelude::{
        Alignment, Box, BoxSpec, Column, ColumnSpec, LazyColumn, LazyColumnSpec, LazyItems,
        LazyListScope, LazyListState, LinearArrangement, Modifier, Row, RowSpec, Text,
        TextFieldState, TextWithOptions, VerticalAlignment, composable, key, remember,
        rememberLazyListState, rememberMutableStateOf,
    },
    text::FontWeight,
    widgets::{FlowRow, FlowSpec},
};
use cranpose_coroflow::{
    CollectFlow, Handle, StateFlowCollect, ViewModelStoreOwner, snapshotFlow, viewModel,
};

use crate::{
    data::AppServices,
    icons::{IconButtonSpec, IconKind, VectorIconButton},
    presentation::{OutboxViewModel, Selection},
    schedule_picker::{PickerDialog, RepeatPicker, SchedulePicker},
    theme::{CrangramPalette, text_style},
    widgets::{
        CrangramVerticalScrollbar, InputFieldSpec, PillButton, PillButtonEnabled, StyledTextField,
        single_line_options,
    },
};

#[composable]
pub(crate) fn ScheduledSlot(services: Handle<AppServices>, palette: CrangramPalette) {
    let Some(view) = services
        .get()
        .telegram
        .outbox()
        .collectAsStateWithLifecycle()
        .get()
    else {
        return;
    };
    let target = DraftTarget {
        chat: view.chat,
        topic_id: view.topic_id,
    };
    let topics: Arc<[ForumTopicSummary]> = services
        .get()
        .telegram
        .messages()
        .collectAsStateWithLifecycle()
        .read(|messages| {
            if messages.source == Some(view.chat) {
                Arc::clone(&messages.forum_topics)
            } else {
                Arc::default()
            }
        });
    key(target, move || {
        let topics = Arc::clone(&topics);
        let view = Arc::clone(&view);
        ViewModelStoreOwner(move || {
            let vm = viewModel(target, move |scope| {
                OutboxViewModel::new(scope, target, services.get().telegram.clone())
            });
            CollectFlow(target, services.get().telegram.outbox(), move |queue| {
                vm.get().on_queue_changed(queue.as_deref());
            });
            // Keep the chosen row visible when an editor temporarily replaces the queue.
            let list = rememberLazyListState();
            let selection = vm
                .get()
                .selection()
                .collectAsStateWithLifecycle()
                .get()
                .filter(|s| s.current(&view).is_some());
            let retiming = vm
                .get()
                .retiming()
                .collectAsStateWithLifecycle()
                .get()
                .filter(|row| view.uploads.contains(row));
            if let Some(upload) = retiming {
                let initial = match upload.date {
                    ScheduleDate::At(at) if i64::from(at) > crangram_client::schedule_now() => {
                        Some(at)
                    }
                    _ => None,
                };
                key(upload.random_id, || {
                    SchedulePicker(
                        initial,
                        palette,
                        move || vm.get().on_retime_upload(None),
                        move |at| vm.get().on_pick_upload_time(at),
                    );
                });
            } else if let Some(Selection::Repeat(row)) = &selection {
                let premium = vm
                    .get()
                    .account()
                    .collectAsStateWithLifecycle()
                    .read(|profile| profile.as_ref().is_some_and(|p| p.premium));
                RepeatPicker(
                    row.repeat(),
                    if premium { &ScheduleRepeat::ALL } else { &[] },
                    palette,
                    move || vm.get().on_select(None),
                    move |period| vm.get().on_repeat(period),
                );
            } else if let Some(edit @ Selection::Edit(row)) = &selection {
                if let Some(current) = edit.current(&view) {
                    let destination =
                        topic_label(&topics, view.topic_id.or(current.context.topic_id));
                    key(row.id, || {
                        EditContent(row, current, destination, &view.status, palette, vm)
                    });
                }
            } else if let Some(Selection::Reschedule(row)) = &selection {
                let initial = match row.date {
                    ScheduleDate::At(at) => Some(at),
                    ScheduleDate::WhenOnline => None,
                };
                key(row.id, || {
                    crate::schedule_picker::SchedulePickerAtOffset(
                        initial,
                        row.original_offset,
                        palette,
                        move || vm.get().on_select(None),
                        move |at| vm.get().on_confirm(Some(at)),
                    )
                });
            } else {
                let view = Arc::clone(&view);
                let topics = Arc::clone(&topics);
                crate::list_actions::ActionDialog(
                    crate::widgets::Callback::new(move || vm.get().on_close()),
                    move |place| {
                        Queue(
                            place,
                            Arc::clone(&view),
                            Arc::clone(&topics),
                            selection.clone(),
                            list,
                            palette,
                            vm,
                        );
                    },
                );
            }
        });
    });
}

fn topic_label(topics: &[ForumTopicSummary], id: Option<i32>) -> Option<String> {
    let id = match id {
        Some(id) => id,
        None if !topics.is_empty() => TopicHistory::GENERAL,
        None => return None,
    };
    Some(match topics.iter().find(|topic| topic.id == id) {
        Some(topic) => format!("Topic · {}", topic.title),
        None if id == TopicHistory::GENERAL => "Topic · General".into(),
        None => "Topic title unavailable".into(),
    })
}

#[composable]
fn Queue(
    place: Modifier,
    view: Arc<ScheduledOutbox>,
    topics: Arc<[ForumTopicSummary]>,
    selection: Option<Selection>,
    list: LazyListState,
    palette: CrangramPalette,
    vm: Handle<OutboxViewModel>,
) {
    let topic = view.topic_id.and_then(|id| topic_label(&topics, Some(id)));
    let (reminders, premium) = vm.get().account().collectAsStateWithLifecycle().read(|me| {
        (
            view.chat.is_saved_messages(me.as_ref().map(|p| p.user_id)),
            me.as_ref().is_some_and(|p| p.premium),
        )
    });
    let busy = matches!(
        view.status,
        OutboxStatus::Loading | OutboxStatus::Updating(_)
    );
    Column(
        crate::glass::card(
            place
                .padding(6.0)
                .width_in(0.0, 580.0)
                .height_in(0.0, 720.0)
                .fill_max_size(),
            18.0,
            palette,
        )
        .padding(14.0)
        .test_tag("scheduled-outbox"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
        move || {
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .vertical_alignment(VerticalAlignment::CenterVertically)
                    .horizontal_arrangement(LinearArrangement::SpacedBy(8.0)),
                move || {
                    Text(
                        if reminders { "Reminders" } else { "Scheduled" },
                        Modifier::empty().weight(1.0),
                        text_style(18.0, FontWeight::BOLD, palette.text_primary),
                    );
                    PillButtonEnabled(
                        "Refresh".into(),
                        palette.accent_soft,
                        palette.accent_text,
                        !busy,
                        Modifier::empty().test_tag("scheduled-refresh"),
                        move || vm.get().on_refresh(),
                    );
                    VectorIconButton(
                        IconKind::Close,
                        IconButtonSpec::compact(palette.surface, palette.text_secondary, 36.0),
                        move || vm.get().on_close(),
                    );
                },
            );
            if let Some(ref label) = topic {
                TextWithOptions(
                    label.clone(),
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag("scheduled-topic"),
                    text_style(14.0, FontWeight::SEMI_BOLD, palette.accent_text),
                    single_line_options(),
                );
            }
            let status = match &view.status {
                OutboxStatus::Failed(error) => Some((error.as_str(), palette.danger_red)),
                OutboxStatus::Loading => Some((
                    if reminders {
                        "Loading reminders…"
                    } else {
                        "Loading scheduled messages…"
                    },
                    palette.text_secondary,
                )),
                OutboxStatus::Updating(_) => {
                    Some(("Waiting for Telegram…", palette.text_secondary))
                }
                OutboxStatus::Ready if view.messages.is_empty() && view.uploads.is_empty() => {
                    Some((
                        if reminders {
                            "No reminders"
                        } else {
                            "No scheduled messages"
                        },
                        palette.text_secondary,
                    ))
                }
                OutboxStatus::Ready => None,
            };
            if let Some((line, color)) = status {
                Text(
                    line.to_owned(),
                    Modifier::empty().test_tag("scheduled-status"),
                    text_style(14.0, FontWeight::MEDIUM, color),
                );
            }
            if let Some(message) = &view.upload_error {
                Text(
                    message.clone(),
                    Modifier::empty()
                        .test_tag("scheduled-upload-error")
                        .live_region(cranpose::LiveRegionMode::Assertive),
                    text_style(14.0, FontWeight::MEDIUM, palette.danger_red),
                );
            }
            let topics = Arc::clone(&topics);
            let rows = Arc::clone(&view);
            let selected = selection.clone();
            Box(
                Modifier::empty()
                    .fill_max_width()
                    .weight(1.0)
                    .clip_to_bounds(),
                BoxSpec::new(),
                move || {
                    let topics = Arc::clone(&topics);
                    let keys = Arc::clone(&rows);
                    let items = Arc::clone(&rows);
                    let choice = selected.clone();
                    LazyColumn(
                        Modifier::empty().fill_max_size(),
                        list,
                        LazyColumnSpec::new(),
                        move |scope| {
                            if !items.uploads.is_empty() {
                                let uploads = Arc::clone(&items);
                                let upload_keys = Arc::clone(&keys);
                                scope.items(
                                    LazyItems::new(uploads.uploads.len())
                                        .key(move |idx| {
                                            (upload_keys.uploads[idx].random_id as u64)
                                                | (1_u64 << 63)
                                        })
                                        .content_type(|_| 1),
                                    move |idx| {
                                        InterruptedUpload(uploads.uploads[idx].clone(), palette, vm)
                                    },
                                );
                            }
                            let keys = Arc::clone(&keys);
                            let topics = Arc::clone(&topics);
                            let items = Arc::clone(&items);
                            let choice = choice.clone();
                            scope.items(
                                LazyItems::new(items.messages.len())
                                    .key(move |idx| keys.messages[idx].id.0 as u64)
                                    .content_type(|_| 0),
                                move |idx| {
                                    let row = &items.messages[idx];
                                    let confirm = choice
                                        .as_ref()
                                        .filter(|s| s.message().id == row.id)
                                        .cloned();
                                    let destination = if items.topic_id.is_none() {
                                        topic_label(&topics, row.context.topic_id)
                                    } else {
                                        None
                                    };
                                    ScheduledRow(
                                        row.clone(),
                                        destination,
                                        items.status == OutboxStatus::Ready,
                                        (premium || row.repeat_period.is_some())
                                            && row.can_edit_repeat(),
                                        confirm,
                                        palette,
                                        vm,
                                    );
                                },
                            );
                        },
                    );
                    CrangramVerticalScrollbar(
                        list,
                        palette,
                        Modifier::empty().align(Alignment::CENTER_END),
                    );
                },
            );
        },
    );
}

#[composable]
fn InterruptedUpload(row: ScheduledUpload, palette: CrangramPalette, vm: Handle<OutboxViewModel>) {
    let remove = rememberMutableStateOf(|| false);
    let date = schedule_label(row.date, row.repeat.map(ScheduleRepeat::seconds));
    Column(
        crate::glass::row(
            Modifier::empty()
                .fill_max_width()
                .padding_symmetric(0.0, 4.0),
            12.0,
            palette.surface,
        )
        .padding(12.0)
        .test_tag("scheduled-upload"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            Text(
                "Upload paused · Not scheduled",
                Modifier::empty(),
                text_style(14.0, FontWeight::SEMI_BOLD, palette.accent_text),
            );
            TextWithOptions(
                row.file_name.clone(),
                Modifier::empty().fill_max_width(),
                text_style(15.0, FontWeight::NORMAL, palette.text_primary),
                single_line_options(),
            );
            Text(
                date.clone(),
                Modifier::empty(),
                text_style(13.0, FontWeight::NORMAL, palette.text_secondary),
            );
            let upload = row.clone();
            FlowRow(
                Modifier::empty().fill_max_width(),
                FlowSpec::new()
                    .main_axis_spacing(6.0)
                    .cross_axis_spacing(6.0),
                move || {
                    if remove.get() {
                        PillButton(
                            "Cancel".into(),
                            palette.sidebar_bg,
                            palette.text_primary,
                            Modifier::empty(),
                            move || remove.set(false),
                        );
                        let original = upload.clone();
                        PillButton(
                            "Discard upload".into(),
                            palette.danger_soft,
                            palette.danger_red,
                            Modifier::empty().test_tag("scheduled-upload-confirm-remove"),
                            move || vm.get().on_discard_upload(original.clone()),
                        );
                    } else {
                        let original = upload.clone();
                        PillButton(
                            "Resume upload".into(),
                            palette.accent_soft,
                            palette.accent_text,
                            Modifier::empty().test_tag("scheduled-upload-resume"),
                            move || vm.get().on_resume_upload(original.clone()),
                        );
                        let original = upload.clone();
                        PillButton(
                            "Change time".into(),
                            palette.sidebar_bg,
                            palette.text_primary,
                            Modifier::empty().test_tag("scheduled-upload-change"),
                            move || vm.get().on_retime_upload(Some(original.clone())),
                        );
                        PillButton(
                            "Remove".into(),
                            palette.danger_soft,
                            palette.danger_red,
                            Modifier::empty().test_tag("scheduled-upload-remove"),
                            move || remove.set(true),
                        );
                    }
                },
            );
        },
    );
}

#[composable]
fn QueueContext(id: i32, destination: Option<&str>, reply: Option<&str>, palette: CrangramPalette) {
    if let Some(topic) = destination {
        TextWithOptions(
            topic.to_owned(),
            Modifier::empty()
                .fill_max_width()
                .test_tag(format!("scheduled-topic-{id}")),
            text_style(13.0, FontWeight::SEMI_BOLD, palette.accent_text),
            single_line_options(),
        );
    }
    if let Some(quote) = reply {
        TextWithOptions(
            quote.to_owned(),
            Modifier::empty()
                .fill_max_width()
                .background(palette.accent_soft)
                .rounded_corners(8.0)
                .padding(8.0)
                .test_tag(format!("scheduled-reply-{id}")),
            text_style(13.0, FontWeight::MEDIUM, palette.accent_text),
            single_line_options(),
        );
    }
}

#[composable]
fn ScheduledRow(
    row: ScheduledMessage,
    destination: Option<String>,
    ready: bool,
    can_repeat: bool,
    confirm: Option<Selection>,
    palette: CrangramPalette,
    vm: Handle<OutboxViewModel>,
) {
    let date = schedule_label(row.date, row.repeat_period);
    let original = match (row.date, row.original_offset) {
        (ScheduleDate::At(at), Some(offset)) => crate::schedule_picker::previous_label(at, offset),
        _ => None,
    };
    Column(
        crate::glass::row(
            Modifier::empty()
                .fill_max_width()
                .padding_symmetric(0.0, 4.0),
            12.0,
            palette.surface,
        )
        .padding(12.0),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            Text(
                date.clone(),
                Modifier::empty(),
                text_style(13.0, FontWeight::SEMI_BOLD, palette.accent_text),
            );
            if let Some(label) = &original {
                Text(
                    label.clone(),
                    Modifier::empty().test_tag(format!("scheduled-original-{}", row.id.0)),
                    text_style(13.0, FontWeight::MEDIUM, palette.text_secondary),
                );
            }
            QueueContext(
                row.id.0,
                destination.as_deref(),
                row.context.reply.as_deref(),
                palette,
            );
            Text(
                row.text.to_string(),
                Modifier::empty(),
                text_style(15.0, FontWeight::NORMAL, palette.text_primary),
            );
            if let Some(recovery) = row.body.as_ref().and_then(|b| b.recovery.as_ref()) {
                let (title, local) = match recovery {
                    ScheduledRecovery::Resume(value) => ("Edit unconfirmed", value),
                    ScheduledRecovery::Changed(value) => ("Scheduled message changed", value),
                };
                Text(
                    title,
                    Modifier::empty(),
                    text_style(13.0, FontWeight::MEDIUM, palette.accent_text),
                );
                TextWithOptions(
                    if local.is_empty() {
                        "Remove caption"
                    } else {
                        "Local edit saved"
                    },
                    Modifier::empty(),
                    text_style(13.0, FontWeight::NORMAL, palette.text_secondary),
                    single_line_options(),
                );
            }
            if ready {
                if let Some(Selection::ConfirmRepeat(_, Some(next))) = &confirm {
                    Text(
                        format!(
                            "New interval · {}",
                            crate::presentation::period_label(*next)
                        ),
                        Modifier::empty(),
                        text_style(14.0, FontWeight::SEMI_BOLD, palette.accent_text),
                    );
                }
                let item = row.clone();
                let confirm = confirm.clone();
                FlowRow(
                    Modifier::empty().fill_max_width(),
                    FlowSpec::new()
                        .main_axis_spacing(6.0)
                        .cross_axis_spacing(6.0),
                    move || {
                        if let Some(selection) = &confirm {
                            PillButton(
                                "Cancel".into(),
                                palette.sidebar_bg,
                                palette.text_secondary,
                                Modifier::empty().test_tag("scheduled-cancel"),
                                move || vm.get().on_select(None),
                            );
                            let (title, bg, fg) = if matches!(selection, Selection::Discard(_)) {
                                ("Discard edit", palette.danger_soft, palette.danger_red)
                            } else if matches!(selection, Selection::Delete(_)) {
                                ("Confirm delete", palette.danger_soft, palette.danger_red)
                            } else if let Selection::ConfirmRepeat(_, every) = selection {
                                (
                                    if every.is_some() {
                                        "Apply repeat"
                                    } else {
                                        "Stop repeating"
                                    },
                                    palette.accent_soft,
                                    palette.accent_text,
                                )
                            } else {
                                ("Confirm send", palette.accent_soft, palette.accent_text)
                            };
                            PillButton(
                                title.into(),
                                bg,
                                fg,
                                Modifier::empty().test_tag("scheduled-confirm"),
                                move || vm.get().on_confirm(None),
                            );
                        } else {
                            let id = item.id.0;
                            if let Some(body) = &item.body {
                                if let Some(ScheduledRecovery::Changed(local)) = &body.recovery {
                                    if !local.is_empty() {
                                        let copy = Arc::clone(local);
                                        PillButton(
                                            "Copy edit".into(),
                                            palette.sidebar_bg,
                                            palette.text_primary,
                                            Modifier::empty()
                                                .test_tag(format!("scheduled-copy-{id}")),
                                            move || {
                                                cranpose::clipboard_session::clipboard_write_text(
                                                    &copy,
                                                );
                                            },
                                        );
                                    }
                                } else {
                                    let original = item.clone();
                                    let title = if body.recovery.is_some() {
                                        "Resume edit"
                                    } else {
                                        match body.field {
                                            ScheduledField::Text => "Edit text",
                                            ScheduledField::Caption => "Edit caption",
                                        }
                                    };
                                    PillButton(
                                        title.into(),
                                        palette.accent_soft,
                                        palette.accent_text,
                                        Modifier::empty()
                                            .test_tag(format!("scheduled-content-{id}")),
                                        move || {
                                            vm.get()
                                                .on_select(Some(Selection::Edit(original.clone())));
                                        },
                                    );
                                }
                                if body.recovery.is_some() {
                                    let original = item.clone();
                                    PillButton(
                                        "Discard".into(),
                                        palette.sidebar_bg,
                                        palette.danger_red,
                                        Modifier::empty()
                                            .test_tag(format!("scheduled-discard-{id}")),
                                        move || {
                                            vm.get().on_select(Some(Selection::Discard(
                                                original.clone(),
                                            )));
                                        },
                                    );
                                }
                            }
                            if can_repeat {
                                let original = item.clone();
                                PillButton(
                                    "Repeat".into(),
                                    palette.sidebar_bg,
                                    palette.accent_text,
                                    Modifier::empty().test_tag(format!("scheduled-repeat-{id}")),
                                    move || {
                                        vm.get()
                                            .on_select(Some(Selection::Repeat(original.clone())));
                                    },
                                );
                            }
                            let send = item.clone();
                            let edit = item.clone();
                            let delete = item.clone();
                            PillButton(
                                "Send now".into(),
                                palette.accent_soft,
                                palette.accent_text,
                                Modifier::empty().test_tag(format!("scheduled-send-{id}")),
                                move || vm.get().on_select(Some(Selection::SendNow(send.clone()))),
                            );
                            PillButton(
                                "Reschedule".into(),
                                palette.sidebar_bg,
                                palette.accent_text,
                                Modifier::empty().test_tag(format!("scheduled-edit-{id}")),
                                move || {
                                    vm.get()
                                        .on_select(Some(Selection::Reschedule(edit.clone())));
                                },
                            );
                            PillButton(
                                "Delete".into(),
                                palette.danger_soft,
                                palette.danger_red,
                                Modifier::empty().test_tag(format!("scheduled-delete-{id}")),
                                move || vm.get().on_select(Some(Selection::Delete(delete.clone()))),
                            );
                        }
                    },
                );
            }
        },
    );
}

fn schedule_label(date: ScheduleDate, repeat_period: Option<i32>) -> String {
    let mut label = crate::schedule_picker::schedule_label(date);
    if let Some(period) = repeat_period {
        label.push_str(" · ");
        label.push_str(crate::presentation::repeat_label(period));
    }
    label
}

#[composable]
fn EditContent(
    row: &ScheduledMessage,
    current: &ScheduledMessage,
    destination: Option<String>,
    status: &OutboxStatus,
    palette: CrangramPalette,
    vm: Handle<OutboxViewModel>,
) {
    let Some(body) = row.body.as_ref() else {
        return;
    };
    let initial = match &body.recovery {
        Some(ScheduledRecovery::Resume(local)) => local.as_ref(),
        Some(ScheduledRecovery::Changed(_)) => return,
        None => body.text.as_ref(),
    };
    let field = remember(|| TextFieldState::new(initial)).with(|s| *s);
    let valid = rememberMutableStateOf(|| false);
    let content = body.clone();
    CollectFlow(
        (field, Arc::clone(&body.text)),
        snapshotFlow(move || field.text()),
        move |text| {
            vm.get().on_editor_input(&text);
            valid.set(content.accepts(&text));
        },
    );
    let title = match body.field {
        ScheduledField::Text => "Edit scheduled text",
        ScheduledField::Caption => "Edit caption",
    };
    let (date, repeat_period) = (current.date, current.repeat_period);
    let (id, reply) = (current.id.0, current.context.reply.clone());
    let replacement = (row != current).then(|| current.clone());
    let ready = *status == OutboxStatus::Ready;
    let failed = matches!(status, OutboxStatus::Failed(_));
    let cancel = move || vm.get().on_select(None);
    PickerDialog(palette, cancel, move |panel| {
        let destination = destination.clone();
        let reply = reply.clone();
        let replacement = replacement.clone();
        Column(
            panel.padding(14.0).test_tag("scheduled-editor"),
            ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
            move || {
                Text(
                    title,
                    Modifier::empty(),
                    text_style(18.0, FontWeight::BOLD, palette.text_primary),
                );
                Text(
                    schedule_label(date, repeat_period),
                    Modifier::empty(),
                    text_style(13.0, FontWeight::MEDIUM, palette.accent_text),
                );
                QueueContext(id, destination.as_deref(), reply.as_deref(), palette);
                if let Some(latest) = &replacement {
                    Text(
                        "This message changed on Telegram",
                        Modifier::empty()
                            .live_region(cranpose::LiveRegionMode::Assertive)
                            .test_tag("scheduled-edit-conflict"),
                        text_style(14.0, FontWeight::SEMI_BOLD, palette.accent_text),
                    );
                    Text(
                        latest.text.to_string(),
                        Modifier::empty()
                            .fill_max_width()
                            .test_tag("scheduled-server-text"),
                        text_style(14.0, FontWeight::NORMAL, palette.text_secondary),
                    );
                    Text(
                        "Your edit",
                        Modifier::empty(),
                        text_style(13.0, FontWeight::SEMI_BOLD, palette.text_primary),
                    );
                }
                StyledTextField(
                    field,
                    InputFieldSpec::multiline("Message", 6),
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag("scheduled-body"),
                    palette,
                );
                if !ready {
                    Text(
                        if failed {
                            "Edit not confirmed. Refresh before retrying."
                        } else {
                            "Waiting for Telegram…"
                        },
                        Modifier::empty(),
                        text_style(
                            13.0,
                            FontWeight::MEDIUM,
                            if failed {
                                palette.danger_red
                            } else {
                                palette.text_secondary
                            },
                        ),
                    );
                }
                let updated = replacement.clone();
                FlowRow(
                    Modifier::empty().fill_max_width(),
                    FlowSpec::new()
                        .main_axis_spacing(8.0)
                        .cross_axis_spacing(8.0),
                    move || {
                        PillButton(
                            "Cancel".into(),
                            palette.surface,
                            palette.text_secondary,
                            Modifier::empty().test_tag("scheduled-cancel"),
                            cancel,
                        );
                        if failed {
                            PillButton(
                                "Refresh".into(),
                                palette.accent_soft,
                                palette.accent_text,
                                Modifier::empty().test_tag("scheduled-refresh"),
                                move || vm.get().on_refresh(),
                            );
                        } else if let Some(latest) = updated.clone() {
                            PillButtonEnabled(
                                "Keep my edit".into(),
                                palette.accent_soft,
                                palette.accent_text,
                                ready,
                                Modifier::empty().test_tag("scheduled-review"),
                                move || vm.get().on_review(&latest),
                            );
                        } else {
                            PillButtonEnabled(
                                "Save".into(),
                                palette.accent,
                                palette.text_on_accent,
                                ready && valid.get(),
                                Modifier::empty().test_tag("scheduled-save"),
                                move || vm.get().on_edit(field.text()),
                            );
                        }
                    },
                );
            },
        );
    });
}
