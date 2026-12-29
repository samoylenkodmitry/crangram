//! On-device storage by conversation.

use std::sync::Arc;

use crangram_client::client::storage_usage::StorageUsage;
use cranpose::{
    prelude::{
        Column, ColumnSpec, LazyColumn, LazyColumnSpec, LazyItems, LazyListScope,
        LinearArrangement, Modifier, Row, RowSpec, Text, TextWithOptions, VerticalAlignment,
        composable, rememberLazyListState,
    },
    text::FontWeight,
};
use cranpose_coroflow::{Handle, StateFlowCollect};

use crate::{
    presentation::{SettingsViewModel, StorageState},
    theme::{CrangramPalette, text_style},
    widgets::{PillButton, format_bytes, glass_modal_modifier, single_line_options},
};

#[composable]
pub(super) fn StorageDialog(vm: Handle<SettingsViewModel>, palette: CrangramPalette) {
    let state = vm.get().storage().collectAsStateWithLifecycle().get();
    super::AccountPage("Storage usage", "storage-back", vm, palette, move || {
        match &state {
            StorageState::Loading => {
                Text(
                    "Measuring media…",
                    Modifier::empty(),
                    text_style(15.0, FontWeight::NORMAL, palette.text_secondary),
                );
                return;
            }
            StorageState::Unavailable => {
                Text(
                    "Could not measure storage.",
                    Modifier::empty(),
                    text_style(15.0, FontWeight::NORMAL, palette.text_primary),
                );
            }
            StorageState::Ready(report) => StorageReport(Arc::clone(report), palette),
        }
        PillButton(
            "Refresh".into(),
            palette.accent_soft,
            palette.accent_text,
            Modifier::empty()
                .fill_max_width()
                .test_tag("storage-refresh"),
            move || vm.get().on_refresh_storage(),
        );
    });
}

#[composable]
fn StorageReport(report: Arc<StorageUsage>, palette: CrangramPalette) {
    let scroll = rememberLazyListState();
    let total = report.total_bytes();
    let incomplete = report.incomplete;
    Column(
        glass_modal_modifier(Modifier::empty().fill_max_width(), 24.0, palette).padding(16.0),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(4.0)),
        move || {
            Text(
                "Media on this device",
                Modifier::empty(),
                text_style(14.0, FontWeight::MEDIUM, palette.text_secondary),
            );
            Text(
                if incomplete && total == 0 {
                    "Unavailable".to_string()
                } else {
                    size_label(total)
                },
                Modifier::empty(),
                text_style(30.0, FontWeight::BOLD, palette.text_primary),
            );
            if incomplete {
                Text(
                    "Some files could not be measured.",
                    Modifier::empty().test_tag("storage-incomplete"),
                    text_style(14.0, FontWeight::NORMAL, palette.text_secondary),
                );
            } else if total == 0 {
                Text(
                    "No cached media",
                    Modifier::empty().test_tag("storage-empty"),
                    text_style(14.0, FontWeight::NORMAL, palette.text_secondary),
                );
            }
        },
    );
    if total == 0 {
        return;
    }
    LazyColumn(
        glass_modal_modifier(
            Modifier::empty().weight(1.0).fill_max_width(),
            22.0,
            palette,
        )
        .padding(14.0),
        scroll,
        LazyColumnSpec::new(),
        move |scope| {
            let items = Arc::clone(&report);
            let keys = Arc::clone(&report);
            scope.items(
                LazyItems::new(items.chats.len())
                    .key(move |i| keys.chats[i].chat.stable_key().cast_unsigned()),
                move |i| {
                    let row = &items.chats[i];
                    StorageRow(row.title.clone(), row.bytes, palette);
                },
            );
            for (name, bytes) in [
                ("Shared files", report.shared_bytes),
                ("Other media", report.other_bytes),
                ("Unsent attachments", report.unsent_bytes),
            ] {
                if bytes > 0 {
                    scope.item(move || StorageRow(name.into(), bytes, palette));
                }
            }
            if report.unsent_bytes > 0 {
                scope.item(move || {
                    Text(
                        "Clearing the cache keeps unsent attachments.",
                        Modifier::empty(),
                        text_style(13.0, FontWeight::NORMAL, palette.text_secondary),
                    );
                });
            }
        },
    );
}

#[composable]
fn StorageRow(name: String, bytes: u64, palette: CrangramPalette) {
    Row(
        Modifier::empty()
            .fill_max_width()
            .padding_each(0.0, 10.0, 0.0, 10.0),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(10.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            TextWithOptions(
                name.clone(),
                Modifier::empty().weight(1.0),
                text_style(15.0, FontWeight::MEDIUM, palette.text_primary),
                single_line_options(),
            );
            Text(
                size_label(bytes),
                Modifier::empty(),
                text_style(15.0, FontWeight::MEDIUM, palette.accent_text),
            );
        },
    );
}

fn size_label(bytes: u64) -> String {
    format_bytes(i64::try_from(bytes).unwrap_or(i64::MAX))
}
