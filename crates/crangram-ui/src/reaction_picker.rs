// Reaction UI components: expanded allowed-reaction picker, paginated participant list with
// per-reaction filters, and Settings default quick reaction selector.

use std::rc::Rc;

use crangram_client::{
    AllowedReactions, ChatId, MessageReaction, MessageReactionsListView, ReactionCatalogView,
};
use cranpose::{
    prelude::{
        Alignment, Box, BoxSpec, Column, ColumnSpec, LinearArrangement, Modifier, Point, Row,
        RowSpec, Text, TextWithOptions, VerticalAlignment, composable, key, rememberMutableStateOf,
    },
    text::FontWeight,
    widgets::{CircularProgressIndicator, FlowRow, FlowSpec},
};
use cranpose_coroflow::{Handle, StateFlowCollect};

use crate::{
    presentation::{ChatViewModel, SettingsViewModel},
    theme::{CrangramPalette, text_style},
    widgets::{PillButton, single_line_options},
};

#[composable]
pub(crate) fn ExpandedReactionPicker(
    chat: ChatId,
    message_id: i64,
    allowed: AllowedReactions,
    catalog: ReactionCatalogView,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
    on_done: impl Fn() + 'static,
) {
    let options = catalog.all_options_for(&allowed);
    if options.is_empty() {
        return;
    }
    let done = Rc::new(on_done);
    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface)
            .rounded_corners(14.0)
            .padding_symmetric(10.0, 8.0)
            .test_tag("reaction-expanded-picker"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpaceBetween)
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    Text(
                        "Allowed reactions",
                        Modifier::empty(),
                        text_style(12.0, FontWeight::SEMI_BOLD, palette.text_secondary),
                    );
                    if catalog.loading {
                        CircularProgressIndicator(
                            Modifier::empty().size_points(14.0, 14.0),
                            palette.accent,
                            2.0,
                        );
                    }
                },
            );
            let done_row = Rc::clone(&done);
            let opts = options.clone();
            FlowRow(
                Modifier::empty().fill_max_width(),
                FlowSpec::new()
                    .main_axis_spacing(4.0)
                    .cross_axis_spacing(4.0),
                move || {
                    for (idx, opt) in opts.iter().enumerate() {
                        let kind = opt.reaction.clone();
                        let label = opt.label.clone();
                        let done_cb = Rc::clone(&done_row);
                        key(kind.stable_key(), || {
                            Box(
                                Modifier::empty()
                                    .size_points(34.0, 34.0)
                                    .background(palette.reaction_bg)
                                    .rounded_corners(17.0)
                                    .test_tag(format!("reaction-option-{idx}"))
                                    .clickable(move |_: Point| {
                                        vm.get().on_toggle_reaction(chat, message_id, kind.clone());
                                        done_cb();
                                    }),
                                BoxSpec::new().content_alignment(Alignment::CENTER),
                                move || {
                                    Text(
                                        label.clone(),
                                        Modifier::empty(),
                                        text_style(18.0, FontWeight::NORMAL, palette.text_primary),
                                    );
                                },
                            );
                        });
                    }
                },
            );
        },
    );
}

#[composable]
pub(crate) fn ReactionParticipantsPanel(
    chat: ChatId,
    message_id: i64,
    message_reactions: Vec<MessageReaction>,
    view: MessageReactionsListView,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
    on_close_overlay: impl Fn() + 'static,
) {
    let close_cb = Rc::new(on_close_overlay);
    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface)
            .rounded_corners(12.0)
            .padding_symmetric(10.0, 8.0)
            .test_tag("reaction-participants-panel"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            let active_filter = view.filter.clone();
            let chips = message_reactions.clone();
            let all_count = view.total_count.max(view.entries.len() as u32);
            FlowRow(
                Modifier::empty().fill_max_width(),
                FlowSpec::new()
                    .main_axis_spacing(4.0)
                    .cross_axis_spacing(4.0),
                move || {
                    let all_active = active_filter.is_none();
                    PillButton(
                        format!("All ({all_count})"),
                        if all_active {
                            palette.accent
                        } else {
                            palette.reaction_bg
                        },
                        if all_active {
                            palette.text_on_accent
                        } else {
                            palette.text_primary
                        },
                        Modifier::empty().test_tag("reaction-filter-all"),
                        move || {
                            vm.get()
                                .on_load_message_reactions(chat, message_id, None, None);
                        },
                    );
                    let filters = chips
                        .iter()
                        .filter_map(|rx| rx.reaction_kind().map(|kind| (rx, kind)));
                    for (idx, (rx, kind)) in filters.enumerate() {
                        let selected = active_filter.as_ref() == Some(&kind);
                        let label = format!("{} {}", rx.emoji, rx.count);
                        key(kind.stable_key(), || {
                            PillButton(
                                label.clone(),
                                if selected {
                                    palette.accent
                                } else {
                                    palette.reaction_bg
                                },
                                if selected {
                                    palette.text_on_accent
                                } else {
                                    palette.text_primary
                                },
                                Modifier::empty().test_tag(format!("reaction-filter-{idx}")),
                                move || {
                                    vm.get().on_load_message_reactions(
                                        chat,
                                        message_id,
                                        Some(kind.clone()),
                                        None,
                                    );
                                },
                            );
                        });
                    }
                },
            );

            if let Some(err) = view.error.clone() {
                Text(
                    err,
                    Modifier::empty().test_tag("reaction-participants-error"),
                    text_style(12.0, FontWeight::MEDIUM, palette.danger_red),
                );
            }

            if view.loading && view.entries.is_empty() {
                Row(
                    Modifier::empty().fill_max_width(),
                    RowSpec::new()
                        .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
                        .vertical_alignment(VerticalAlignment::CenterVertically),
                    move || {
                        CircularProgressIndicator(
                            Modifier::empty().size_points(14.0, 14.0),
                            palette.accent,
                            2.0,
                        );
                        Text(
                            "Loading reactions…",
                            Modifier::empty(),
                            text_style(12.0, FontWeight::NORMAL, palette.text_secondary),
                        );
                    },
                );
            } else if view.entries.is_empty() {
                Text(
                    "No reaction details reported for this message.",
                    Modifier::empty(),
                    text_style(12.0, FontWeight::NORMAL, palette.text_muted),
                );
            } else {
                for (idx, entry) in view.entries.iter().enumerate() {
                    let peer = entry.peer_id;
                    let name = entry.display_name.clone();
                    let glyph = entry.reaction_label.clone();
                    let when = entry.time_label.clone();
                    let close_row = Rc::clone(&close_cb);
                    key((peer.stable_key(), entry.reaction.stable_key()), || {
                        Row(
                            Modifier::empty()
                                .fill_max_width()
                                .rounded_corners(8.0)
                                .padding_symmetric(6.0, 4.0)
                                .test_tag(format!("reaction-peer-{idx}"))
                                .clickable(move |_: Point| {
                                    vm.get().on_open_chat_info(peer);
                                    close_row();
                                }),
                            RowSpec::new()
                                .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
                                .vertical_alignment(VerticalAlignment::CenterVertically),
                            move || {
                                Text(
                                    glyph.clone(),
                                    Modifier::empty(),
                                    text_style(14.0, FontWeight::NORMAL, palette.text_primary),
                                );
                                TextWithOptions(
                                    name.clone(),
                                    Modifier::empty().weight(1.0),
                                    text_style(12.5, FontWeight::MEDIUM, palette.text_primary),
                                    single_line_options(),
                                );
                                Text(
                                    when.clone(),
                                    Modifier::empty(),
                                    text_style(11.0, FontWeight::NORMAL, palette.text_muted),
                                );
                            },
                        );
                    });
                }
            }

            if let Some(next_offset) = view.next_offset.clone() {
                let filter_more = view.filter.clone();
                PillButton(
                    if view.loading {
                        "Loading…".to_owned()
                    } else {
                        "Load more".to_owned()
                    },
                    palette.reaction_bg,
                    palette.accent_text,
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag("reaction-participants-more"),
                    move || {
                        if !view.loading {
                            vm.get().on_load_message_reactions(
                                chat,
                                message_id,
                                filter_more.clone(),
                                Some(next_offset.clone()),
                            );
                        }
                    },
                );
            }
        },
    );
}

#[composable]
pub(crate) fn DefaultQuickReactionCard(vm: Handle<SettingsViewModel>, palette: CrangramPalette) {
    let expanded = rememberMutableStateOf(|| false);
    let reactions_state = vm.get().reactions().collectAsStateWithLifecycle().get();
    let catalog = reactions_state.catalog;
    let current_label = catalog.default_label.clone();
    let current_kind = catalog.default_reaction.clone();
    let choices = catalog.default_choices();

    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface)
            .rounded_corners(14.0)
            .padding(12.0),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            let cur_lbl = current_label.clone();
            Row(
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("settings-default-reaction-toggle")
                    .clickable(move |_: Point| {
                        let next = !expanded.get_non_reactive();
                        expanded.set(next);
                        if next {
                            vm.get().on_load_reaction_catalog();
                        }
                    }),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpaceBetween)
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    Text(
                        "Quick reaction",
                        Modifier::empty(),
                        text_style(14.0, FontWeight::SEMI_BOLD, palette.text_primary),
                    );
                    Text(
                        cur_lbl.clone(),
                        Modifier::empty().test_tag("settings-default-reaction-value"),
                        text_style(16.0, FontWeight::NORMAL, palette.accent_text),
                    );
                },
            );

            if expanded.get() {
                if let Some(err) = catalog.error.clone() {
                    Text(
                        err,
                        Modifier::empty().test_tag("settings-default-reaction-error"),
                        text_style(12.0, FontWeight::MEDIUM, palette.danger_red),
                    );
                }
                if catalog.loading || catalog.saving_default {
                    Row(
                        Modifier::empty().fill_max_width(),
                        RowSpec::new()
                            .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
                            .vertical_alignment(VerticalAlignment::CenterVertically),
                        move || {
                            CircularProgressIndicator(
                                Modifier::empty().size_points(14.0, 14.0),
                                palette.accent,
                                2.0,
                            );
                            Text(
                                if catalog.saving_default {
                                    "Saving quick reaction…"
                                } else {
                                    "Loading reactions…"
                                },
                                Modifier::empty(),
                                text_style(12.0, FontWeight::NORMAL, palette.text_secondary),
                            );
                        },
                    );
                }
                let opts = choices.clone();
                let active_kind = current_kind.clone();
                FlowRow(
                    Modifier::empty().fill_max_width(),
                    FlowSpec::new()
                        .main_axis_spacing(6.0)
                        .cross_axis_spacing(6.0),
                    move || {
                        for (idx, opt) in opts.iter().enumerate() {
                            let kind = opt.reaction.clone();
                            let selected = kind == active_kind;
                            let label = opt.label.clone();
                            key(kind.stable_key(), || {
                                PillButton(
                                    label.clone(),
                                    if selected {
                                        palette.accent
                                    } else {
                                        palette.reaction_bg
                                    },
                                    if selected {
                                        palette.text_on_accent
                                    } else {
                                        palette.text_primary
                                    },
                                    Modifier::empty()
                                        .test_tag(format!("settings-default-reaction-opt-{idx}")),
                                    move || {
                                        vm.get().on_set_default_reaction(kind.clone());
                                    },
                                );
                            });
                        }
                    },
                );
            }
        },
    );
}
