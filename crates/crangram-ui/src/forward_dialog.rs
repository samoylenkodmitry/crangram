// A second tap confirms the destination before the client receives a forward command.

use std::sync::Arc;

use crangram_client::model::ChatId;
use cranpose::{
    prelude::{
        Alignment, Box, BoxSpec, Column, ColumnSpec, LazyColumn, LazyColumnSpec, LazyItems,
        LazyListScope, LinearArrangement, Modifier, Text, TextFieldState, TextWithOptions,
        composable, remember, rememberLazyListState, rememberMutableStateOf,
    },
    text::FontWeight,
    widgets::DialogSpec,
};
use cranpose_coroflow::{
    CollectFlow, Handle, StateFlowCollect, ViewModelStoreOwner, snapshotFlow, viewModel,
};

use crate::{
    data::AppServices,
    presentation::ForwardViewModel,
    theme::{CrangramPalette, text_style},
    widgets::{
        CrangramVerticalScrollbar, InputFieldSpec, PillButton, StyledTextField,
        glass_modal_modifier, single_line_options,
    },
};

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
fn ForwardContents(
    vm: Handle<ForwardViewModel>,
    palette: CrangramPalette,
    close: impl Fn() + Copy + 'static,
) {
    let field = remember(|| TextFieldState::new("")).with(|s| *s);
    let selected = rememberMutableStateOf(|| None::<ChatId>);
    CollectFlow((), snapshotFlow(move || field.text()), move |query| {
        selected.set(None);
        vm.get().on_search(query);
    });
    let rows = vm.get().recipients().collectAsStateWithLifecycle().get();
    Column(
        glass_modal_modifier(
            Modifier::empty()
                .width_in(0.0, 420.0)
                .height_in(0.0, 560.0)
                .fill_max_size(),
            26.0,
            palette,
        )
        .padding(14.0),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
        move || {
            let count = vm.get().message_count();
            let title = if count > 1 {
                format!("Forward {count} messages")
            } else {
                "Forward message".to_string()
            };
            Text(
                title,
                Modifier::empty(),
                text_style(18.0, FontWeight::BOLD, palette.text_primary),
            );
            StyledTextField(
                field,
                InputFieldSpec::single_line("Search this folder"),
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("forward-search"),
                palette,
            );
            let chosen = selected.get();
            if rows.is_empty() {
                Text(
                    "No matching chats in this folder",
                    Modifier::empty(),
                    text_style(14.0, FontWeight::NORMAL, palette.text_secondary),
                );
            }
            let recipients = Arc::clone(&rows);
            let list_state = rememberLazyListState();
            Box(
                Modifier::empty()
                    .fill_max_width()
                    .weight(1.0)
                    .clip_to_bounds(),
                BoxSpec::new(),
                move || {
                    let recipients_list = Arc::clone(&recipients);
                    LazyColumn(
                        Modifier::empty().fill_max_size(),
                        list_state,
                        LazyColumnSpec::new(),
                        move |scope| {
                            let keys = Arc::clone(&recipients_list);
                            let items = Arc::clone(&recipients_list);
                            scope.items(
                                LazyItems::new(items.len())
                                    .key(move |idx| keys[idx].id.stable_key() as u64)
                                    .content_type(|_| 0),
                                move |idx| {
                                    let recipient = &items[idx];
                                    let id = recipient.id;
                                    TextWithOptions(
                                        recipient.name.clone(),
                                        Modifier::empty()
                                            .fill_max_width()
                                            .background(if chosen == Some(id) {
                                                palette.accent_soft
                                            } else {
                                                palette.surface
                                            })
                                            .clickable(move |_| selected.set(Some(id)))
                                            .padding(12.0),
                                        text_style(15.0, FontWeight::MEDIUM, palette.text_primary),
                                        single_line_options(),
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
            if let Some(recipient) = rows.iter().find(|recipient| Some(recipient.id) == chosen) {
                let destination = recipient.id;
                Text(
                    format!("Forward to {}?", recipient.name),
                    Modifier::empty(),
                    text_style(15.0, FontWeight::MEDIUM, palette.text_primary),
                );
                PillButton(
                    "Send".into(),
                    palette.accent,
                    palette.text_on_accent,
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag("confirm-forward"),
                    move || {
                        vm.get().on_confirm(destination);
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
