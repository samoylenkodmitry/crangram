// Liquid Glass dialogs for permission-aware chat history deletion (all or UTC date range)
// and per-chat / account-default automatic message deletion timers.

use crangram_client::{
    AUTO_DELETE_PRESETS, ChatId, ClientCommand, HistoryCleanupCapabilities, HistoryDay,
    HistoryDeleteAudience, HistoryDeleteRequest, HistoryDeleteScope, SearchDates,
    format_auto_delete_ttl, schedule_now,
};
use cranpose::{
    liquid::{CalendarDate, LiquidTheme},
    prelude::{
        Column, ColumnSpec, LinearArrangement, Modifier, Point, Row, RowSpec, Text,
        TextWithOptions, VerticalAlignment, composable, rememberMutableStateOf,
    },
    text::FontWeight,
    widgets::{CircularProgressIndicator, FlowRow, FlowSpec},
};
use cranpose_coroflow::{Handle, StateFlowCollect};

use crate::{
    data::AppServices,
    icons::{IconButtonSpec, IconKind, VectorIcon, VectorIconButtonWithModifier},
    list_actions::ActionDialog,
    schedule_picker::DayPicker,
    theme::{CrangramPalette, text_style},
    widgets::{Callback, PillButton, PillButtonEnabled, glass_modal_modifier, single_line_options},
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum DeleteScopeMode {
    All,
    Range,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DateBound {
    From,
    Through,
}

fn format_day(day: HistoryDay) -> String {
    let d = CalendarDate::from_unix_days(day.unix_days());
    format!("{:04}-{:02}-{:02}", d.year, d.month, d.day)
}

fn relative_range(days_back: i64) -> SearchDates {
    let Some(today) = HistoryDay::from_unix_seconds(schedule_now()) else {
        return SearchDates::default();
    };
    let start = HistoryDay::from_unix_days((today.unix_days() - days_back).max(0));
    SearchDates {
        from: start,
        through: Some(today),
    }
}

#[composable]
pub(crate) fn HistoryCleanupDialog(
    chat: ChatId,
    title: String,
    caps: HistoryCleanupCapabilities,
    services: Handle<AppServices>,
    palette: CrangramPalette,
    on_close: Callback,
) {
    let scope_mode = rememberMutableStateOf(|| DeleteScopeMode::All);
    let dates = rememberMutableStateOf(SearchDates::default);
    let picking_bound = rememberMutableStateOf(|| None::<DateBound>);
    let revoke_everyone = rememberMutableStateOf(|| false);

    let current_dates = dates.get();
    if let Some(edge) = picking_bound.get() {
        let (initial_day, picker_title) = match edge {
            DateBound::From => (
                current_dates.from.or(current_dates.through),
                "Delete from date (UTC)",
            ),
            DateBound::Through => (
                current_dates.through.or(current_dates.from),
                "Delete through date (UTC)",
            ),
        };
        if let Some(initial) = initial_day.or_else(|| HistoryDay::from_unix_seconds(schedule_now()))
        {
            DayPicker(
                None,
                initial,
                palette,
                picker_title,
                "Choose",
                move || picking_bound.set(None),
                move |day| {
                    dates.set(match edge {
                        DateBound::From => SearchDates {
                            from: Some(day),
                            ..current_dates
                        },
                        DateBound::Through => SearchDates {
                            through: Some(day),
                            ..current_dates
                        },
                    });
                    picking_bound.set(None);
                },
            );
            return;
        }
    }

    let close_bg = on_close.clone();
    ActionDialog(close_bg, move |place| {
        let mode = if caps.can_delete_date_range {
            scope_mode.get()
        } else {
            DeleteScopeMode::All
        };
        let current_dates = dates.get();
        let show_revoke = caps.can_revoke_for_everyone
            && !(matches!(chat, ChatId::Secret(_)) && matches!(mode, DeleteScopeMode::Range));
        let revoke = show_revoke && revoke_everyone.get();
        let range_valid = !current_dates.is_empty() && current_dates.valid();
        let can_confirm = matches!(mode, DeleteScopeMode::All) || range_valid;
        let peer_label = title.clone();
        let close_hdr = on_close.clone();
        let close_cancel = on_close.clone();
        let close_confirm = on_close.clone();

        LiquidTheme(palette.liquid_theme(), move || {
            let peer_label = peer_label.clone();
            let close_hdr = close_hdr.clone();
            let close_cancel = close_cancel.clone();
            let close_confirm = close_confirm.clone();
            Column(
                glass_modal_modifier(
                    place.padding(10.0).width_in(0.0, 420.0).fill_max_width(),
                    22.0,
                    palette,
                )
                .clickable(|_: Point| {})
                .padding(14.0)
                .test_tag("history-cleanup-dialog"),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
                move || {
                    let close_btn = close_hdr.clone();
                    Row(
                        Modifier::empty().fill_max_width(),
                        RowSpec::new()
                            .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                            .vertical_alignment(VerticalAlignment::CenterVertically),
                        move || {
                            TextWithOptions(
                                "Clear chat history".to_owned(),
                                Modifier::empty().weight(1.0),
                                text_style(16.5, FontWeight::SEMI_BOLD, palette.text_primary),
                                single_line_options(),
                            );
                            let close_cb = close_btn.clone();
                            VectorIconButtonWithModifier(
                                IconKind::Close,
                                IconButtonSpec::round(
                                    palette.surface,
                                    palette.text_secondary,
                                    30.0,
                                ),
                                Modifier::empty().test_tag("history-cleanup-close"),
                                move || close_cb.call(),
                            );
                        },
                    );

                    if caps.can_delete_date_range {
                        Row(
                            Modifier::empty().fill_max_width(),
                            RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(6.0)),
                            move || {
                                let all_selected = matches!(mode, DeleteScopeMode::All);
                                PillButton(
                                    "All history".to_owned(),
                                    if all_selected {
                                        palette.accent
                                    } else {
                                        palette.surface
                                    },
                                    if all_selected {
                                        palette.text_on_accent
                                    } else {
                                        palette.text_primary
                                    },
                                    Modifier::empty()
                                        .weight(1.0)
                                        .test_tag("history-delete-scope-all"),
                                    move || scope_mode.set(DeleteScopeMode::All),
                                );
                                PillButton(
                                    "Date range".to_owned(),
                                    if !all_selected {
                                        palette.accent
                                    } else {
                                        palette.surface
                                    },
                                    if !all_selected {
                                        palette.text_on_accent
                                    } else {
                                        palette.text_primary
                                    },
                                    Modifier::empty()
                                        .weight(1.0)
                                        .test_tag("history-delete-scope-range"),
                                    move || scope_mode.set(DeleteScopeMode::Range),
                                );
                            },
                        );
                    } else {
                        Text(
                            "Clears loaded channel/group history up to the latest message.",
                            Modifier::empty().test_tag("history-delete-channel-note"),
                            text_style(12.0, FontWeight::NORMAL, palette.text_secondary),
                        );
                    }

                    if matches!(mode, DeleteScopeMode::Range) {
                        FlowRow(
                            Modifier::empty().fill_max_width(),
                            FlowSpec::new()
                                .main_axis_spacing(6.0)
                                .cross_axis_spacing(6.0),
                            move || {
                                PillButton(
                                    "Today".to_owned(),
                                    palette.surface,
                                    palette.accent_text,
                                    Modifier::empty().test_tag("history-delete-preset-today"),
                                    move || dates.set(relative_range(0)),
                                );
                                PillButton(
                                    "Last 7 days".to_owned(),
                                    palette.surface,
                                    palette.accent_text,
                                    Modifier::empty().test_tag("history-delete-preset-7d"),
                                    move || dates.set(relative_range(6)),
                                );
                                PillButton(
                                    "Last 30 days".to_owned(),
                                    palette.surface,
                                    palette.accent_text,
                                    Modifier::empty().test_tag("history-delete-preset-30d"),
                                    move || dates.set(relative_range(29)),
                                );
                            },
                        );

                        for (edge, label, tag, value) in [
                            (
                                DateBound::From,
                                "From",
                                "history-delete-from",
                                current_dates.from,
                            ),
                            (
                                DateBound::Through,
                                "Through",
                                "history-delete-through",
                                current_dates.through,
                            ),
                        ] {
                            Row(
                                Modifier::empty().fill_max_width(),
                                RowSpec::new()
                                    .horizontal_arrangement(LinearArrangement::SpacedBy(6.0)),
                                move || {
                                    PillButton(
                                        format!(
                                            "{label}: {}",
                                            value.map_or_else(|| "any day".to_owned(), format_day)
                                        ),
                                        palette.surface,
                                        palette.text_primary,
                                        Modifier::empty().weight(1.0).test_tag(tag),
                                        move || picking_bound.set(Some(edge)),
                                    );
                                    if value.is_some() {
                                        PillButton(
                                            "Clear".to_owned(),
                                            palette.surface,
                                            palette.accent_text,
                                            Modifier::empty().test_tag(format!("{tag}-clear")),
                                            move || {
                                                dates.set(match edge {
                                                    DateBound::From => SearchDates {
                                                        from: None,
                                                        ..current_dates
                                                    },
                                                    DateBound::Through => SearchDates {
                                                        through: None,
                                                        ..current_dates
                                                    },
                                                });
                                            },
                                        );
                                    }
                                },
                            );
                        }

                        if !range_valid {
                            let hint = if current_dates.is_empty() {
                                "Pick a start date, end date, or quick range."
                            } else {
                                "Start date must be on or before end date."
                            };
                            Text(
                                hint,
                                Modifier::empty().test_tag("history-delete-range-error"),
                                text_style(12.0, FontWeight::MEDIUM, palette.danger_red),
                            );
                        }
                    }

                    if show_revoke {
                        let revoke_label = if matches!(chat, ChatId::User(_)) {
                            format!(
                                "{} Also delete for {peer_label}",
                                if revoke { "✓" } else { "○" }
                            )
                        } else {
                            format!(
                                "{} Also delete for everyone",
                                if revoke { "✓" } else { "○" }
                            )
                        };
                        PillButton(
                            revoke_label,
                            if revoke {
                                palette.danger_soft
                            } else {
                                palette.surface
                            },
                            if revoke {
                                palette.danger_red
                            } else {
                                palette.text_primary
                            },
                            Modifier::empty()
                                .fill_max_width()
                                .test_tag("history-delete-revoke-toggle"),
                            move || revoke_everyone.set(!revoke_everyone.get_non_reactive()),
                        );
                    }

                    let close_no = close_cancel.clone();
                    let close_yes = close_confirm.clone();
                    Row(
                        Modifier::empty().fill_max_width(),
                        RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(8.0)),
                        move || {
                            let close_no = close_no.clone();
                            let close_yes = close_yes.clone();
                            PillButton(
                                "Cancel".to_owned(),
                                palette.surface,
                                palette.text_secondary,
                                Modifier::empty()
                                    .weight(1.0)
                                    .test_tag("history-delete-cancel"),
                                move || close_no.call(),
                            );
                            let confirm_label = if matches!(mode, DeleteScopeMode::Range) {
                                "Delete range".to_owned()
                            } else {
                                "Confirm clear".to_owned()
                            };
                            PillButtonEnabled(
                                confirm_label,
                                palette.danger_red,
                                palette.text_on_accent,
                                can_confirm,
                                Modifier::empty().weight(1.0).test_tag("info-clear-confirm"),
                                move || {
                                    let scope = match mode {
                                        DeleteScopeMode::All => HistoryDeleteScope::All,
                                        DeleteScopeMode::Range => {
                                            HistoryDeleteScope::DateRange(current_dates)
                                        }
                                    };
                                    let audience = if revoke {
                                        HistoryDeleteAudience::Everyone
                                    } else {
                                        HistoryDeleteAudience::SelfOnly
                                    };
                                    if matches!(scope, HistoryDeleteScope::All)
                                        && matches!(audience, HistoryDeleteAudience::SelfOnly)
                                    {
                                        services
                                            .get()
                                            .telegram
                                            .dispatch(ClientCommand::ClearChatHistory(chat));
                                    } else {
                                        services.get().telegram.dispatch(
                                            ClientCommand::DeleteChatHistory(
                                                HistoryDeleteRequest {
                                                    chat,
                                                    scope,
                                                    audience,
                                                },
                                            ),
                                        );
                                    }
                                    close_yes.call();
                                },
                            );
                        },
                    );
                },
            );
        });
    });
}

#[composable]
pub(crate) fn AutoDeleteTimerDialog(
    chat: ChatId,
    current_ttl: i32,
    services: Handle<AppServices>,
    palette: CrangramPalette,
    on_close: Callback,
) {
    let close_bg = on_close.clone();
    ActionDialog(close_bg, move |place| {
        let close_hdr = on_close.clone();
        let close_row = on_close.clone();
        LiquidTheme(palette.liquid_theme(), move || {
            let close_hdr = close_hdr.clone();
            let close_row = close_row.clone();
            Column(
                glass_modal_modifier(
                    place.padding(10.0).width_in(0.0, 380.0).fill_max_width(),
                    22.0,
                    palette,
                )
                .clickable(|_: Point| {})
                .padding(14.0)
                .test_tag("auto-delete-dialog"),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
                move || {
                    let close_btn = close_hdr.clone();
                    Row(
                        Modifier::empty().fill_max_width(),
                        RowSpec::new()
                            .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                            .vertical_alignment(VerticalAlignment::CenterVertically),
                        move || {
                            TextWithOptions(
                                "Auto-delete messages".to_owned(),
                                Modifier::empty().weight(1.0),
                                text_style(16.5, FontWeight::SEMI_BOLD, palette.text_primary),
                                single_line_options(),
                            );
                            let close_cb = close_btn.clone();
                            VectorIconButtonWithModifier(
                                IconKind::Close,
                                IconButtonSpec::round(
                                    palette.surface,
                                    palette.text_secondary,
                                    30.0,
                                ),
                                Modifier::empty().test_tag("auto-delete-close"),
                                move || close_cb.call(),
                            );
                        },
                    );
                    Text(
                        "New messages sent in this chat will be deleted automatically after the selected time.",
                        Modifier::empty(),
                        text_style(12.0, FontWeight::NORMAL, palette.text_secondary),
                    );
                    for &(period, label) in AUTO_DELETE_PRESETS {
                        let active = current_ttl == period;
                        let close_opt = close_row.clone();
                        PillButton(
                            if active {
                                format!("✓ {label}")
                            } else {
                                label.to_owned()
                            },
                            if active {
                                palette.accent_soft
                            } else {
                                palette.surface
                            },
                            if active {
                                palette.accent_text
                            } else {
                                palette.text_primary
                            },
                            Modifier::empty()
                                .fill_max_width()
                                .test_tag(format!("auto-delete-opt-{period}")),
                            move || {
                                services
                                    .get()
                                    .telegram
                                    .dispatch(ClientCommand::SetChatHistoryTtl { chat, period });
                                close_opt.call();
                            },
                        );
                    }
                },
            );
        });
    });
}

#[composable]
pub(crate) fn AutoDeleteDefaultsCard(services: Handle<AppServices>, palette: CrangramPalette) {
    let expanded = rememberMutableStateOf(|| false);
    let state = services
        .get()
        .telegram
        .default_history_ttl()
        .collectAsStateWithLifecycle()
        .get();
    let is_open = expanded.get();
    let current_label = if state.loaded {
        format_auto_delete_ttl(state.period)
    } else if state.loading {
        "Loading…".to_owned()
    } else {
        "Manage".to_owned()
    };

    Column(
        glass_modal_modifier(Modifier::empty().fill_max_width(), 18.0, palette).padding(12.0),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            let loaded = state.loaded;
            let loading = state.loading;
            let label = current_label.clone();
            Row(
                Modifier::empty()
                    .fill_max_width()
                    .clickable(move |_: Point| {
                        let next = !expanded.get_non_reactive();
                        expanded.set(next);
                        if next && !loaded && !loading {
                            services
                                .get()
                                .telegram
                                .dispatch(ClientCommand::LoadDefaultHistoryTtl);
                        }
                    })
                    .test_tag("settings-auto-delete-toggle"),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpaceBetween)
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    Text(
                        "Auto-Delete Messages",
                        Modifier::empty(),
                        text_style(13.5, FontWeight::SEMI_BOLD, palette.text_primary),
                    );
                    Text(
                        label.clone(),
                        Modifier::empty().test_tag("settings-auto-delete-value"),
                        text_style(12.0, FontWeight::SEMI_BOLD, palette.accent_text),
                    );
                },
            );
            if !is_open {
                return;
            }
            Text(
                "Default auto-delete timer for new chats you start.",
                Modifier::empty(),
                text_style(11.5, FontWeight::NORMAL, palette.text_secondary),
            );
            if state.loading {
                Row(
                    Modifier::empty().fill_max_width(),
                    RowSpec::new()
                        .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                        .vertical_alignment(VerticalAlignment::CenterVertically),
                    move || {
                        CircularProgressIndicator(
                            Modifier::empty().size_points(14.0, 14.0),
                            palette.accent,
                            2.0,
                        );
                        Text(
                            "Syncing auto-delete setting…",
                            Modifier::empty(),
                            text_style(12.0, FontWeight::MEDIUM, palette.text_muted),
                        );
                    },
                );
            }
            if let Some(err) = state.error.clone() {
                Row(
                    Modifier::empty()
                        .fill_max_width()
                        .background(palette.danger_soft)
                        .rounded_corners(12.0)
                        .padding_symmetric(10.0, 6.0),
                    RowSpec::new()
                        .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                        .vertical_alignment(VerticalAlignment::CenterVertically),
                    move || {
                        VectorIcon(IconKind::Alert, palette.danger_red, 14.0);
                        Text(
                            err.clone(),
                            Modifier::empty()
                                .weight(1.0)
                                .test_tag("settings-auto-delete-error"),
                            text_style(11.5, FontWeight::MEDIUM, palette.text_primary),
                        );
                        PillButton(
                            "Retry".to_owned(),
                            palette.surface,
                            palette.accent_text,
                            Modifier::empty().test_tag("settings-auto-delete-retry"),
                            move || {
                                services
                                    .get()
                                    .telegram
                                    .dispatch(ClientCommand::LoadDefaultHistoryTtl);
                            },
                        );
                    },
                );
            }
            let current_period = state.period;
            FlowRow(
                Modifier::empty().fill_max_width(),
                FlowSpec::new()
                    .main_axis_spacing(6.0)
                    .cross_axis_spacing(6.0),
                move || {
                    for &(period, label) in AUTO_DELETE_PRESETS {
                        let active = state.loaded && current_period == period;
                        PillButtonEnabled(
                            if active {
                                format!("✓ {label}")
                            } else {
                                label.to_owned()
                            },
                            if active {
                                palette.accent_soft
                            } else {
                                palette.surface
                            },
                            if active {
                                palette.accent_text
                            } else {
                                palette.text_primary
                            },
                            !state.loading,
                            Modifier::empty()
                                .test_tag(format!("settings-auto-delete-opt-{period}")),
                            move || {
                                services
                                    .get()
                                    .telegram
                                    .dispatch(ClientCommand::SetDefaultHistoryTtl(period));
                            },
                        );
                    }
                },
            );
        },
    );
}
