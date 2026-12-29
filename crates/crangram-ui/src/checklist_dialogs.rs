//! Liquid Glass create and edit modals for collaborative checklists (`B06`).

use crangram_client::{ChatId, ChecklistDraft, ChecklistEditDraft, MAX_CHECKLIST_ITEMS};
use cranpose::{
    liquid::LiquidTheme,
    prelude::{
        Column, ColumnSpec, LinearArrangement, Modifier, Point, Row, RowSpec, ScrollState, Text,
        TextFieldState, TextWithOptions, VerticalAlignment, composable, key, remember,
        rememberMutableStateOf,
    },
    text::FontWeight,
};
use cranpose_coroflow::Handle;

use crate::{
    icons::{IconButtonSpec, IconKind, VectorIcon, VectorIconButtonWithModifier},
    presentation::ChatViewModel,
    theme::{CrangramPalette, text_style},
    widgets::{
        Callback, InputFieldSpec, PillButton, PillButtonEnabled, StyledTextField,
        glass_modal_modifier, single_line_options,
    },
};

#[derive(Clone, Copy, PartialEq, Eq)]
struct ChecklistToggleSpec {
    label: &'static str,
    enabled: bool,
    tag: &'static str,
}

#[composable]
pub(crate) fn ChecklistComposerDialog(
    chat: ChatId,
    reply_to_id: Option<i64>,
    vm: Handle<ChatViewModel>,
    palette: CrangramPalette,
    on_close: Callback,
) {
    let title_field = remember(|| TextFieldState::new("")).with(|s| *s);
    let item_fields = rememberMutableStateOf(|| {
        vec![
            (1i32, TextFieldState::new("")),
            (2i32, TextFieldState::new("")),
        ]
    });
    let next_id = rememberMutableStateOf(|| 3i32);
    let others_can_append = rememberMutableStateOf(|| true);
    let others_can_complete = rememberMutableStateOf(|| true);
    let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);

    crate::list_actions::ActionDialog(on_close.clone(), move |place| {
        let on_close = on_close.clone();
        LiquidTheme(palette.liquid_theme(), move || {
            let fields = item_fields.get();
            let draft = ChecklistDraft {
                chat,
                title: title_field.text(),
                items: fields.iter().map(|(_, f)| f.text()).collect(),
                others_can_append: others_can_append.get(),
                others_can_complete: others_can_complete.get(),
                reply_to_id,
            };
            let validation = draft.validate();
            let can_submit = validation.is_ok();
            let validation_msg = validation.err().map(|e| e.message());
            let close_hdr = on_close.clone();
            let close_submit = on_close.clone();

            Column(
                glass_modal_modifier(
                    place.padding(10.0).width_in(300.0, 440.0).fill_max_width(),
                    22.0,
                    palette,
                )
                .clickable(|_: Point| {})
                .vertical_scroll(scroll, false)
                .padding(14.0)
                .test_tag("checklist-composer-dialog"),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
                move || {
                    let close_btn = close_hdr.clone();
                    Row(
                        Modifier::empty().fill_max_width(),
                        RowSpec::new()
                            .horizontal_arrangement(LinearArrangement::SpaceBetween)
                            .vertical_alignment(VerticalAlignment::CenterVertically),
                        move || {
                            Row(
                                Modifier::empty().weight(1.0),
                                RowSpec::new()
                                    .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                                    .vertical_alignment(VerticalAlignment::CenterVertically),
                                move || {
                                    VectorIcon(IconKind::Check, palette.accent_text, 18.0);
                                    TextWithOptions(
                                        "New Checklist".to_owned(),
                                        Modifier::empty(),
                                        text_style(16.0, FontWeight::BOLD, palette.text_primary),
                                        single_line_options(),
                                    );
                                },
                            );
                            let close_click = close_btn.clone();
                            VectorIconButtonWithModifier(
                                IconKind::Close,
                                IconButtonSpec::round(
                                    palette.surface,
                                    palette.text_secondary,
                                    32.0,
                                ),
                                Modifier::empty().test_tag("checklist-composer-close"),
                                move || close_click.call(),
                            );
                        },
                    );

                    StyledTextField(
                        title_field,
                        InputFieldSpec::single_line("Checklist title"),
                        Modifier::empty()
                            .fill_max_width()
                            .test_tag("checklist-title-input"),
                        palette,
                    );

                    for (idx, (item_id, field)) in fields.iter().copied().enumerate() {
                        let count = fields.len();
                        key(item_id, move || {
                            Row(
                                Modifier::empty().fill_max_width(),
                                RowSpec::new()
                                    .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
                                    .vertical_alignment(VerticalAlignment::CenterVertically),
                                move || {
                                    StyledTextField(
                                        field,
                                        InputFieldSpec::single_line(format!("Task {}", idx + 1)),
                                        Modifier::empty()
                                            .weight(1.0)
                                            .test_tag(format!("checklist-task-input-{idx}")),
                                        palette,
                                    );
                                    if count > 1 {
                                        PillButton(
                                            "×".to_owned(),
                                            palette.surface,
                                            palette.danger_red,
                                            Modifier::empty()
                                                .test_tag(format!("checklist-task-remove-{idx}")),
                                            move || {
                                                let mut next = item_fields.get();
                                                next.retain(|(id, _)| *id != item_id);
                                                item_fields.set(next);
                                            },
                                        );
                                    }
                                },
                            );
                        });
                    }

                    if fields.len() < MAX_CHECKLIST_ITEMS {
                        PillButton(
                            "+ Add task".to_owned(),
                            palette.surface,
                            palette.accent_text,
                            Modifier::empty().test_tag("checklist-add-task-row"),
                            move || {
                                let id = next_id.get();
                                next_id.set(id + 1);
                                let mut next = item_fields.get();
                                next.push((id, TextFieldState::new("")));
                                item_fields.set(next);
                            },
                        );
                    }

                    PermissionToggle(
                        ChecklistToggleSpec {
                            label: "Others can add tasks",
                            enabled: others_can_append.get(),
                            tag: "checklist-toggle-others-append",
                        },
                        palette,
                        Callback::new(move || {
                            others_can_append.set(!others_can_append.get());
                        }),
                    );
                    PermissionToggle(
                        ChecklistToggleSpec {
                            label: "Others can complete tasks",
                            enabled: others_can_complete.get(),
                            tag: "checklist-toggle-others-complete",
                        },
                        palette,
                        Callback::new(move || {
                            others_can_complete.set(!others_can_complete.get());
                        }),
                    );

                    if let Some(err) = validation_msg {
                        Text(
                            err,
                            Modifier::empty().test_tag("checklist-validation-error"),
                            text_style(12.0, FontWeight::MEDIUM, palette.text_muted),
                        );
                    }

                    let submit_draft = draft.clone();
                    let submit_close = close_submit.clone();
                    PillButtonEnabled(
                        "Send Checklist".to_owned(),
                        palette.accent,
                        palette.text_on_accent,
                        can_submit,
                        Modifier::empty()
                            .fill_max_width()
                            .test_tag("checklist-create-submit"),
                        move || {
                            vm.get().on_create_checklist(submit_draft.clone());
                            submit_close.call();
                        },
                    );
                },
            );
        });
    });
}

#[composable]
pub(crate) fn ChecklistEditDialog(
    initial: ChecklistEditDraft,
    vm: Handle<ChatViewModel>,
    palette: CrangramPalette,
    on_close: Callback,
) {
    let chat = initial.chat;
    let message_id = initial.message_id;
    let init_title = initial.title.clone();
    let init_items = initial.items.clone();
    let base_items = remember(|| initial.base_items.clone()).with(Clone::clone);
    let title_field = remember(|| TextFieldState::new(init_title)).with(|s| *s);
    let item_fields = rememberMutableStateOf(|| {
        init_items
            .iter()
            .map(|(id, text)| (*id, TextFieldState::new(text.clone())))
            .collect::<Vec<_>>()
    });
    let next_temp_id = rememberMutableStateOf(|| -1i32);
    let others_can_append = rememberMutableStateOf(|| initial.others_can_append);
    let others_can_complete = rememberMutableStateOf(|| initial.others_can_complete);
    let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);

    crate::list_actions::ActionDialog(on_close.clone(), move |place| {
        let on_close = on_close.clone();
        let captured_base = base_items.clone();
        LiquidTheme(palette.liquid_theme(), move || {
            let fields = item_fields.get();
            let draft = ChecklistEditDraft {
                chat,
                message_id,
                title: title_field.text(),
                items: fields.iter().map(|(id, f)| (*id, f.text())).collect(),
                base_items: captured_base.clone(),
                others_can_append: others_can_append.get(),
                others_can_complete: others_can_complete.get(),
            };
            let validation = draft.validate();
            let can_save = validation.is_ok();
            let close_hdr = on_close.clone();
            let close_save = on_close.clone();

            Column(
                glass_modal_modifier(
                    place.padding(10.0).width_in(300.0, 440.0).fill_max_width(),
                    22.0,
                    palette,
                )
                .clickable(|_: Point| {})
                .vertical_scroll(scroll, false)
                .padding(14.0)
                .test_tag("checklist-edit-dialog"),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
                move || {
                    let close_btn = close_hdr.clone();
                    Row(
                        Modifier::empty().fill_max_width(),
                        RowSpec::new()
                            .horizontal_arrangement(LinearArrangement::SpaceBetween)
                            .vertical_alignment(VerticalAlignment::CenterVertically),
                        move || {
                            Text(
                                "Edit Checklist",
                                Modifier::empty(),
                                text_style(16.0, FontWeight::BOLD, palette.text_primary),
                            );
                            let close_click = close_btn.clone();
                            VectorIconButtonWithModifier(
                                IconKind::Close,
                                IconButtonSpec::round(
                                    palette.surface,
                                    palette.text_secondary,
                                    32.0,
                                ),
                                Modifier::empty().test_tag("checklist-edit-close"),
                                move || close_click.call(),
                            );
                        },
                    );

                    StyledTextField(
                        title_field,
                        InputFieldSpec::single_line("Checklist title"),
                        Modifier::empty()
                            .fill_max_width()
                            .test_tag("checklist-edit-title"),
                        palette,
                    );

                    for (idx, (item_id, field)) in fields.iter().copied().enumerate() {
                        key(item_id, move || {
                            StyledTextField(
                                field,
                                InputFieldSpec::single_line(format!("Task {}", idx + 1)),
                                Modifier::empty()
                                    .fill_max_width()
                                    .test_tag(format!("checklist-edit-task-{idx}")),
                                palette,
                            );
                        });
                    }

                    if fields.len() < MAX_CHECKLIST_ITEMS {
                        PillButton(
                            "+ Add task".to_owned(),
                            palette.surface,
                            palette.accent_text,
                            Modifier::empty().test_tag("checklist-edit-add-row"),
                            move || {
                                let id = next_temp_id.get();
                                next_temp_id.set(id - 1);
                                let mut next = item_fields.get();
                                next.push((id, TextFieldState::new("")));
                                item_fields.set(next);
                            },
                        );
                    }

                    PermissionToggle(
                        ChecklistToggleSpec {
                            label: "Others can add tasks",
                            enabled: others_can_append.get(),
                            tag: "checklist-edit-others-append",
                        },
                        palette,
                        Callback::new(move || {
                            others_can_append.set(!others_can_append.get());
                        }),
                    );
                    PermissionToggle(
                        ChecklistToggleSpec {
                            label: "Others can complete tasks",
                            enabled: others_can_complete.get(),
                            tag: "checklist-edit-others-complete",
                        },
                        palette,
                        Callback::new(move || {
                            others_can_complete.set(!others_can_complete.get());
                        }),
                    );

                    let save_draft = draft.clone();
                    let save_close = close_save.clone();
                    PillButtonEnabled(
                        "Save Checklist".to_owned(),
                        palette.accent,
                        palette.text_on_accent,
                        can_save,
                        Modifier::empty()
                            .fill_max_width()
                            .test_tag("checklist-edit-submit"),
                        move || {
                            vm.get().on_edit_checklist(save_draft.clone());
                            save_close.call();
                        },
                    );
                },
            );
        });
    });
}

#[composable]
fn PermissionToggle(spec: ChecklistToggleSpec, palette: CrangramPalette, on_toggle: Callback) {
    Row(
        Modifier::empty().fill_max_width(),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpaceBetween)
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            Text(
                spec.label,
                Modifier::empty().weight(1.0),
                text_style(12.5, FontWeight::MEDIUM, palette.text_primary),
            );
            let cb = on_toggle.clone();
            PillButton(
                if spec.enabled { "On" } else { "Off" }.to_owned(),
                if spec.enabled {
                    palette.accent
                } else {
                    palette.surface
                },
                if spec.enabled {
                    palette.text_on_accent
                } else {
                    palette.text_secondary
                },
                Modifier::empty().test_tag(spec.tag),
                move || cb.call(),
            );
        },
    );
}

#[composable]
pub(crate) fn ChecklistAppendDialog(
    chat: ChatId,
    message_id: i64,
    checklist_title: String,
    vm: Handle<ChatViewModel>,
    palette: CrangramPalette,
    on_close: Callback,
) {
    let task_field = remember(|| TextFieldState::new("")).with(|s| *s);
    let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);

    crate::list_actions::ActionDialog(on_close.clone(), move |place| {
        let on_close = on_close.clone();
        let header_title = checklist_title.clone();
        LiquidTheme(palette.liquid_theme(), move || {
            let text = task_field.text();
            let trimmed = text.trim().to_owned();
            let can_submit = !trimmed.is_empty();
            let close_hdr = on_close.clone();
            let close_submit = on_close.clone();
            let title_inner = header_title.clone();

            Column(
                glass_modal_modifier(
                    place.padding(10.0).width_in(280.0, 420.0).fill_max_width(),
                    22.0,
                    palette,
                )
                .clickable(|_: Point| {})
                .vertical_scroll(scroll, false)
                .padding(14.0)
                .test_tag("checklist-append-dialog"),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
                move || {
                    let close_btn = close_hdr.clone();
                    let hdr_sub = title_inner.clone();
                    Row(
                        Modifier::empty().fill_max_width(),
                        RowSpec::new()
                            .horizontal_arrangement(LinearArrangement::SpaceBetween)
                            .vertical_alignment(VerticalAlignment::CenterVertically),
                        move || {
                            let sub = hdr_sub.clone();
                            Column(
                                Modifier::empty().weight(1.0),
                                ColumnSpec::new()
                                    .vertical_arrangement(LinearArrangement::SpacedBy(2.0)),
                                move || {
                                    Text(
                                        "Add Checklist Task",
                                        Modifier::empty(),
                                        text_style(16.0, FontWeight::BOLD, palette.text_primary),
                                    );
                                    TextWithOptions(
                                        sub.clone(),
                                        Modifier::empty(),
                                        text_style(
                                            12.0,
                                            FontWeight::NORMAL,
                                            palette.text_secondary,
                                        ),
                                        single_line_options(),
                                    );
                                },
                            );
                            let c = close_btn.clone();
                            VectorIconButtonWithModifier(
                                IconKind::Close,
                                IconButtonSpec::round(
                                    palette.surface,
                                    palette.text_secondary,
                                    32.0,
                                ),
                                Modifier::empty().test_tag("checklist-append-close"),
                                move || c.call(),
                            );
                        },
                    );

                    StyledTextField(
                        task_field,
                        InputFieldSpec::single_line("New task title"),
                        Modifier::empty()
                            .fill_max_width()
                            .test_tag("checklist-append-input"),
                        palette,
                    );

                    let submit_text = trimmed.clone();
                    let submit_close = close_submit.clone();
                    PillButtonEnabled(
                        "Add Task".to_owned(),
                        palette.accent,
                        palette.text_on_accent,
                        can_submit,
                        Modifier::empty()
                            .fill_max_width()
                            .test_tag("checklist-append-submit"),
                        move || {
                            if !submit_text.is_empty() {
                                vm.get().on_append_checklist_items(
                                    chat,
                                    message_id,
                                    vec![submit_text.clone()],
                                );
                                submit_close.call();
                            }
                        },
                    );
                },
            );
        });
    });
}
