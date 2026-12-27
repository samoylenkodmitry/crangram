// A channel stays open behind its linked group or a single post's comments.

use std::sync::Arc;

use crangram_client::{Discussion, DiscussionAction, DiscussionMessage, DiscussionStatus};
use cranpose::{
    LaunchedEffect, TextFieldBuffer,
    prelude::{
        Alignment, Box, BoxSpec, Column, ColumnSpec, ImeAction, LazyColumn, LazyColumnSpec,
        LazyItems, LazyListScope, LinearArrangement, Modifier, PaddingValues, Row, RowSpec, Text,
        TextFieldState, TextWithOptions, VerticalAlignment, composable, key, remember,
        rememberLazyListState, rememberMutableStateOf,
    },
    text::FontWeight,
    widgets::{Dialog, DialogSpec},
};
use cranpose_coroflow::{Handle, StateFlowCollect, ViewModelStoreOwner, viewModel};

use crate::{
    data::AppServices,
    icons::{IconButtonSpec, IconKind, VectorIconButton},
    presentation::DiscussionViewModel,
    theme::{CrangramPalette, text_style},
    widgets::{
        Callback, CrangramVerticalScrollbar, InputFieldSpec, PillButton, PillButtonEnabled,
        StyledTextField, single_line_options,
    },
};

#[composable]
pub(crate) fn DiscussionSlot(services: Handle<AppServices>, palette: CrangramPalette) {
    let Some(view) = services
        .get()
        .telegram
        .discussion()
        .collectAsStateWithLifecycle()
        .get()
    else {
        return;
    };
    let target = view.target;
    key(target, move || {
        ViewModelStoreOwner(move || {
            let vm = viewModel(target, move |scope| {
                DiscussionViewModel::new(scope, target, services.get().telegram.clone())
            });
            Dialog(
                DialogSpec::default().with_alignment(Alignment::CENTER),
                move |_| vm.get().on_action(DiscussionAction::Close),
                move || {
                    DiscussionContents(Arc::clone(&view), palette, vm);
                },
            );
        });
    });
}

#[composable]
fn DiscussionContents(
    view: Arc<Discussion>,
    palette: CrangramPalette,
    vm: Handle<DiscussionViewModel>,
) {
    let is_thread = view.target.post_id.is_some();
    let label = if is_thread { "Comments" } else { "Discussion" };
    let busy = matches!(
        view.status,
        DiscussionStatus::Loading | DiscussionStatus::Sending
    );
    Column(
        Modifier::empty()
            .width_in(0.0, 580.0)
            .height_in(0.0, 720.0)
            .fill_max_size()
            .background(palette.sidebar_bg)
            .rounded_corners(18.0)
            .padding(14.0),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
        move || {
            let header = Arc::clone(&view);
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    let title = Arc::clone(&header);
                    Column(
                        Modifier::empty().weight(1.0),
                        ColumnSpec::new(),
                        move || {
                            Text(
                                label,
                                Modifier::empty(),
                                text_style(18.0, FontWeight::BOLD, palette.text_primary),
                            );
                            if !title.title.is_empty() {
                                TextWithOptions(
                                    title.title.clone(),
                                    Modifier::empty(),
                                    text_style(12.0, FontWeight::MEDIUM, palette.text_secondary),
                                    single_line_options(),
                                );
                            }
                        },
                    );
                    PillButtonEnabled(
                        "Refresh".into(),
                        palette.accent_soft,
                        palette.accent_text,
                        !busy,
                        Modifier::empty(),
                        move || vm.get().on_action(DiscussionAction::Refresh),
                    );
                    VectorIconButton(
                        IconKind::Close,
                        IconButtonSpec::compact(palette.surface, palette.text_secondary, 36.0),
                        move || vm.get().on_action(DiscussionAction::Close),
                    );
                },
            );
            if let Some(text) = &view.post {
                TextWithOptions(
                    text.clone(),
                    Modifier::empty()
                        .fill_max_width()
                        .background(palette.accent_soft)
                        .rounded_corners(8.0)
                        .padding(10.0),
                    text_style(13.0, FontWeight::MEDIUM, palette.accent_text),
                    single_line_options(),
                );
            }
            match &view.status {
                DiscussionStatus::Loading => StatusLine("Loading…".into(), palette),
                DiscussionStatus::Sending => StatusLine("Sending…".into(), palette),
                DiscussionStatus::Failed(error) => {
                    Text(
                        error.clone(),
                        Modifier::empty(),
                        text_style(13.0, FontWeight::MEDIUM, palette.danger_red),
                    );
                }
                DiscussionStatus::Ready if view.messages.is_empty() => {
                    StatusLine(
                        if is_thread {
                            "No comments yet"
                        } else {
                            "No messages yet"
                        }
                        .into(),
                        palette,
                    );
                }
                DiscussionStatus::Ready => {}
            }
            let rows = Arc::clone(&view);
            let count = rows.messages.len();
            let list_state = rememberLazyListState();
            Box(
                Modifier::empty()
                    .fill_max_width()
                    .weight(1.0)
                    .clip_to_bounds(),
                BoxSpec::new(),
                move || {
                    let rows_list = Arc::clone(&rows);
                    LazyColumn(
                        Modifier::empty().fill_max_size(),
                        list_state,
                        LazyColumnSpec::new()
                            .reverse_layout(true)
                            .content_padding(PaddingValues::symmetric(0.0, 4.0)),
                        move |scope| {
                            let keys = Arc::clone(&rows_list);
                            let items = Arc::clone(&rows_list);
                            scope.items(
                                LazyItems::new(count)
                                    .key(move |idx| keys.messages[count - 1 - idx].id as u64)
                                    .content_type(|_| 0),
                                move |idx| {
                                    DiscussionRow(items.messages[count - 1 - idx].clone(), palette);
                                },
                            );
                            if rows_list.has_more && !busy {
                                scope.item(move || {
                                    PillButton(
                                        "Load older".into(),
                                        palette.surface,
                                        palette.accent_text,
                                        Modifier::empty().fill_max_width(),
                                        move || vm.get().on_action(DiscussionAction::Older),
                                    );
                                });
                            }
                        },
                    );
                    CrangramVerticalScrollbar(
                        list_state,
                        palette,
                        Modifier::empty().align(Alignment::CENTER_END),
                    );
                },
            );
            if view.can_send {
                DiscussionComposer(is_thread, busy, view.sent, palette, vm);
            } else if view.status == DiscussionStatus::Ready {
                StatusLine(
                    "You can read this discussion. Posting is unavailable.".into(),
                    palette,
                );
            }
        },
    );
}

#[composable]
fn StatusLine(label: String, palette: CrangramPalette) {
    Text(
        label,
        Modifier::empty(),
        text_style(13.0, FontWeight::MEDIUM, palette.text_secondary),
    );
}

#[composable]
fn DiscussionRow(row: DiscussionMessage, palette: CrangramPalette) {
    let background = if row.outgoing {
        palette.bubble_out
    } else {
        palette.surface
    };
    Column(
        Modifier::empty()
            .fill_max_width()
            .padding_symmetric(0.0, 3.0)
            .background(background)
            .rounded_corners(12.0)
            .padding(10.0),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(4.0)),
        move || {
            let author = row.author.clone();
            let time = row.time.clone();
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new().vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    TextWithOptions(
                        author.clone(),
                        Modifier::empty().weight(1.0),
                        text_style(13.0, FontWeight::SEMI_BOLD, palette.accent_text),
                        single_line_options(),
                    );
                    Text(
                        time.clone(),
                        Modifier::empty(),
                        text_style(11.0, FontWeight::MEDIUM, palette.text_muted),
                    );
                },
            );
            Text(
                row.text.clone(),
                Modifier::empty(),
                text_style(15.0, FontWeight::NORMAL, palette.text_primary),
            );
        },
    );
}

#[composable]
fn DiscussionComposer(
    is_thread: bool,
    busy: bool,
    sent: u64,
    palette: CrangramPalette,
    vm: Handle<DiscussionViewModel>,
) {
    let field = remember(|| TextFieldState::new("")).with(|value| *value);
    let label = if is_thread {
        "Add a comment…"
    } else {
        "Message…"
    };
    let submitted = rememberMutableStateOf(|| None::<(u64, u64)>);
    // An acknowledgement may arrive after the author starts changing the text.
    LaunchedEffect(sent, async move |_| {
        if let Some((previous, revision)) = submitted.get_non_reactive()
            && previous < sent
        {
            if field.text_revision() == revision {
                field.edit(TextFieldBuffer::clear);
            }
            submitted.set(None);
        }
    });
    let submit = Callback::new(move || {
        if !busy && field.with_text(|s| !s.trim().is_empty()) {
            submitted.set(Some((sent, field.text_revision())));
            vm.get().on_send(field.text());
        }
    });
    Row(
        Modifier::empty().fill_max_width(),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            StyledTextField(
                field,
                InputFieldSpec::multiline(label, 4)
                    .with_ime_action(ImeAction::Send)
                    .with_submit(submit.clone()),
                Modifier::empty().weight(1.0).test_tag("discussion-input"),
                palette,
            );
            let send = submit.clone();
            PillButtonEnabled(
                "Send".into(),
                palette.accent,
                palette.text_on_accent,
                !busy && field.with_text(|s| !s.trim().is_empty()),
                Modifier::empty(),
                move || send.call(),
            );
        },
    );
}
