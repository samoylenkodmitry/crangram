//! Liquid Glass channel/supergroup admin event log, moderation event filters,
//! `max_id` pagination, and Aggressive Anti-Spam controls (`G07`).

use crangram_client::{AdminLogCategory, AdminLogEntry, AdminLogFilter, AdminLogState, ChatId};
use cranpose::{
    liquid::LiquidTheme,
    prelude::{
        Alignment, Box, BoxSpec, Column, ColumnSpec, LinearArrangement, Modifier, Point, Row,
        RowSpec, ScrollState, Text, TextFieldState, TextWithOptions, VerticalAlignment, composable,
        key, remember,
    },
    text::FontWeight,
    widgets::{FlowRow, FlowSpec},
};
use cranpose_coroflow::{Handle, StateFlowCollect};

use crate::{
    icons::{IconButtonSpec, IconKind, VectorIcon, VectorIconButtonWithModifier},
    presentation::AdminLogViewModel,
    quiet_tap::QuietTap as _,
    theme::{CrangramPalette, text_style},
    widgets::{
        Callback, InputFieldSpec, PillButtonEnabled, StyledTextField, glass_modal_modifier,
        single_line_options,
    },
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum ChipTone {
    Active,
    Idle,
}

#[composable]
pub(crate) fn AdminLogDialog(vm: Handle<AdminLogViewModel>, palette: CrangramPalette) {
    let state = vm.get().state().collectAsStateWithLifecycle().get();
    let Some(chat) = state.chat else {
        return;
    };
    let on_close = Callback::new(move || vm.get().on_close());
    let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);

    crate::list_actions::ActionDialog(on_close.clone(), move |place| {
        let state = state.clone();
        let on_close = on_close.clone();
        LiquidTheme(palette.liquid_theme(), move || {
            let state = state.clone();
            let close_outer = on_close.clone();

            Column(
                glass_modal_modifier(
                    place.padding(10.0).width_in(320.0, 520.0).fill_max_width(),
                    22.0,
                    palette,
                )
                .keep_taps()
                .height_in(300.0, 650.0)
                .padding(16.0)
                .test_tag("admin-log-dialog"),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
                move || {
                    let close_hdr = close_outer.clone();
                    Row(
                        Modifier::empty().fill_max_width(),
                        RowSpec::new()
                            .horizontal_arrangement(LinearArrangement::SpaceBetween)
                            .vertical_alignment(VerticalAlignment::CenterVertically),
                        move || {
                            Row(
                                Modifier::empty(),
                                RowSpec::new()
                                    .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                                    .vertical_alignment(VerticalAlignment::CenterVertically),
                                move || {
                                    VectorIcon(IconKind::Shield, palette.accent_text, 18.0);
                                    Text(
                                        "Recent Admin Actions",
                                        Modifier::empty(),
                                        text_style(16.0, FontWeight::BOLD, palette.text_primary),
                                    );
                                },
                            );
                            let close_btn = close_hdr.clone();
                            VectorIconButtonWithModifier(
                                IconKind::Close,
                                IconButtonSpec::round(
                                    palette.surface,
                                    palette.text_secondary,
                                    32.0,
                                ),
                                Modifier::empty().test_tag("admin-log-close"),
                                move || close_btn.call(),
                            );
                        },
                    );

                    if let Some(err) = state.error.clone() {
                        Text(
                            err,
                            Modifier::empty().test_tag("admin-log-error"),
                            text_style(12.0, FontWeight::MEDIUM, palette.danger_red),
                        );
                    }
                    if let Some(msg) = state.status_message.clone() {
                        Text(
                            msg,
                            Modifier::empty().test_tag("admin-log-status"),
                            text_style(12.0, FontWeight::MEDIUM, palette.accent_text),
                        );
                    }

                    if !state.loaded {
                        Row(
                            Modifier::empty()
                                .fill_max_width()
                                .padding_vertical(20.0)
                                .test_tag("admin-log-loading"),
                            RowSpec::new()
                                .horizontal_arrangement(LinearArrangement::SpacedBy(10.0))
                                .vertical_alignment(VerticalAlignment::CenterVertically),
                            move || {
                                if state.loading {
                                    VectorIcon(IconKind::Refresh, palette.accent_text, 16.0);
                                }
                                Text(
                                    if state.loading {
                                        "Loading recent admin actions…"
                                    } else {
                                        "Admin log unavailable — retry after reconnecting."
                                    },
                                    Modifier::empty(),
                                    text_style(13.0, FontWeight::NORMAL, palette.text_secondary),
                                );
                            },
                        );
                    } else {
                        let loaded_state = state.clone();
                        key(chat, move || {
                            LoadedAdminLogBody(chat, loaded_state.clone(), scroll, vm, palette);
                        });
                    }
                },
            );
        });
    });
}

#[composable]
fn LoadedAdminLogBody(
    chat: ChatId,
    state: AdminLogState,
    scroll: ScrollState,
    vm: Handle<AdminLogViewModel>,
    palette: CrangramPalette,
) {
    let initial_query = state.query.clone();
    let query_field = remember(|| TextFieldState::new(initial_query)).with(|s| *s);
    let query_now = query_field.text();
    let active_filter = state.filter;
    let selected_admins = state.selected_admin_ids.clone();

    Column(
        Modifier::empty()
            .fill_max_width()
            .weight(1.0)
            .vertical_scroll(scroll, false),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
        move || {
            let state = state.clone();
            let q_submit = query_now.clone();
            let q_chips = query_now.clone();
            let q_actors = query_now.clone();
            let sel_submit = selected_admins.clone();
            let sel_chips = selected_admins.clone();
            let sel_actors = selected_admins.clone();

            if !state.is_broadcast {
                let can_toggle = state.can_manage_antispam && !state.busy;
                let enabled_now = state.antispam_enabled;
                Row(
                    Modifier::empty()
                        .fill_max_width()
                        .background(palette.surface_elevated)
                        .rounded_corners(12.0)
                        .padding_symmetric(12.0, 10.0),
                    RowSpec::new()
                        .horizontal_arrangement(LinearArrangement::SpaceBetween)
                        .vertical_alignment(VerticalAlignment::CenterVertically),
                    move || {
                        Column(
                            Modifier::empty().weight(1.0),
                            ColumnSpec::new()
                                .vertical_arrangement(LinearArrangement::SpacedBy(2.0)),
                            move || {
                                Text(
                                    "Aggressive Anti-Spam",
                                    Modifier::empty(),
                                    text_style(13.5, FontWeight::SEMI_BOLD, palette.text_primary),
                                );
                                Text(
                                    if state.can_manage_antispam {
                                        "Automatically remove spam messages using Telegram filters."
                                    } else {
                                        "Read-only: requires admin rights to change anti-spam."
                                    },
                                    Modifier::empty(),
                                    text_style(11.5, FontWeight::NORMAL, palette.text_muted),
                                );
                            },
                        );
                        PillButtonEnabled(
                            if enabled_now { "On" } else { "Off" }.to_owned(),
                            if enabled_now {
                                palette.accent
                            } else {
                                palette.surface
                            },
                            if enabled_now {
                                palette.text_on_accent
                            } else {
                                palette.text_primary
                            },
                            can_toggle,
                            Modifier::empty().test_tag("admin-log-antispam-toggle"),
                            move || {
                                if enabled_now {
                                    vm.get().on_disable_antispam(chat);
                                } else {
                                    vm.get().on_enable_antispam(chat);
                                }
                            },
                        );
                    },
                );
            }

            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    let q_go = q_submit.clone();
                    let admins_go = sel_submit.clone();
                    StyledTextField(
                        query_field,
                        InputFieldSpec::single_line("Filter log events by text"),
                        Modifier::empty()
                            .weight(1.0)
                            .test_tag("admin-log-search-input"),
                        palette,
                    );
                    PillButtonEnabled(
                        "Filter".to_owned(),
                        palette.accent,
                        palette.text_on_accent,
                        !state.loading,
                        Modifier::empty().test_tag("admin-log-search-submit"),
                        move || {
                            vm.get().on_open_or_filter(
                                chat,
                                q_go.clone(),
                                active_filter,
                                admins_go.clone(),
                            );
                        },
                    );
                },
            );

            FilterPresetRow(chat, active_filter, q_chips, sel_chips, vm, palette);

            if !state.actors.is_empty() {
                let actors = state.actors.clone();
                FlowRow(
                    Modifier::empty().fill_max_width(),
                    FlowSpec::new()
                        .main_axis_spacing(6.0)
                        .cross_axis_spacing(6.0),
                    move || {
                        let q_all = q_actors.clone();
                        FilterChip(
                            "All Admins",
                            if sel_actors.is_empty() {
                                ChipTone::Active
                            } else {
                                ChipTone::Idle
                            },
                            "admin-log-actor-all",
                            palette,
                            Callback::new(move || {
                                vm.get().on_open_or_filter(
                                    chat,
                                    q_all.clone(),
                                    active_filter,
                                    Vec::new(),
                                );
                            }),
                        );
                        for actor in actors.iter().cloned() {
                            let uid = actor.user_id;
                            let selected = sel_actors.contains(&uid);
                            let q_one = q_actors.clone();
                            let tag = format!("admin-log-actor-{uid}");
                            FilterChipOwned(
                                actor.name,
                                if selected {
                                    ChipTone::Active
                                } else {
                                    ChipTone::Idle
                                },
                                tag,
                                palette,
                                Callback::new(move || {
                                    let next = if selected { Vec::new() } else { vec![uid] };
                                    vm.get().on_open_or_filter(
                                        chat,
                                        q_one.clone(),
                                        active_filter,
                                        next,
                                    );
                                }),
                            );
                        }
                    },
                );
            }

            if state.events.is_empty() {
                Text(
                    "No admin log events match this filter.",
                    Modifier::empty().test_tag("admin-log-empty"),
                    text_style(13.0, FontWeight::NORMAL, palette.text_muted),
                );
            } else {
                let can_report = state.can_manage_antispam && !state.busy;
                for entry in state.events.iter().cloned() {
                    key(entry.id, move || {
                        EventRow(chat, entry.clone(), can_report, vm, palette);
                    });
                }
            }

            if state.has_more {
                let loading_more = state.loading_more;
                PillButtonEnabled(
                    if loading_more {
                        "Loading older events…"
                    } else {
                        "Load older events"
                    }
                    .to_owned(),
                    palette.surface,
                    palette.accent_text,
                    !loading_more,
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag("admin-log-load-more"),
                    move || vm.get().on_load_more(chat),
                );
            }
        },
    );
}

#[composable]
fn FilterPresetRow(
    chat: ChatId,
    active_filter: AdminLogFilter,
    query: String,
    selected_admins: Vec<i64>,
    vm: Handle<AdminLogViewModel>,
    palette: CrangramPalette,
) {
    let presets: [(&'static str, &'static str, AdminLogFilter); 5] = [
        ("All Events", "admin-log-filter-all", AdminLogFilter::all()),
        (
            "Restrictions",
            "admin-log-filter-bans",
            AdminLogFilter {
                ban: true,
                unban: true,
                kick: true,
                unkick: true,
                ..empty_filter()
            },
        ),
        (
            "Admins",
            "admin-log-filter-admins",
            AdminLogFilter {
                promote: true,
                demote: true,
                edit_rank: true,
                ..empty_filter()
            },
        ),
        (
            "Messages",
            "admin-log-filter-messages",
            AdminLogFilter {
                edit: true,
                delete: true,
                pinned: true,
                ..empty_filter()
            },
        ),
        (
            "Settings",
            "admin-log-filter-settings",
            AdminLogFilter {
                info: true,
                settings: true,
                invites: true,
                forums: true,
                ..empty_filter()
            },
        ),
    ];

    FlowRow(
        Modifier::empty().fill_max_width(),
        FlowSpec::new()
            .main_axis_spacing(6.0)
            .cross_axis_spacing(6.0),
        move || {
            for (label, tag, preset) in presets {
                let q = query.clone();
                let admins = selected_admins.clone();
                FilterChip(
                    label,
                    if active_filter == preset {
                        ChipTone::Active
                    } else {
                        ChipTone::Idle
                    },
                    tag,
                    palette,
                    Callback::new(move || {
                        vm.get()
                            .on_open_or_filter(chat, q.clone(), preset, admins.clone());
                    }),
                );
            }
        },
    );
}

#[composable]
fn EventRow(
    chat: ChatId,
    entry: AdminLogEntry,
    can_report: bool,
    vm: Handle<AdminLogViewModel>,
    palette: CrangramPalette,
) {
    let badge = category_label(entry.category);
    let event_id = entry.id;
    let deleted_msg_id = entry.deleted_message_id;
    let reported = entry.false_positive_reported;

    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface_elevated)
            .rounded_corners(12.0)
            .padding(10.0)
            .test_tag(format!("admin-log-event-{event_id}")),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(4.0)),
        move || {
            let actor = entry.actor_name.clone();
            let headline = entry.summary.clone();
            let detail = entry.detail.clone();
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpaceBetween)
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    TextWithOptions(
                        actor.clone(),
                        Modifier::empty().weight(1.0),
                        text_style(13.0, FontWeight::SEMI_BOLD, palette.text_primary),
                        single_line_options(),
                    );
                    Text(
                        badge,
                        Modifier::empty(),
                        text_style(11.0, FontWeight::SEMI_BOLD, palette.accent_text),
                    );
                },
            );
            Text(
                headline,
                Modifier::empty(),
                text_style(12.5, FontWeight::MEDIUM, palette.text_secondary),
            );
            if let Some(body) = detail {
                Text(
                    body,
                    Modifier::empty(),
                    text_style(12.0, FontWeight::NORMAL, palette.text_muted),
                );
            }
            if let Some(msg_id) = deleted_msg_id {
                if reported {
                    Text(
                        "Reported as anti-spam false positive",
                        Modifier::empty().test_tag(format!("admin-log-fp-reported-{msg_id}")),
                        text_style(11.5, FontWeight::SEMI_BOLD, palette.secret_text),
                    );
                } else {
                    PillButtonEnabled(
                        "Report Anti-Spam False Positive".to_owned(),
                        palette.surface,
                        palette.accent_text,
                        can_report,
                        Modifier::empty().test_tag(format!("admin-log-report-fp-{msg_id}")),
                        move || vm.get().on_report_false_positive(chat, msg_id),
                    );
                }
            }
        },
    );
}

#[composable]
fn FilterChip(
    label: &str,
    tone: ChipTone,
    tag: &'static str,
    palette: CrangramPalette,
    on_click: Callback,
) {
    FilterChipOwned(label.to_owned(), tone, tag.to_owned(), palette, on_click);
}

#[composable]
fn FilterChipOwned(
    label: String,
    tone: ChipTone,
    tag: String,
    palette: CrangramPalette,
    on_click: Callback,
) {
    let bg = match tone {
        ChipTone::Active => palette.accent,
        ChipTone::Idle => palette.surface_elevated,
    };
    let fg = match tone {
        ChipTone::Active => palette.text_on_accent,
        ChipTone::Idle => palette.text_primary,
    };
    Box(
        crate::glass::pill(
            Modifier::empty()
                .test_tag(tag)
                .clickable(move |_: Point| on_click.call())
                .padding_symmetric(10.0, 5.0),
            bg,
        ),
        BoxSpec::new().content_alignment(Alignment::CENTER),
        move || {
            Text(
                label.clone(),
                Modifier::empty(),
                text_style(12.0, FontWeight::SEMI_BOLD, fg),
            );
        },
    );
}

const fn empty_filter() -> AdminLogFilter {
    AdminLogFilter {
        join: false,
        leave: false,
        invite: false,
        ban: false,
        unban: false,
        kick: false,
        unkick: false,
        promote: false,
        demote: false,
        info: false,
        settings: false,
        pinned: false,
        edit: false,
        delete: false,
        group_call: false,
        invites: false,
        send: false,
        forums: false,
        sub_extend: false,
        edit_rank: false,
    }
}

const fn category_label(category: AdminLogCategory) -> &'static str {
    match category {
        AdminLogCategory::Membership => "Member",
        AdminLogCategory::Restriction => "Restriction",
        AdminLogCategory::Admin => "Admin",
        AdminLogCategory::Settings => "Settings",
        AdminLogCategory::Message => "Message",
        AdminLogCategory::InviteLinks => "Invite",
        AdminLogCategory::Forums => "Forum",
        AdminLogCategory::Calls => "Call",
        AdminLogCategory::AntiSpam => "Anti-Spam",
    }
}
