//! Native shares require a recipient review before dispatch.
use crangram_client::{ChatId, DialogSummary};
use cranpose::{
    liquid::LiquidTheme,
    prelude::{
        Alignment, Box, BoxSpec, CollectEvents, Column, ColumnSpec, LinearArrangement, Modifier,
        Point, Row, RowSpec, ScrollState, Text, TextFieldState, TextWithOptions, VerticalAlignment,
        composable, remember,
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
    presentation::{IncomingShareViewModel, ShareReview, share_available},
    quiet_tap::QuietTap as _,
    theme::{CrangramPalette, text_style},
    widgets::{
        Avatar, AvatarSpec, Callback, CrangramVerticalScrollbar, GlassHairline, InputFieldSpec,
        PillButton, StyledTextField, glass_modal_modifier, single_line_options,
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
        if review.destination.is_some() {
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
        DestinationPicker(services, vm, palette, summary);
    });
}

#[composable]
fn DestinationPicker(
    services: Handle<AppServices>,
    vm: Handle<IncomingShareViewModel>,
    palette: CrangramPalette,
    summary: String,
) {
    let dialogs = services
        .get()
        .telegram
        .dialogs()
        .collectAsStateWithLifecycle()
        .get();
    let self_id = services
        .get()
        .telegram
        .profile()
        .collectAsStateWithLifecycle()
        .read(|p| p.as_ref().map(|me| ChatId::User(me.user_id)));

    let mut targets: Vec<DialogSummary> = dialogs
        .dialogs
        .iter()
        .filter(|d| share_available(d))
        .cloned()
        .collect();
    if let Some(me) = self_id {
        targets.sort_by_key(|d| i32::from(d.id != me));
    }

    let on_close = Callback::new(move || vm.get().on_cancel());
    let query = remember(|| TextFieldState::new("")).with(|s| *s);
    let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);

    crate::list_actions::ActionDialog(on_close.clone(), move |place| {
        let targets = targets.clone();
        let summary = summary.clone();
        let on_close = on_close.clone();
        LiquidTheme(palette.liquid_theme(), move || {
            let filter = query.text().trim().trim_start_matches('@').to_lowercase();
            let filtered: Vec<DialogSummary> = targets
                .iter()
                .filter(|d| {
                    filter.is_empty()
                        || d.title.to_lowercase().contains(&filter)
                        || d.username
                            .as_deref()
                            .is_some_and(|u| u.to_lowercase().contains(&filter))
                })
                .cloned()
                .collect();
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
                                Modifier::empty(),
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
                    StyledTextField(
                        query,
                        InputFieldSpec::single_line("Search destination chat…"),
                        Modifier::empty()
                            .fill_max_width()
                            .test_tag("incoming-share-search"),
                        palette,
                    );
                    GlassHairline(palette, 0.0, 0.0);

                    let rows = filtered.clone();
                    Box(
                        Modifier::empty()
                            .fill_max_width()
                            .weight(1.0)
                            .clip_to_bounds(),
                        BoxSpec::new(),
                        move || {
                            let rows_col = rows.clone();
                            Column(
                                Modifier::empty()
                                    .fill_max_width()
                                    .vertical_scroll(scroll, false)
                                    .padding_each(0.0, 0.0, 10.0, 0.0),
                                ColumnSpec::new()
                                    .vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
                                move || {
                                    if rows_col.is_empty() {
                                        Text(
                                            "No writable chats match your search.",
                                            Modifier::empty().padding_symmetric(6.0, 12.0),
                                            text_style(
                                                13.0,
                                                FontWeight::NORMAL,
                                                palette.text_muted,
                                            ),
                                        );
                                    }
                                    for chat in &rows_col {
                                        let chat_id = chat.id;
                                        let title = chat.title.clone();
                                        let avatar_bytes = chat.avatar_bytes.clone();
                                        let color_idx = chat.avatar_color;
                                        Row(
                                            Modifier::empty()
                                                .fill_max_width()
                                                .background(palette.surface)
                                                .rounded_corners(14.0)
                                                .clickable(move |_: Point| {
                                                    vm.get().on_select(chat_id);
                                                })
                                                .padding_symmetric(10.0, 8.0)
                                                .test_tag(format!(
                                                    "incoming-share-target-{}",
                                                    chat_id.stable_key()
                                                )),
                                            RowSpec::new()
                                                .horizontal_arrangement(
                                                    LinearArrangement::SpacedBy(10.0),
                                                )
                                                .vertical_alignment(
                                                    VerticalAlignment::CenterVertically,
                                                ),
                                            move || {
                                                Avatar(
                                                    title.clone(),
                                                    AvatarSpec {
                                                        color_index: color_idx,
                                                        size: 36.0,
                                                        online: false,
                                                        is_secret: chat_id.is_secret(),
                                                        ring_color: palette.surface,
                                                        cache_key: Some(format!(
                                                            "avatar-share-{}",
                                                            chat_id.stable_key()
                                                        )),
                                                        image_bytes: avatar_bytes.clone(),
                                                    },
                                                    palette,
                                                );
                                                TextWithOptions(
                                                    title.clone(),
                                                    Modifier::empty().weight(1.0),
                                                    text_style(
                                                        14.0,
                                                        FontWeight::SEMI_BOLD,
                                                        palette.text_primary,
                                                    ),
                                                    single_line_options(),
                                                );
                                            },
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
    let title = format!("Send to {}?", target.title);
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
                    TextWithOptions(
                        title.clone(),
                        Modifier::empty()
                            .fill_max_width()
                            .test_tag("incoming-share-recipient"),
                        text_style(17.0, FontWeight::BOLD, palette.text_primary),
                        single_line_options(),
                    );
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
                                Text(
                                    item.label(),
                                    Modifier::empty()
                                        .fill_max_width()
                                        .test_tag(format!("incoming-share-item-{index}")),
                                    text_style(14.0, FontWeight::NORMAL, palette.text_primary),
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
                                    "Change chat".into(),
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
                                        move || vm.get().on_remove_failed(),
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
