// Offline JSON export archive browser for CranGram (`crangram-export.json`) and
// Telegram Desktop (`result.json`) exports (`README.md:1037`).

use std::sync::Arc;

use coroflow::{Dispatchers, MainScope};
use crangram_client::{
    MAX_OFFLINE_EXPORT_BYTES, OfflineExportArchive, OfflineExportChat, SharedBytes,
};
use cranpose::{
    prelude::{
        Column, ColumnSpec, FileFilter, FilePickerOptions, LinearArrangement, Modifier,
        MutableState, Row, RowSpec, Text, TextFieldState, VerticalAlignment, composable, remember,
        rememberMutableStateOf, rememberOpenFileLauncher,
    },
    text::FontWeight,
    widgets::{FlowRow, FlowSpec},
};
use cranpose_coroflow::{Handle, rememberCoroutineScope};

use crate::{
    theme::{CrangramPalette, text_style},
    widgets::{InputFieldSpec, PillButton, StyledTextField},
};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct LoadedOfflineArchive {
    file_name: String,
    archive: Arc<OfflineExportArchive>,
}

fn spawn_archive_parse(
    scope: Handle<MainScope>,
    file_name: String,
    bytes: Vec<u8>,
    selected_chat: MutableState<usize>,
    load_error: MutableState<Option<String>>,
    loaded: MutableState<Option<LoadedOfflineArchive>>,
) {
    if bytes.len() > MAX_OFFLINE_EXPORT_BYTES {
        load_error.set(Some(
            "Export archive exceeds the 32 MiB offline browser limit.".to_owned(),
        ));
        return;
    }
    scope.get().launch(async move {
        let parsed = coroflow::with_context(&Dispatchers::default_pool(), async move {
            OfflineExportArchive::parse_json(&bytes)
        })
        .await;
        match parsed {
            Ok(Ok(archive)) => {
                selected_chat.set(0);
                load_error.set(None);
                loaded.set(Some(LoadedOfflineArchive {
                    file_name,
                    archive: Arc::new(archive),
                }));
            }
            Ok(Err(err)) => load_error.set(Some(err.to_string())),
            Err(_) => {}
        }
    });
}

#[composable]
pub(crate) fn OfflineExportBrowserSection(
    last_export_json: Option<SharedBytes>,
    palette: CrangramPalette,
) {
    let loaded = rememberMutableStateOf(|| None::<LoadedOfflineArchive>);
    let load_error = rememberMutableStateOf(|| None::<String>);
    let selected_chat = rememberMutableStateOf(|| 0usize);
    let search_field = remember(|| TextFieldState::new("")).with(|s| *s);
    let scope = rememberCoroutineScope();

    let open_picker = rememberOpenFileLauncher("crangram.open-offline-export", move |picked| {
        if let Ok(Some(handle)) = picked {
            let file_name = handle.metadata().name;
            scope.get().launch(async move {
                match handle.read_all().await {
                    Ok(bytes) => spawn_archive_parse(
                        scope,
                        file_name,
                        bytes,
                        selected_chat,
                        load_error,
                        loaded,
                    ),
                    Err(err) => load_error.set(Some(format!("Could not read export file: {err}"))),
                }
            });
        }
    });

    let current = loaded.get();
    let error = load_error.get();
    let last_json = last_export_json;

    Column(
        Modifier::empty().fill_max_width(),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            Text(
                "Browse Offline Export",
                Modifier::empty(),
                text_style(13.5, FontWeight::BOLD, palette.text_primary),
            );
            Text(
                "Open a saved crangram-export.json or Telegram Desktop result.json archive locally without a network connection.",
                Modifier::empty(),
                text_style(12.0, FontWeight::NORMAL, palette.text_muted),
            );
            let open_btn_picker = open_picker.clone();
            let last_for_btn = last_json.clone();
            let has_loaded = current.is_some();
            FlowRow(
                Modifier::empty().fill_max_width(),
                FlowSpec::new()
                    .main_axis_spacing(6.0)
                    .cross_axis_spacing(6.0),
                move || {
                    let picker = open_btn_picker.clone();
                    PillButton(
                        "Open Export (.json)".to_owned(),
                        palette.accent_soft,
                        palette.accent_text,
                        Modifier::empty().test_tag("offline-export-open-btn"),
                        move || {
                            picker.launch(
                                FilePickerOptions::default()
                                    .with_title("Open Telegram or CranGram JSON Export")
                                    .with_filter(FileFilter::new("JSON export", &["json"])),
                            );
                        },
                    );
                    if let Some(raw) = last_for_btn.clone() {
                        PillButton(
                            "Browse Last Export".to_owned(),
                            palette.surface,
                            palette.text_primary,
                            Modifier::empty().test_tag("offline-export-browse-last-btn"),
                            move || {
                                spawn_archive_parse(
                                    scope,
                                    "crangram-export.json".to_owned(),
                                    raw.as_slice().to_vec(),
                                    selected_chat,
                                    load_error,
                                    loaded,
                                );
                            },
                        );
                    }
                    if has_loaded {
                        PillButton(
                            "Close Archive".to_owned(),
                            palette.surface,
                            palette.text_secondary,
                            Modifier::empty().test_tag("offline-export-close-btn"),
                            move || {
                                loaded.set(None);
                                load_error.set(None);
                                search_field.set_text("");
                            },
                        );
                    }
                },
            );
            if let Some(err) = error.clone() {
                Text(
                    err,
                    Modifier::empty().test_tag("offline-export-error"),
                    text_style(12.0, FontWeight::MEDIUM, palette.danger_red),
                );
            }
            if let Some(archive_entry) = current.clone() {
                OfflineArchiveBody(archive_entry, selected_chat, search_field, palette);
            }
        },
    );
}

#[composable]
fn OfflineArchiveBody(
    entry: LoadedOfflineArchive,
    selected_chat: MutableState<usize>,
    search_field: TextFieldState,
    palette: CrangramPalette,
) {
    let archive = &entry.archive;
    let total_msgs = archive.total_messages();
    let summary = format!(
        "{} · {} chats · {} msgs · {} contacts",
        entry.file_name,
        archive.chats.len(),
        total_msgs,
        archive.contacts.len(),
    );
    let profile_line = archive.profile.as_ref().map(|p| {
        if p.username.is_empty() {
            format!("Profile: {} (ID {})", p.name, p.user_id)
        } else {
            format!("Profile: {} (@{})", p.name, p.username)
        }
    });
    let query = search_field.text();
    let trimmed_query = query.trim().to_owned();
    let chats = archive.chats.clone();
    let hits = if trimmed_query.is_empty() {
        Vec::new()
    } else {
        archive.search_messages(&trimmed_query)
    };
    let active_idx = selected_chat.get().min(chats.len().saturating_sub(1));

    Column(
        crate::glass::card(Modifier::empty().fill_max_width(), 14.0, palette)
            .padding(12.0)
            .test_tag("offline-export-viewer"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            Text(
                summary.clone(),
                Modifier::empty().test_tag("offline-export-summary"),
                text_style(12.5, FontWeight::SEMI_BOLD, palette.accent_text),
            );
            if let Some(line) = profile_line.clone() {
                Text(
                    line,
                    Modifier::empty().test_tag("offline-export-profile"),
                    text_style(12.0, FontWeight::NORMAL, palette.text_secondary),
                );
            }
            StyledTextField(
                search_field,
                InputFieldSpec::single_line("Search exported messages…"),
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("offline-export-search-input"),
                palette,
            );
            if !trimmed_query.is_empty() {
                let hits_list = hits.clone();
                if hits_list.is_empty() {
                    Text(
                        "No exported messages match that query.",
                        Modifier::empty().test_tag("offline-export-no-hits"),
                        text_style(12.0, FontWeight::NORMAL, palette.text_muted),
                    );
                } else {
                    Text(
                        format!("{} matching message(s)", hits_list.len()),
                        Modifier::empty().test_tag("offline-export-hit-count"),
                        text_style(11.5, FontWeight::MEDIUM, palette.text_muted),
                    );
                    for (idx, hit) in hits_list.into_iter().take(12).enumerate() {
                        let chat_idx = hit.chat_index;
                        let label = format!("{} · {}: {}", hit.chat_title, hit.sender, hit.text);
                        PillButton(
                            label,
                            palette.surface,
                            palette.text_primary,
                            Modifier::empty()
                                .fill_max_width()
                                .test_tag(format!("offline-export-hit-{idx}")),
                            move || {
                                selected_chat.set(chat_idx);
                                search_field.set_text("");
                            },
                        );
                    }
                }
            } else if !chats.is_empty() {
                let chat_chips = chats.clone();
                FlowRow(
                    Modifier::empty().fill_max_width(),
                    FlowSpec::new()
                        .main_axis_spacing(6.0)
                        .cross_axis_spacing(6.0),
                    move || {
                        for (idx, chat) in chat_chips.iter().take(16).enumerate() {
                            let is_active = idx == active_idx;
                            PillButton(
                                format!("{} ({})", chat.title, chat.messages.len()),
                                if is_active {
                                    palette.accent
                                } else {
                                    palette.surface
                                },
                                if is_active {
                                    palette.text_on_accent
                                } else {
                                    palette.text_primary
                                },
                                Modifier::empty().test_tag(format!("offline-export-chat-{idx}")),
                                move || selected_chat.set(idx),
                            );
                        }
                    },
                );
                if let Some(chat) = chats.get(active_idx).cloned() {
                    OfflineChatTranscript(chat, palette);
                }
            }
        },
    );
}

#[composable]
fn OfflineChatTranscript(chat: OfflineExportChat, palette: CrangramPalette) {
    let title = chat.title.clone();
    let protected = chat.protected;
    let messages = chat.messages;
    Column(
        Modifier::empty().fill_max_width(),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(4.0)),
        move || {
            let header_title = title.clone();
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpaceBetween)
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    Text(
                        header_title.clone(),
                        Modifier::empty().test_tag("offline-export-active-chat-title"),
                        text_style(13.0, FontWeight::BOLD, palette.text_primary),
                    );
                },
            );
            if protected {
                Text(
                    "Protected content omitted from export.",
                    Modifier::empty().test_tag("offline-export-protected-notice"),
                    text_style(12.0, FontWeight::NORMAL, palette.text_muted),
                );
            } else if messages.is_empty() {
                Text(
                    "No messages recorded in this exported chat.",
                    Modifier::empty(),
                    text_style(12.0, FontWeight::NORMAL, palette.text_muted),
                );
            } else {
                for (idx, msg) in messages.iter().take(40).enumerate() {
                    let body = match (&msg.attachment, msg.text.is_empty()) {
                        (Some(att), true) => format!("[{att}]"),
                        (Some(att), false) => format!("[{att}] {}", msg.text),
                        (None, _) => msg.text.clone(),
                    };
                    let line = if msg.sender.is_empty() {
                        body
                    } else {
                        format!("{}: {body}", msg.sender)
                    };
                    Text(
                        line,
                        Modifier::empty()
                            .fill_max_width()
                            .rounded_corners(8.0)
                            .background(palette.surface)
                            .padding_symmetric(8.0, 5.0)
                            .test_tag(format!("offline-export-msg-{idx}")),
                        text_style(12.0, FontWeight::NORMAL, palette.text_primary),
                    );
                }
            }
        },
    );
}
