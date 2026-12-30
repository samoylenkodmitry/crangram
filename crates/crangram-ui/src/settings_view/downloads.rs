//! Transfers across chats, including interrupted files.
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    sync::Arc,
};

use crangram_client::model::{DownloadAction, DownloadBatch, DownloadStatus, FileProgress};
use cranpose::{
    prelude::{
        Column, ColumnSpec, LazyColumn, LazyColumnSpec, LazyItems, LazyListScope,
        LinearArrangement, Modifier, PointerEventKind, Row, RowSpec, Text, TextWithOptions,
        composable, rememberLazyListState,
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
        if files.len() > 1 {
            BatchControls(Arc::clone(&files), vm, palette);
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
                        DownloadRow(i, items[i].clone(), vm, palette);
                    },
                );
            },
        );
    });
}

#[composable]
fn BatchControls(
    files: Arc<[FileProgress]>,
    vm: Handle<SettingsViewModel>,
    palette: CrangramPalette,
) {
    let actions = [
        (DownloadBatch::Pause, "Pause all"),
        (DownloadBatch::Resume, "Resume all"),
    ]
    .map(|(op, label)| {
        // A single eligible file already has its own button.
        files
            .iter()
            .filter(|item| op.includes(item.status))
            .nth(1)
            .map(|_| (op, label))
    });
    if actions.iter().all(Option::is_none) {
        return;
    }
    Row(
        Modifier::empty().fill_max_width(),
        RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            for (op, label) in actions.into_iter().flatten() {
                let snapshot = Arc::clone(&files);
                PillButton(
                    label.into(),
                    palette.surface,
                    palette.text_primary,
                    Modifier::empty().weight(1.0),
                    move || vm.get().on_download_batch(Arc::clone(&snapshot), op),
                );
            }
        },
    );
}

#[composable]
fn DownloadRow(
    index: usize,
    file: FileProgress,
    vm: Handle<SettingsViewModel>,
    palette: CrangramPalette,
) {
    let (status, label, action) = match file.status {
        DownloadStatus::Loading => ("Downloading", "Pause", DownloadAction::Pause),
        DownloadStatus::Paused => ("Paused", "Resume", DownloadAction::Resume),
        DownloadStatus::Interrupted => ("Interrupted", "Resume", DownloadAction::Resume),
        DownloadStatus::Checking => ("Checking message", "Pause", DownloadAction::Pause),
        DownloadStatus::Failed => ("Failed", "Retry", DownloadAction::Resume),
    };
    let (chat, message_id, document_id) = (file.chat, file.message_id, file.document_id);
    let submit = move |op| vm.get().on_download(chat, message_id, document_id, op);
    let row_mod = Modifier::empty()
        .fill_max_width()
        .padding_symmetric(2.0, 8.0)
        .test_tag(format!("download-row-{document_id}"))
        .then(if index > 0 {
            Modifier::empty().pointer_input(
                ("download-drag-top", document_id),
                move |scope| async move {
                    scope
                        .await_pointer_event_scope(|await_scope| async move {
                            let mut drag_start_y = None::<f32>;
                            let mut promoted = false;
                            loop {
                                let ev = await_scope.await_pointer_event().await;
                                match ev.kind {
                                    PointerEventKind::Down => {
                                        drag_start_y = Some(ev.position.y);
                                        promoted = false;
                                    }
                                    PointerEventKind::Move if !promoted => {
                                        if let Some(start_y) = drag_start_y
                                            && start_y - ev.position.y >= 24.0
                                        {
                                            promoted = true;
                                            submit(DownloadAction::MoveToTop);
                                            ev.consume();
                                        }
                                    }
                                    PointerEventKind::Up | PointerEventKind::Cancel => {
                                        drag_start_y = None;
                                        promoted = false;
                                    }
                                    _ => {}
                                }
                            }
                        })
                        .await;
                },
            )
        } else {
            Modifier::empty()
        });
    Column(
        row_mod,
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
                    if index > 0 {
                        PillButton(
                            "Top".into(),
                            palette.surface,
                            palette.accent_text,
                            Modifier::empty()
                                .test_tag(format!("download-prioritize-{document_id}"))
                                .content_description(format!("Move {name} to top")),
                            move || submit(DownloadAction::MoveToTop),
                        );
                    }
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
