//! The active cloud chat's schedule. Queue IDs never enter the conversation list.

use std::sync::Arc;

use crangram_client::{
    OutboxStatus, ScheduleDate, ScheduledMessage, ScheduledOutbox, TopicHistory,
    client::DraftTarget,
};
use cranpose::{
    prelude::{
        Alignment, Box, BoxSpec, Column, ColumnSpec, LazyColumn, LazyColumnSpec, LazyItems,
        LazyListScope, LinearArrangement, Modifier, Row, RowSpec, Text, TextWithOptions,
        VerticalAlignment, composable, key, rememberLazyListState,
    },
    text::FontWeight,
    widgets::{FlowRow, FlowSpec},
};
use cranpose_coroflow::{Handle, StateFlowCollect, ViewModelStoreOwner, viewModel};

use crate::{
    data::AppServices,
    icons::{IconButtonSpec, IconKind, VectorIconButton},
    presentation::{OutboxViewModel, Selection},
    schedule_picker::{SchedulePicker, delivery_label},
    theme::{CrangramPalette, text_style},
    widgets::{CrangramVerticalScrollbar, PillButton, PillButtonEnabled, single_line_options},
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
    let topic = if let Some(id) = target.topic_id {
        let messages = services
            .get()
            .telegram
            .messages()
            .collectAsStateWithLifecycle()
            .get();
        Some(match messages.forum_topics.iter().find(|r| r.id == id) {
            Some(row) => format!("Topic · {}", row.title),
            None if id == TopicHistory::GENERAL => "Topic · General".into(),
            None => "Current topic".into(),
        })
    } else {
        None
    };
    key(target, move || {
        ViewModelStoreOwner(move || {
            let vm = viewModel(target, move |scope| {
                OutboxViewModel::new(scope, target, services.get().telegram.clone())
            });
            let selection = vm
                .get()
                .selection()
                .collectAsStateWithLifecycle()
                .get()
                .filter(|s| view.messages.contains(s.message()));
            if let Some(Selection::Reschedule(row)) = &selection {
                let initial = match row.date {
                    ScheduleDate::At(at) => Some(at),
                    ScheduleDate::WhenOnline => None,
                };
                SchedulePicker(
                    initial,
                    palette,
                    move || vm.get().on_select(None),
                    move |at| vm.get().on_confirm(Some(at)),
                );
            } else {
                crate::list_actions::ActionDialog(
                    crate::widgets::Callback::new(move || vm.get().on_close()),
                    move |place| {
                        Queue(
                            place,
                            Arc::clone(&view),
                            topic.clone(),
                            selection.clone(),
                            palette,
                            vm,
                        );
                    },
                );
            }
        });
    });
}

#[composable]
fn Queue(
    place: Modifier,
    view: Arc<ScheduledOutbox>,
    topic: Option<String>,
    selection: Option<Selection>,
    palette: CrangramPalette,
    vm: Handle<OutboxViewModel>,
) {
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
                        "Scheduled",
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
                OutboxStatus::Loading => {
                    Some(("Loading scheduled messages…", palette.text_secondary))
                }
                OutboxStatus::Updating(_) => {
                    Some(("Waiting for Telegram…", palette.text_secondary))
                }
                OutboxStatus::Ready if view.messages.is_empty() => {
                    Some(("No scheduled messages", palette.text_secondary))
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
            let list = rememberLazyListState();
            let rows = Arc::clone(&view);
            let selected = selection.clone();
            Box(
                Modifier::empty()
                    .fill_max_width()
                    .weight(1.0)
                    .clip_to_bounds(),
                BoxSpec::new(),
                move || {
                    let keys = Arc::clone(&rows);
                    let items = Arc::clone(&rows);
                    let choice = selected.clone();
                    LazyColumn(
                        Modifier::empty().fill_max_size(),
                        list,
                        LazyColumnSpec::new(),
                        move |scope| {
                            let keys = Arc::clone(&keys);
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
                                    ScheduledRow(
                                        row.clone(),
                                        items.status == OutboxStatus::Ready,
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
fn ScheduledRow(
    row: ScheduledMessage,
    ready: bool,
    confirm: Option<Selection>,
    palette: CrangramPalette,
    vm: Handle<OutboxViewModel>,
) {
    let mut date = match row.date {
        ScheduleDate::At(at) => delivery_label(at),
        ScheduleDate::WhenOnline => "When online".to_string(),
    };
    if row.repeat_period.is_some() {
        date.push_str(" · Repeats");
    }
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
            Text(
                row.text.to_string(),
                Modifier::empty(),
                text_style(15.0, FontWeight::NORMAL, palette.text_primary),
            );
            if ready {
                let item = row.clone();
                let confirm = confirm.clone();
                FlowRow(
                    Modifier::empty().fill_max_width(),
                    FlowSpec::new()
                        .main_axis_spacing(6.0)
                        .cross_axis_spacing(6.0),
                    move || {
                        if let Some(selection) = &confirm {
                            let delete = matches!(selection, Selection::Delete(_));
                            PillButton(
                                "Cancel".into(),
                                palette.sidebar_bg,
                                palette.text_secondary,
                                Modifier::empty().test_tag("scheduled-cancel"),
                                move || vm.get().on_select(None),
                            );
                            let (title, bg, fg) = if delete {
                                ("Confirm delete", palette.danger_soft, palette.danger_red)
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
