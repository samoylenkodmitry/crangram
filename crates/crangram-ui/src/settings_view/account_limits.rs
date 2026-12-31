//! Show only the pairs reported for this account.
use crangram_client::{AccountLimits, LimitPair};
use cranpose::{prelude::*, text::FontWeight};
use cranpose_coroflow::{Handle, StateFlowCollect};

use crate::{
    presentation::SettingsViewModel,
    theme::{CrangramPalette, text_style},
    widgets::{PillButton, PillButtonEnabled, format_bytes},
};

#[composable]
pub(super) fn LimitsRow(
    user_id: i64,
    premium: bool,
    vm: Handle<SettingsViewModel>,
    palette: CrangramPalette,
) {
    key(user_id, || {
        let expanded = rememberMutableStateOf(|| false);
        let details = vm.get().account_details().collectAsStateWithLifecycle();
        let limits = details.read(|profile| profile.account_limits.clone());
        let shown = expanded.get();
        let pending = limits == AccountLimits::Loading;
        let title = match (&limits, shown) {
            (AccountLimits::Loading, true) => "Loading limits…",
            (AccountLimits::Unavailable, true) => "Limits unavailable · Retry",
            (AccountLimits::Available { .. }, true) => "Refresh limits",
            _ if premium => "Premium account · View limits",
            _ => "Compare account limits",
        };
        PillButtonEnabled(
            title.into(),
            palette.surface,
            palette.accent_text,
            !pending || !shown,
            Modifier::empty()
                .fill_max_width()
                .test_tag("settings-account-limits"),
            move || {
                expanded.set(true);
                if !pending {
                    vm.get().on_load_account_limits();
                }
            },
        );
        if shown {
            PillButton(
                "Hide limits".into(),
                palette.surface,
                palette.text_primary,
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("settings-hide-limits"),
                move || expanded.set(false),
            );
            if let AccountLimits::Available { premium, rows } = limits {
                Text(
                    match premium {
                        Some(true) => "Your plan is Premium",
                        Some(false) => "Your plan is Standard",
                        None => "Standard and Premium limits",
                    },
                    Modifier::empty(),
                    text_style(15.0, FontWeight::BOLD, palette.text_primary),
                );
                for row in rows {
                    let (name, free, paid) = match row {
                        LimitPair::Count {
                            name,
                            standard,
                            premium,
                        } => (name, standard.to_string(), premium.to_string()),
                        LimitPair::Upload { standard, premium } => (
                            "Telegram file size limit",
                            format_bytes(standard),
                            format_bytes(premium),
                        ),
                    };
                    Text(
                        name,
                        Modifier::empty(),
                        text_style(14.0, FontWeight::SEMI_BOLD, palette.text_primary),
                    );
                    Text(
                        format!("Standard {free} · Premium {paid}"),
                        Modifier::empty(),
                        text_style(14.0, FontWeight::MEDIUM, palette.text_secondary),
                    );
                }
            }
        }
    });
}
