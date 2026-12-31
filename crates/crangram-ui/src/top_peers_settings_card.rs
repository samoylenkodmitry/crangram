//! The switch of frequent contacts in Settings.

use crangram_client::TopPeersState;
use cranpose::{
    prelude::{
        Column, ColumnSpec, LinearArrangement, Modifier, Row, RowSpec, Text, VerticalAlignment,
        composable, rememberMutableStateOf,
    },
    text::FontWeight,
};
use cranpose_coroflow::Handle;

use crate::{
    presentation::SettingsViewModel,
    theme::{CrangramPalette, text_style},
    widgets::{ConfirmActionRow, PillButton},
};

#[composable]
pub(crate) fn TopPeersSettingsCard(
    top_peers: TopPeersState,
    palette: CrangramPalette,
    vm: Handle<SettingsViewModel>,
) {
    let confirm_clear = rememberMutableStateOf(|| false);
    let enabled = top_peers.enabled;
    let peer_count = top_peers.peers.len();
    let busy = top_peers.busy;
    let error = top_peers.error;

    Column(
        crate::glass::card(Modifier::empty().fill_max_width(), 14.0, palette)
            .padding(14.0)
            .test_tag("settings-top-peers-section"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpaceBetween)
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    Text(
                        "Frequent Peers",
                        Modifier::empty(),
                        text_style(14.5, FontWeight::SEMI_BOLD, palette.text_primary),
                    );
                    Text(
                        if enabled {
                            format!("{peer_count} synced")
                        } else {
                            "Off".to_owned()
                        },
                        Modifier::empty().test_tag("settings-top-peers-status"),
                        text_style(12.0, FontWeight::MEDIUM, palette.text_muted),
                    );
                },
            );
            Text(
                "Show frequently contacted people, groups, and channels synced with Telegram.",
                Modifier::empty(),
                text_style(12.0, FontWeight::NORMAL, palette.text_secondary),
            );
            PillButton(
                if enabled {
                    "Suggest Frequent Contacts: On".to_owned()
                } else {
                    "Suggest Frequent Contacts: Off".to_owned()
                },
                if enabled {
                    palette.accent_soft
                } else {
                    palette.surface
                },
                palette.accent_text,
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("settings-top-peers-toggle"),
                move || {
                    if !busy {
                        confirm_clear.set(false);
                        vm.get().on_set_top_peers_enabled(!enabled);
                    }
                },
            );
            if enabled && peer_count > 0 {
                if confirm_clear.get() {
                    ConfirmActionRow(
                        "Clear all frequent peer suggestions?",
                        "Confirm Clear",
                        palette,
                        move || {
                            vm.get().on_clear_all_top_peers();
                            confirm_clear.set(false);
                        },
                        move || confirm_clear.set(false),
                    );
                } else {
                    PillButton(
                        format!("Clear Frequent Peers ({peer_count})"),
                        palette.surface,
                        palette.danger_red,
                        Modifier::empty()
                            .fill_max_width()
                            .test_tag("settings-top-peers-clear"),
                        move || {
                            if !busy {
                                confirm_clear.set(true);
                            }
                        },
                    );
                }
            }
            if let Some(err) = error.clone() {
                Row(
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag("settings-top-peers-error"),
                    RowSpec::new()
                        .horizontal_arrangement(LinearArrangement::SpaceBetween)
                        .vertical_alignment(VerticalAlignment::CenterVertically),
                    move || {
                        Text(
                            err.clone(),
                            Modifier::empty().weight(1.0),
                            text_style(11.5, FontWeight::MEDIUM, palette.danger_red),
                        );
                        Text(
                            "Retry",
                            Modifier::empty()
                                .clickable(move |_| vm.get().on_refresh_top_peers())
                                .padding_each(8.0, 4.0, 4.0, 4.0)
                                .test_tag("settings-top-peers-retry"),
                            text_style(12.0, FontWeight::SEMI_BOLD, palette.accent_text),
                        );
                    },
                );
            }
        },
    );
}
