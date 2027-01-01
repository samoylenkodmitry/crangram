//! Per-chat notification settings modal opened from Chat Info (`C09`).

use crangram_client::NotifyTarget;
use cranpose::{
    liquid::LiquidTheme,
    prelude::{
        Column, ColumnSpec, LinearArrangement, Modifier, Row, RowSpec, Text, VerticalAlignment,
        composable,
    },
    text::FontWeight,
};
use cranpose_coroflow::{Handle, StateFlowCollect};

use crate::{
    icons::{IconButtonSpec, IconKind, VectorIcon, VectorIconButtonWithModifier},
    presentation::NotifySettingsViewModel,
    quiet_tap::QuietTap as _,
    settings_view::notifications::{CategoryControls, NotifyEditMode},
    theme::{CrangramPalette, text_style},
    widgets::{Callback, glass_modal_modifier},
};

#[composable]
pub(crate) fn PeerNotifyDialog(vm: Handle<NotifySettingsViewModel>, palette: CrangramPalette) {
    let state = vm.get().state().collectAsStateWithLifecycle().get();
    let Some(chat) = state.peer_target else {
        return;
    };
    let on_close = Callback::new(move || vm.get().on_close_peer());

    crate::list_actions::ActionDialog(on_close.clone(), move |place| {
        let state = state.clone();
        let on_close = on_close.clone();
        LiquidTheme(palette.liquid_theme(), move || {
            let state = state.clone();
            let close_hdr = on_close.clone();
            Column(
                glass_modal_modifier(
                    place.padding(10.0).width_in(300.0, 440.0).fill_max_width(),
                    22.0,
                    palette,
                )
                .keep_taps()
                .padding(16.0)
                .test_tag("peer-notify-dialog"),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
                move || {
                    let close_btn = close_hdr.clone();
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
                                    VectorIcon(IconKind::Speaker, palette.accent_text, 18.0);
                                    Text(
                                        "Chat Notifications",
                                        Modifier::empty(),
                                        text_style(16.0, FontWeight::BOLD, palette.text_primary),
                                    );
                                },
                            );
                            let close_click = close_btn.clone();
                            VectorIconButtonWithModifier(
                                IconKind::Close,
                                IconButtonSpec::round(
                                    palette.surface,
                                    palette.text_secondary,
                                    32.0,
                                ),
                                Modifier::empty().test_tag("peer-notify-close"),
                                move || close_click.call(),
                            );
                        },
                    );

                    if let Some(err) = state.error.clone() {
                        Text(
                            err,
                            Modifier::empty().test_tag("peer-notify-error"),
                            text_style(12.0, FontWeight::MEDIUM, palette.danger_red),
                        );
                    }
                    if let Some(msg) = state.status_message.clone() {
                        Text(
                            msg,
                            Modifier::empty().test_tag("peer-notify-status"),
                            text_style(12.0, FontWeight::MEDIUM, palette.accent_text),
                        );
                    }

                    if !state.peer.loaded {
                        Row(
                            Modifier::empty()
                                .fill_max_width()
                                .padding_vertical(14.0)
                                .test_tag("peer-notify-loading"),
                            RowSpec::new()
                                .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                                .vertical_alignment(VerticalAlignment::CenterVertically),
                            move || {
                                if state.peer.loading {
                                    VectorIcon(IconKind::Refresh, palette.accent_text, 16.0);
                                }
                                Text(
                                    if state.peer.loading {
                                        "Loading chat notification settings…"
                                    } else {
                                        "Chat notification settings unavailable."
                                    },
                                    Modifier::empty(),
                                    text_style(13.0, FontWeight::NORMAL, palette.text_secondary),
                                );
                            },
                        );
                    } else {
                        CategoryControls(
                            NotifyTarget::Peer(chat),
                            &state.peer,
                            &state.ringtones,
                            if !state.peer.busy && !state.resetting {
                                NotifyEditMode::Interactive
                            } else {
                                NotifyEditMode::Busy
                            },
                            vm,
                            palette,
                        );
                    }
                },
            );
        });
    });
}
