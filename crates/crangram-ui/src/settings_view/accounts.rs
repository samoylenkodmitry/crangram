// Liquid Glass Settings modal for multi-account switching, Add Account, and independent per-account sign-out (`A05`).

use crangram_client::{AccountKey, AccountSummary, MAX_FREE_ACCOUNTS};
use crangram_mtproto::Environment;
use cranpose::{
    prelude::{
        Alignment, Box, BoxSpec, Column, ColumnSpec, LinearArrangement, Modifier, Row, RowSpec,
        ScrollState, Text, VerticalAlignment, composable, key, remember, rememberMutableStateOf,
    },
    text::FontWeight,
    widgets::DialogSpec,
};
use cranpose_coroflow::{Handle, StateFlowCollect, viewModel};

use crate::{
    data::AppServices,
    icons::{IconButtonSpec, IconKind, VectorIconButton},
    presentation::AccountsViewModel,
    theme::{CrangramPalette, text_style},
    widgets::{
        Callback, ConfirmActionRow, CrangramVerticalScrollbar, PillButton, glass_modal_modifier,
    },
};

#[composable]
pub(super) fn AccountsDialog(
    services: Handle<AppServices>,
    palette: CrangramPalette,
    on_close: Callback,
    on_close_all_settings: Callback,
) {
    let vm = viewModel((), move |_| {
        AccountsViewModel::new(services.get().telegram.clone())
    });
    let state = vm.get().state().collectAsStateWithLifecycle().get();
    let confirm_signout = rememberMutableStateOf(|| None::<AccountKey>);
    let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);

    let dismiss_bg = on_close.clone();
    crate::glass::GlassDialog(
        DialogSpec::default().with_alignment(Alignment::CENTER),
        move |_| dismiss_bg.call(),
        move || {
            let st = state.clone();
            let close = on_close.clone();
            let close_all = on_close_all_settings.clone();
            Box(
                glass_modal_modifier(
                    Modifier::empty()
                        .padding_symmetric(8.0, 0.0)
                        .test_tag("accounts-dialog")
                        .width_in(280.0, 440.0)
                        .height_in(0.0, 620.0),
                    20.0,
                    palette,
                )
                .clip_to_bounds(),
                BoxSpec::new(),
                move || {
                    let st_col = st.clone();
                    let close_col = close.clone();
                    let close_all_col = close_all.clone();
                    Column(
                        Modifier::empty()
                            .fill_max_width()
                            .vertical_scroll(scroll, false)
                            .padding(18.0),
                        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
                        move || {
                            let count = st_col.accounts.len();
                            let close_hdr = close_col.clone();
                            Row(
                                Modifier::empty().fill_max_width(),
                                RowSpec::new()
                                    .horizontal_arrangement(LinearArrangement::SpaceBetween)
                                    .vertical_alignment(VerticalAlignment::CenterVertically),
                                move || {
                                    Text(
                                        format!("Accounts ({count} / {MAX_FREE_ACCOUNTS})"),
                                        Modifier::empty().test_tag("accounts-dialog-title"),
                                        text_style(17.0, FontWeight::BOLD, palette.text_primary),
                                    );
                                    let c = close_hdr.clone();
                                    VectorIconButton(
                                        IconKind::Close,
                                        IconButtonSpec::round(
                                            palette.surface,
                                            palette.text_secondary,
                                            34.0,
                                        ),
                                        move || c.call(),
                                    );
                                },
                            );

                            if let Some(err) = st_col.error.clone() {
                                Text(
                                    err,
                                    Modifier::empty().test_tag("settings-accounts-error"),
                                    text_style(12.0, FontWeight::MEDIUM, palette.danger_red),
                                );
                            }

                            let confirming_key = confirm_signout.get();
                            for account in st_col.accounts.clone() {
                                let row_key =
                                    (account.key.user_id, account.key.env == Environment::Test);
                                let close_row = close_all_col.clone();
                                let is_confirming = confirming_key == Some(account.key);
                                key(row_key, move || {
                                    AccountCard(
                                        account.clone(),
                                        is_confirming,
                                        confirm_signout,
                                        vm,
                                        palette,
                                        close_row,
                                    );
                                });
                            }

                            if st_col.can_add_account() {
                                let close_add = close_all_col.clone();
                                PillButton(
                                    "Add Account".to_owned(),
                                    palette.accent,
                                    palette.text_on_accent,
                                    Modifier::empty()
                                        .fill_max_width()
                                        .test_tag("settings-add-account"),
                                    move || {
                                        vm.get().on_start_add_account();
                                        close_add.call();
                                    },
                                );
                            } else {
                                Text(
                                    format!(
                                        "Free limit reached ({MAX_FREE_ACCOUNTS} / {MAX_FREE_ACCOUNTS} accounts). Sign out one account to add another."
                                    ),
                                    Modifier::empty().test_tag("settings-accounts-limit-note"),
                                    text_style(12.0, FontWeight::NORMAL, palette.text_secondary),
                                );
                            }
                        },
                    );
                    CrangramVerticalScrollbar(
                        scroll,
                        palette,
                        Modifier::empty()
                            .align(Alignment::CENTER_END)
                            .fill_max_height()
                            .padding_symmetric(2.0, 10.0),
                    );
                },
            );
        },
    );
}

#[composable]
fn AccountCard(
    account: AccountSummary,
    confirming: bool,
    confirm_signout: cranpose::MutableState<Option<AccountKey>>,
    vm: Handle<AccountsViewModel>,
    palette: CrangramPalette,
    on_close_all: Callback,
) {
    let account_key = account.key;
    let uid = account_key.user_id;

    Column(
        crate::glass::panel(Modifier::empty().fill_max_width(), 14.0, palette.surface)
            .padding(12.0)
            .test_tag(format!("account-row-{uid}")),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            let name = account.display_name.clone();
            let subtitle = account_subtitle(&account);
            let is_active = account.active;
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpaceBetween)
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    let name_col = name.clone();
                    let sub_col = subtitle.clone();
                    Column(
                        Modifier::empty().weight(1.0),
                        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(2.0)),
                        move || {
                            Text(
                                name_col.clone(),
                                Modifier::empty(),
                                text_style(14.0, FontWeight::SEMI_BOLD, palette.text_primary),
                            );
                            Text(
                                sub_col.clone(),
                                Modifier::empty(),
                                text_style(12.0, FontWeight::NORMAL, palette.text_secondary),
                            );
                        },
                    );
                    if is_active {
                        Text(
                            "Active",
                            Modifier::empty()
                                .padding_symmetric(8.0, 4.0)
                                .test_tag(format!("account-active-badge-{uid}")),
                            text_style(12.0, FontWeight::SEMI_BOLD, palette.accent_text),
                        );
                    }
                },
            );

            if confirming {
                ConfirmActionRow(
                    "Sign out this account?",
                    "Confirm",
                    palette,
                    move || {
                        confirm_signout.set(None);
                        vm.get().on_sign_out_account(account_key);
                    },
                    move || confirm_signout.set(None),
                );
            } else {
                let close_switch = on_close_all.clone();
                Row(
                    Modifier::empty().fill_max_width(),
                    RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(8.0)),
                    move || {
                        if !is_active {
                            let c_sw = close_switch.clone();
                            PillButton(
                                "Switch".to_owned(),
                                palette.accent_soft,
                                palette.accent_text,
                                Modifier::empty()
                                    .weight(1.0)
                                    .test_tag(format!("account-switch-{uid}")),
                                move || {
                                    confirm_signout.set(None);
                                    vm.get().on_switch_account(account_key);
                                    c_sw.call();
                                },
                            );
                        }
                        PillButton(
                            "Sign Out".to_owned(),
                            palette.surface_elevated,
                            palette.danger_red,
                            Modifier::empty()
                                .weight(1.0)
                                .test_tag(format!("account-signout-{uid}")),
                            move || confirm_signout.set(Some(account_key)),
                        );
                    },
                );
            }
        },
    );
}

fn account_subtitle(account: &AccountSummary) -> String {
    let mut parts = Vec::with_capacity(3);
    if let Some(username) = account.username.as_deref()
        && !username.is_empty()
    {
        parts.push(format!("@{username}"));
    } else if let Some(phone) = account.phone.as_deref()
        && !phone.is_empty()
    {
        parts.push(phone.to_owned());
    } else {
        parts.push(format!("ID {}", account.key.user_id));
    }
    if account.key.env == Environment::Test {
        parts.push("Test DC".to_owned());
    }
    parts.push(format!("DC {}", account.dc_id));
    parts.join(" · ")
}
