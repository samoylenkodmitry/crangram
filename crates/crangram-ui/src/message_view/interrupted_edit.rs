//! An interrupted edit belongs to one message. Its contents must stay out of the chat draft.
use crangram_client::InterruptedEdit;
use cranpose::{
    clipboard_session::clipboard_write_text,
    prelude::{Modifier, Text, TextWithOptions, composable, rememberMutableStateOf},
    text::FontWeight,
    widgets::{FlowRow, FlowSpec},
};
use cranpose_coroflow::{Handle, StateFlowCollect};

use crate::{
    presentation::{ChatViewModel, ComposerMode},
    theme::{CrangramPalette, text_style},
    widgets::{PillButton, single_line_options},
};

#[composable]
pub(super) fn EditRecovery(
    edit: InterruptedEdit,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    let confirmation = rememberMutableStateOf(|| false);
    let confirming = confirmation.get();
    let mode = vm.get().composer_mode().collectAsStateWithLifecycle().get();
    if matches!(mode, ComposerMode::Edit { .. }) {
        return;
    }
    let state = vm.get().ui_state().collectAsStateWithLifecycle().get();
    let read_only = state.dialog.is_some_and(|d| !d.can_post);
    let copy_only = read_only || edit.original_changed;
    let id = edit.message_id;
    Text(
        if confirming {
            "Discard your local edit?"
        } else if edit.original_changed {
            "Message changed"
        } else {
            "Edit unconfirmed"
        },
        Modifier::empty(),
        text_style(12.0, FontWeight::MEDIUM, palette.text_primary),
    );
    TextWithOptions(
        edit.text.to_string(),
        Modifier::empty(),
        text_style(12.0, FontWeight::NORMAL, palette.text_secondary),
        single_line_options(),
    );
    FlowRow(
        Modifier::empty(),
        FlowSpec::new()
            .main_axis_spacing(6.0)
            .cross_axis_spacing(4.0),
        move || {
            if confirming {
                PillButton(
                    "Cancel".into(),
                    palette.sidebar_bg,
                    palette.text_primary,
                    Modifier::empty().test_tag("keep-edit"),
                    move || confirmation.set(false),
                );
                PillButton(
                    "Remove edit".into(),
                    palette.sidebar_bg,
                    palette.danger_red,
                    Modifier::empty().test_tag("remove-edit"),
                    move || vm.get().on_discard_edit(id),
                );
            } else {
                if copy_only {
                    let copy = std::sync::Arc::clone(&edit.text);
                    PillButton(
                        "Copy edit".into(),
                        palette.sidebar_bg,
                        palette.text_primary,
                        Modifier::empty().test_tag("copy-edit"),
                        move || {
                            clipboard_write_text(&copy);
                        },
                    );
                } else {
                    PillButton(
                        "Resume edit".into(),
                        palette.sidebar_bg,
                        palette.text_primary,
                        Modifier::empty().test_tag("resume-edit"),
                        move || vm.get().on_resume_edit(id),
                    );
                }
                PillButton(
                    "Discard".into(),
                    palette.sidebar_bg,
                    palette.text_primary,
                    Modifier::empty().test_tag("discard-edit"),
                    move || confirmation.set(true),
                );
            }
        },
    );
}
