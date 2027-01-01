//! Liquid Glass personalized Telegram channel feed dialog (`feed.*`, `L836`).

use crangram_client::{
    ChannelFeedAvailability, ChannelFeedDensity, ChannelFeedTab, FeedChannelVisibility,
    FeedPostEntry, FeedPostFeedback,
};
use cranpose::{
    liquid::LiquidTheme,
    prelude::{
        Alignment, Box, BoxSpec, Column, ColumnSpec, LinearArrangement, Modifier, Row, RowSpec,
        ScrollState, Text, TextWithOptions, VerticalAlignment, composable, key, remember,
    },
    text::FontWeight,
    widgets::{FlowRow, FlowSpec},
};
use cranpose_coroflow::{Handle, StateFlowCollect, viewModel};

use crate::{
    data::AppServices,
    icons::{IconButtonSpec, IconKind, VectorIconButtonWithModifier},
    presentation::ChannelFeedViewModel,
    quiet_tap::QuietTap as _,
    theme::{CrangramPalette, text_style},
    widgets::{
        Callback, CrangramVerticalScrollbar, PillButton, glass_modal_modifier, single_line_options,
    },
};

#[composable]
pub(crate) fn ChannelFeedSlot(services: Handle<AppServices>, palette: CrangramPalette) {
    let vm = viewModel((), move |scope| {
        ChannelFeedViewModel::new(scope, services.get().telegram.clone())
    });
    let state = vm.get().state().collectAsStateWithLifecycle().get();
    if !state.open {
        return;
    }
    let on_close = Callback::new(move || vm.get().on_close());
    let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);

    crate::list_actions::ActionDialog(on_close.clone(), move |place| {
        let state = std::sync::Arc::clone(&state);
        let on_close = on_close.clone();
        LiquidTheme(palette.liquid_theme(), move || {
            let state = std::sync::Arc::clone(&state);
            let close_hdr = on_close.clone();
            Box(
                glass_modal_modifier(
                    place
                        .padding(10.0)
                        .width_in(310.0, 520.0)
                        .height_in(0.0, 640.0)
                        .fill_max_width(),
                    22.0,
                    palette,
                )
                .clip_to_bounds()
                .keep_taps()
                .test_tag("channel-feed-dialog"),
                BoxSpec::new(),
                move || {
                    let state = std::sync::Arc::clone(&state);
                    let close_col = close_hdr.clone();
                    Column(
                        Modifier::empty()
                            .fill_max_width()
                            .vertical_scroll(scroll, false)
                            .padding(16.0),
                        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
                        move || {
                            let close_btn = close_col.clone();
                            Row(
                                Modifier::empty().fill_max_width(),
                                RowSpec::new()
                                    .horizontal_arrangement(LinearArrangement::SpaceBetween)
                                    .vertical_alignment(VerticalAlignment::CenterVertically),
                                move || {
                                    Text(
                                        "Channel Feed",
                                        Modifier::empty().test_tag("channel-feed-title"),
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
                                        Modifier::empty().test_tag("channel-feed-close"),
                                        move || close_click.call(),
                                    );
                                },
                            );

                            let tab = state.tab;
                            let density = state.density;
                            Row(
                                Modifier::empty().fill_max_width(),
                                RowSpec::new()
                                    .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
                                    .vertical_alignment(VerticalAlignment::CenterVertically),
                                move || {
                                    for choice in
                                        [ChannelFeedTab::Subscribed, ChannelFeedTab::ForYou]
                                    {
                                        let active = choice == tab;
                                        PillButton(
                                            choice.label().to_owned(),
                                            if active {
                                                palette.accent
                                            } else {
                                                palette.surface
                                            },
                                            if active {
                                                palette.text_on_accent
                                            } else {
                                                palette.text_primary
                                            },
                                            Modifier::empty().weight(1.0).test_tag(match choice {
                                                ChannelFeedTab::Subscribed => {
                                                    "channel-feed-tab-subscribed"
                                                }
                                                ChannelFeedTab::ForYou => "channel-feed-tab-foryou",
                                            }),
                                            move || vm.get().on_select_tab(choice),
                                        );
                                    }
                                    PillButton(
                                        if density.is_expanded() {
                                            "Expanded"
                                        } else {
                                            "Compact"
                                        }
                                        .to_owned(),
                                        palette.surface_elevated,
                                        palette.accent_text,
                                        Modifier::empty().test_tag("channel-feed-density-toggle"),
                                        move || {
                                            vm.get().on_set_density(if density.is_expanded() {
                                                ChannelFeedDensity::Compact
                                            } else {
                                                ChannelFeedDensity::Expanded
                                            });
                                        },
                                    );
                                },
                            );

                            if let ChannelFeedAvailability::Unavailable(reason) =
                                &state.availability
                            {
                                Text(
                                    reason.clone(),
                                    Modifier::empty()
                                        .fill_max_width()
                                        .background(palette.surface)
                                        .rounded_corners(10.0)
                                        .padding(8.0)
                                        .test_tag("channel-feed-unavailable"),
                                    text_style(11.5, FontWeight::MEDIUM, palette.warning_amber),
                                );
                            }
                            if let Some(err) = state.error.clone() {
                                Text(
                                    err,
                                    Modifier::empty().test_tag("channel-feed-error"),
                                    text_style(12.0, FontWeight::MEDIUM, palette.danger_red),
                                );
                            }
                            if let Some(status) = state.status_message.clone() {
                                Text(
                                    status,
                                    Modifier::empty().test_tag("channel-feed-status"),
                                    text_style(12.0, FontWeight::MEDIUM, palette.accent_text),
                                );
                            }

                            if !state.categories.is_empty() {
                                let cats = state.categories.clone();
                                FlowRow(
                                    Modifier::empty()
                                        .fill_max_width()
                                        .test_tag("channel-feed-categories"),
                                    FlowSpec::new()
                                        .main_axis_spacing(6.0)
                                        .cross_axis_spacing(6.0),
                                    move || {
                                        for cat in &cats {
                                            let id = cat.id;
                                            let selected = cat.selected;
                                            let label = match cat.emoji.as_deref() {
                                                Some(em) if !em.is_empty() => {
                                                    format!("{em} {}", cat.title)
                                                }
                                                _ => cat.title.clone(),
                                            };
                                            PillButton(
                                                label,
                                                if selected {
                                                    palette.accent_soft
                                                } else {
                                                    palette.surface
                                                },
                                                if selected {
                                                    palette.accent_text
                                                } else {
                                                    palette.text_primary
                                                },
                                                Modifier::empty()
                                                    .test_tag(format!("channel-feed-cat-{id}")),
                                                move || vm.get().on_toggle_category(id),
                                            );
                                        }
                                    },
                                );
                            }

                            if state.loading {
                                Text(
                                    "Loading personalized channel feed…",
                                    Modifier::empty().test_tag("channel-feed-loading"),
                                    text_style(12.5, FontWeight::MEDIUM, palette.text_secondary),
                                );
                            } else if state.posts.is_empty() {
                                Text(
                                    "No channel posts available for this feed view yet.",
                                    Modifier::empty().test_tag("channel-feed-empty"),
                                    text_style(12.5, FontWeight::NORMAL, palette.text_secondary),
                                );
                            } else {
                                for post in state.posts.iter().cloned() {
                                    FeedPostCard(post, density, vm, palette);
                                }
                            }

                            if !state.hidden_channels.is_empty() {
                                let hidden = state.hidden_channels.clone();
                                Column(
                                    Modifier::empty()
                                        .fill_max_width()
                                        .background(palette.surface)
                                        .rounded_corners(12.0)
                                        .padding(10.0)
                                        .test_tag("channel-feed-hidden-section"),
                                    ColumnSpec::new()
                                        .vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
                                    move || {
                                        Text(
                                            format!("Hidden Channels ({})", hidden.len()),
                                            Modifier::empty(),
                                            text_style(
                                                12.0,
                                                FontWeight::SEMI_BOLD,
                                                palette.text_secondary,
                                            ),
                                        );
                                        for item in &hidden {
                                            let chat = item.chat;
                                            let title = item.title.clone();
                                            let key_id = chat.stable_key();
                                            Row(
                                                Modifier::empty().fill_max_width(),
                                                RowSpec::new()
                                                    .horizontal_arrangement(
                                                        LinearArrangement::SpaceBetween,
                                                    )
                                                    .vertical_alignment(
                                                        VerticalAlignment::CenterVertically,
                                                    ),
                                                move || {
                                                    TextWithOptions(
                                                        title.clone(),
                                                        Modifier::empty().weight(1.0),
                                                        text_style(
                                                            12.5,
                                                            FontWeight::MEDIUM,
                                                            palette.text_primary,
                                                        ),
                                                        single_line_options(),
                                                    );
                                                    PillButton(
                                                        "Restore".to_owned(),
                                                        palette.surface_elevated,
                                                        palette.accent_text,
                                                        Modifier::empty().test_tag(format!(
                                                            "channel-feed-unhide-{key_id}"
                                                        )),
                                                        move || {
                                                            vm.get().on_set_channel_visibility(
                                                                chat,
                                                                FeedChannelVisibility::Visible,
                                                            );
                                                        },
                                                    );
                                                },
                                            );
                                        }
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
        });
    });
}

#[composable]
fn FeedPostCard(
    post: FeedPostEntry,
    density: ChannelFeedDensity,
    vm: Handle<ChannelFeedViewModel>,
    palette: CrangramPalette,
) {
    let chat = post.chat;
    let msg_id = post.msg_id;
    let key_id = chat.stable_key();
    let title = post.channel_title;
    let body = if density.is_expanded() {
        post.text
    } else {
        post.text.chars().take(90).collect::<String>()
    };
    let feedback = post.feedback;
    let views = post.views;

    key((key_id, msg_id), move || {
        let title = title.clone();
        let body = body.clone();
        Column(
            Modifier::empty()
                .fill_max_width()
                .background(palette.surface)
                .rounded_corners(12.0)
                .padding(10.0)
                .test_tag(format!("channel-feed-post-{key_id}-{msg_id}")),
            ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
            move || {
                let title = title.clone();
                Row(
                    Modifier::empty().fill_max_width(),
                    RowSpec::new()
                        .horizontal_arrangement(LinearArrangement::SpaceBetween)
                        .vertical_alignment(VerticalAlignment::CenterVertically),
                    move || {
                        TextWithOptions(
                            title.clone(),
                            Modifier::empty().weight(1.0),
                            text_style(12.5, FontWeight::SEMI_BOLD, palette.accent_text),
                            single_line_options(),
                        );
                        if views > 0 {
                            Text(
                                format!("{views} views"),
                                Modifier::empty(),
                                text_style(11.0, FontWeight::NORMAL, palette.text_muted),
                            );
                        }
                    },
                );
                Text(
                    body.clone(),
                    Modifier::empty(),
                    text_style(12.5, FontWeight::NORMAL, palette.text_primary),
                );
                FlowRow(
                    Modifier::empty().fill_max_width(),
                    FlowSpec::new()
                        .main_axis_spacing(6.0)
                        .cross_axis_spacing(6.0),
                    move || {
                        PillButton(
                            "Open Post".to_owned(),
                            palette.surface_elevated,
                            palette.accent_text,
                            Modifier::empty()
                                .test_tag(format!("channel-feed-open-{key_id}-{msg_id}")),
                            move || vm.get().on_open_post(chat, msg_id),
                        );
                        let liked = feedback == FeedPostFeedback::Liked;
                        PillButton(
                            if liked { "Liked" } else { "Like" }.to_owned(),
                            if liked {
                                palette.accent
                            } else {
                                palette.surface_elevated
                            },
                            if liked {
                                palette.text_on_accent
                            } else {
                                palette.text_primary
                            },
                            Modifier::empty()
                                .test_tag(format!("channel-feed-like-{key_id}-{msg_id}")),
                            move || {
                                vm.get()
                                    .on_post_feedback(chat, msg_id, FeedPostFeedback::Liked);
                            },
                        );
                        let disliked = feedback == FeedPostFeedback::Disliked;
                        PillButton(
                            if disliked { "Less" } else { "Fewer" }.to_owned(),
                            if disliked {
                                palette.warning_amber
                            } else {
                                palette.surface_elevated
                            },
                            if disliked {
                                palette.text_on_accent
                            } else {
                                palette.text_primary
                            },
                            Modifier::empty()
                                .test_tag(format!("channel-feed-dislike-{key_id}-{msg_id}")),
                            move || {
                                vm.get()
                                    .on_post_feedback(chat, msg_id, FeedPostFeedback::Disliked);
                            },
                        );
                        PillButton(
                            "Hide Channel".to_owned(),
                            palette.surface_elevated,
                            palette.danger_red,
                            Modifier::empty().test_tag(format!("channel-feed-hide-{key_id}")),
                            move || {
                                vm.get()
                                    .on_set_channel_visibility(chat, FeedChannelVisibility::Hidden);
                            },
                        );
                    },
                );
            },
        );
    });
}
