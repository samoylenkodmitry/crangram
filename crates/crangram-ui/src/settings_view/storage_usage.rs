//! Local media by chat and type.

mod browser;
mod file_limit;

use std::sync::Arc;

use crangram_client::client::storage_usage::{ChatStorage, StorageUsage};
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
            StorageState::Ready(browser) => {
                browser::StorageReport(browser, vm, palette);
                if !browser.selected.is_empty() || browser.chat.is_some() {
                    return;
                }
                if let Some(files) = browser.report.files {
                    file_limit::Controls(files, vm, palette);
                    return;
                }
            }
            StorageState::Limit { browser, failed } => {
                if let Some(files) = browser.report.files {
                    file_limit::Editor(files, *failed, vm, palette);
                }
                return;
            }
            StorageState::Review(browser) => {
                browser::ConfirmRemoval(browser, vm, palette);
                return;
            }
            StorageState::ConfirmClear { report, chat } => {
                if let Some(row) = report.chats.iter().find(|row| row.chat == *chat) {
                    ConfirmClearChat(row, Arc::clone(report), vm, palette);
                }
                return;
            }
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
fn ConfirmClearChat(
    row: &ChatStorage,
    report: Arc<StorageUsage>,
    vm: Handle<SettingsViewModel>,
    palette: CrangramPalette,
) {
    let chat = row.chat;
    let available = report.chat_items(chat).next().is_some();
    let bytes = size_label(row.bytes);
    let title = row.title.clone();
    Column(
        crate::glass::card(Modifier::empty().fill_max_width(), 22.0, palette)
            .padding(16.0)
            .test_tag("chat-cache-confirmation"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(12.0)),
        move || {
            TextWithOptions(
                title.clone(),
                Modifier::empty().fill_max_width(),
                text_style(18.0, FontWeight::BOLD, palette.text_primary),
                single_line_options(),
            );
            Text(
                format!(
                    "This chat uses {bytes} on this device. Shared files, pending transfers and unsent attachments stay on the device."
                ),
                Modifier::empty(),
                text_style(15.0, FontWeight::NORMAL, palette.text_secondary),
            );
            if available {
                let shown = Arc::clone(&report);
                PillButton(
                    "Choose files".into(),
                    palette.accent_soft,
                    palette.accent_text,
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag("chat-cache-browse"),
                    move || vm.get().on_browse_chat(&shown, chat),
                );
            }
            let shown = Arc::clone(&report);
            PillButton(
                "Remove cached media".into(),
                palette.danger_soft,
                palette.danger_red,
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("chat-cache-remove"),
                move || vm.get().on_confirm_clear_chat(&shown, chat),
            );
            PillButton(
                "Cancel".into(),
                palette.surface,
                palette.text_primary,
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("chat-cache-cancel"),
                move || vm.get().on_cancel_clear_chat(),
            );
        },
    );
}

#[composable]
fn ChatList(
    report: Arc<StorageUsage>,
    selectable: bool,
    vm: Handle<SettingsViewModel>,
    palette: CrangramPalette,
) {
    let total = report.total_bytes();
    if total == 0 {
        return;
    }
    let scroll = rememberLazyListState();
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
                    let chat = row.chat;
                    let selectable = selectable && items.account.is_some();
                    let modifier = if !selectable || chat.is_secret() {
                        Modifier::empty()
                    } else {
                        let shown = Arc::clone(&items);
                        Modifier::empty()
                            .test_tag(format!("storage-chat-{}", chat.stable_key()))
                            .clickable(move |_: cranpose::prelude::Point| {
                                vm.get().on_request_clear_chat(&shown, chat);
                            })
                    };
                    StorageRow(
                        row.title.clone(),
                        row.bytes,
                        modifier,
                        selectable && !chat.is_secret(),
                        palette,
                    );
                },
            );
            for (name, bytes) in [
                ("Pending downloads", report.queued_bytes),
                ("Shared files", report.shared_bytes),
                ("Other media", report.other_bytes),
                ("Unsent attachments", report.unsent_bytes),
            ] {
                if bytes > 0 {
                    scope.item(move || {
                        StorageRow(name.into(), bytes, Modifier::empty(), false, palette);
                    });
                }
            }
            if report.unsent_bytes > 0 || report.queued_bytes > 0 {
                scope.item(move || {
                    Text(
                        "Chat cleanup keeps pending downloads and unsent attachments.",
                        Modifier::empty(),
                        text_style(13.0, FontWeight::NORMAL, palette.text_secondary),
                    );
                });
            }
        },
    );
}

#[composable]
fn StorageRow(
    name: String,
    bytes: u64,
    modifier: Modifier,
    selectable: bool,
    palette: CrangramPalette,
) {
    Row(
        modifier
            .height_in(44.0, f32::INFINITY)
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
            if selectable {
                crate::icons::VectorIcon(
                    crate::icons::IconKind::ChevronRight,
                    palette.text_secondary,
                    15.0,
                );
            }
        },
    );
}

fn size_label(bytes: u64) -> String {
    format_bytes(i64::try_from(bytes).unwrap_or(i64::MAX))
}
