//! The device shares a file cache across accounts. Image blobs have separate retention rules.

use crangram_client::client::storage_usage::{FileCacheLimit, FileCacheUsage};
use cranpose::{
    prelude::{
        Column, ColumnSpec, ImeAction, KeyboardOptions, KeyboardType, LinearArrangement, Modifier,
        Row, RowSpec, ScrollState, Text, TextFieldState, composable, remember, window_insets,
    },
    text::FontWeight,
};
use cranpose_coroflow::Handle;

use super::size_label;
use crate::{
    presentation::SettingsViewModel,
    theme::{CrangramPalette, text_style},
    widgets::{InputFieldSpec, PillButton, PillButtonEnabled, StyledTextField},
};

#[composable]
pub(super) fn Controls(
    files: FileCacheUsage,
    vm: Handle<SettingsViewModel>,
    palette: CrangramPalette,
) {
    Row(
        Modifier::empty().fill_max_width(),
        RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            PillButton(
                format!("File limit · {} MiB", files.limit.mib()),
                palette.surface,
                palette.text_primary,
                Modifier::empty().weight(1.0).test_tag("storage-file-limit"),
                move || vm.get().on_edit_file_limit(),
            );
            PillButton(
                "Refresh".into(),
                palette.accent_soft,
                palette.accent_text,
                Modifier::empty().test_tag("storage-refresh"),
                move || vm.get().on_refresh_storage(),
            );
        },
    );
}

#[composable]
pub(super) fn Editor(
    files: FileCacheUsage,
    failed: bool,
    vm: Handle<SettingsViewModel>,
    palette: CrangramPalette,
) {
    let field =
        remember(|| TextFieldState::new(files.limit.mib().to_string())).with(|state| *state);
    let scroll = remember(|| ScrollState::new(0.0)).with(|state| *state);
    let insets = window_insets();
    let keyboard = (insets.ime.bottom - insets.safe_area.bottom).max(0.0);
    Column(
        Modifier::empty()
            .fill_max_width()
            .weight(1.0)
            .padding_each(0.0, 0.0, 0.0, keyboard)
            .vertical_scroll(scroll, false),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(12.0)),
        move || {
            Text(
                "Maximum file cache size",
                Modifier::empty(),
                text_style(18.0, FontWeight::SEMI_BOLD, palette.text_primary),
            );
            Text(
                format!(
                    "{} used · {} MiB limit",
                    size_label(files.used_bytes),
                    files.limit.mib()
                ),
                Modifier::empty(),
                text_style(15.0, FontWeight::MEDIUM, palette.accent_text),
            );
            Text(
                "This limit covers downloaded files and streams for all accounts on this device. Images in the photo cache have separate retention settings.",
                Modifier::empty(),
                text_style(14.0, FontWeight::NORMAL, palette.text_secondary),
            );
            StyledTextField(
                field,
                InputFieldSpec::single_line("Maximum size in MiB").with_keyboard(KeyboardOptions {
                    keyboard_type: KeyboardType::Number,
                    ime_action: ImeAction::Done,
                    auto_correct: false,
                    ..KeyboardOptions::default()
                }),
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("storage-limit-mib"),
                palette,
            );
            let proposed = field
                .text()
                .trim()
                .parse::<u64>()
                .ok()
                .and_then(FileCacheLimit::from_mib);
            let pressure = proposed.is_some_and(|new| new.bytes() < files.used_bytes);
            let hint = if failed {
                "The device could not save this limit. Check available storage and try again."
            } else if proposed.is_none() {
                "Enter a positive whole number of MiB."
            } else if pressure {
                "Saving will remove the least recently used copies first. Files in use and queued downloads can keep usage above the limit."
            } else {
                "The cache removes older copies as it fills. Active readers and queued downloads keep their files."
            };
            Text(
                hint,
                Modifier::empty().test_tag("storage-limit-hint"),
                text_style(14.0, FontWeight::NORMAL, palette.text_secondary),
            );
            PillButtonEnabled(
                if pressure {
                    "Save and remove old copies"
                } else {
                    "Save limit"
                }
                .into(),
                palette.accent,
                palette.text_on_accent,
                proposed.is_some_and(|new| new != files.limit),
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("storage-limit-save"),
                move || {
                    if let Some(new) = proposed {
                        vm.get().on_apply_file_limit(new);
                    }
                },
            );
            let default_mib = FileCacheLimit::default().mib();
            PillButton(
                format!("Use default · {default_mib} MiB"),
                palette.surface,
                palette.text_primary,
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("storage-limit-default"),
                move || {
                    field.set_text(default_mib.to_string());
                },
            );
            PillButton(
                "Cancel".into(),
                palette.surface,
                palette.text_primary,
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("storage-limit-cancel"),
                move || vm.get().on_cancel_file_limit(),
            );
        },
    );
}
