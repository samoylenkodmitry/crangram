//! Reveal the current balance on demand for the lifetime of this settings page.

use crangram_client::StarsBalance;
use cranpose::prelude::{Modifier, composable, key, rememberMutableStateOf};
use cranpose_coroflow::{Handle, StateFlowCollect};

use crate::{
    presentation::SettingsViewModel,
    theme::CrangramPalette,
    widgets::{PillButton, PillButtonEnabled},
};

#[composable]
pub(super) fn StarsBalanceRow(
    user_id: i64,
    vm: Handle<SettingsViewModel>,
    palette: CrangramPalette,
) {
    key(user_id, || {
        let revealed = rememberMutableStateOf(|| false);
        let details = vm.get().account_details().collectAsStateWithLifecycle();
        let state = details.read(|profile| profile.stars_balance);
        let title = match state {
            StarsBalance::Loading => "Loading Stars…".to_owned(),
            _ if !revealed.get() => "My Stars".to_owned(),
            StarsBalance::Hidden => "My Stars".to_owned(),
            StarsBalance::Unavailable => "Stars unavailable · Retry".to_owned(),
            StarsBalance::Available(amount) => format!("{amount} · Refresh"),
        };
        PillButtonEnabled(
            title,
            palette.surface,
            palette.accent_text,
            state != StarsBalance::Loading,
            Modifier::empty()
                .fill_max_width()
                .test_tag("settings-stars-balance"),
            move || {
                revealed.set(true);
                vm.get().on_load_stars();
            },
        );
        if revealed.get() {
            PillButton(
                "Stars history".into(),
                palette.surface,
                palette.accent_text,
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("settings-stars-history"),
                move || vm.get().on_open_stars_history(),
            );
            PillButton(
                "Stars subscriptions".into(),
                palette.surface,
                palette.accent_text,
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("settings-stars-subscriptions"),
                move || vm.get().on_open_stars_subscriptions(),
            );
        }
    });
}
