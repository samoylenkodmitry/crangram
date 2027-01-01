// Liquid Glass channel & supergroup statistics, interactive sparkline graphs, and post public forwards (G10).

use std::sync::Arc;

use crangram_client::{
    BroadcastStatsSummary, ChatId, ChatStatsPayload, ChatStatsState, MegagroupStatsSummary,
    MessageStatsSummary, PostInteractionRow, PublicForwardEntry, StatsDateRange, StatsGraphCard,
    StatsGraphSeries, StatsGraphSlot, StatsGraphState, StatsMetricValue, StatsPercentMetric,
    TopGroupAdmin, TopGroupInviter, TopGroupPoster,
};
use cranpose::{
    liquid::LiquidTheme,
    prelude::{
        Alignment, Box, BoxSpec, Brush, Canvas, Color, Column, ColumnSpec, CornerRadii, DrawStyle,
        LinearArrangement, Modifier, Path, Point, Rect, RoundedCornerShape, Row, RowSpec,
        ScrollState, Size, Stroke, StrokeCap, StrokeJoin, Text, TextWithOptions, VerticalAlignment,
        composable, key, remember,
    },
    text::FontWeight,
    widgets::{FlowRow, FlowSpec},
};
use cranpose_coroflow::{Handle, StateFlowCollect, ViewModelStoreOwner, viewModel};

use crate::{
    data::AppServices,
    icons::{IconButtonSpec, IconKind, VectorIcon, VectorIconButtonWithModifier},
    presentation::ChatStatsViewModel,
    quiet_tap::QuietTap as _,
    theme::{CrangramPalette, text_style},
    widgets::{
        Callback, CrangramVerticalScrollbar, GlassHairline, PillButton, PillButtonEnabled,
        glass_modal_modifier, single_line_options,
    },
};

#[composable]
pub(crate) fn ChatStatsSlot(services: Handle<AppServices>, palette: CrangramPalette) {
    let state = services
        .get()
        .telegram
        .chat_stats()
        .collectAsStateWithLifecycle()
        .get();
    if !state.open {
        return;
    }
    ViewModelStoreOwner(move || {
        let vm = viewModel((), move |scope| {
            ChatStatsViewModel::new(scope, services.get().telegram.clone())
        });
        ChatStatsDialog(vm, palette);
    });
}

#[composable]
fn ChatStatsDialog(vm: Handle<ChatStatsViewModel>, palette: CrangramPalette) {
    let state = vm.get().state().collectAsStateWithLifecycle().get();
    if !state.open {
        return;
    }
    let on_close = Callback::new(move || vm.get().on_close());
    let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);

    crate::list_actions::ActionDialog(on_close.clone(), move |place| {
        let state = Arc::clone(&state);
        let on_close = on_close.clone();
        LiquidTheme(palette.liquid_theme(), move || {
            let state = Arc::clone(&state);
            let close_outer = on_close.clone();

            Column(
                glass_modal_modifier(
                    place.padding(10.0).width_in(320.0, 560.0).fill_max_width(),
                    22.0,
                    palette,
                )
                .keep_taps()
                .height_in(320.0, 680.0)
                .padding(16.0)
                .test_tag("chat-stats-dialog"),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
                move || {
                    StatsHeader(&state, close_outer.clone(), vm, palette);
                    GlassHairline(palette, 0.0, 0.0);

                    if let Some(err) = state.error.clone() {
                        Text(
                            err,
                            Modifier::empty().test_tag("chat-stats-error"),
                            text_style(12.5, FontWeight::MEDIUM, palette.danger_red),
                        );
                    }

                    if state.loading {
                        StatsLoadingRow("Loading statistics…", "chat-stats-loading", palette);
                        return;
                    }

                    let body_state = Arc::clone(&state);
                    Box(
                        Modifier::empty().fill_max_width().weight(1.0),
                        BoxSpec::new(),
                        move || {
                            let inner_state = Arc::clone(&body_state);
                            Column(
                                Modifier::empty()
                                    .fill_max_size()
                                    .vertical_scroll(scroll, false)
                                    .padding_each(0.0, 2.0, 10.0, 8.0),
                                ColumnSpec::new()
                                    .vertical_arrangement(LinearArrangement::SpacedBy(12.0)),
                                move || {
                                    if let Some(msg_stats) = inner_state.message_stats.clone()
                                        && let Some(chat) = inner_state.chat
                                    {
                                        MessageStatsPanel(chat, msg_stats, vm, palette);
                                        return;
                                    }
                                    match &inner_state.payload {
                                        Some(ChatStatsPayload::Broadcast(summary)) => {
                                            if let Some(chat) = inner_state.chat {
                                                BroadcastStatsBody(
                                                    chat,
                                                    summary.clone(),
                                                    vm,
                                                    palette,
                                                );
                                            }
                                        }
                                        Some(ChatStatsPayload::Megagroup(summary)) => {
                                            MegagroupStatsBody(summary.clone(), vm, palette);
                                        }
                                        None if inner_state.error.is_none() => {
                                            Text(
                                                "No statistics loaded yet.",
                                                Modifier::empty(),
                                                text_style(
                                                    13.0,
                                                    FontWeight::NORMAL,
                                                    palette.text_secondary,
                                                ),
                                            );
                                        }
                                        None => {}
                                    }
                                },
                            );
                            CrangramVerticalScrollbar(
                                scroll,
                                palette,
                                Modifier::empty()
                                    .align(Alignment::CENTER_END)
                                    .fill_max_height(),
                            );
                        },
                    );
                },
            );
        });
    });
}

#[composable]
fn StatsHeader(
    state: &ChatStatsState,
    on_close: Callback,
    vm: Handle<ChatStatsViewModel>,
    palette: CrangramPalette,
) {
    let title = if state.title.is_empty() {
        "Statistics".to_owned()
    } else {
        format!("{} · Statistics", state.title)
    };
    let period_label = match &state.payload {
        Some(ChatStatsPayload::Broadcast(b)) => Some(format_date_range(b.period)),
        Some(ChatStatsPayload::Megagroup(m)) => Some(format_date_range(m.period)),
        None => None,
    };
    let refresh_chat = state.chat;
    let can_load_revenue = matches!(
        &state.payload,
        Some(ChatStatsPayload::Broadcast(summary))
            if *summary.revenue == crangram_client::ChannelRevenue::Unloaded
    );

    Row(
        Modifier::empty().fill_max_width(),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpaceBetween)
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            let title_inner = title.clone();
            let period_inner = period_label.clone();
            let close_right = on_close.clone();
            Row(
                Modifier::empty().weight(1.0),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    let title_col = title_inner.clone();
                    let period_col = period_inner.clone();
                    VectorIcon(IconKind::Stats, palette.accent_text, 18.0);
                    Column(
                        Modifier::empty().weight(1.0),
                        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(2.0)),
                        move || {
                            TextWithOptions(
                                title_col.clone(),
                                Modifier::empty(),
                                text_style(16.0, FontWeight::BOLD, palette.text_primary),
                                single_line_options(),
                            );
                            if let Some(period) = period_col.clone() {
                                TextWithOptions(
                                    period,
                                    Modifier::empty(),
                                    text_style(11.5, FontWeight::NORMAL, palette.text_secondary),
                                    single_line_options(),
                                );
                            }
                        },
                    );
                },
            );
            Row(
                Modifier::empty(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    if let Some(chat) = refresh_chat {
                        if can_load_revenue {
                            PillButton(
                                "Revenue".into(),
                                palette.surface,
                                palette.accent_text,
                                Modifier::empty().test_tag("stats-revenue"),
                                move || {
                                    vm.get()
                                        .on_revenue(chat, crangram_client::RevenueUnit::Stars);
                                },
                            );
                        }
                        VectorIconButtonWithModifier(
                            IconKind::Refresh,
                            IconButtonSpec::round(palette.surface, palette.text_secondary, 32.0),
                            Modifier::empty().test_tag("chat-stats-refresh"),
                            move || vm.get().on_open(chat),
                        );
                    }
                    let close_btn = close_right.clone();
                    VectorIconButtonWithModifier(
                        IconKind::Close,
                        IconButtonSpec::round(palette.surface, palette.text_secondary, 32.0),
                        Modifier::empty().test_tag("chat-stats-close"),
                        move || close_btn.call(),
                    );
                },
            );
        },
    );
}

#[composable]
fn StatsLoadingRow(label: &str, tag: &str, palette: CrangramPalette) {
    let text = label.to_owned();
    Row(
        Modifier::empty()
            .fill_max_width()
            .padding_vertical(18.0)
            .test_tag(tag),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(10.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            VectorIcon(IconKind::Refresh, palette.accent_text, 16.0);
            Text(
                text.clone(),
                Modifier::empty(),
                text_style(13.0, FontWeight::NORMAL, palette.text_secondary),
            );
        },
    );
}

#[composable]
fn BroadcastStatsBody(
    chat: ChatId,
    summary: BroadcastStatsSummary,
    vm: Handle<ChatStatsViewModel>,
    palette: CrangramPalette,
) {
    ChannelRevenuePanel(chat, *summary.revenue, vm, palette);
    let kpis = [
        ("Followers", summary.followers, "stats-kpi-followers"),
        ("Views / post", summary.views_per_post, "stats-kpi-views"),
        ("Shares / post", summary.shares_per_post, "stats-kpi-shares"),
        (
            "Reactions / post",
            summary.reactions_per_post,
            "stats-kpi-reactions",
        ),
    ];
    FlowRow(
        Modifier::empty().fill_max_width(),
        FlowSpec::new()
            .main_axis_spacing(8.0)
            .cross_axis_spacing(8.0),
        move || {
            for (label, value, tag) in kpis {
                StatsKpiTile(label, value, tag, palette);
            }
        },
    );

    NotificationsPercentCard(summary.enabled_notifications, palette);

    if !summary.graphs.is_empty() {
        SectionHeading("Charts", palette);
        for (idx, card) in summary.graphs.iter().enumerate() {
            let card_owned = card.clone();
            key(idx, move || {
                StatsGraphCardView(
                    card_owned.clone(),
                    format!("stats-graph-{idx}"),
                    format!("stats-load-graph-{idx}"),
                    vm,
                    palette,
                );
            });
        }
    }

    if !summary.recent_posts.is_empty() {
        SectionHeading("Recent Posts", palette);
        for row in summary.recent_posts {
            key((row.is_story, row.message_id), move || {
                RecentPostRow(chat, row, vm, palette);
            });
        }
    }
}

#[composable]
fn ChannelRevenuePanel(
    chat: ChatId,
    revenue: crangram_client::ChannelRevenue,
    vm: Handle<ChatStatsViewModel>,
    palette: CrangramPalette,
) {
    use crangram_client::{ChannelRevenue, RevenueUnit};
    let (label, unit) = match revenue {
        ChannelRevenue::Hidden | ChannelRevenue::Unloaded => return,
        ChannelRevenue::Loading(_) => {
            return StatsLoadingRow("Loading revenue…", "stats-revenue-loading", palette);
        }
        ChannelRevenue::Failed(unit) => {
            Text(
                "Channel revenue is unavailable. Check your access or retry.",
                Modifier::empty().test_tag("stats-revenue-error"),
                text_style(13., FontWeight::NORMAL, palette.text_secondary),
            );
            ("Retry revenue", unit)
        }
        ChannelRevenue::Ready(values) => {
            SectionHeading(
                match values.overall.unit() {
                    RevenueUnit::Stars => "Channel Star revenue",
                    RevenueUnit::Ton => "Channel ad revenue in TON",
                },
                palette,
            );
            for (name, value) in [
                ("Total earned", values.overall),
                ("Current balance", values.current),
                ("Available", values.available),
            ] {
                Text(
                    format!("{name} · {value}"),
                    Modifier::empty(),
                    text_style(15., FontWeight::MEDIUM, palette.text_primary),
                );
            }
            let hint = if values.withdrawal_enabled {
                "Withdrawals enabled".into()
            } else if let Some(at) = values.next_withdrawal_at {
                format!(
                    "Next withdrawal · {}",
                    crate::schedule_picker::delivery_label(at)
                )
            } else {
                "Withdrawals unavailable".into()
            };
            Text(
                hint,
                Modifier::empty().test_tag("stats-revenue-availability"),
                text_style(13., FontWeight::NORMAL, palette.text_secondary),
            );
            ("Refresh revenue", values.overall.unit())
        }
    };
    PillButton(
        label.into(),
        palette.surface,
        palette.accent_text,
        Modifier::empty().fill_max_width().test_tag("stats-revenue"),
        move || vm.get().on_revenue(chat, unit),
    );
    let (switch, other) = match unit {
        RevenueUnit::Stars => ("View ad revenue in TON", RevenueUnit::Ton),
        RevenueUnit::Ton => ("View Star revenue", RevenueUnit::Stars),
    };
    PillButton(
        switch.into(),
        palette.surface,
        palette.accent_text,
        Modifier::empty()
            .fill_max_width()
            .test_tag("stats-revenue-switch"),
        move || vm.get().on_revenue(chat, other),
    );
}

#[composable]
fn MegagroupStatsBody(
    summary: MegagroupStatsSummary,
    vm: Handle<ChatStatsViewModel>,
    palette: CrangramPalette,
) {
    let kpis = [
        ("Members", summary.members, "stats-kpi-members"),
        ("Messages", summary.messages, "stats-kpi-messages"),
        ("Viewers", summary.viewers, "stats-kpi-viewers"),
        ("Posters", summary.posters, "stats-kpi-posters"),
    ];
    FlowRow(
        Modifier::empty().fill_max_width(),
        FlowSpec::new()
            .main_axis_spacing(8.0)
            .cross_axis_spacing(8.0),
        move || {
            for (label, value, tag) in kpis {
                StatsKpiTile(label, value, tag, palette);
            }
        },
    );

    if !summary.graphs.is_empty() {
        SectionHeading("Charts", palette);
        for (idx, card) in summary.graphs.iter().enumerate() {
            let card_owned = card.clone();
            key(idx, move || {
                StatsGraphCardView(
                    card_owned.clone(),
                    format!("stats-graph-{idx}"),
                    format!("stats-load-graph-{idx}"),
                    vm,
                    palette,
                );
            });
        }
    }

    if !summary.top_posters.is_empty() {
        SectionHeading("Top Members", palette);
        for poster in summary.top_posters {
            key(poster.user_id, move || {
                TopPosterRow(poster.clone(), palette);
            });
        }
    }

    if !summary.top_admins.is_empty() {
        SectionHeading("Top Admins", palette);
        for admin in summary.top_admins {
            key(admin.user_id, move || {
                TopAdminRow(admin.clone(), palette);
            });
        }
    }

    if !summary.top_inviters.is_empty() {
        SectionHeading("Top Inviters", palette);
        for inviter in summary.top_inviters {
            key(inviter.user_id, move || {
                TopInviterRow(inviter.clone(), palette);
            });
        }
    }
}

#[composable]
fn MessageStatsPanel(
    chat: ChatId,
    summary: MessageStatsSummary,
    vm: Handle<ChatStatsViewModel>,
    palette: CrangramPalette,
) {
    let msg_id = summary.message_id;
    Column(
        Modifier::empty()
            .fill_max_width()
            .test_tag("stats-message-panel"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
        move || {
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpaceBetween)
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    PillButton(
                        "Back to Overview".to_owned(),
                        palette.surface,
                        palette.text_primary,
                        Modifier::empty().test_tag("stats-message-back"),
                        move || vm.get().on_close_message_stats(),
                    );
                    Text(
                        format!("Post #{msg_id}"),
                        Modifier::empty(),
                        text_style(14.0, FontWeight::BOLD, palette.text_primary),
                    );
                },
            );

            if let Some(err) = summary.error.clone() {
                Text(
                    err,
                    Modifier::empty().test_tag("stats-message-error"),
                    text_style(12.5, FontWeight::MEDIUM, palette.danger_red),
                );
            }

            if summary.loading {
                StatsLoadingRow("Loading post statistics…", "stats-message-loading", palette);
            } else {
                StatsGraphCardView(
                    StatsGraphCard {
                        slot: StatsGraphSlot::MessageViews,
                        title: "Post Views".to_owned(),
                        state: summary.views_graph.clone(),
                    },
                    "stats-graph-msg-views".to_owned(),
                    "stats-load-graph-msg-views".to_owned(),
                    vm,
                    palette,
                );
                StatsGraphCardView(
                    StatsGraphCard {
                        slot: StatsGraphSlot::MessageReactions,
                        title: "Post Reactions".to_owned(),
                        state: summary.reactions_graph.clone(),
                    },
                    "stats-graph-msg-reactions".to_owned(),
                    "stats-load-graph-msg-reactions".to_owned(),
                    vm,
                    palette,
                );
            }

            SectionHeading(
                &format!("Public Forwards ({})", summary.public_forwards_total),
                palette,
            );
            if summary.public_forwards.is_empty() {
                Text(
                    "No public channel forwards recorded.",
                    Modifier::empty(),
                    text_style(12.5, FontWeight::NORMAL, palette.text_secondary),
                );
            } else {
                for (idx, entry) in summary.public_forwards.iter().enumerate() {
                    let row_entry = entry.clone();
                    key((row_entry.chat_id, row_entry.message_id), move || {
                        PublicForwardRow(idx, row_entry.clone(), vm, palette);
                    });
                }
            }

            if summary.next_offset.is_some() {
                let loading_more = summary.loading_more_forwards;
                PillButtonEnabled(
                    if loading_more {
                        "Loading forwards…".to_owned()
                    } else {
                        "Load more forwards".to_owned()
                    },
                    palette.accent_soft,
                    palette.accent_text,
                    !loading_more,
                    Modifier::empty().test_tag("stats-forwards-more"),
                    move || vm.get().on_load_more_forwards(chat, msg_id),
                );
            }
        },
    );
}

#[composable]
fn StatsKpiTile(label: &str, value: StatsMetricValue, tag: &str, palette: CrangramPalette) {
    let title = label.to_owned();
    let current_text = format_metric_number(value.current);
    let delta_text = format_metric_delta(value);
    let delta_color = if value.delta < -f64::EPSILON {
        palette.danger_red
    } else if value.delta > f64::EPSILON {
        palette.accent_text
    } else {
        palette.text_secondary
    };

    Column(
        Modifier::empty()
            .width_in(136.0, 220.0)
            .background(palette.surface)
            .rounded_corners(14.0)
            .border(
                1.0,
                Brush::solid(palette.divider),
                RoundedCornerShape::uniform(14.0),
            )
            .padding_symmetric(12.0, 10.0)
            .test_tag(tag),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(3.0)),
        move || {
            Text(
                title.clone(),
                Modifier::empty(),
                text_style(11.5, FontWeight::MEDIUM, palette.text_secondary),
            );
            Text(
                current_text.clone(),
                Modifier::empty(),
                text_style(18.0, FontWeight::BOLD, palette.text_primary),
            );
            Text(
                delta_text.clone(),
                Modifier::empty(),
                text_style(11.5, FontWeight::MEDIUM, delta_color),
            );
        },
    );
}

#[composable]
fn NotificationsPercentCard(metric: StatsPercentMetric, palette: CrangramPalette) {
    let ratio = (metric.percent as f32 / 100.0).clamp(0.0, 1.0);
    let pct_label = format!("{:.1}%", metric.percent);
    let detail = format!(
        "{} of {} enabled",
        format_metric_number(metric.part),
        format_metric_number(metric.total)
    );
    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface)
            .rounded_corners(14.0)
            .border(
                1.0,
                Brush::solid(palette.divider),
                RoundedCornerShape::uniform(14.0),
            )
            .padding(12.0)
            .test_tag("stats-notifications-bar"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            let pct_row = pct_label.clone();
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpaceBetween)
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    Text(
                        "Enabled Notifications",
                        Modifier::empty(),
                        text_style(13.0, FontWeight::SEMI_BOLD, palette.text_primary),
                    );
                    Text(
                        pct_row.clone(),
                        Modifier::empty(),
                        text_style(13.0, FontWeight::BOLD, palette.accent_text),
                    );
                },
            );
            Canvas(
                Modifier::empty().fill_max_width().height(8.0),
                move |scope| {
                    let size = scope.size();
                    let radii = CornerRadii::uniform(4.0);
                    scope.draw_round_rect(Brush::solid(palette.divider), radii);
                    let fill_w = (size.width * ratio).max(0.0);
                    if fill_w > 0.5 {
                        scope.draw_round_rect_at(
                            Rect::from_size(Size::new(fill_w, size.height)),
                            Brush::solid(palette.accent),
                            radii,
                        );
                    }
                },
            );
            Text(
                detail.clone(),
                Modifier::empty(),
                text_style(11.5, FontWeight::NORMAL, palette.text_secondary),
            );
        },
    );
}

#[composable]
fn StatsGraphCardView(
    card: StatsGraphCard,
    card_tag: String,
    load_tag: String,
    vm: Handle<ChatStatsViewModel>,
    palette: CrangramPalette,
) {
    let slot = card.slot;
    let title = card.title;
    let state = card.state;

    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface)
            .rounded_corners(14.0)
            .border(
                1.0,
                Brush::solid(palette.divider),
                RoundedCornerShape::uniform(14.0),
            )
            .padding(12.0)
            .test_tag(&card_tag),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            Text(
                title.clone(),
                Modifier::empty(),
                text_style(13.5, FontWeight::SEMI_BOLD, palette.text_primary),
            );
            match state.clone() {
                StatsGraphState::Ready { series, .. } => {
                    if series.is_empty() {
                        Text(
                            "No chart samples available.",
                            Modifier::empty(),
                            text_style(12.0, FontWeight::NORMAL, palette.text_secondary),
                        );
                    } else {
                        SparklineChart(series.clone(), palette);
                        FlowRow(
                            Modifier::empty().fill_max_width(),
                            FlowSpec::new()
                                .main_axis_spacing(10.0)
                                .cross_axis_spacing(4.0),
                            move || {
                                for (i, s) in series.iter().enumerate() {
                                    let last = s.values.last().copied().unwrap_or(0.0);
                                    let color = series_color(i, palette);
                                    let summary_text =
                                        format!("{}: {}", s.label, format_metric_number(last));
                                    Text(
                                        summary_text,
                                        Modifier::empty(),
                                        text_style(11.5, FontWeight::MEDIUM, color),
                                    );
                                }
                            },
                        );
                    }
                }
                StatsGraphState::AsyncPending { token, loading } => {
                    let tok = token;
                    PillButtonEnabled(
                        if loading {
                            "Loading graph…".to_owned()
                        } else {
                            "Load graph".to_owned()
                        },
                        palette.accent_soft,
                        palette.accent_text,
                        !loading,
                        Modifier::empty().test_tag(&load_tag),
                        move || vm.get().on_load_async_graph(slot, tok.clone()),
                    );
                }
                StatsGraphState::Unavailable(reason) => {
                    Text(
                        reason,
                        Modifier::empty(),
                        text_style(12.0, FontWeight::NORMAL, palette.text_secondary),
                    );
                }
            }
        },
    );
}

#[composable]
fn SparklineChart(series: Vec<StatsGraphSeries>, palette: CrangramPalette) {
    let series = Arc::new(series);
    Canvas(
        Modifier::empty().fill_max_width().height(64.0),
        move |scope| {
            let size = scope.size();
            if size.width <= 4.0 || size.height <= 4.0 {
                return;
            }
            let (mut min_v, mut max_v) = (f64::INFINITY, f64::NEG_INFINITY);
            for s in series.iter() {
                for &v in &s.values {
                    if v < min_v {
                        min_v = v;
                    }
                    if v > max_v {
                        max_v = v;
                    }
                }
            }
            if !min_v.is_finite() || !max_v.is_finite() {
                return;
            }
            let span = (max_v - min_v).max(1.0);
            let pad_y = 6.0;
            let usable_h = (size.height - pad_y * 2.0).max(1.0);

            for (idx, s) in series.iter().enumerate() {
                let n = s.values.len();
                if n == 0 {
                    continue;
                }
                let mut path = Path::new();
                for (i, &val) in s.values.iter().enumerate() {
                    let x = if n > 1 {
                        size.width * (i as f32 / (n - 1) as f32)
                    } else {
                        size.width * 0.5
                    };
                    let norm = ((val - min_v) / span) as f32;
                    let y = pad_y + usable_h * (1.0 - norm);
                    if i == 0 {
                        path.move_to(Point::new(x, y));
                    } else {
                        path.line_to(Point::new(x, y));
                    }
                }
                let color = series_color(idx, palette);
                scope.draw_path(
                    &path,
                    Brush::solid(color),
                    DrawStyle::Stroke(Stroke {
                        width: 2.0,
                        cap: StrokeCap::Round,
                        join: StrokeJoin::Round,
                    }),
                );
            }
        },
    );
}

#[composable]
fn RecentPostRow(
    chat: ChatId,
    row: PostInteractionRow,
    vm: Handle<ChatStatsViewModel>,
    palette: CrangramPalette,
) {
    let tag = format!("stats-post-{}", row.message_id);
    let open_tag = format!("stats-post-open-{}", row.message_id);
    let title = if row.is_story {
        format!("Story #{}", row.message_id)
    } else {
        format!("Post #{}", row.message_id)
    };
    let counters = format!(
        "{} views · {} forwards · {} reactions",
        row.views, row.forwards, row.reactions
    );

    Row(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface)
            .rounded_corners(12.0)
            .padding_symmetric(12.0, 9.0)
            .test_tag(&tag),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpaceBetween)
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            let t = title.clone();
            let c = counters.clone();
            Column(
                Modifier::empty().weight(1.0),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(2.0)),
                move || {
                    Text(
                        t.clone(),
                        Modifier::empty(),
                        text_style(13.0, FontWeight::SEMI_BOLD, palette.text_primary),
                    );
                    Text(
                        c.clone(),
                        Modifier::empty(),
                        text_style(11.5, FontWeight::NORMAL, palette.text_secondary),
                    );
                },
            );
            if !row.is_story {
                PillButton(
                    "Stats & Forwards".to_owned(),
                    palette.accent_soft,
                    palette.accent_text,
                    Modifier::empty().test_tag(&open_tag),
                    move || vm.get().on_open_message_stats(chat, row.message_id),
                );
            }
        },
    );
}

#[composable]
fn PublicForwardRow(
    idx: usize,
    entry: PublicForwardEntry,
    vm: Handle<ChatStatsViewModel>,
    palette: CrangramPalette,
) {
    let tag = format!("stats-forward-{idx}");
    let subtitle = match (entry.channel_username.as_deref(), entry.views) {
        (Some(un), Some(v)) if !un.is_empty() => format!("@{un} · {v} views"),
        (Some(un), None) if !un.is_empty() => format!("@{un}"),
        (_, Some(v)) => format!("{v} views"),
        _ => format!("Message #{}", entry.message_id),
    };
    let click_entry = entry.clone();
    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface)
            .rounded_corners(12.0)
            .clickable(move |_: Point| vm.get().on_open_forward(&click_entry))
            .padding_symmetric(12.0, 9.0)
            .test_tag(&tag),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(2.0)),
        move || {
            TextWithOptions(
                entry.channel_title.clone(),
                Modifier::empty(),
                text_style(13.0, FontWeight::SEMI_BOLD, palette.text_primary),
                single_line_options(),
            );
            TextWithOptions(
                subtitle.clone(),
                Modifier::empty(),
                text_style(11.5, FontWeight::MEDIUM, palette.accent_text),
                single_line_options(),
            );
            if !entry.snippet.is_empty() {
                TextWithOptions(
                    entry.snippet.clone(),
                    Modifier::empty(),
                    text_style(12.0, FontWeight::NORMAL, palette.text_secondary),
                    single_line_options(),
                );
            }
        },
    );
}

#[composable]
fn TopPosterRow(poster: TopGroupPoster, palette: CrangramPalette) {
    let tag = format!("stats-top-poster-{}", poster.user_id);
    let detail = format!("{} msgs · avg {} chars", poster.messages, poster.avg_chars);
    LeaderboardRow(&poster.display_name, &detail, &tag, palette);
}

#[composable]
fn TopAdminRow(admin: TopGroupAdmin, palette: CrangramPalette) {
    let tag = format!("stats-top-admin-{}", admin.user_id);
    let detail = format!(
        "{} deleted · {} kicked · {} banned",
        admin.deleted, admin.kicked, admin.banned
    );
    LeaderboardRow(&admin.display_name, &detail, &tag, palette);
}

#[composable]
fn TopInviterRow(inviter: TopGroupInviter, palette: CrangramPalette) {
    let tag = format!("stats-top-inviter-{}", inviter.user_id);
    let detail = format!("{} invitations", inviter.invitations);
    LeaderboardRow(&inviter.display_name, &detail, &tag, palette);
}

#[composable]
fn LeaderboardRow(name: &str, detail: &str, tag: &str, palette: CrangramPalette) {
    let n = name.to_owned();
    let d = detail.to_owned();
    Row(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface)
            .rounded_corners(12.0)
            .padding_symmetric(12.0, 8.0)
            .test_tag(tag),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpaceBetween)
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            TextWithOptions(
                n.clone(),
                Modifier::empty().weight(1.0),
                text_style(13.0, FontWeight::SEMI_BOLD, palette.text_primary),
                single_line_options(),
            );
            Text(
                d.clone(),
                Modifier::empty(),
                text_style(11.5, FontWeight::NORMAL, palette.text_secondary),
            );
        },
    );
}

#[composable]
fn SectionHeading(label: &str, palette: CrangramPalette) {
    let title = label.to_owned();
    Text(
        title,
        Modifier::empty().padding_each(2.0, 4.0, 0.0, 0.0),
        text_style(13.0, FontWeight::BOLD, palette.text_secondary),
    );
}

fn series_color(index: usize, palette: CrangramPalette) -> Color {
    match index % 4 {
        0 => palette.accent,
        1 => Color::from_rgba_u8(52, 199, 89, 255),
        2 => Color::from_rgba_u8(255, 159, 10, 255),
        _ => Color::from_rgba_u8(191, 90, 242, 255),
    }
}

fn format_metric_number(v: f64) -> String {
    let abs = v.abs();
    if abs >= 1_000_000.0 {
        format!("{:.1}M", v / 1_000_000.0)
    } else if abs >= 10_000.0 {
        format!("{:.1}K", v / 1_000.0)
    } else if (v - v.round()).abs() < 0.05 {
        format!("{:.0}", v.round())
    } else {
        format!("{v:.1}")
    }
}

fn format_metric_delta(m: StatsMetricValue) -> String {
    let sign = if m.delta > f64::EPSILON { "+" } else { "" };
    let base = format!("{sign}{}", format_metric_number(m.delta));
    match m.percent_change {
        Some(pct) => format!("{base} ({sign}{pct:.1}%)"),
        None => base,
    }
}

fn format_date_range(range: StatsDateRange) -> String {
    if range.min_date <= 0 || range.max_date <= 0 {
        return "Reporting window".to_owned();
    }
    let days = ((range.max_date - range.min_date).max(0) / 86_400).max(1);
    format!("Last {days} days")
}
