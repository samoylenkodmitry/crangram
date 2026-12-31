//! Settings-only actions for a fully reviewed shortcut.
use crangram_client::{QuickReplyAction, ReplyReview, ReplyShortcut, ShortcutChange};
use cranpose::{
    prelude::{Modifier, Text, TextFieldState, composable, remember, rememberMutableStateOf},
    text::FontWeight,
    widgets::{FlowRow, FlowSpec},
};
use cranpose_coroflow::Handle;

use crate::{
    presentation::QuickRepliesViewModel,
    theme::{CrangramPalette, text_style},
    widgets::{InputFieldSpec, PillButton, PillButtonEnabled, StyledTextField},
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Editor {
    Closed,
    Rename,
    Delete,
}

#[composable]
pub(super) fn OwnerActions(
    vm: Handle<QuickRepliesViewModel>,
    review: &ReplyReview,
    entries: &[ReplyShortcut],
    palette: CrangramPalette,
) {
    let Some(index) = entries.iter().position(|s| *s == review.shortcut) else {
        return;
    };
    let mode = rememberMutableStateOf(|| Editor::Closed);
    let selection = review.clone();
    let apply = move |change| {
        vm.get().on_action(QuickReplyAction::Manage {
            review: selection.clone(),
            change,
        });
    };
    let cancel = move || mode.set(Editor::Closed);
    match mode.get() {
        Editor::Closed => {
            let move_up = index > 0;
            let move_down = index + 1 < entries.len();
            FlowRow(
                Modifier::empty().fill_max_width(),
                FlowSpec::new()
                    .main_axis_spacing(8.0)
                    .cross_axis_spacing(8.0),
                move || {
                    PillButton(
                        "Rename".into(),
                        palette.surface,
                        palette.accent_text,
                        Modifier::empty().test_tag("quick-reply-rename"),
                        move || mode.set(Editor::Rename),
                    );
                    if move_up {
                        let shift = apply.clone();
                        PillButton(
                            "Move up".into(),
                            palette.surface,
                            palette.accent_text,
                            Modifier::empty().test_tag("quick-reply-up"),
                            move || shift(ShortcutChange::MoveEarlier),
                        );
                    }
                    if move_down {
                        let shift = apply.clone();
                        PillButton(
                            "Move down".into(),
                            palette.surface,
                            palette.accent_text,
                            Modifier::empty().test_tag("quick-reply-down"),
                            move || shift(ShortcutChange::MoveLater),
                        );
                    }
                    PillButton(
                        "Delete".into(),
                        palette.surface,
                        palette.danger_red,
                        Modifier::empty().test_tag("quick-reply-delete"),
                        move || mode.set(Editor::Delete),
                    );
                },
            );
            return;
        }
        Editor::Rename => {
            let original = review.shortcut.name.clone();
            let name = remember(move || TextFieldState::new(&original)).with(|field| *field);
            StyledTextField(
                name,
                InputFieldSpec::single_line("Shortcut name"),
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("quick-reply-rename-field"),
                palette,
            );
            let allowed = review
                .shortcut
                .replacement_name(entries, &name.text())
                .is_some();
            PillButtonEnabled(
                "Save name".into(),
                palette.accent,
                palette.text_on_accent,
                allowed,
                Modifier::empty().test_tag("quick-reply-rename-save"),
                move || apply(ShortcutChange::Rename(name.text())),
            );
        }
        Editor::Delete => {
            Text(
                format!("Delete /{} and all its messages?", review.shortcut.name),
                Modifier::empty(),
                text_style(15.0, FontWeight::NORMAL, palette.text_primary),
            );
            PillButton(
                "Delete shortcut".into(),
                palette.surface,
                palette.danger_red,
                Modifier::empty().test_tag("quick-reply-delete-confirm"),
                move || apply(ShortcutChange::Delete),
            );
        }
    }
    PillButton(
        "Cancel".into(),
        palette.surface,
        palette.accent_text,
        Modifier::empty().test_tag("quick-reply-manage-cancel"),
        cancel,
    );
}

#[composable]
pub(super) fn RemovePart(
    vm: Handle<QuickRepliesViewModel>,
    review: &ReplyReview,
    id: i32,
    palette: CrangramPalette,
) {
    let confirm = rememberMutableStateOf(|| false);
    if !confirm.get() {
        PillButton(
            "Remove message".into(),
            palette.surface,
            palette.danger_red,
            Modifier::empty().test_tag(format!("quick-part-remove-{id}")),
            move || confirm.set(true),
        );
        return;
    }
    let original = review.clone();
    PillButton(
        format!("Remove from /{}?", review.shortcut.name),
        palette.surface,
        palette.danger_red,
        Modifier::empty().test_tag(format!("quick-part-confirm-{id}")),
        move || {
            confirm.set(false);
            vm.get().on_action(QuickReplyAction::RemovePart {
                review: original.clone(),
                id,
            });
        },
    );
    PillButton(
        "Cancel".into(),
        palette.surface,
        palette.accent_text,
        Modifier::empty().test_tag(format!("quick-part-cancel-{id}")),
        move || confirm.set(false),
    );
}
