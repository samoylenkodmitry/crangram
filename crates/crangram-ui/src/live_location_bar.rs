//! Show active shares and unresolved stop requests across the signed-in shell.

use crangram_client::{
    AccountKey,
    client::{DeviceLocationState, DeviceShare},
};
use cranpose::{
    prelude::{
        Column, ColumnSpec, LinearArrangement, Modifier, Row, RowSpec, ScrollState, Text,
        TextWithOptions, VerticalAlignment, composable, key, remember, rememberMutableStateOf,
    },
    text::FontWeight,
};
use cranpose_coroflow::{Handle, StateFlowCollect, viewModel};

use crate::{
    data::AppServices,
    list_actions::ActionDialog,
    presentation::LiveLocationsViewModel,
    theme::{CrangramPalette, text_style},
    widgets::{Callback, PillButton, glass_modal_modifier, single_line_options},
};

pub(crate) fn share_status(state: DeviceLocationState) -> &'static str {
    match state {
        DeviceLocationState::Checking => "Checking status…",
        DeviceLocationState::Active => "Sharing",
        DeviceLocationState::Queued => "Stop queued",
        DeviceLocationState::Stopping => "Stopping…",
        DeviceLocationState::Retry => "Stop unconfirmed",
    }
}

#[composable]
pub(crate) fn LiveLocationBar(services: Handle<AppServices>, palette: CrangramPalette) {
    let vm = viewModel((), move |scope| {
        LiveLocationsViewModel::new(scope, services.get().telegram.clone())
    });
    let Some(owner) = vm
        .get()
        .accounts()
        .collectAsStateWithLifecycle()
        .read(|a| a.active_account)
    else {
        return;
    };
    let locations = vm.get().locations().collectAsStateWithLifecycle().get();
    key(owner, move || {
        let now = cranpose_services::unix_time_secs() as i64;
        let mut shown = Vec::new();
        for share in locations.shares(owner, now) {
            if share.deadline.is_none()
                || key((share.chat, share.message_id), move || {
                    crate::deadline::rememberBeforeDeadline(share.deadline)
                })
            {
                shown.push(share);
            }
        }
        if !shown.is_empty() {
            Shares(owner, shown, vm, palette);
        }
    });
}

#[composable]
fn Shares(
    owner: AccountKey,
    shown: Vec<DeviceShare>,
    vm: Handle<LiveLocationsViewModel>,
    palette: CrangramPalette,
) {
    let open = rememberMutableStateOf(|| false);
    let retry = shown
        .iter()
        .any(|share| share.state == DeviceLocationState::Retry);
    let label = if retry {
        "Retry Stop".to_owned()
    } else if let [share] = shown.as_slice() {
        share_status(share.state).to_owned()
    } else if shown.iter().all(|share| share.state.stopping()) {
        format!("{} pending stops", shown.len())
    } else {
        format!("{} shares", shown.len())
    };
    PillButton(
        format!("Live Location · {label}"),
        if retry {
            palette.danger_soft
        } else {
            palette.accent_soft
        },
        if retry {
            palette.danger_red
        } else {
            palette.accent_text
        },
        Modifier::empty()
            .padding_symmetric(12.0, 3.0)
            .fill_max_width()
            .test_tag("live-location-bar"),
        move || open.set(true),
    );
    if !open.get() {
        return;
    }
    let dialogs = vm.get().dialogs().collectAsStateWithLifecycle().get();
    let close = move || open.set(false);
    ActionDialog(Callback::new(close), move |place| {
        let rows = shown.clone();
        let dialogs = dialogs.clone();
        let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);
        Column(
            glass_modal_modifier(
                place
                    .padding(16.0)
                    .width_in(0.0, 420.0)
                    .test_tag("live-location-review"),
                22.0,
                palette,
            )
            .padding(16.0)
            .vertical_scroll(scroll, false),
            ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
            move || {
                Text(
                    "Live Location",
                    Modifier::empty(),
                    text_style(18.0, FontWeight::BOLD, palette.text_primary),
                );
                if rows.iter().any(|row| row.state.stopping()) {
                    Text(
                        "Updates stop here immediately. Telegram must confirm each stop.",
                        Modifier::empty(),
                        text_style(14.0, FontWeight::NORMAL, palette.text_secondary),
                    );
                }
                for &share in &rows {
                    let title = dialogs
                        .find_dialog(share.chat)
                        .map(|d| d.title.clone())
                        .unwrap_or_else(|| format!("Chat {}", share.chat.stable_key()));
                    key((share.chat, share.message_id), move || {
                        ShareRow(owner, share, title, vm, palette);
                    });
                }
                let active: Vec<_> = rows
                    .iter()
                    .copied()
                    .filter(|s| !s.state.stopping())
                    .collect();
                if active.len() > 1 {
                    PillButton(
                        "Stop All".into(),
                        palette.danger_soft,
                        palette.danger_red,
                        Modifier::empty()
                            .fill_max_width()
                            .test_tag("live-location-stop-all"),
                        move || vm.get().on_stop(owner, &active),
                    );
                }
                PillButton(
                    "Close".into(),
                    palette.surface,
                    palette.text_secondary,
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag("live-location-close"),
                    close,
                );
            },
        );
    });
}

#[composable]
fn ShareRow(
    owner: AccountKey,
    share: DeviceShare,
    title: String,
    vm: Handle<LiveLocationsViewModel>,
    palette: CrangramPalette,
) {
    Row(
        Modifier::empty().fill_max_width(),
        RowSpec::new()
            .vertical_alignment(VerticalAlignment::CenterVertically)
            .horizontal_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            let name = title.clone();
            Column(
                Modifier::empty().weight(1.0),
                ColumnSpec::new(),
                move || {
                    TextWithOptions(
                        name.clone(),
                        Modifier::empty(),
                        text_style(15.0, FontWeight::MEDIUM, palette.text_primary),
                        single_line_options(),
                    );
                    Text(
                        share_status(share.state),
                        Modifier::empty(),
                        text_style(13.0, FontWeight::NORMAL, palette.text_secondary),
                    );
                },
            );
            let retry = share.state == DeviceLocationState::Retry;
            if retry || !share.state.stopping() {
                PillButton(
                    if retry {
                        "Retry Stop".into()
                    } else {
                        "Stop".into()
                    },
                    palette.danger_soft,
                    palette.danger_red,
                    Modifier::empty().test_tag(format!(
                        "live-location-stop-{}-{}",
                        share.chat.stable_key(),
                        share.message_id
                    )),
                    move || vm.get().on_stop(owner, &[share]),
                );
            }
        },
    );
}
