//! The native picker selects a document. Only Save reads and uploads its bytes.
use crangram_client::QuickReplyAction as Action;
use cranpose::{
    prelude::{
        FilePickerOptions, Modifier, Text, TextFieldState, composable, rememberMutableStateOf,
        rememberMutableStateOfNeverEqual, rememberOpenFileLauncher,
    },
    text::FontWeight,
};
use cranpose_coroflow::{Handle, rememberCoroutineScope};
use cranpose_services::ContentHandle;

use crate::{
    presentation::QuickRepliesViewModel,
    theme::{CrangramPalette, text_style},
    widgets::{PillButton, PillButtonEnabled},
};

#[composable]
pub(super) fn SaveMessage(
    vm: Handle<QuickRepliesViewModel>,
    body: TextFieldState,
    checked: &str,
    palette: CrangramPalette,
) {
    let selected = rememberMutableStateOfNeverEqual(|| None::<ContentHandle>);
    let busy = rememberMutableStateOf(|| false);
    let error = rememberMutableStateOf(|| None::<&'static str>);
    let scope = rememberCoroutineScope();
    let picker =
        rememberOpenFileLauncher("crangram.quick-reply-file", move |result| match result {
            Ok(Some(file)) => {
                selected.set(Some(file));
                error.set(None);
            }
            Ok(None) => {}
            Err(_) => error.set(Some("Could not open the file picker.")),
        });
    let file = selected.get();
    if let Some(ref handle) = file {
        Text(
            format!("Add {} to /{checked}", handle.metadata().name),
            Modifier::empty().test_tag("quick-file-name"),
            text_style(15., FontWeight::MEDIUM, palette.text_primary),
        );
    }
    if let Some(message) = error.get() {
        Text(
            message,
            Modifier::empty().test_tag("quick-file-error"),
            text_style(14., FontWeight::NORMAL, palette.text_secondary),
        );
    }
    if busy.get() {
        Text(
            "Reading file…",
            Modifier::empty(),
            text_style(14., FontWeight::NORMAL, palette.text_secondary),
        );
        return;
    }
    let attached = file.is_some();
    PillButton(
        if attached {
            "Remove file"
        } else {
            "Attach file"
        }
        .into(),
        palette.surface,
        palette.accent_text,
        Modifier::empty()
            .fill_max_width()
            .test_tag("quick-file-pick"),
        move || {
            error.set(None);
            if attached {
                selected.set(None);
            } else {
                picker.launch(FilePickerOptions::default());
            }
        },
    );
    let checked = checked.to_owned();
    PillButtonEnabled(
        if attached {
            "Save file to shortcut"
        } else {
            "Save message"
        }
        .into(),
        palette.accent,
        palette.text_on_accent,
        attached || !body.text().trim().is_empty(),
        Modifier::empty()
            .fill_max_width()
            .test_tag("quick-reply-save"),
        move || {
            if busy.get() {
                return;
            }
            let name = checked.clone();
            let Some(handle) = selected.get() else {
                vm.get().on_action(Action::Save {
                    name,
                    body: body.text(),
                });
                return;
            };
            let caption = body.text();
            let meta = handle.metadata();
            busy.set(true);
            scope.get().launch(async move {
                let result = crate::upload_content::read(
                    handle,
                    "This file exceeds the upload limit.",
                    "Could not read this file.",
                )
                .await;
                match result {
                    Ok(bytes) if !bytes.is_empty() => {
                        let mime_type = meta
                            .mime_type
                            .filter(|s| !s.is_empty())
                            .unwrap_or_else(|| "application/octet-stream".into());
                        vm.get().on_action(Action::SaveFile {
                            name,
                            file_name: meta.name,
                            mime_type,
                            bytes,
                            caption,
                        });
                    }
                    Ok(_) => error.set(Some("Choose a non-empty file.")),
                    Err(message) => error.set(Some(message)),
                }
                busy.set(false);
            });
        },
    );
}
