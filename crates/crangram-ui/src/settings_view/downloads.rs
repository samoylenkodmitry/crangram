//! Transfers across chats, including interrupted files.
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    sync::Arc,
};

use crangram_client::model::{DownloadAction, DownloadStatus, FileProgress};
use cranpose::{
    prelude::{
        Column, ColumnSpec, LazyColumn, LazyColumnSpec, LazyItems, LazyListScope,
        LinearArrangement, Modifier, Row, RowSpec, Text, TextWithOptions, composable,
        rememberLazyListState,
    },
    text::FontWeight,
};
use cranpose_coroflow::{Handle, StateFlowCollect};

use crate::{
    presentation::SettingsViewModel,
    theme::{CrangramPalette, text_style},
    widgets::{PillButton, glass_modal_modifier, single_line_options},
};

#[composable]
pub(super) fn DownloadsDialog(vm: Handle<SettingsViewModel>, palette: CrangramPalette) {
    let files = vm.get().downloads().collectAsStateWithLifecycle().get();
    let scroll = rememberLazyListState();
    super::AccountPage("Downloads", "downloads-back", vm, palette, move || {
        if files.is_empty() {
            Text(
                "No downloads in progress",
                Modifier::empty().test_tag("downloads-empty"),
                text_style(15.0, FontWeight::NORMAL, palette.text_secondary),
            );
            return;
        }
        let rows = Arc::clone(&files);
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
                let keys = Arc::clone(&rows);
                let items = Arc::clone(&rows);
                scope.items(
                    LazyItems::new(items.len()).key(move |i| {
                        let file = &keys[i];
                        let mut key = DefaultHasher::new();
                        (file.chat.stable_key(), file.message_id, file.document_id).hash(&mut key);
                        key.finish()
                    }),
                    move |i| {
                        DownloadRow(items[i].clone(), vm, palette);
                    },
                );
            },
        );
    });
}

#[composable]
fn DownloadRow(file: FileProgress, vm: Handle<SettingsViewModel>, palette: CrangramPalette) {
    let (status, label, action) = match file.status {
        DownloadStatus::Loading => ("Downloading", "Pause", DownloadAction::Pause),
        DownloadStatus::Paused => ("Paused", "Resume", DownloadAction::Resume),
        DownloadStatus::Failed => ("Failed", "Retry", DownloadAction::Resume),
    };
    let (chat, message_id, document_id) = (file.chat, file.message_id, file.document_id);
    let submit = move |op| vm.get().on_download(chat, message_id, document_id, op);
    Column(
        Modifier::empty()
            .fill_max_width()
            .padding_symmetric(2.0, 8.0),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            TextWithOptions(
                file.name.to_string(),
                Modifier::empty().fill_max_width(),
                text_style(16.0, FontWeight::SEMI_BOLD, palette.text_primary),
                single_line_options(),
            );
            Text(
                format!("{status} · {}%", file.percent),
                Modifier::empty(),
                text_style(14.0, FontWeight::NORMAL, palette.text_secondary),
            );
            let name = Arc::clone(&file.name);
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(8.0)),
                move || {
                    PillButton(
                        label.into(),
                        palette.accent_soft,
                        palette.accent_text,
                        Modifier::empty()
                            .weight(1.0)
                            .content_description(format!("{label} {name}")),
                        move || submit(action),
                    );
                    PillButton(
                        "Cancel".into(),
                        palette.surface,
                        palette.danger_red,
                        Modifier::empty()
                            .weight(1.0)
                            .content_description(format!("Cancel {name}")),
                        move || submit(DownloadAction::Cancel),
                    );
                },
            );
        },
    );
}
