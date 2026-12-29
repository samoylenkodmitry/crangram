//! The account timer is distinct from chat cleanup and signing out.
use crangram_client::{AccountInactivity, InactivityDays};
use cranpose::{
    prelude::{
        Column, ColumnSpec, ImeAction, KeyboardOptions, KeyboardType, LinearArrangement, Modifier,
        Text, TextFieldState, composable, remember,
    },
    text::FontWeight,
};
use cranpose_coroflow::{Handle, StateFlowCollect};

use crate::{
    presentation::{InactivityEditor, SettingsViewModel},
    schedule_picker::PickerDialog,
    theme::{CrangramPalette, text_style},
    widgets::{InputFieldSpec, PillButton, PillButtonEnabled, StyledTextField},
};

fn period(value: InactivityDays) -> String {
    match value.days() {
        1 => "1 day".into(),
        n => format!("{n} days"),
    }
}

#[composable]
pub(super) fn InactivityDialog(
    vm: Handle<SettingsViewModel>,
    editor: InactivityEditor,
    palette: CrangramPalette,
) {
    let cancel = move || vm.get().on_cancel_inactivity();
    let status = vm.get().inactivity().collectAsStateWithLifecycle().get();
    let field = remember(|| TextFieldState::new("")).with(|s| *s);
    PickerDialog(palette, cancel, move |panel| {
        Column(
            panel.padding(16.0).test_tag("inactivity-editor"),
            ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
            move || {
                Text(
                    "Account inactivity",
                    Modifier::empty(),
                    text_style(18.0, FontWeight::BOLD, palette.text_primary),
                );
                if let InactivityEditor::Review { current, requested } = editor {
                    Text(
                        format!(
                            "Change the limit from {} to {}?",
                            period(current),
                            period(requested)
                        ),
                        Modifier::empty(),
                        text_style(16.0, FontWeight::SEMI_BOLD, palette.text_primary),
                    );
                    Text(
                        format!(
                            "Telegram will permanently delete your account and cloud data after {} without activity on any device.",
                            period(requested)
                        ),
                        Modifier::empty(),
                        text_style(14.0, FontWeight::NORMAL, palette.text_primary),
                    );
                    PillButtonEnabled(
                        "Confirm change".into(),
                        palette.accent,
                        palette.text_on_accent,
                        status.period() == Some(current),
                        Modifier::empty()
                            .fill_max_width()
                            .test_tag("inactivity-confirm"),
                        move || vm.get().on_save_inactivity(),
                    );
                } else {
                    DurationEditor(vm, field, status, palette);
                }
                PillButton(
                    if matches!(editor, InactivityEditor::Review { .. }) {
                        "Cancel".into()
                    } else {
                        "Back".into()
                    },
                    palette.surface,
                    palette.text_secondary,
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag("inactivity-back"),
                    cancel,
                );
            },
        );
    });
}

#[composable]
fn DurationEditor(
    vm: Handle<SettingsViewModel>,
    field: TextFieldState,
    status: AccountInactivity,
    palette: CrangramPalette,
) {
    let detail = match status {
        AccountInactivity::Idle | AccountInactivity::Loading => "Loading the current limit…",
        AccountInactivity::Saving => "Waiting for Telegram…",
        AccountInactivity::InvalidPeriod(_) => {
            "Telegram rejected that period. Try another number of days."
        }
        AccountInactivity::Unavailable => {
            "Telegram could not confirm the setting. Reload the current limit."
        }
        AccountInactivity::Unconfirmed => {
            "Telegram did not confirm the change. Check the current limit before trying again."
        }
        AccountInactivity::Current(_) => {
            "Telegram deletes your account and cloud data after this period without activity on any device."
        }
        AccountInactivity::Updated(_) => "Telegram confirmed the new inactivity limit.",
    };
    if let Some(value) = status.period() {
        Text(
            format!("Current limit · {}", period(value)),
            Modifier::empty(),
            text_style(16.0, FontWeight::SEMI_BOLD, palette.text_primary),
        );
    }
    Text(
        detail,
        Modifier::empty(),
        text_style(14.0, FontWeight::NORMAL, palette.text_secondary),
    );
    if status.period().is_some() {
        StyledTextField(
            field,
            InputFieldSpec::single_line("New limit in days").with_keyboard(KeyboardOptions {
                keyboard_type: KeyboardType::Number,
                ime_action: ImeAction::Done,
                auto_correct: false,
                ..KeyboardOptions::default()
            }),
            Modifier::empty()
                .fill_max_width()
                .test_tag("inactivity-days"),
            palette,
        );
        let enabled = vm.get().proposed_days(&field.text()).is_some();
        PillButtonEnabled(
            "Review change".into(),
            palette.accent,
            palette.text_on_accent,
            enabled,
            Modifier::empty()
                .fill_max_width()
                .test_tag("inactivity-review"),
            move || vm.get().on_review_inactivity(&field.text()),
        );
    } else if matches!(
        status,
        AccountInactivity::Unavailable | AccountInactivity::Unconfirmed
    ) {
        PillButton(
            "Reload limit".into(),
            palette.accent,
            palette.text_on_accent,
            Modifier::empty()
                .fill_max_width()
                .test_tag("inactivity-reload"),
            move || vm.get().on_open_inactivity(),
        );
    }
}
