// Liquid Glass Data & Auto-Download settings dialog: per-network auto-download rules
// (Wi-Fi / Cellular / Roaming), media size limits, preload toggles, and data usage totals + reset (M13).

mod retention;
use std::sync::Arc;

use crangram_client::{
    AutoDownloadRuleSet, CacheRetention, CacheScope, DataUsageCounters, DataUsageSettingsState,
    FILE_LIMIT_PRESETS, NetworkKind, PHOTO_LIMIT_PRESETS, VIDEO_LIMIT_PRESETS, format_byte_size,
};
use cranpose::{
    liquid::LiquidTheme,
    prelude::{
        Alignment, Box, BoxSpec, Column, ColumnSpec, LinearArrangement, Modifier, Row, RowSpec,
        ScrollState, Text, VerticalAlignment, composable, remember, rememberMutableStateOf,
    },
    text::FontWeight,
};
use cranpose_coroflow::{Handle, StateFlowCollect, ViewModelStoreOwner, viewModel};
use retention::{CachePage, RetentionChats};

use crate::{
    data::AppServices,
    icons::{IconButtonSpec, IconKind, VectorIconButtonWithModifier},
    presentation::DataUsageViewModel,
    quiet_tap::QuietTap as _,
    theme::{CrangramPalette, text_style},
    widgets::{
        Callback, ConfirmActionRow, CrangramVerticalScrollbar, GlassHairline, PillButton,
        PillButtonEnabled, glass_modal_modifier,
    },
};

#[composable]
pub(crate) fn DataUsageDialog(
    services: Handle<AppServices>,
    palette: CrangramPalette,
    on_close: Callback,
) {
    ViewModelStoreOwner(move || {
        let vm = viewModel("data-usage-settings", move |scope| {
            let vm = DataUsageViewModel::new(scope, services.get().telegram.clone());
            vm.on_load();
            vm
        });
        let state = vm.get().state().collectAsStateWithLifecycle().get();
        DataUsageDialogBody(state, vm, palette, on_close);
    });
}

#[composable]
fn DataUsageDialogBody(
    state: Arc<DataUsageSettingsState>,
    vm: Handle<DataUsageViewModel>,
    palette: CrangramPalette,
    on_close: Callback,
) {
    let selected_net = rememberMutableStateOf(|| state.active_network);
    let draft_wifi = rememberMutableStateOf(|| state.wifi);
    let draft_cellular = rememberMutableStateOf(|| state.cellular);
    let draft_roaming = rememberMutableStateOf(|| state.roaming);
    let synced_from_server = rememberMutableStateOf(|| false);
    if state.loaded_from_server && !synced_from_server.get() {
        synced_from_server.set(true);
        draft_wifi.set(state.wifi);
        draft_cellular.set(state.cellular);
        draft_roaming.set(state.roaming);
    }
    let page = rememberMutableStateOf(|| CachePage::Account);
    let close = Callback::new(move || match page.get_non_reactive() {
        CachePage::Account => on_close.call(),
        CachePage::Chats => page.set(CachePage::Account),
        CachePage::Edit(CacheScope::Chat(_)) => page.set(CachePage::Chats),
        CachePage::Edit(_) => page.set(CachePage::Account),
    });
    let confirm_reset = rememberMutableStateOf(|| false);
    let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);

    crate::list_actions::ActionDialog(close.clone(), move |place| {
        let state = Arc::clone(&state);
        let on_close = close.clone();
        LiquidTheme(palette.liquid_theme(), move || {
            let state = Arc::clone(&state);
            let close_btn = on_close.clone();

            Column(
                glass_modal_modifier(
                    place.padding(10.0).width_in(310.0, 480.0).fill_max_width(),
                    22.0,
                    palette,
                )
                .keep_taps()
                .height_in(360.0, 680.0)
                .padding(16.0)
                .test_tag("data-usage-dialog"),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
                move || {
                    let close_row = close_btn.clone();
                    Row(
                        Modifier::empty().fill_max_width(),
                        RowSpec::new()
                            .horizontal_arrangement(LinearArrangement::SpaceBetween)
                            .vertical_alignment(VerticalAlignment::CenterVertically),
                        move || {
                            let c = close_row.clone();
                            Text(
                                match page.get() {
                                    CachePage::Account => "Data & Auto-Download",
                                    CachePage::Chats => "Chat exceptions",
                                    CachePage::Edit(_) => "Keep cached media",
                                },
                                Modifier::empty(),
                                text_style(16.0, FontWeight::BOLD, palette.text_primary),
                            );
                            VectorIconButtonWithModifier(
                                if page.get() == CachePage::Account {
                                    IconKind::Close
                                } else {
                                    IconKind::Back
                                },
                                IconButtonSpec::round(
                                    palette.surface,
                                    palette.text_secondary,
                                    32.0,
                                ),
                                Modifier::empty().test_tag("data-usage-close"),
                                move || c.call(),
                            );
                        },
                    );
                    GlassHairline(palette, 0.0, 0.0);

                    if let Some(err) = state.error.clone() {
                        Text(
                            err,
                            Modifier::empty().test_tag("data-usage-error"),
                            text_style(12.5, FontWeight::MEDIUM, palette.danger_red),
                        );
                    } else if let Some(msg) = state.status_message.clone() {
                        Text(
                            msg,
                            Modifier::empty().test_tag("data-usage-status"),
                            text_style(12.5, FontWeight::MEDIUM, palette.accent_text),
                        );
                    }

                    if page.get() != CachePage::Account {
                        RetentionChats(page, vm, &state, palette);
                        return;
                    }
                    let st_scroll = Arc::clone(&state);
                    Box(
                        Modifier::empty()
                            .fill_max_width()
                            .weight(1.0)
                            .clip_to_bounds(),
                        BoxSpec::new(),
                        move || {
                            let st = Arc::clone(&st_scroll);
                            Column(
                                Modifier::empty()
                                    .fill_max_width()
                                    .vertical_scroll(scroll, false)
                                    .padding_each(0.0, 0.0, 10.0, 0.0),
                                ColumnSpec::new()
                                    .vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
                                move || {
                                    NetworkTabsSection(
                                        selected_net,
                                        st.active_network,
                                        vm,
                                        palette,
                                    );

                                    let net = selected_net.get();
                                    let draft_state = match net {
                                        NetworkKind::WiFi => draft_wifi,
                                        NetworkKind::Cellular => draft_cellular,
                                        NetworkKind::Roaming => draft_roaming,
                                    };
                                    AutoDownloadRulesSection(
                                        net,
                                        draft_state,
                                        st.saving,
                                        vm,
                                        palette,
                                    );

                                    GlassHairline(palette, 2.0, 2.0);
                                    CacheRetentionSection(st.cache_retention, vm, palette);
                                    for (scope, tag) in [
                                        (CacheScope::Private, "private"),
                                        (CacheScope::Groups, "groups"),
                                        (CacheScope::Channels, "channels"),
                                    ] {
                                        let value = st.category_retention(scope).label();
                                        PillButton(
                                            format!("{} · {value}", scope.label()),
                                            palette.surface_elevated,
                                            palette.text_primary,
                                            Modifier::empty()
                                                .fill_max_width()
                                                .test_tag(format!("data-retention-{tag}")),
                                            move || page.set(CachePage::Edit(scope)),
                                        );
                                    }
                                    let count = st
                                        .cache_exceptions
                                        .keys()
                                        .filter(|entry| matches!(entry, CacheScope::Chat(_)))
                                        .count();
                                    PillButton(
                                        format!("Chat exceptions ({count})"),
                                        palette.surface_elevated,
                                        palette.accent_text,
                                        Modifier::empty()
                                            .fill_max_width()
                                            .test_tag("data-chat-exceptions"),
                                        move || page.set(CachePage::Chats),
                                    );

                                    GlassHairline(palette, 2.0, 2.0);
                                    DataUsageTotalsSection(
                                        Arc::clone(&st),
                                        confirm_reset,
                                        vm,
                                        palette,
                                    );
                                },
                            );
                            CrangramVerticalScrollbar(
                                scroll,
                                palette,
                                Modifier::empty().align(Alignment::CENTER_END),
                            );
                        },
                    );
                },
            );
        });
    });
}

#[composable]
fn NetworkTabsSection(
    selected_net: cranpose::prelude::MutableState<NetworkKind>,
    active_net: NetworkKind,
    vm: Handle<DataUsageViewModel>,
    palette: CrangramPalette,
) {
    let current = selected_net.get();
    Row(
        Modifier::empty().fill_max_width(),
        RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            for (kind, tag) in [
                (NetworkKind::WiFi, "data-net-wifi"),
                (NetworkKind::Cellular, "data-net-cellular"),
                (NetworkKind::Roaming, "data-net-roaming"),
            ] {
                let is_sel = current == kind;
                let suffix = if active_net == kind { " ●" } else { "" };
                PillButton(
                    format!("{}{suffix}", kind.label()),
                    if is_sel {
                        palette.accent
                    } else {
                        palette.surface
                    },
                    if is_sel {
                        palette.text_on_accent
                    } else {
                        palette.text_primary
                    },
                    Modifier::empty().weight(1.0).test_tag(tag),
                    move || {
                        selected_net.set(kind);
                        vm.get().on_set_active_network(kind);
                    },
                );
            }
        },
    );
}

#[composable]
fn AutoDownloadRulesSection(
    network: NetworkKind,
    draft: cranpose::prelude::MutableState<AutoDownloadRuleSet>,
    saving: bool,
    vm: Handle<DataUsageViewModel>,
    palette: CrangramPalette,
) {
    let rules = draft.get();
    Column(
        Modifier::empty().fill_max_width(),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            PillButton(
                if rules.disabled {
                    format!("Auto-Download on {}: OFF", network.label())
                } else {
                    format!("Auto-Download on {}: ON", network.label())
                },
                if rules.disabled {
                    palette.surface
                } else {
                    palette.accent_soft
                },
                palette.text_primary,
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("data-autodl-enabled"),
                move || {
                    let mut next = draft.get();
                    next.disabled = !next.disabled;
                    draft.set(next);
                },
            );

            let photo_label = PHOTO_LIMIT_PRESETS
                .iter()
                .find(|(limit, _)| *limit == rules.photo_size_max)
                .map_or_else(
                    || format_byte_size(u64::try_from(rules.photo_size_max).unwrap_or(0)),
                    |(_, lbl)| (*lbl).to_owned(),
                );
            PillButton(
                format!("Photos max: {photo_label}"),
                palette.surface,
                palette.text_primary,
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("data-limit-photo"),
                move || {
                    let mut next = draft.get();
                    next.photo_size_max = next_i32_preset(next.photo_size_max, PHOTO_LIMIT_PRESETS);
                    draft.set(next);
                },
            );

            let video_label = VIDEO_LIMIT_PRESETS
                .iter()
                .find(|(limit, _)| *limit == rules.video_size_max)
                .map_or_else(
                    || format_byte_size(u64::try_from(rules.video_size_max).unwrap_or(0)),
                    |(_, lbl)| (*lbl).to_owned(),
                );
            PillButton(
                format!("Videos max: {video_label}"),
                palette.surface,
                palette.text_primary,
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("data-limit-video"),
                move || {
                    let mut next = draft.get();
                    next.video_size_max = next_i64_preset(next.video_size_max, VIDEO_LIMIT_PRESETS);
                    draft.set(next);
                },
            );

            let file_label = FILE_LIMIT_PRESETS
                .iter()
                .find(|(limit, _)| *limit == rules.file_size_max)
                .map_or_else(
                    || format_byte_size(u64::try_from(rules.file_size_max).unwrap_or(0)),
                    |(_, lbl)| (*lbl).to_owned(),
                );
            PillButton(
                format!("Files max: {file_label}"),
                palette.surface,
                palette.text_primary,
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("data-limit-file"),
                move || {
                    let mut next = draft.get();
                    next.file_size_max = next_i64_preset(next.file_size_max, FILE_LIMIT_PRESETS);
                    draft.set(next);
                },
            );

            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(6.0)),
                move || {
                    PillButton(
                        if rules.video_preload_large {
                            "Preload Video: ON"
                        } else {
                            "Preload Video: OFF"
                        }
                        .to_owned(),
                        if rules.video_preload_large {
                            palette.accent_soft
                        } else {
                            palette.surface
                        },
                        palette.text_primary,
                        Modifier::empty().weight(1.0).test_tag("data-preload-video"),
                        move || {
                            let mut next = draft.get();
                            next.video_preload_large = !next.video_preload_large;
                            draft.set(next);
                        },
                    );
                    PillButton(
                        if rules.phonecalls_less_data {
                            "Less Call Data: ON"
                        } else {
                            "Less Call Data: OFF"
                        }
                        .to_owned(),
                        if rules.phonecalls_less_data {
                            palette.accent_soft
                        } else {
                            palette.surface
                        },
                        palette.text_primary,
                        Modifier::empty().weight(1.0).test_tag("data-less-calls"),
                        move || {
                            let mut next = draft.get();
                            next.phonecalls_less_data = !next.phonecalls_less_data;
                            draft.set(next);
                        },
                    );
                },
            );

            PillButtonEnabled(
                if saving {
                    "Saving…"
                } else {
                    "Save Auto-Download Rules"
                }
                .to_owned(),
                palette.accent,
                palette.text_on_accent,
                !saving,
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("data-autodl-save"),
                move || vm.get().on_save_rules(network, draft.get()),
            );
        },
    );
}

#[composable]
fn CacheRetentionSection(
    active: CacheRetention,
    vm: Handle<DataUsageViewModel>,
    palette: CrangramPalette,
) {
    Column(
        Modifier::empty()
            .fill_max_width()
            .test_tag("data-cache-retention-section"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            Text(
                format!("Keep Cached Media: {}", active.label()),
                Modifier::empty().test_tag("data-cache-retention-label"),
                text_style(13.5, FontWeight::BOLD, palette.text_primary),
            );
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(6.0)),
                move || {
                    for (retention, tag) in [
                        (CacheRetention::OneDay, "data-cache-retention-1d"),
                        (CacheRetention::OneWeek, "data-cache-retention-1w"),
                        (CacheRetention::OneMonth, "data-cache-retention-1m"),
                        (CacheRetention::Forever, "data-cache-retention-forever"),
                    ] {
                        let selected = active == retention;
                        PillButton(
                            retention.label().to_owned(),
                            if selected {
                                palette.accent
                            } else {
                                palette.surface
                            },
                            if selected {
                                palette.text_on_accent
                            } else {
                                palette.text_primary
                            },
                            Modifier::empty().weight(1.0).test_tag(tag),
                            move || vm.get().on_set_cache_retention(retention),
                        );
                    }
                },
            );
            PillButton(
                "Clean Expired Cache Now".to_owned(),
                palette.surface,
                palette.accent_text,
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("data-cache-prune-now"),
                move || vm.get().on_prune_expired_cache(),
            );
        },
    );
}

#[composable]
fn DataUsageTotalsSection(
    state: Arc<DataUsageSettingsState>,
    confirm_reset: cranpose::prelude::MutableState<bool>,
    vm: Handle<DataUsageViewModel>,
    palette: CrangramPalette,
) {
    let usage = state.usage;
    Column(
        Modifier::empty().fill_max_width(),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            Text(
                format!(
                    "Data Usage Total: {} (↓ {} · ↑ {})",
                    format_byte_size(usage.total_bytes()),
                    format_byte_size(usage.total_received),
                    format_byte_size(usage.total_sent),
                ),
                Modifier::empty().test_tag("data-usage-total"),
                text_style(13.5, FontWeight::BOLD, palette.text_primary),
            );
            UsageRow("Photos", usage.photos, "data-usage-photos", palette);
            UsageRow("Videos", usage.videos, "data-usage-videos", palette);
            UsageRow(
                "Audio & Voice",
                usage.audio_voice,
                "data-usage-audio",
                palette,
            );
            UsageRow("Files", usage.files, "data-usage-files", palette);
            UsageRow("Other", usage.other, "data-usage-other", palette);

            if confirm_reset.get() {
                ConfirmActionRow(
                    "Reset all local data usage counters?",
                    "Confirm Reset",
                    palette,
                    move || {
                        vm.get().on_reset_usage();
                        confirm_reset.set(false);
                    },
                    move || confirm_reset.set(false),
                );
            } else {
                PillButton(
                    "Reset Data Usage".to_owned(),
                    palette.surface,
                    palette.danger_red,
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag("data-usage-reset-btn"),
                    move || confirm_reset.set(true),
                );
            }
        },
    );
}

#[composable]
fn UsageRow(
    label: &'static str,
    counters: DataUsageCounters,
    tag: &'static str,
    palette: CrangramPalette,
) {
    Row(
        Modifier::empty().fill_max_width().test_tag(tag),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpaceBetween)
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            Text(
                label,
                Modifier::empty(),
                text_style(12.5, FontWeight::MEDIUM, palette.text_secondary),
            );
            Text(
                format!(
                    "{} (↓ {} · ↑ {})",
                    format_byte_size(counters.total_bytes()),
                    format_byte_size(counters.bytes_received),
                    format_byte_size(counters.bytes_sent),
                ),
                Modifier::empty(),
                text_style(12.5, FontWeight::SEMI_BOLD, palette.text_primary),
            );
        },
    );
}

fn next_i32_preset(current: i32, presets: &[(i32, &str)]) -> i32 {
    let idx = presets
        .iter()
        .position(|(v, _)| *v == current)
        .map_or(0, |i| (i + 1) % presets.len());
    presets[idx].0
}

fn next_i64_preset(current: i64, presets: &[(i64, &str)]) -> i64 {
    let idx = presets
        .iter()
        .position(|(v, _)| *v == current)
        .map_or(0, |i| (i + 1) % presets.len());
    presets[idx].0
}
