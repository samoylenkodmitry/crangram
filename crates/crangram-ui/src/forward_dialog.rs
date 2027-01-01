// Multi-destination forward picker with optional comment, author/caption options, and album badge.

use std::sync::Arc;

use crangram_client::{ForwardOptions, model::ChatId};
use cranpose::{
    prelude::{
        Alignment, Box, BoxSpec, Column, ColumnSpec, LazyColumn, LazyColumnSpec, LazyItems,
        LazyListScope, LinearArrangement, Modifier, Point, Row, RowSpec, Text, TextFieldState,
        TextWithOptions, VerticalAlignment, composable, remember, rememberLazyListState,
        rememberMutableStateOf,
    },
    text::FontWeight,
    widgets::{DialogSpec, FlowRow, FlowSpec},
};
use cranpose_coroflow::{
    CollectFlow, Handle, StateFlowCollect, ViewModelStoreOwner, snapshotFlow, viewModel,
};

use crate::{
    data::AppServices,
    icons::{IconKind, VectorIcon},
    presentation::{ChatViewModel, ForwardViewModel},
    quiet_tap::QuietTap as _,
    theme::{CrangramPalette, text_style},
    widgets::{
        Callback, CrangramVerticalScrollbar, InputFieldSpec, PillButton, StyledTextField,
        glass_modal_modifier, single_line_options,
    },
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum OptionToggle {
    Off,
    On,
}

impl OptionToggle {
    const fn from_flag(flag: bool) -> Self {
        if flag { Self::On } else { Self::Off }
    }
}

#[composable]
pub(crate) fn ForwardDialog(
    source: ChatId,
    message_ids: Vec<i32>,
    services: Handle<AppServices>,
    palette: CrangramPalette,
    close: impl Fn() + Copy + 'static,
) {
    ViewModelStoreOwner(move || {
        let ids_for_vm = message_ids.clone();
        let vm = viewModel((source, message_ids.clone()), move |scope| {
            ForwardViewModel::new(
                scope,
                source,
                ids_for_vm.clone(),
                services.get().telegram.clone(),
            )
        });
        crate::glass::GlassDialog(
            DialogSpec::default().with_alignment(Alignment::CENTER),
            move |_| close(),
            move || ForwardContents(vm, palette, close),
        );
    });
}

#[composable]
pub(crate) fn QuotePickerSlot(
    chat: Handle<ChatViewModel>,
    services: Handle<AppServices>,
    palette: CrangramPalette,
) {
    let Some(selection) = chat
        .get()
        .quote_picker()
        .collectAsStateWithLifecycle()
        .get()
    else {
        return;
    };
    let close = move || chat.get().on_quote_picker(None);
    ViewModelStoreOwner(move || {
        let original = selection.clone();
        let vm = viewModel((original.source, original.message_id), move |scope| {
            ForwardViewModel::for_quote(scope, original.clone(), services.get().telegram.clone())
        });
        crate::glass::GlassDialog(
            DialogSpec::default().with_alignment(Alignment::CENTER),
            move |_| close(),
            move || ForwardContents(vm, palette, close),
        );
    });
}

#[composable]
fn QuoteEditor(
    vm: Handle<ForwardViewModel>,
    recipient: Option<crate::presentation::Recipient>,
    editor: TextFieldState,
    palette: CrangramPalette,
    change: impl Fn() + Copy + 'static,
    close: impl Fn() + Copy + 'static,
) {
    let error = rememberMutableStateOf(|| None::<String>);
    let destination = recipient.as_ref().map(|r| r.id);
    TextWithOptions(
        recipient.map_or_else(
            || "Chat unavailable".into(),
            |r| format!("Reply to {}", r.name),
        ),
        Modifier::empty()
            .fill_max_width()
            .test_tag("quote-destination"),
        text_style(18.0, FontWeight::BOLD, palette.text_primary),
        single_line_options(),
    );
    if let Some(text) = vm.get().quote_text() {
        TextWithOptions(
            text.to_owned(),
            crate::glass::panel(
                Modifier::empty().fill_max_width(),
                12.0,
                palette.accent_soft,
            )
            .padding(10.0)
            .test_tag("quote-excerpt"),
            text_style(14.0, FontWeight::MEDIUM, palette.accent_text),
            single_line_options(),
        );
    }
    let submit = move || {
        if let Some(id) = destination {
            match vm.get().on_quote(id, Some(&editor.text())) {
                Ok(()) => close(),
                Err(reason) => error.set(Some(reason)),
            }
        }
    };
    StyledTextField(
        editor,
        InputFieldSpec::single_line("Your reply")
            .with_ime_action(cranpose::prelude::ImeAction::Send)
            .with_submit(Callback::new(submit)),
        Modifier::empty()
            .fill_max_width()
            .test_tag("quote-response"),
        palette,
    );
    if let Some(reason) = error.get() {
        Text(
            reason,
            Modifier::empty(),
            text_style(13.0, FontWeight::MEDIUM, palette.text_primary),
        );
    }
    if editor.text().is_empty() && vm.get().can_compose_quote() {
        crate::widgets::PillButtonEnabled(
            "Open composer".into(),
            palette.accent,
            palette.text_on_accent,
            destination.is_some(),
            Modifier::empty().fill_max_width().test_tag("compose-quote"),
            move || {
                if let Some(id) = destination
                    && editor.text().is_empty()
                {
                    match vm.get().on_quote(id, None) {
                        Ok(()) => close(),
                        Err(reason) => error.set(Some(reason)),
                    }
                }
            },
        );
    } else {
        crate::widgets::PillButtonEnabled(
            "Send reply".into(),
            palette.accent,
            palette.text_on_accent,
            destination.is_some() && !editor.text().trim().is_empty(),
            Modifier::empty().fill_max_width().test_tag("send-quote"),
            submit,
        );
    }
    Row(
        Modifier::empty().fill_max_width(),
        RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            PillButton(
                "Change chat".into(),
                palette.surface,
                palette.text_primary,
                Modifier::empty().weight(1.0).test_tag("quote-change-chat"),
                change,
            );
            PillButton(
                "Cancel".into(),
                palette.surface,
                palette.text_primary,
                Modifier::empty().weight(1.0).test_tag("quote-cancel"),
                close,
            );
        },
    );
}

#[composable]
fn ForwardContents(
    vm: Handle<ForwardViewModel>,
    palette: CrangramPalette,
    close: impl Fn() + Copy + 'static,
) {
    let quoting = vm.get().quote_text().is_some();
    let search_field = remember(|| TextFieldState::new("")).with(|s| *s);
    let comment_field = remember(|| TextFieldState::new("")).with(|s| *s);
    let selected = rememberMutableStateOf(Vec::<ChatId>::new);
    let moved_notice = rememberMutableStateOf(|| false);
    let hide_author = rememberMutableStateOf(|| false);
    let hide_captions = rememberMutableStateOf(|| false);
    CollectFlow(
        (),
        snapshotFlow(move || search_field.text()),
        move |query| {
            vm.get().on_search(query);
        },
    );
    let rows = vm.get().recipients().collectAsStateWithLifecycle().get();
    let all_rows = vm
        .get()
        .all_recipients()
        .collectAsStateWithLifecycle()
        .get();
    let allow_hide_author = vm.get().allow_hide_author();
    let allow_hide_captions = vm.get().allow_hide_captions();
    let album_expanded = vm.get().album_expanded();

    Column(
        glass_modal_modifier(
            Modifier::empty()
                .width_in(0.0, 420.0)
                .height_in(0.0, 620.0)
                .fill_max_size(),
            26.0,
            palette,
        )
        .keep_taps()
        .padding(14.0)
        .test_tag(if quoting {
            "quote-dialog"
        } else {
            "forward-dialog"
        }),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            let count = vm.get().message_count();
            let chosen_ids = selected.get();
            if quoting && let [id] = chosen_ids.as_slice() {
                let recipient = all_rows.iter().find(|row| row.id == *id);
                QuoteEditor(
                    vm,
                    recipient.cloned(),
                    comment_field,
                    palette,
                    move || selected.set(Vec::new()),
                    close,
                );
                return;
            }
            let title = if quoting {
                "Reply in another chat".to_string()
            } else if count > 1 {
                format!("Forward {count} messages")
            } else {
                "Forward message".to_string()
            };
            Text(
                title,
                Modifier::empty(),
                text_style(18.0, FontWeight::BOLD, palette.text_primary),
            );
            if album_expanded {
                Text(
                    format!("Album preserved ({count} items)"),
                    Modifier::empty().test_tag("forward-album-badge"),
                    text_style(12.0, FontWeight::SEMI_BOLD, palette.accent_text),
                );
            }
            StyledTextField(
                search_field,
                InputFieldSpec::single_line("Search this folder"),
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("forward-search"),
                palette,
            );
            if moved_notice.get() && chosen_ids.is_empty() {
                Text(
                    "Recipient cleared — your comment and forward options were kept.",
                    Modifier::empty().test_tag("forward-moved-banner"),
                    text_style(12.0, FontWeight::MEDIUM, palette.accent_text),
                );
            }
            if !chosen_ids.is_empty() {
                let pool = Arc::clone(&all_rows);
                let chips = chosen_ids.clone();
                FlowRow(
                    Modifier::empty().fill_max_width(),
                    FlowSpec::new()
                        .main_axis_spacing(6.0)
                        .cross_axis_spacing(6.0),
                    move || {
                        for (idx, chat_id) in chips.iter().copied().enumerate() {
                            let label = pool
                                .iter()
                                .find(|r| r.id == chat_id)
                                .map_or_else(|| "Chat".to_owned(), |r| r.name.clone());
                            Row(
                                crate::glass::panel(Modifier::empty(), 14.0, palette.accent_soft)
                                    .clickable(move |_: Point| {
                                        let mut next = selected.get_non_reactive();
                                        next.retain(|id| *id != chat_id);
                                        selected.set(next);
                                    })
                                    .padding_symmetric(9.0, 5.0)
                                    .test_tag(format!("forward-chip-{idx}")),
                                RowSpec::new()
                                    .horizontal_arrangement(LinearArrangement::SpacedBy(5.0))
                                    .vertical_alignment(VerticalAlignment::CenterVertically),
                                move || {
                                    TextWithOptions(
                                        label.clone(),
                                        Modifier::empty(),
                                        text_style(
                                            12.0,
                                            FontWeight::SEMI_BOLD,
                                            palette.accent_text,
                                        ),
                                        single_line_options(),
                                    );
                                    VectorIcon(IconKind::Close, palette.accent_text, 12.0);
                                },
                            );
                        }
                    },
                );
            }
            if rows.is_empty() {
                Text(
                    "No matching chats in this folder",
                    Modifier::empty(),
                    text_style(14.0, FontWeight::NORMAL, palette.text_secondary),
                );
            }
            let recipients = Arc::clone(&rows);
            let list_state = rememberLazyListState();
            let chosen_for_list = chosen_ids.clone();
            Box(
                Modifier::empty()
                    .fill_max_width()
                    .weight(1.0)
                    .clip_to_bounds(),
                BoxSpec::new(),
                move || {
                    let recipients_list = Arc::clone(&recipients);
                    let chosen_in_lazy = chosen_for_list.clone();
                    LazyColumn(
                        Modifier::empty().fill_max_size(),
                        list_state,
                        LazyColumnSpec::new(),
                        move |scope| {
                            let keys = Arc::clone(&recipients_list);
                            let items = Arc::clone(&recipients_list);
                            let chosen_ref = chosen_in_lazy.clone();
                            scope.items(
                                LazyItems::new(items.len())
                                    .key(move |idx| keys[idx].id.stable_key() as u64)
                                    .content_type(|_| 0),
                                move |idx| {
                                    let recipient = &items[idx];
                                    let id = recipient.id;
                                    let name = recipient.name.clone();
                                    let is_selected = chosen_ref.contains(&id);
                                    Row(
                                        Modifier::empty()
                                            .fill_max_width()
                                            .background(if is_selected {
                                                palette.accent_soft
                                            } else {
                                                palette.surface
                                            })
                                            .rounded_corners(12.0)
                                            .clickable(move |_: Point| {
                                                let mut next = selected.get_non_reactive();
                                                if let Some(pos) =
                                                    next.iter().position(|existing| *existing == id)
                                                {
                                                    next.remove(pos);
                                                } else {
                                                    next.push(id);
                                                }
                                                selected.set(next);
                                                moved_notice.set(false);
                                            })
                                            .padding_symmetric(12.0, 10.0),
                                        RowSpec::new()
                                            .horizontal_arrangement(LinearArrangement::SpacedBy(
                                                8.0,
                                            ))
                                            .vertical_alignment(
                                                VerticalAlignment::CenterVertically,
                                            ),
                                        move || {
                                            TextWithOptions(
                                                name.clone(),
                                                Modifier::empty().weight(1.0),
                                                text_style(
                                                    15.0,
                                                    FontWeight::MEDIUM,
                                                    palette.text_primary,
                                                ),
                                                single_line_options(),
                                            );
                                            if is_selected {
                                                VectorIcon(
                                                    IconKind::Check,
                                                    palette.accent_text,
                                                    15.0,
                                                );
                                            }
                                        },
                                    );
                                },
                            );
                        },
                    );
                    CrangramVerticalScrollbar(
                        list_state,
                        palette,
                        Modifier::empty().align(Alignment::CENTER_END),
                    );
                },
            );

            if allow_hide_author {
                let drop_author = hide_author.get();
                let drop_captions = hide_captions.get();
                FlowRow(
                    Modifier::empty().fill_max_width(),
                    FlowSpec::new()
                        .main_axis_spacing(6.0)
                        .cross_axis_spacing(6.0),
                    move || {
                        ForwardOptionChip(
                            "Hide sender names",
                            OptionToggle::from_flag(drop_author),
                            "forward-hide-author",
                            palette,
                            Callback::new(move || {
                                let next = !hide_author.get_non_reactive();
                                hide_author.set(next);
                                if !next {
                                    hide_captions.set(false);
                                }
                            }),
                        );
                        if allow_hide_captions {
                            ForwardOptionChip(
                                "Hide captions",
                                OptionToggle::from_flag(drop_captions),
                                "forward-hide-captions",
                                palette,
                                Callback::new(move || {
                                    let next = !hide_captions.get_non_reactive();
                                    hide_captions.set(next);
                                    if next {
                                        hide_author.set(true);
                                    }
                                }),
                            );
                        }
                    },
                );
            }

            if moved_notice.get() && chosen_ids.is_empty() {
                Text(
                    "Recipient cleared — your comment and forward options were kept.",
                    Modifier::empty().test_tag("forward-moved-banner"),
                    text_style(12.0, FontWeight::MEDIUM, palette.accent_text),
                );
            }
            if !chosen_ids.is_empty() {
                StyledTextField(
                    comment_field,
                    InputFieldSpec::single_line("Add a comment (optional)"),
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag("forward-comment-input"),
                    palette,
                );
                let summary = if chosen_ids.len() == 1 {
                    let target_name = all_rows
                        .iter()
                        .find(|r| r.id == chosen_ids[0])
                        .map_or_else(|| "selected chat".to_owned(), |r| r.name.clone());
                    format!("Forward to {target_name}?")
                } else {
                    format!("Forward to {} chats?", chosen_ids.len())
                };
                Row(
                    Modifier::empty().fill_max_width(),
                    RowSpec::new()
                        .horizontal_arrangement(LinearArrangement::SpaceBetween)
                        .vertical_alignment(VerticalAlignment::CenterVertically),
                    move || {
                        Text(
                            summary.clone(),
                            Modifier::empty().weight(1.0),
                            text_style(14.0, FontWeight::MEDIUM, palette.text_primary),
                        );
                        PillButton(
                            "Change recipient".to_owned(),
                            palette.surface,
                            palette.accent_text,
                            Modifier::empty().test_tag("forward-change-recipient"),
                            move || {
                                selected.set(Vec::new());
                                search_field.set_text("");
                                moved_notice.set(true);
                            },
                        );
                    },
                );
                let send_label = if chosen_ids.len() == 1 {
                    "Send".to_owned()
                } else {
                    format!("Send to {} chats", chosen_ids.len())
                };
                let confirm_ids = chosen_ids;
                PillButton(
                    send_label,
                    palette.accent,
                    palette.text_on_accent,
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag("confirm-forward"),
                    move || {
                        let opts = ForwardOptions {
                            drop_author: hide_author.get_non_reactive(),
                            drop_media_captions: hide_captions.get_non_reactive(),
                            preserve_albums: true,
                        };
                        vm.get()
                            .on_confirm_batch(confirm_ids.clone(), comment_field.text(), opts);
                        close();
                    },
                );
            }
            PillButton(
                "Cancel".into(),
                palette.surface,
                palette.text_primary,
                Modifier::empty().fill_max_width(),
                close,
            );
        },
    );
}

#[composable]
fn ForwardOptionChip(
    label: &'static str,
    state: OptionToggle,
    tag: &'static str,
    palette: CrangramPalette,
    on_toggle: Callback,
) {
    let active = state == OptionToggle::On;
    let bg = if active {
        palette.accent_soft
    } else {
        palette.surface
    };
    let fg = if active {
        palette.accent_text
    } else {
        palette.text_primary
    };
    Row(
        crate::glass::panel(Modifier::empty(), 14.0, bg)
            .clickable(move |_: Point| on_toggle.call())
            .padding_symmetric(10.0, 6.0)
            .test_tag(tag),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(5.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            if active {
                VectorIcon(IconKind::Check, fg, 12.0);
            }
            TextWithOptions(
                label.to_owned(),
                Modifier::empty(),
                text_style(12.0, FontWeight::SEMI_BOLD, fg),
                single_line_options(),
            );
        },
    );
}
