//! Native shares require a recipient review before dispatch.
mod topics;

use std::sync::Arc;

use crangram_client::{ChatId, DialogSummary};
use cranpose::{
    liquid::LiquidTheme,
    prelude::{
        Alignment, Box, BoxSpec, CollectEvents, Column, ColumnSpec, LaunchedEffect, LazyColumn,
        LazyColumnSpec, LazyItems, LazyListScope, LinearArrangement, Modifier, Point, Row, RowSpec,
        ScrollState, Text, TextFieldState, TextWithOptions, VerticalAlignment, composable,
        remember, rememberLazyListState,
    },
    text::FontWeight,
    widgets::{FlowRow, FlowSpec},
};
use cranpose_coroflow::{Handle, StateFlowCollect, ViewModelStoreOwner, viewModel};
use cranpose_services::rememberIncomingContent;

use crate::{
    data::{AppServices, SharedItem},
    drop_handler::DropDispatchGate,
    icons::{IconButtonSpec, IconKind, VectorIconButtonWithModifier},
    presentation::{
        IncomingShareViewModel, ShareReview, share_available, share_recipient_label,
        share_saved_chat,
    },
    quiet_tap::QuietTap as _,
    theme::{CrangramPalette, text_style},
    widgets::{
        Avatar, AvatarSpec, Callback, CrangramVerticalScrollbar, FocusRef, GlassHairline,
        InputFieldSpec, PillButton, PillButtonEnabled, StyledTextField, glass_modal_modifier,
        single_line_options,
    },
};

#[composable]
pub(crate) fn IncomingShareSlot(
    services: Handle<AppServices>,
    drop_gate: Handle<DropDispatchGate>,
    palette: CrangramPalette,
) {
    ViewModelStoreOwner(move || {
        let vm = viewModel((), move |scope| {
            IncomingShareViewModel::new(scope, services.get().telegram.clone())
        });
        CollectEvents(rememberIncomingContent(), (), move |item| {
            if !drop_gate.get().take_incoming_suppressed() {
                vm.get().on_item(SharedItem::new(item));
            }
        });
        let review = vm.get().state().collectAsStateWithLifecycle().get();
        let count = review.items().len();
        if count == 0 {
            return;
        }
        if let Some(text) = review.editing_text() {
            EditSharedText(vm, text, palette);
            return;
        }
        if let Some(recipient) = &review.destination {
            if recipient.choosing_topic() {
                let forum = services
                    .get()
                    .telegram
                    .messages()
                    .collectAsStateWithLifecycle()
                    .read(|s| s.share_forum.clone())
                    .filter(|f| f.chat == recipient.chat);
                topics::TopicPicker(vm, recipient.title.clone(), forum, palette);
                return;
            }
            ReviewDialog(vm, review, palette);
            return;
        }
        let summary = if count > 1 {
            format!("{count} shared items")
        } else {
            review
                .items()
                .next()
                .map(SharedItem::label)
                .unwrap_or_default()
        };
        let changing = review.changing_recipient();
        cranpose::prelude::key(changing, || {
            DestinationPicker(services, vm, palette, summary, changing)
        });
    });
}

#[composable]
fn DestinationPicker(
    services: Handle<AppServices>,
    vm: Handle<IncomingShareViewModel>,
    palette: CrangramPalette,
    summary: String,
    changing: bool,
) {
    let dialogs = services
        .get()
        .telegram
        .dialogs()
        .collectAsStateWithLifecycle()
        .get();
    let owner = services
        .get()
        .telegram
        .accounts()
        .collectAsStateWithLifecycle()
        .read(|a| a.active_account);
    let self_id = services
        .get()
        .telegram
        .profile()
        .collectAsStateWithLifecycle()
        .read(|profile| share_saved_chat(owner, profile.as_ref()));
    let targets = Arc::clone(&dialogs.dialogs);
    let on_close = Callback::new(move || vm.get().on_cancel());
    let query = remember(|| TextFieldState::new("")).with(|s| *s);
    crate::list_actions::ActionDialog(on_close.clone(), move |place| {
        let targets = targets.clone();
        let summary = summary.clone();
        let on_close = on_close.clone();
        LiquidTheme(palette.liquid_theme(), move || {
            let filter = query.text().trim().trim_start_matches('@').to_lowercase();
            let saved = self_id.filter(|&chat| {
                DialogSummary::SAVED.to_lowercase().contains(&filter)
                    || targets
                        .iter()
                        .any(|d| d.id == chat && matches_query(d, &filter))
            });
            let filtered: Arc<[usize]> = targets
                .iter()
                .enumerate()
                .filter_map(|(index, dialog)| {
                    (Some(dialog.id) != self_id
                        && share_available(dialog)
                        && matches_query(dialog, &filter))
                    .then_some(index)
                })
                .collect();
            let targets = Arc::clone(&targets);
            let close_hdr = on_close.clone();
            let close_cancel = on_close.clone();
            let summary_hdr = summary.clone();

            Column(
                glass_modal_modifier(
                    place.padding(10.0).width_in(300.0, 440.0).fill_max_width(),
                    22.0,
                    palette,
                )
                .keep_taps()
                .height_in(260.0, 560.0)
                .padding(16.0)
                .test_tag("incoming-share-dialog"),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
                move || {
                    let close_btn = close_hdr.clone();
                    Row(
                        Modifier::empty().fill_max_width(),
                        RowSpec::new()
                            .horizontal_arrangement(LinearArrangement::SpaceBetween)
                            .vertical_alignment(VerticalAlignment::CenterVertically),
                        move || {
                            let c = close_btn.clone();
                            Text(
                                "Share to CranGram",
                                Modifier::empty().weight(1.0).heading(),
                                text_style(16.0, FontWeight::BOLD, palette.text_primary),
                            );
                            VectorIconButtonWithModifier(
                                IconKind::Close,
                                IconButtonSpec::round(
                                    palette.surface,
                                    palette.text_secondary,
                                    32.0,
                                ),
                                Modifier::empty().test_tag("incoming-share-close"),
                                move || c.call(),
                            );
                        },
                    );
                    TextWithOptions(
                        summary_hdr.clone(),
                        Modifier::empty().test_tag("incoming-share-summary"),
                        text_style(12.5, FontWeight::MEDIUM, palette.accent_text),
                        single_line_options(),
                    );
                    let focus = remember(FocusRef::new).with(Clone::clone);
                    StyledTextField(
                        query,
                        InputFieldSpec::single_line("Search destination chat…")
                            .with_focus(focus.clone()),
                        Modifier::empty()
                            .fill_max_width()
                            .test_tag("incoming-share-search"),
                        palette,
                    );
                    if changing {
                        LaunchedEffect((), async move |_| {
                            focus.request_focus();
                        });
                    }
                    GlassHairline(palette, 0.0, 0.0);

                    let rows = Arc::clone(&filtered);
                    let dialogs = Arc::clone(&targets);
                    cranpose::prelude::key(filter.as_str(), || {
                        RecipientList(dialogs, rows, saved, vm, palette);
                    });
                    let cancel_row = close_cancel.clone();
                    Row(
                        Modifier::empty().fill_max_width(),
                        RowSpec::new().horizontal_arrangement(LinearArrangement::End),
                        move || {
                            let cancel = cancel_row.clone();
                            PillButton(
                                "Cancel".to_owned(),
                                palette.surface,
                                palette.text_secondary,
                                Modifier::empty().test_tag("incoming-share-cancel"),
                                move || cancel.call(),
                            );
                        },
                    );
                },
            );
        });
    });
}

#[composable]
fn ReviewDialog(vm: Handle<IncomingShareViewModel>, review: ShareReview, palette: CrangramPalette) {
    let Some(target) = review.destination.as_ref() else {
        return;
    };
    let (title, change) = match target.topic() {
        Some(topic) => (
            format!("Send to {} in {}?", topic.title, target.title),
            "Change topic",
        ),
        None => (format!("Send to {}?", target.title), "Change chat"),
    };
    let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);
    let close = Callback::new(move || vm.get().on_cancel());
    crate::list_actions::ActionDialog(close, move |place| {
        let title = title.clone();
        let review = review.clone();
        LiquidTheme(palette.liquid_theme(), move || {
            let title = title.clone();
            let review = review.clone();
            Column(
                glass_modal_modifier(
                    place.padding(10.0).width_in(300.0, 440.0).fill_max_width(),
                    22.0,
                    palette,
                )
                .keep_taps()
                .height_in(220.0, 520.0)
                .padding(16.0)
                .test_tag("incoming-share-review"),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(12.0)),
                move || {
                    let focus = remember(FocusRef::new).with(Clone::clone);
                    Text(
                        title.clone(),
                        Modifier::empty()
                            .fill_max_width()
                            .heading()
                            .test_tag("incoming-share-recipient")
                            .focus_requester(focus.as_requester())
                            .focusable(),
                        text_style(17.0, FontWeight::BOLD, palette.text_primary),
                    );
                    LaunchedEffect((), async move |_| {
                        focus.request_focus();
                    });
                    if review.waiting_count() > 0 {
                        Text(
                            "New items will open in a separate review.",
                            Modifier::empty()
                                .test_tag("incoming-share-waiting")
                                .live_region(cranpose::LiveRegionMode::Polite),
                            text_style(13.0, FontWeight::MEDIUM, palette.text_secondary),
                        );
                    }
                    let rows = review.clone();
                    Column(
                        Modifier::empty()
                            .fill_max_width()
                            .weight(1.0)
                            .clip_to_bounds()
                            .vertical_scroll(scroll, false),
                        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
                        move || {
                            for (index, item) in rows.items().enumerate() {
                                if index > 0 {
                                    GlassHairline(palette, 0.0, 0.0);
                                }
                                let can_edit = !rows.sending && matches!(item, SharedItem::Text(_));
                                let rows_failed = rows.error.is_some();
                                let can_remove = !rows.sending && rows.items().len() > 1;
                                let label = item.label();
                                Row(
                                    Modifier::empty().fill_max_width(),
                                    RowSpec::new()
                                        .vertical_alignment(VerticalAlignment::CenterVertically),
                                    move || {
                                        Text(
                                            label.clone(),
                                            Modifier::empty()
                                                .weight(1.0)
                                                .test_tag(format!("incoming-share-item-{index}")),
                                            text_style(
                                                14.0,
                                                FontWeight::NORMAL,
                                                palette.text_primary,
                                            ),
                                        );
                                        if can_edit {
                                            VectorIconButtonWithModifier(
                                                IconKind::Edit,
                                                IconButtonSpec::round(
                                                    palette.surface,
                                                    palette.accent_text,
                                                    36.0,
                                                ),
                                                Modifier::empty()
                                                    .test_tag(format!(
                                                        "incoming-share-edit-{index}"
                                                    ))
                                                    .content_description(format!(
                                                        "Edit shared text {}",
                                                        index + 1
                                                    )),
                                                move || vm.get().on_edit(index),
                                            );
                                        }
                                        if can_remove && !(index == 0 && rows_failed) {
                                            VectorIconButtonWithModifier(
                                                IconKind::Close,
                                                IconButtonSpec::round(
                                                    palette.surface,
                                                    palette.text_secondary,
                                                    36.0,
                                                ),
                                                Modifier::empty()
                                                    .test_tag(format!(
                                                        "incoming-share-drop-{index}"
                                                    ))
                                                    .content_description(format!(
                                                        "Remove item {}",
                                                        index + 1
                                                    )),
                                                move || vm.get().on_remove(index),
                                            );
                                        }
                                    },
                                );
                            }
                        },
                    );
                    if let Some(error) = review.error {
                        Text(
                            error,
                            Modifier::empty()
                                .test_tag("incoming-share-error")
                                .live_region(cranpose::LiveRegionMode::Assertive),
                            text_style(14.0, FontWeight::MEDIUM, palette.danger_red),
                        );
                    }
                    let sending = review.sending;
                    let failed = review.error.is_some();
                    if sending {
                        Text(
                            "Preparing shared items…",
                            Modifier::empty()
                                .test_tag("incoming-share-progress")
                                .live_region(cranpose::LiveRegionMode::Polite),
                            text_style(14.0, FontWeight::NORMAL, palette.text_secondary),
                        );
                    }
                    FlowRow(
                        Modifier::empty().fill_max_width(),
                        FlowSpec::new()
                            .main_axis_spacing(6.0)
                            .cross_axis_spacing(6.0),
                        move || {
                            PillButton(
                                "Cancel".into(),
                                palette.surface,
                                palette.text_secondary,
                                Modifier::empty().test_tag("incoming-share-cancel"),
                                move || vm.get().on_cancel(),
                            );
                            if !sending {
                                PillButton(
                                    change.into(),
                                    palette.surface,
                                    palette.text_primary,
                                    Modifier::empty().test_tag("incoming-share-change"),
                                    move || vm.get().on_change(),
                                );
                                if failed {
                                    PillButton(
                                        "Remove first item".into(),
                                        palette.surface,
                                        palette.danger_red,
                                        Modifier::empty().test_tag("incoming-share-remove"),
                                        move || vm.get().on_remove(0),
                                    );
                                }
                                PillButton(
                                    if failed {
                                        "Retry".into()
                                    } else {
                                        "Send".into()
                                    },
                                    palette.accent_soft,
                                    palette.accent_text,
                                    Modifier::empty().test_tag("incoming-share-send"),
                                    move || vm.get().on_confirm(),
                                );
                            }
                        },
                    );
                },
            );
        });
    });
}

#[composable]
fn EditSharedText(vm: Handle<IncomingShareViewModel>, text: &str, palette: CrangramPalette) {
    let field = remember(|| TextFieldState::new(text.to_owned())).with(|state| *state);
    let cancel = Callback::new(move || vm.get().on_finish_edit(None));
    let scroll = remember(|| ScrollState::new(0.0)).with(|state| *state);
    crate::list_actions::ActionDialog(cancel.clone(), move |place| {
        let close = cancel.clone();
        LiquidTheme(palette.liquid_theme(), move || {
            let close = close.clone();
            Column(
                glass_modal_modifier(
                    place.padding(10.0).width_in(0.0, 440.0).fill_max_width(),
                    22.0,
                    palette,
                )
                .keep_taps()
                .vertical_scroll(scroll, false)
                .padding(16.0),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(12.0)),
                move || {
                    Text(
                        "Edit shared text",
                        Modifier::empty().heading(),
                        text_style(17.0, FontWeight::BOLD, palette.text_primary),
                    );
                    let focus = remember(FocusRef::new).with(Clone::clone);
                    StyledTextField(
                        field,
                        InputFieldSpec::multiline("Shared text", 6).with_focus(focus.clone()),
                        Modifier::empty()
                            .fill_max_width()
                            .test_tag("incoming-share-text"),
                        palette,
                    );
                    LaunchedEffect((), async move |_| {
                        focus.request_focus();
                    });
                    let close = close.clone();
                    FlowRow(
                        Modifier::empty().fill_max_width(),
                        FlowSpec::new()
                            .main_axis_spacing(6.0)
                            .cross_axis_spacing(6.0),
                        move || {
                            let close = close.clone();
                            PillButton(
                                "Cancel".into(),
                                palette.surface,
                                palette.text_secondary,
                                Modifier::empty().test_tag("incoming-share-edit-cancel"),
                                move || close.call(),
                            );
                            PillButtonEnabled(
                                "Done".into(),
                                palette.accent_soft,
                                palette.accent_text,
                                !field.text().trim().is_empty(),
                                Modifier::empty().test_tag("incoming-share-edit-save"),
                                move || vm.get().on_finish_edit(Some(field.text().to_string())),
                            );
                        },
                    );
                },
            );
        });
    });
}

fn matches_query(dialog: &DialogSummary, filter: &str) -> bool {
    filter.is_empty()
        || dialog.title.to_lowercase().contains(filter)
        || dialog
            .username
            .as_deref()
            .is_some_and(|u| u.to_lowercase().contains(filter))
}

#[composable]
fn RecipientList(
    dialogs: Arc<[DialogSummary]>,
    rows: Arc<[usize]>,
    saved: Option<ChatId>,
    vm: Handle<IncomingShareViewModel>,
    palette: CrangramPalette,
) {
    let list = rememberLazyListState();
    Box(
        Modifier::empty()
            .fill_max_width()
            .weight(1.0)
            .clip_to_bounds(),
        BoxSpec::new(),
        move || {
            let targets = Arc::clone(&dialogs);
            let indices = Arc::clone(&rows);
            LazyColumn(
                Modifier::empty().fill_max_size(),
                list,
                LazyColumnSpec::new(),
                move |scope| {
                    if let Some(chat) = saved {
                        scope.item(move || {
                            PillButton(
                                DialogSummary::SAVED.to_owned(),
                                palette.accent_soft,
                                palette.accent_text,
                                Modifier::empty().fill_max_width().test_tag(format!(
                                    "incoming-share-target-{}",
                                    chat.stable_key()
                                )),
                                move || vm.get().on_select(chat),
                            );
                        });
                    } else if indices.is_empty() {
                        scope.item(move || {
                            Text(
                                "No writable chats match your search.",
                                Modifier::empty().padding_symmetric(6.0, 12.0),
                                text_style(13.0, FontWeight::NORMAL, palette.text_muted),
                            );
                        });
                    }
                    let keys = Arc::clone(&indices);
                    let owners = Arc::clone(&targets);
                    let items = Arc::clone(&indices);
                    let recipients = Arc::clone(&targets);
                    scope.items(
                        LazyItems::new(indices.len())
                            .key(move |i| owners[keys[i]].id.stable_key() as u64),
                        move |i| {
                            RecipientRow(&recipients[items[i]], vm, palette);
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
}

#[composable]
fn RecipientRow(
    chat: &DialogSummary,
    vm: Handle<IncomingShareViewModel>,
    palette: CrangramPalette,
) {
    let chat_id = chat.id;
    let title = share_recipient_label(chat);
    let avatar_bytes = chat.avatar_bytes.clone();
    let color_idx = chat.avatar_color;
    Row(
        Modifier::empty()
            .fill_max_width()
            .padding_symmetric(0.0, 3.0)
            .background(palette.surface)
            .rounded_corners(14.0)
            .clickable(move |_: Point| {
                vm.get().on_select(chat_id);
            })
            .padding_symmetric(10.0, 8.0)
            .test_tag(format!("incoming-share-target-{}", chat_id.stable_key())),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(10.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            Avatar(
                title.clone(),
                AvatarSpec {
                    color_index: color_idx,
                    size: 36.0,
                    online: false,
                    is_secret: chat_id.is_secret(),
                    ring_color: palette.surface,
                    cache_key: Some(format!("avatar-share-{}", chat_id.stable_key())),
                    image_bytes: avatar_bytes.clone(),
                },
                palette,
            );
            TextWithOptions(
                title.clone(),
                Modifier::empty().weight(1.0),
                text_style(14.0, FontWeight::SEMI_BOLD, palette.text_primary),
                single_line_options(),
            );
        },
    );
}
