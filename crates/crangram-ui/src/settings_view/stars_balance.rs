//! Reveal the current balance on demand for the lifetime of this settings page.

use crangram_client::StarsBalance;
use cranpose::prelude::{composable, key, rememberMutableStateOf};
use cranpose_coroflow::{Handle, StateFlowCollect};

use crate::{
    icons::IconKind,
    line_icons::LineIcon,
    presentation::SettingsViewModel,
    row_group::{ActionRow, GroupRow, RowKind},
    theme::CrangramPalette,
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
        ActionRow(
            GroupRow::new(
                IconKind::Line(LineIcon::Star),
                title,
                "settings-stars-balance",
            )
            .enabled(state != StarsBalance::Loading)
            .kind(RowKind::Acts),
            palette,
            move || {
                revealed.set(true);
                vm.get().on_load_stars();
            },
        );
        if revealed.get() {
            ActionRow(
                GroupRow::new(IconKind::Clock, "Stars history", "settings-stars-history"),
                palette,
                move || vm.get().on_open_stars_history(),
            );
            ActionRow(
                GroupRow::new(
                    IconKind::Refresh,
                    "Stars subscriptions",
                    "settings-stars-subscriptions",
                ),
                palette,
                move || vm.get().on_open_stars_subscriptions(),
            );
        }
    });
}
