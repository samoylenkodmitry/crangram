//! Read-only transactions and recurring payments for My Stars.
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    sync::Arc,
};

use crangram_client::{
    SearchPhase, StarSubscription, StarTransaction, StarTransferStatus, StarsList, StarsPage,
    SubscriptionStatus,
};
use cranpose::{
    prelude::{
        Column, ColumnSpec, LazyColumn, LazyColumnSpec, LazyItems, LazyListScope, Modifier, Text,
        composable, rememberLazyListState,
    },
    text::FontWeight,
};
use cranpose_coroflow::{Handle, StateFlowCollect};

use crate::{
    presentation::SettingsViewModel,
    theme::{CrangramPalette, text_style},
    widgets::{PillButton, glass_modal_modifier},
};

#[composable]
pub(super) fn StarsHistoryDialog(vm: Handle<SettingsViewModel>, palette: CrangramPalette) {
    let details = vm.get().account_details().collectAsStateWithLifecycle();
    let history = details.read(|profile| profile.stars_history.clone());
    ActivityList(
        history,
        "Stars history",
        "transactions",
        vm,
        palette,
        |row| row_key((&row.id, row.refund)),
        TransactionRow,
    );
}

fn row_key(value: impl Hash) -> u64 {
    let mut key = DefaultHasher::new();
    value.hash(&mut key);
    key.finish()
}

#[composable]
pub(super) fn SubscriptionsDialog(vm: Handle<SettingsViewModel>, palette: CrangramPalette) {
    let details = vm.get().account_details().collectAsStateWithLifecycle();
    let list = details.read(|profile| profile.stars_subscriptions.clone());
    ActivityList(
        list,
        "Stars subscriptions",
        "subscriptions",
        vm,
        palette,
        |row| row_key(&row.id),
        SubscriptionRow,
    );
}

#[composable]
fn ActivityList<T: Clone + PartialEq + 'static>(
    history: StarsList<T>,
    title: &'static str,
    noun: &'static str,
    vm: Handle<SettingsViewModel>,
    palette: CrangramPalette,
    key_for: fn(&T) -> u64,
    draw: fn(&T, CrangramPalette),
) {
    let scroll = rememberLazyListState();
    super::AccountPage(title, "stars-history-back", vm, palette, move || {
        let entries = Arc::clone(&history.entries);
        let empty = entries.is_empty();
        if !empty {
            LazyColumn(
                glass_modal_modifier(
                    Modifier::empty().weight(1.0).fill_max_width(),
                    20.0,
                    palette,
                )
                .padding(10.0),
                scroll,
                LazyColumnSpec::new(),
                move |scope| {
                    let rows = Arc::clone(&entries);
                    let keys = Arc::clone(&entries);
                    scope.items(
                        LazyItems::new(rows.len()).key(move |i| key_for(&keys[i])),
                        move |i| draw(&rows[i], palette),
                    );
                },
            );
        }
        let more = history.next_offset.is_some();
        let (label, page) = match history.phase {
            SearchPhase::Loading => {
                Text(
                    format!("Loading {noun}…"),
                    Modifier::empty(),
                    text_style(15.0, FontWeight::NORMAL, palette.text_secondary),
                );
                return;
            }
            SearchPhase::Failed | SearchPhase::Offline => (
                format!("Could not load {noun} · Retry"),
                if more {
                    StarsPage::Older
                } else {
                    StarsPage::Latest
                },
            ),
            SearchPhase::Ready if more => (format!("Older {noun}"), StarsPage::Older),
            SearchPhase::Ready => {
                if empty {
                    Text(
                        format!("No Stars {noun}"),
                        Modifier::empty(),
                        text_style(15.0, FontWeight::NORMAL, palette.text_secondary),
                    );
                }
                (format!("Refresh {noun}"), StarsPage::Latest)
            }
        };
        PillButton(
            label,
            palette.surface,
            palette.accent_text,
            Modifier::empty()
                .fill_max_width()
                .test_tag("stars-history-load"),
            move || vm.get().on_load_stars_history(page),
        );
    });
}

#[composable]
fn TransactionRow(entry: &StarTransaction, palette: CrangramPalette) {
    let status = match entry.status {
        StarTransferStatus::Pending => " · Pending",
        StarTransferStatus::Failed => " · Failed",
        StarTransferStatus::Complete => "",
    };
    let kind = if entry.refund { "Refund · " } else { "" };
    let amount = format!("{kind}{}{status}", entry.amount);
    ActivityRow(
        &entry.source,
        entry.title.as_deref(),
        amount,
        crate::schedule_picker::delivery_label(entry.date),
        palette,
    );
}

fn interval(period: std::time::Duration) -> String {
    let seconds = period.as_secs();
    let (size, unit) = [(86_400_u64, "day"), (3_600, "hour"), (60, "minute")]
        .into_iter()
        .find(|(size, _)| seconds.is_multiple_of(*size))
        .unwrap_or((1, "second"));
    let count = seconds / size;
    if count == 1 {
        format!("every {unit}")
    } else {
        format!("every {count} {unit}s")
    }
}

#[composable]
fn SubscriptionRow(entry: &StarSubscription, palette: CrangramPalette) {
    let status = match entry.status {
        SubscriptionStatus::Canceled => "Canceled",
        SubscriptionStatus::CanceledByBot => "Canceled by bot",
        SubscriptionStatus::InsufficientBalance => "Insufficient Stars",
        SubscriptionStatus::CanRejoin => "Can rejoin",
        SubscriptionStatus::Renewing => "Period ends",
    };
    let amount = format!("{} {}", entry.amount, interval(entry.period));
    let date = format!(
        "{status} · {}",
        crate::schedule_picker::delivery_label(entry.until_date)
    );
    ActivityRow(&entry.source, entry.title.as_deref(), amount, date, palette);
}

#[composable]
fn ActivityRow(
    source: &str,
    title: Option<&str>,
    amount: String,
    date: String,
    palette: CrangramPalette,
) {
    let details = title.map_or_else(|| source.to_owned(), |name| format!("{name} · {source}"));
    Column(
        Modifier::empty()
            .fill_max_width()
            .padding_symmetric(2.0, 8.0),
        ColumnSpec::new(),
        move || {
            Text(
                details.clone(),
                Modifier::empty(),
                text_style(16.0, FontWeight::BOLD, palette.text_primary),
            );
            Text(
                amount.clone(),
                Modifier::empty(),
                text_style(15.0, FontWeight::NORMAL, palette.accent_text),
            );
            Text(
                date.clone(),
                Modifier::empty(),
                text_style(13.0, FontWeight::NORMAL, palette.text_secondary),
            );
        },
    );
}
