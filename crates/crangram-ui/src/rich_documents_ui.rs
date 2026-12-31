// Liquid Glass UI for inline rich documents (`messages.getRichMessage`),
// rich Markdown document composer, and editable inline message buttons (`B07`).

use crangram_client::{
    ChatId, EditableButtonKind, EditableButtonStyle, EditableMessageButton, RichDocumentComposer,
    RichDocumentDraft, RichDocumentReader, RichDocumentSummary,
};
use cranpose::{
    clipboard_session::clipboard_write_text,
    prelude::{
        Alignment, Box, BoxSpec, Column, ColumnSpec, LinearArrangement, Modifier, Row, RowSpec,
        ScrollState, Text, TextFieldState, VerticalAlignment, composable, key, local_uri_handler,
        remember, rememberMutableStateOf,
    },
    text::FontWeight,
    widgets::{CircularProgressIndicator, DialogSpec},
};
use cranpose_coroflow::{Handle, StateFlowCollect, viewModel};

use crate::{
    data::AppServices,
    icons::{IconButtonSpec, IconKind, VectorIconButton},
    presentation::{ChatViewModel, RichDocumentsViewModel},
    theme::{CrangramPalette, text_style},
    widgets::{
        CrangramVerticalScrollbar, InputFieldSpec, PillButton, PillButtonEnabled, StyledTextField,
        glass_modal_modifier,
    },
};

#[composable]
pub(crate) fn RichDocumentBubbleChip(
    chat: ChatId,
    summary: RichDocumentSummary,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    let msg_id = summary.message_id;
    let label = if summary.is_partial {
        "Inline Document · Load Full".to_owned()
    } else if summary.block_count > 0 {
        format!("Inline Document ({} blocks)", summary.block_count)
    } else {
        "Open Inline Document".to_owned()
    };
    PillButton(
        label,
        palette.surface_elevated,
        palette.accent_text,
        Modifier::empty().test_tag(format!("rich-doc-open-{msg_id}")),
        move || vm.get().on_open_rich_document(chat, msg_id),
    );
}

#[composable]
pub(crate) fn RichDocumentsSlot(services: Handle<AppServices>, palette: CrangramPalette) {
    let vm = viewModel((), move |scope| {
        RichDocumentsViewModel::new(scope, services.get().as_ref())
    });
    let state = vm.get().state().collectAsStateWithLifecycle().get();
    if let Some(composer) = state.composer.clone() {
        key((composer.chat, composer.edit_message_id), || {
            RichDocumentComposerDialog(composer.clone(), palette, vm);
        });
        return;
    }
    if let Some(reader) = state.open_reader.clone() {
        RichDocumentReaderDialog(reader, palette, vm);
    }
}

#[composable]
fn RichDocumentReaderDialog(
    reader: RichDocumentReader,
    palette: CrangramPalette,
    vm: Handle<RichDocumentsViewModel>,
) {
    let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);
    let uri = local_uri_handler().current();
    crate::glass::GlassDialog(
        DialogSpec::default().with_alignment(Alignment::CENTER),
        move |_| vm.get().on_close_reader(),
        move || {
            let rd = reader.clone();
            let uri_modal = std::rc::Rc::clone(&uri);
            Box(
                glass_modal_modifier(
                    Modifier::empty()
                        .test_tag("rich-doc-reader-dialog")
                        .width_in(300.0, 500.0)
                        .height_in(0.0, 620.0),
                    20.0,
                    palette,
                )
                .clip_to_bounds(),
                BoxSpec::new(),
                move || {
                    let rd_col = rd.clone();
                    let uri_col = std::rc::Rc::clone(&uri_modal);
                    Column(
                        Modifier::empty()
                            .fill_max_width()
                            .vertical_scroll(scroll, false)
                            .padding(18.0),
                        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
                        move || {
                            let rd = rd_col.clone();
                            let uri_body = std::rc::Rc::clone(&uri_col);
                            Row(
                                Modifier::empty().fill_max_width(),
                                RowSpec::new()
                                    .horizontal_arrangement(LinearArrangement::SpaceBetween)
                                    .vertical_alignment(VerticalAlignment::CenterVertically),
                                move || {
                                    Text(
                                        "Inline Document",
                                        Modifier::empty(),
                                        text_style(17.0, FontWeight::BOLD, palette.text_primary),
                                    );
                                    VectorIconButton(
                                        IconKind::Close,
                                        IconButtonSpec::round(
                                            palette.surface,
                                            palette.text_secondary,
                                            34.0,
                                        ),
                                        move || vm.get().on_close_reader(),
                                    );
                                },
                            );

                            let dir = if rd.rtl { "RTL" } else { "LTR" };
                            let status = if rd.is_partial { "Preview" } else { "Full" };
                            Text(
                                format!(
                                    "{status} · {dir} · {} blocks · {} photos · {} files",
                                    rd.block_count, rd.photo_count, rd.document_count
                                ),
                                Modifier::empty().test_tag("rich-doc-reader-meta"),
                                text_style(11.5, FontWeight::MEDIUM, palette.text_muted),
                            );

                            if rd.loading {
                                Row(
                                    Modifier::empty().fill_max_width(),
                                    RowSpec::new()
                                        .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                                        .vertical_alignment(VerticalAlignment::CenterVertically),
                                    move || {
                                        CircularProgressIndicator(
                                            Modifier::empty().size_points(18.0, 18.0),
                                            palette.accent,
                                            2.0,
                                        );
                                        Text(
                                            "Loading full inline document…",
                                            Modifier::empty(),
                                            text_style(
                                                12.5,
                                                FontWeight::NORMAL,
                                                palette.text_secondary,
                                            ),
                                        );
                                    },
                                );
                            }
                            if let Some(err) = &rd.error {
                                Text(
                                    err.clone(),
                                    Modifier::empty().test_tag("rich-doc-reader-error"),
                                    text_style(12.5, FontWeight::MEDIUM, palette.danger_red),
                                );
                            }

                            Text(
                                if rd.text.is_empty() {
                                    "Empty inline document".to_owned()
                                } else {
                                    rd.text.clone()
                                },
                                Modifier::empty()
                                    .fill_max_width()
                                    .background(palette.surface)
                                    .rounded_corners(12.0)
                                    .padding(12.0)
                                    .test_tag("rich-doc-reader-body"),
                                text_style(13.5, FontWeight::NORMAL, palette.text_primary),
                            );

                            if !rd.inline_buttons.is_empty() {
                                Text(
                                    "Inline Buttons",
                                    Modifier::empty(),
                                    text_style(12.0, FontWeight::SEMI_BOLD, palette.text_secondary),
                                );
                                for (idx, btn) in rd.inline_buttons.iter().enumerate() {
                                    let (bg, fg) = button_colors(btn.style, palette);
                                    let kind = btn.kind.clone();
                                    let uri_btn = std::rc::Rc::clone(&uri_body);
                                    PillButton(
                                        btn.label.clone(),
                                        bg,
                                        fg,
                                        Modifier::empty()
                                            .fill_max_width()
                                            .test_tag(format!("rich-doc-inline-btn-{idx}")),
                                        move || match &kind {
                                            EditableButtonKind::Url(u) => {
                                                let _ = uri_btn.open_uri(u);
                                            }
                                            EditableButtonKind::CopyText(t) => {
                                                clipboard_write_text(t);
                                            }
                                            EditableButtonKind::Callback(_) => {}
                                        },
                                    );
                                }
                            }

                            if rd.editable {
                                let chat = rd.chat;
                                let msg_id = rd.message_id;
                                PillButton(
                                    "Edit Rich Document & Buttons".into(),
                                    palette.accent,
                                    palette.text_on_accent,
                                    Modifier::empty()
                                        .fill_max_width()
                                        .test_tag("rich-doc-reader-edit"),
                                    move || vm.get().on_open_composer(chat, Some(msg_id)),
                                );
                            }
                        },
                    );
                    CrangramVerticalScrollbar(
                        scroll,
                        palette,
                        Modifier::empty().align(Alignment::CENTER_END),
                    );
                },
            );
        },
    );
}

#[composable]
fn RichDocumentComposerDialog(
    composer: RichDocumentComposer,
    palette: CrangramPalette,
    vm: Handle<RichDocumentsViewModel>,
) {
    let md_initial = composer.initial_markdown.clone();
    let undo_history = rememberMutableStateOf(Vec::<String>::new);
    let last_recorded_md = rememberMutableStateOf(|| md_initial.clone());
    let markdown_field = remember(move || TextFieldState::new(md_initial)).with(|s| *s);
    let rtl_state = rememberMutableStateOf(|| composer.initial_rtl);
    let buttons_state = rememberMutableStateOf(|| composer.initial_buttons.clone());
    let btn_label_field = remember(|| TextFieldState::new("")).with(|s| *s);
    let btn_value_field = remember(|| TextFieldState::new("")).with(|s| *s);
    let btn_is_copy = rememberMutableStateOf(|| false);
    let btn_style = rememberMutableStateOf(|| EditableButtonStyle::Primary);
    let local_error = rememberMutableStateOf(|| None::<String>);
    let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);

    crate::glass::GlassDialog(
        DialogSpec::default().with_alignment(Alignment::CENTER),
        move |_| vm.get().on_close_composer(),
        move || {
            let comp = composer.clone();
            Box(
                glass_modal_modifier(
                    Modifier::empty()
                        .test_tag("rich-doc-composer-dialog")
                        .width_in(300.0, 480.0)
                        .height_in(0.0, 640.0),
                    20.0,
                    palette,
                )
                .clip_to_bounds(),
                BoxSpec::new(),
                move || {
                    let comp_col = comp.clone();
                    Column(
                        Modifier::empty()
                            .fill_max_width()
                            .vertical_scroll(scroll, false)
                            .padding(18.0),
                        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
                        move || {
                            let comp = comp_col.clone();
                            let editing = comp.edit_message_id.is_some();
                            Row(
                                Modifier::empty().fill_max_width(),
                                RowSpec::new()
                                    .horizontal_arrangement(LinearArrangement::SpaceBetween)
                                    .vertical_alignment(VerticalAlignment::CenterVertically),
                                move || {
                                    Text(
                                        if editing {
                                            "Edit Rich Document"
                                        } else {
                                            "New Rich Document"
                                        },
                                        Modifier::empty(),
                                        text_style(17.0, FontWeight::BOLD, palette.text_primary),
                                    );
                                    VectorIconButton(
                                        IconKind::Close,
                                        IconButtonSpec::round(
                                            palette.surface,
                                            palette.text_secondary,
                                            34.0,
                                        ),
                                        move || vm.get().on_close_composer(),
                                    );
                                },
                            );

                            if let Some(err) = local_error.get().or_else(|| comp.error.clone()) {
                                Text(
                                    err,
                                    Modifier::empty().test_tag("rich-doc-composer-error"),
                                    text_style(12.5, FontWeight::MEDIUM, palette.danger_red),
                                );
                            }

                            let current_md = markdown_field.text();
                            let prev_recorded = last_recorded_md.get();
                            if current_md != prev_recorded {
                                let mut stack = undo_history.get();
                                if stack.last().map(String::as_str) != Some(prev_recorded.as_str())
                                {
                                    stack.push(prev_recorded);
                                    if stack.len() > 24 {
                                        stack.remove(0);
                                    }
                                    undo_history.set(stack);
                                }
                                last_recorded_md.set(current_md.clone());
                            }
                            let structure_summary = summarize_rich_blocks(&current_md);

                            StyledTextField(
                                markdown_field,
                                InputFieldSpec::single_line(
                                    "Markdown (# Heading, | Table |, - List, ![Media](...))",
                                ),
                                Modifier::empty()
                                    .fill_max_width()
                                    .test_tag("rich-doc-markdown-input"),
                                palette,
                            );

                            Text(
                                structure_summary,
                                Modifier::empty().test_tag("rich-doc-structure-preview"),
                                text_style(11.5, FontWeight::MEDIUM, palette.text_secondary),
                            );

                            Row(
                                Modifier::empty().fill_max_width(),
                                RowSpec::new()
                                    .horizontal_arrangement(LinearArrangement::SpacedBy(6.0)),
                                move || {
                                    let push_snippet = move |snippet: &str| {
                                        let before = markdown_field.text();
                                        let mut stack = undo_history.get();
                                        stack.push(before.clone());
                                        undo_history.set(stack);
                                        let next = if before.is_empty() {
                                            snippet.to_owned()
                                        } else {
                                            format!("{before}\n{snippet}")
                                        };
                                        markdown_field.set_text(&next);
                                        last_recorded_md.set(next);
                                    };
                                    PillButton(
                                        "+ Heading".into(),
                                        palette.surface,
                                        palette.accent_text,
                                        Modifier::empty().test_tag("rich-doc-insert-heading"),
                                        move || push_snippet("# Section Heading"),
                                    );
                                    PillButton(
                                        "+ Table".into(),
                                        palette.surface,
                                        palette.accent_text,
                                        Modifier::empty().test_tag("rich-doc-insert-table"),
                                        move || {
                                            push_snippet(
                                                "| Column A | Column B |\n| --- | --- |\n| Value 1 | Value 2 |",
                                            );
                                        },
                                    );
                                    PillButton(
                                        "+ List".into(),
                                        palette.surface,
                                        palette.accent_text,
                                        Modifier::empty().test_tag("rich-doc-insert-list"),
                                        move || push_snippet("- First item\n- Second item"),
                                    );
                                    PillButton(
                                        "+ Media".into(),
                                        palette.surface,
                                        palette.accent_text,
                                        Modifier::empty().test_tag("rich-doc-insert-media"),
                                        move || {
                                            push_snippet("![Attachment](tg://media?kind=photo)");
                                        },
                                    );
                                },
                            );

                            Row(
                                Modifier::empty().fill_max_width(),
                                RowSpec::new()
                                    .horizontal_arrangement(LinearArrangement::SpacedBy(8.0)),
                                move || {
                                    let is_rtl = rtl_state.get();
                                    PillButton(
                                        if is_rtl {
                                            "Direction: RTL"
                                        } else {
                                            "Direction: LTR"
                                        }
                                        .into(),
                                        palette.surface,
                                        palette.accent_text,
                                        Modifier::empty().test_tag("rich-doc-rtl-toggle"),
                                        move || rtl_state.set(!is_rtl),
                                    );
                                    PillButton(
                                        "+ Insert Date".into(),
                                        palette.surface,
                                        palette.accent_text,
                                        Modifier::empty().test_tag("rich-doc-insert-date"),
                                        move || {
                                            let before = markdown_field.text();
                                            let mut stack = undo_history.get();
                                            stack.push(before.clone());
                                            undo_history.set(stack);
                                            let now = (cranpose_services::unix_time_secs() as i64)
                                                .max(1_760_000_000);
                                            let token = format!(
                                                "[Event](tg://date?unix={now}&flags=long_date,short_time)"
                                            );
                                            let next = if before.is_empty() {
                                                token
                                            } else {
                                                format!("{before} {token}")
                                            };
                                            markdown_field.set_text(&next);
                                            last_recorded_md.set(next);
                                        },
                                    );
                                    let can_undo = !undo_history.get().is_empty();
                                    PillButtonEnabled(
                                        "Undo".into(),
                                        palette.surface,
                                        palette.text_primary,
                                        can_undo,
                                        Modifier::empty().test_tag("rich-doc-undo"),
                                        move || {
                                            let mut stack = undo_history.get();
                                            if let Some(previous) = stack.pop() {
                                                undo_history.set(stack);
                                                last_recorded_md.set(previous.clone());
                                                markdown_field.set_text(&previous);
                                            }
                                        },
                                    );
                                },
                            );

                            Text(
                                "Editable Inline Buttons",
                                Modifier::empty(),
                                text_style(13.0, FontWeight::SEMI_BOLD, palette.text_primary),
                            );

                            let current_buttons = buttons_state.get();
                            for (idx, btn) in current_buttons.iter().enumerate() {
                                let detail = match &btn.kind {
                                    EditableButtonKind::Url(u) => format!("URL: {u}"),
                                    EditableButtonKind::CopyText(t) => format!("Copy: {t}"),
                                    EditableButtonKind::Callback(c) => format!("Callback: {c}"),
                                };
                                let label = btn.label.clone();
                                Row(
                                    Modifier::empty()
                                        .fill_max_width()
                                        .background(palette.surface)
                                        .rounded_corners(10.0)
                                        .padding_symmetric(10.0, 8.0),
                                    RowSpec::new()
                                        .horizontal_arrangement(LinearArrangement::SpaceBetween)
                                        .vertical_alignment(VerticalAlignment::CenterVertically),
                                    move || {
                                        let l = label.clone();
                                        let d = detail.clone();
                                        Column(
                                            Modifier::empty().weight(1.0),
                                            ColumnSpec::new(),
                                            move || {
                                                Text(
                                                    l.clone(),
                                                    Modifier::empty(),
                                                    text_style(
                                                        12.5,
                                                        FontWeight::SEMI_BOLD,
                                                        palette.text_primary,
                                                    ),
                                                );
                                                Text(
                                                    d.clone(),
                                                    Modifier::empty(),
                                                    text_style(
                                                        11.0,
                                                        FontWeight::NORMAL,
                                                        palette.text_muted,
                                                    ),
                                                );
                                            },
                                        );
                                        PillButton(
                                            "Remove".into(),
                                            palette.danger_soft,
                                            palette.danger_red,
                                            Modifier::empty()
                                                .test_tag(format!("rich-doc-btn-remove-{idx}")),
                                            move || {
                                                let mut list = buttons_state.get();
                                                if idx < list.len() {
                                                    list.remove(idx);
                                                    buttons_state.set(list);
                                                }
                                            },
                                        );
                                    },
                                );
                            }

                            StyledTextField(
                                btn_label_field,
                                InputFieldSpec::single_line("Button label"),
                                Modifier::empty()
                                    .fill_max_width()
                                    .test_tag("rich-doc-btn-label"),
                                palette,
                            );
                            StyledTextField(
                                btn_value_field,
                                InputFieldSpec::single_line(if btn_is_copy.get() {
                                    "Text to copy"
                                } else {
                                    "https://example.org"
                                }),
                                Modifier::empty()
                                    .fill_max_width()
                                    .test_tag("rich-doc-btn-value"),
                                palette,
                            );
                            Row(
                                Modifier::empty().fill_max_width(),
                                RowSpec::new()
                                    .horizontal_arrangement(LinearArrangement::SpacedBy(6.0)),
                                move || {
                                    let is_copy = btn_is_copy.get();
                                    PillButton(
                                        if is_copy { "Kind: Copy" } else { "Kind: URL" }.into(),
                                        palette.surface,
                                        palette.accent_text,
                                        Modifier::empty().test_tag("rich-doc-btn-kind-toggle"),
                                        move || btn_is_copy.set(!is_copy),
                                    );
                                    let st = btn_style.get();
                                    PillButton(
                                        format!("Style: {}", style_label(st)),
                                        palette.surface,
                                        palette.accent_text,
                                        Modifier::empty().test_tag("rich-doc-btn-style-toggle"),
                                        move || btn_style.set(next_style(st)),
                                    );
                                    PillButton(
                                        "Add Button".into(),
                                        palette.surface_elevated,
                                        palette.accent_text,
                                        Modifier::empty().test_tag("rich-doc-btn-add"),
                                        move || {
                                            let label = btn_label_field.text().trim().to_owned();
                                            let val = btn_value_field.text().trim().to_owned();
                                            if label.is_empty() || val.is_empty() {
                                                local_error.set(Some(
                                                    "Enter a button label and target first."
                                                        .to_owned(),
                                                ));
                                                return;
                                            }
                                            let kind = if btn_is_copy.get() {
                                                EditableButtonKind::CopyText(val)
                                            } else {
                                                EditableButtonKind::Url(val)
                                            };
                                            let mut list = buttons_state.get();
                                            list.push(EditableMessageButton {
                                                label,
                                                kind,
                                                style: btn_style.get(),
                                            });
                                            buttons_state.set(list);
                                            local_error.set(None);
                                        },
                                    );
                                },
                            );

                            let chat = comp.chat;
                            let edit_id = comp.edit_message_id;
                            PillButtonEnabled(
                                if comp.saving {
                                    "Saving…".into()
                                } else if edit_id.is_some() {
                                    "Save Rich Document".into()
                                } else {
                                    "Send Rich Document".into()
                                },
                                palette.accent,
                                palette.text_on_accent,
                                !comp.saving,
                                Modifier::empty()
                                    .fill_max_width()
                                    .test_tag("rich-doc-composer-submit"),
                                move || {
                                    let md = markdown_field.text().trim().to_owned();
                                    if md.is_empty() {
                                        local_error.set(Some(
                                            "Enter Markdown text before submitting.".to_owned(),
                                        ));
                                        return;
                                    }
                                    local_error.set(None);
                                    let draft = RichDocumentDraft {
                                        chat,
                                        markdown: md,
                                        rtl: rtl_state.get(),
                                        buttons: buttons_state.get(),
                                    };
                                    if let Some(msg_id) = edit_id {
                                        vm.get().on_edit_rich_document(chat, msg_id, draft);
                                    } else {
                                        vm.get().on_send_rich_document(draft);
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
        },
    );
}

fn summarize_rich_blocks(markdown: &str) -> String {
    let mut headings = 0usize;
    let mut table_rows = 0usize;
    let mut list_items = 0usize;
    let mut media_embeds = 0usize;
    for raw in markdown.lines() {
        let line = raw.trim();
        if line.starts_with('#') {
            headings += 1;
        } else if line.starts_with('|') && line.ends_with('|') {
            table_rows += 1;
        } else if line.starts_with("- ") || line.starts_with("* ") || line.starts_with("1. ") {
            list_items += 1;
        }
        if line.contains("![") {
            media_embeds += 1;
        }
    }
    let tables = usize::from(table_rows >= 2);
    format!(
        "Blocks: {headings} heading(s) · {tables} table(s) · {list_items} list item(s) · {media_embeds} media embed(s)"
    )
}

fn button_colors(
    style: EditableButtonStyle,
    palette: CrangramPalette,
) -> (cranpose::prelude::Color, cranpose::prelude::Color) {
    match style {
        EditableButtonStyle::Default => (palette.surface, palette.text_primary),
        EditableButtonStyle::Primary => (palette.accent, palette.text_on_accent),
        EditableButtonStyle::Success => (palette.secret_green, palette.text_on_accent),
        EditableButtonStyle::Danger => (palette.danger_red, palette.text_on_accent),
    }
}

fn style_label(style: EditableButtonStyle) -> &'static str {
    match style {
        EditableButtonStyle::Default => "Default",
        EditableButtonStyle::Primary => "Primary",
        EditableButtonStyle::Success => "Success",
        EditableButtonStyle::Danger => "Danger",
    }
}

fn next_style(style: EditableButtonStyle) -> EditableButtonStyle {
    match style {
        EditableButtonStyle::Default => EditableButtonStyle::Primary,
        EditableButtonStyle::Primary => EditableButtonStyle::Success,
        EditableButtonStyle::Success => EditableButtonStyle::Danger,
        EditableButtonStyle::Danger => EditableButtonStyle::Default,
    }
}
