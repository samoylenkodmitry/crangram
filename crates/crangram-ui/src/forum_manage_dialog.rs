// Liquid Glass dialogs and floating action controls for forum topic management (G01).

use crangram_client::{
    CreateTopicDraft, EditTopicDraft, ForumManageState, GeneralTopicVisibility, TOPIC_ICON_COLORS,
    TopicHistory, model::ChatId, validate_topic_title,
};
use cranpose::{
    prelude::{
        Alignment, Box, BoxSpec, Brush, Color, Column, ColumnSpec, CornerRadii, LinearArrangement,
        Modifier, Point, Row, RowSpec, Stroke, Text, TextFieldState, VerticalAlignment, composable,
        remember, rememberMutableStateOf,
    },
    text::FontWeight,
};
use cranpose_coroflow::Handle;

use crate::{
    icons::IconKind,
    large_button::{LargeButton, LargeButtonSpec},
    line_icons::LineIcon,
    list_actions::ActionDialog,
    presentation::ChatViewModel,
    theme::{CrangramPalette, text_style},
    widgets::{
        Callback, InputFieldSpec, PillButton, PillButtonEnabled, StyledTextField,
        glass_modal_modifier,
    },
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TopicMutationAvailability {
    Ready,
    Busy,
}

impl TopicMutationAvailability {
    pub(crate) const fn from_state(manage: &ForumManageState) -> Self {
        if manage.busy { Self::Busy } else { Self::Ready }
    }

    const fn is_ready(self) -> bool {
        matches!(self, Self::Ready)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum TopicEditorMode {
    Create,
    Edit {
        topic_id: i32,
        initial_title: String,
    },
}

#[composable]
pub(crate) fn ForumManageFloatingBar(
    chat_id: ChatId,
    manage: ForumManageState,
    bottom_clearance: f32,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
    on_open_create: Callback,
) {
    let busy = manage.busy;
    let general_hidden = manage.general_hidden;
    let status = manage.status_message;
    let error = manage.error;
    Column(
        Modifier::empty().align(Alignment::BOTTOM_END).padding_each(
            14.0,
            0.0,
            18.0,
            bottom_clearance + 12.0,
        ),
        ColumnSpec::new()
            .vertical_arrangement(LinearArrangement::SpacedBy(8.0))
            .horizontal_alignment(cranpose::prelude::HorizontalAlignment::End),
        move || {
            if let Some(err) = error.clone() {
                Box(
                    crate::glass::card(
                        Modifier::empty().test_tag("forum-manage-error"),
                        14.0,
                        palette,
                    )
                    .padding_symmetric(12.0, 7.0),
                    BoxSpec::new(),
                    move || {
                        Text(
                            err.clone(),
                            Modifier::empty(),
                            text_style(12.5, FontWeight::MEDIUM, palette.danger_red),
                        );
                    },
                );
            } else if let Some(msg) = status.clone() {
                Box(
                    crate::glass::card(
                        Modifier::empty().test_tag("forum-manage-status"),
                        14.0,
                        palette,
                    )
                    .padding_symmetric(12.0, 7.0),
                    BoxSpec::new(),
                    move || {
                        Text(
                            msg.clone(),
                            Modifier::empty(),
                            text_style(12.5, FontWeight::MEDIUM, palette.text_primary),
                        );
                    },
                );
            }
            let open_create = on_open_create.clone();
            Row(
                Modifier::empty(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    if general_hidden {
                        PillButtonEnabled(
                            "Restore General".into(),
                            palette.surface,
                            palette.accent_text,
                            !busy,
                            Modifier::empty().test_tag("forum-restore-general-btn"),
                            move || {
                                vm.get().on_edit_forum_topic(EditTopicDraft {
                                    chat: chat_id,
                                    topic_id: TopicHistory::GENERAL,
                                    title: None,
                                    icon_emoji_id: None,
                                    closed: None,
                                    hidden: Some(GeneralTopicVisibility::Restore),
                                });
                            },
                        );
                    }
                    let create_cb = open_create.clone();
                    LargeButton(
                        LargeButtonSpec::floating("New topic", IconKind::Line(LineIcon::Plus)),
                        !busy,
                        palette,
                        Modifier::empty().test_tag("forum-new-topic-btn"),
                        move || create_cb.call(),
                    );
                },
            );
        },
    );
}

#[composable]
pub(crate) fn ForumTopicEditorDialog(
    chat_id: ChatId,
    mode: TopicEditorMode,
    availability: TopicMutationAvailability,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
    on_dismiss: Callback,
) {
    let initial_title = match &mode {
        TopicEditorMode::Create => String::new(),
        TopicEditorMode::Edit { initial_title, .. } => initial_title.clone(),
    };
    let title_state = remember(|| TextFieldState::new(initial_title)).with(|s| *s);
    let emoji_state = remember(|| TextFieldState::new("")).with(|s| *s);
    let selected_color = rememberMutableStateOf(|| TOPIC_ICON_COLORS[0]);
    let validation_error = rememberMutableStateOf(|| None::<String>);

    let heading = match &mode {
        TopicEditorMode::Create => "New Topic",
        TopicEditorMode::Edit { .. } => "Edit Topic",
    };
    let submit_label = match &mode {
        TopicEditorMode::Create => "Create",
        TopicEditorMode::Edit { .. } => "Save",
    };
    let is_create = matches!(mode, TopicEditorMode::Create);
    let edit_topic_id = match mode {
        TopicEditorMode::Create => None,
        TopicEditorMode::Edit { topic_id, .. } => Some(topic_id),
    };

    let dismiss_outer = on_dismiss.clone();
    ActionDialog(on_dismiss, move |place| {
        let close_btn = dismiss_outer.clone();
        let close_after = dismiss_outer.clone();
        Column(
            glass_modal_modifier(
                place
                    .padding(14.0)
                    .width_in(0.0, 340.0)
                    .test_tag("forum-topic-editor"),
                22.0,
                palette,
            )
            .padding(16.0),
            ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(12.0)),
            move || {
                Text(
                    heading,
                    Modifier::empty(),
                    text_style(16.5, FontWeight::BOLD, palette.text_primary),
                );
                StyledTextField(
                    title_state,
                    InputFieldSpec::single_line("Topic title"),
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag("forum-topic-title-input"),
                    palette,
                );
                if is_create {
                    TopicColorPicker(selected_color.get(), palette, move |color| {
                        selected_color.set(color);
                    });
                }
                StyledTextField(
                    emoji_state,
                    InputFieldSpec::single_line("Custom emoji ID (optional, 0 clears)"),
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag("forum-topic-emoji-input"),
                    palette,
                );
                if let Some(err) = validation_error.get() {
                    Text(
                        err,
                        Modifier::empty().test_tag("forum-topic-editor-error"),
                        text_style(12.5, FontWeight::MEDIUM, palette.danger_red),
                    );
                }
                let cancel_cb = close_btn.clone();
                let done_cb = close_after.clone();
                Row(
                    Modifier::empty().fill_max_width(),
                    RowSpec::new()
                        .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                        .vertical_alignment(VerticalAlignment::CenterVertically),
                    move || {
                        let c1 = cancel_cb.clone();
                        PillButton(
                            "Cancel".into(),
                            palette.surface_elevated,
                            palette.text_secondary,
                            Modifier::empty()
                                .weight(1.0)
                                .test_tag("forum-topic-editor-cancel"),
                            move || c1.call(),
                        );
                        let c2 = done_cb.clone();
                        PillButtonEnabled(
                            submit_label.into(),
                            palette.accent,
                            palette.text_on_accent,
                            availability.is_ready(),
                            Modifier::empty()
                                .weight(1.0)
                                .test_tag("forum-topic-editor-submit"),
                            move || {
                                let raw_title = title_state.text();
                                let title = match validate_topic_title(&raw_title) {
                                    Ok(t) => t,
                                    Err(msg) => {
                                        validation_error.set(Some(msg.into()));
                                        return;
                                    }
                                };
                                let raw_emoji = emoji_state.text();
                                let trimmed_emoji = raw_emoji.trim();
                                let parsed_emoji = if trimmed_emoji.is_empty() {
                                    None
                                } else {
                                    match trimmed_emoji.parse::<i64>() {
                                        Ok(id) => Some(id),
                                        Err(_) => {
                                            validation_error.set(Some(
                                                "Enter a numeric custom emoji ID.".into(),
                                            ));
                                            return;
                                        }
                                    }
                                };
                                validation_error.set(None);
                                if let Some(topic_id) = edit_topic_id {
                                    vm.get().on_edit_forum_topic(EditTopicDraft {
                                        chat: chat_id,
                                        topic_id,
                                        title: Some(title),
                                        icon_emoji_id: parsed_emoji,
                                        closed: None,
                                        hidden: None,
                                    });
                                } else {
                                    vm.get().on_create_forum_topic(CreateTopicDraft {
                                        chat: chat_id,
                                        title,
                                        icon_color: Some(selected_color.get()),
                                        icon_emoji_id: parsed_emoji,
                                    });
                                }
                                c2.call();
                            },
                        );
                    },
                );
            },
        );
    });
}

#[composable]
fn TopicColorPicker(
    selected: i32,
    palette: CrangramPalette,
    on_select: impl Fn(i32) + Clone + 'static,
) {
    Row(
        Modifier::empty().fill_max_width(),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            for (idx, &hex) in TOPIC_ICON_COLORS.iter().enumerate() {
                let [_, r, g, b] = hex.to_be_bytes();
                let swatch = Color::from_rgb_u8(r, g, b);
                let is_selected = hex == selected;
                let ring = palette.text_primary;
                let select = on_select.clone();
                Box(
                    Modifier::empty()
                        .size_points(30.0, 30.0)
                        .test_tag(format!("forum-topic-color-{idx}"))
                        .draw_behind(move |scope| {
                            scope.draw_round_rect(Brush::solid(swatch), CornerRadii::uniform(15.0));
                            if is_selected {
                                scope.draw_round_rect_stroked(
                                    Brush::solid(ring),
                                    CornerRadii::uniform(15.0),
                                    Stroke::new(2.2),
                                );
                            }
                        })
                        .clickable(move |_: Point| select(hex)),
                    BoxSpec::new(),
                    || {},
                );
            }
        },
    );
}

#[composable]
pub(crate) fn DeleteTopicConfirmDialog(
    chat_id: ChatId,
    topic_id: i32,
    topic_title: String,
    availability: TopicMutationAvailability,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
    on_dismiss: Callback,
) {
    let dismiss_outer = on_dismiss.clone();
    ActionDialog(on_dismiss, move |place| {
        let title = topic_title.clone();
        let cancel_cb = dismiss_outer.clone();
        let confirm_cb = dismiss_outer.clone();
        Column(
            glass_modal_modifier(
                place
                    .padding(14.0)
                    .width_in(0.0, 320.0)
                    .test_tag("forum-delete-confirm-dialog"),
                22.0,
                palette,
            )
            .padding(16.0),
            ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(12.0)),
            move || {
                Text(
                    "Delete Topic",
                    Modifier::empty(),
                    text_style(16.5, FontWeight::BOLD, palette.text_primary),
                );
                Text(
                    format!(
                        "Delete \"{title}\" and all messages in this topic? This cannot be undone."
                    ),
                    Modifier::empty(),
                    text_style(13.5, FontWeight::NORMAL, palette.text_secondary),
                );
                let c1 = cancel_cb.clone();
                let c2 = confirm_cb.clone();
                Row(
                    Modifier::empty().fill_max_width(),
                    RowSpec::new()
                        .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                        .vertical_alignment(VerticalAlignment::CenterVertically),
                    move || {
                        let cancel = c1.clone();
                        PillButton(
                            "Cancel".into(),
                            palette.surface_elevated,
                            palette.text_secondary,
                            Modifier::empty()
                                .weight(1.0)
                                .test_tag("forum-delete-cancel-btn"),
                            move || cancel.call(),
                        );
                        let confirm = c2.clone();
                        PillButtonEnabled(
                            "Delete".into(),
                            palette.danger_red,
                            palette.text_on_accent,
                            availability.is_ready(),
                            Modifier::empty()
                                .weight(1.0)
                                .test_tag("forum-delete-confirm-btn"),
                            move || {
                                vm.get().on_delete_forum_topic(chat_id, topic_id);
                                confirm.call();
                            },
                        );
                    },
                );
            },
        );
    });
}
