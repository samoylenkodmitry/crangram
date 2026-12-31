//! Read-only transaction list for My Stars.
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    sync::Arc,
};

use crangram_client::{SearchPhase, StarTransaction, StarTransferStatus, StarsPage};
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
    let scroll = rememberLazyListState();
    super::AccountPage(
        "Stars history",
        "stars-history-back",
        vm,
        palette,
        move || {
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
                            LazyItems::new(rows.len()).key(move |i| {
                                let mut key = DefaultHasher::new();
                                (&keys[i].id, keys[i].refund).hash(&mut key);
                                key.finish()
                            }),
                            move |i| TransactionRow(&rows[i], palette),
                        );
                    },
                );
            }
            let more = history.next_offset.is_some();
            let (label, page) = match history.phase {
                SearchPhase::Loading => {
                    Text(
                        "Loading transactions…",
                        Modifier::empty(),
                        text_style(15.0, FontWeight::NORMAL, palette.text_secondary),
                    );
                    return;
                }
                SearchPhase::Failed | SearchPhase::Offline => (
                    "Could not load transactions · Retry",
                    if more {
                        StarsPage::Older
                    } else {
                        StarsPage::Latest
                    },
                ),
                SearchPhase::Ready if more => ("Older transactions", StarsPage::Older),
                SearchPhase::Ready => {
                    if empty {
                        Text(
                            "No Stars transactions",
                            Modifier::empty(),
                            text_style(15.0, FontWeight::NORMAL, palette.text_secondary),
                        );
                    }
                    ("Refresh transactions", StarsPage::Latest)
                }
            };
            PillButton(
                label.to_owned(),
                palette.surface,
                palette.accent_text,
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("stars-history-load"),
                move || vm.get().on_load_stars_history(page),
            );
        },
    );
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
    let details = match &entry.title {
        Some(title) => format!("{title} · {}", entry.source),
        None => entry.source.to_owned(),
    };
    let date = crate::schedule_picker::delivery_label(entry.date);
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
