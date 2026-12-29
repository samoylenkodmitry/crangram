//! Settings for one remote Telegram device.
use crangram_client::{ActiveSessionSummary, DeviceSetting};
use cranpose::{
    liquid::LiquidTheme,
    prelude::{
        Column, ColumnSpec, LinearArrangement, Modifier, ScrollState, Text, composable, remember,
        rememberMutableStateOf,
    },
    text::FontWeight,
};
use cranpose_coroflow::{Handle, ViewModelStoreOwner};

use crate::{
    list_actions::ActionDialog,
    presentation::SettingsViewModel,
    theme::{CrangramPalette, text_style},
    widgets::{Callback, ConfirmActionRow, PillButton, glass_modal_modifier},
};

#[composable]
pub(crate) fn DeviceDialog(
    device: ActiveSessionSummary,
    busy: bool,
    vm: Handle<SettingsViewModel>,
    palette: CrangramPalette,
    dismiss: impl Fn() + Copy + 'static,
) {
    ViewModelStoreOwner(move || {
        let device = device.clone();
        ActionDialog(Callback::new(dismiss), move |place| {
            let device = device.clone();
            LiquidTheme(palette.liquid_theme(), move || {
                let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);
                let confirm = rememberMutableStateOf(|| false);
                let hash = device.hash;
                let detail = device.clone();
                Column(
                    glass_modal_modifier(
                        place.padding(12.0).width_in(0.0, 400.0).fill_max_width(),
                        22.0,
                        palette,
                    )
                    .vertical_scroll(scroll, false)
                    .padding(16.0),
                    ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
                    move || {
                        Text(
                            format!("{} · {}", detail.device_model, detail.app_name),
                            Modifier::empty(),
                            text_style(17.0, FontWeight::SEMI_BOLD, palette.text_primary),
                        );
                        Text(
                            format!(
                                "{} {} · {} ({})",
                                detail.platform, detail.app_version, detail.country, detail.ip
                            ),
                            Modifier::empty(),
                            text_style(13.0, FontWeight::NORMAL, palette.text_secondary),
                        );
                        if busy {
                            Text(
                                "Waiting for Telegram…",
                                Modifier::empty(),
                                text_style(14.0, FontWeight::NORMAL, palette.text_secondary),
                            );
                        } else if confirm.get() {
                            ConfirmActionRow(
                                "End this session?",
                                "Sign out",
                                palette,
                                move || {
                                    confirm.set(false);
                                    vm.get().on_terminate_session(hash);
                                },
                                move || confirm.set(false),
                            );
                        } else {
                            if detail.unconfirmed {
                                Text(
                                    "Do you recognize this login?",
                                    Modifier::empty(),
                                    text_style(15.0, FontWeight::MEDIUM, palette.text_primary),
                                );
                                PillButton(
                                    "Yes, this was me".into(),
                                    palette.accent,
                                    palette.text_on_accent,
                                    Modifier::empty()
                                        .fill_max_width()
                                        .test_tag("device-confirm-login"),
                                    move || {
                                        vm.get()
                                            .on_device_setting(hash, DeviceSetting::ConfirmLogin);
                                    },
                                );
                            } else {
                                for (tag, label, setting) in [
                                    (
                                        "device-calls",
                                        if detail.accepts_calls {
                                            "Stop incoming calls"
                                        } else {
                                            "Allow incoming calls"
                                        },
                                        DeviceSetting::Calls(!detail.accepts_calls),
                                    ),
                                    (
                                        "device-secret-chats",
                                        if detail.accepts_secret_chats {
                                            "Stop new secret chats"
                                        } else {
                                            "Allow new secret chats"
                                        },
                                        DeviceSetting::SecretChats(!detail.accepts_secret_chats),
                                    ),
                                ] {
                                    PillButton(
                                        label.into(),
                                        palette.surface,
                                        palette.accent_text,
                                        Modifier::empty().fill_max_width().test_tag(tag),
                                        move || vm.get().on_device_setting(hash, setting),
                                    );
                                }
                            }
                            PillButton(
                                "Terminate session".into(),
                                palette.danger_soft,
                                palette.danger_red,
                                Modifier::empty()
                                    .fill_max_width()
                                    .test_tag(format!("session-terminate-{hash}")),
                                move || confirm.set(true),
                            );
                        }
                        PillButton(
                            "Close".into(),
                            palette.surface,
                            palette.text_secondary,
                            Modifier::empty().fill_max_width().test_tag("device-close"),
                            dismiss,
                        );
                    },
                );
            });
        });
    });
}
