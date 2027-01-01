//! The pending edit remains local until the user selects a copy.
use std::sync::Arc;

use crangram_client::{
    DraftReply,
    client::{DraftChoice, DraftConflict, DraftPreviewPreference, DraftTarget},
};
use cranpose::{
    prelude::{
        Column, ColumnSpec, LinearArrangement, Modifier, ScrollState, Text, TextFieldState,
        composable, remember, rememberMutableStateOf,
    },
    text::FontWeight,
};
use cranpose_coroflow::{Handle, StateFlowCollect};

use crate::{
    list_actions::ActionDialog,
    presentation::ChatViewModel,
    theme::{CrangramPalette, text_style},
    widgets::{Callback, PillButton, glass_modal_modifier},
};

#[composable]
pub(super) fn DraftReview(
    target: DraftTarget,
    editor: TextFieldState,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    let selected = rememberMutableStateOf(|| None::<Arc<DraftConflict>>);
    let remote = vm
        .get()
        .ui_state()
        .collectAsStateWithLifecycle()
        .read(|state| state.messages.draft_conflict.clone());
    let Some(draft) = remote.filter(|d| d.target == target) else {
        PillButton(
            "Saved on this device · Sync draft".into(),
            palette.surface_elevated,
            palette.accent_text,
            Modifier::empty().test_tag("draft-sync-retry"),
            move || vm.get().on_retry_draft(target, editor.text()),
        );
        return;
    };
    let reviewing = selected.read(|value| {
        value
            .as_ref()
            .is_some_and(|shown| Arc::ptr_eq(shown, &draft))
    });
    let current = Arc::clone(&draft);
    PillButton(
        "Drafts differ · Review".into(),
        palette.surface_elevated,
        palette.accent_text,
        Modifier::empty().test_tag("draft-review"),
        move || selected.set(Some(current.clone())),
    );
    if !reviewing {
        return;
    }

    let dismiss = move || selected.set(None);
    ActionDialog(Callback::new(dismiss), move |place| {
        let scroll = remember(|| ScrollState::new(0.0)).with(|state| *state);
        let copy = draft.clone();
        Column(
            glass_modal_modifier(
                place
                    .padding(16.0)
                    .width_in(0.0, 380.0)
                    .test_tag("draft-review-dialog"),
                22.0,
                palette,
            )
            .padding(16.0)
            .clip_to_bounds()
            .vertical_scroll(scroll, false),
            ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(12.0)),
            move || {
                Text(
                    "Choose a draft",
                    Modifier::empty(),
                    text_style(20.0, FontWeight::MEDIUM, palette.text_primary),
                );
                let effects = vm
                    .get()
                    .effects_dice_emoji()
                    .collectAsStateWithLifecycle()
                    .get();
                let effect_name = |id| {
                    effects
                        .available_effects
                        .iter()
                        .find(|item| item.id == id)
                        .map_or_else(
                            || "Message effect selected".to_owned(),
                            |item| format!("{} Message effect", item.emoticon),
                        )
                };
                let (reply, preview) =
                    vm.get()
                        .ui_state()
                        .collectAsStateWithLifecycle()
                        .read(|state| {
                            let messages = &state.messages;
                            (
                                messages
                                    .active_draft_reply
                                    .clone()
                                    .map(DraftReply::Local)
                                    .or_else(|| {
                                        messages
                                            .active_draft_external
                                            .clone()
                                            .map(DraftReply::External)
                                    }),
                                messages.active_draft_preview,
                            )
                        });
                DraftText(
                    "This device".to_owned(),
                    editor.text(),
                    reply,
                    preview,
                    effects.selected_effect_id.map(effect_name),
                    palette,
                );
                let clear = copy.text.is_empty() && copy.reply.is_none();
                let origin = if clear {
                    "Telegram cleared the draft"
                } else {
                    "Last Telegram draft"
                };
                let label = copy.date.filter(|&date| date > 0).map_or_else(
                    || origin.to_owned(),
                    |date| {
                        format!(
                            "{origin} · {}",
                            crate::schedule_picker::delivery_label(date)
                        )
                    },
                );
                DraftText(
                    label,
                    copy.text.clone(),
                    copy.reply.clone(),
                    copy.preview,
                    copy.effect.map(effect_name),
                    palette,
                );
                let chosen = copy.clone();
                let choose = move |choice| {
                    if selected
                        .get_non_reactive()
                        .is_some_and(|shown| Arc::ptr_eq(&shown, &chosen))
                    {
                        dismiss();
                        vm.get()
                            .on_resolve_draft(chosen.clone(), editor.text(), choice);
                    }
                };
                let local = choose.clone();
                PillButton(
                    "Sync this device’s draft".into(),
                    palette.accent,
                    palette.text_on_accent,
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag("draft-choose-local"),
                    move || local(DraftChoice::Local),
                );
                PillButton(
                    if clear {
                        "Clear local draft"
                    } else {
                        "Use Telegram draft"
                    }
                    .into(),
                    palette.surface,
                    if clear {
                        palette.danger_red
                    } else {
                        palette.accent_text
                    },
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag("draft-choose-telegram"),
                    move || choose(DraftChoice::Telegram),
                );
                PillButton(
                    "Cancel".into(),
                    palette.surface,
                    palette.text_secondary,
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag("draft-review-cancel"),
                    dismiss,
                );
            },
        );
    });
}

#[composable]
fn DraftText(
    label: String,
    text: String,
    reply: Option<DraftReply>,
    preview: DraftPreviewPreference,
    effect: Option<String>,
    palette: CrangramPalette,
) {
    Text(
        label,
        Modifier::empty(),
        text_style(14.0, FontWeight::MEDIUM, palette.accent_text),
    );
    Text(
        if text.is_empty() {
            "No text".to_owned()
        } else {
            text
        },
        Modifier::empty().fill_max_width(),
        text_style(16.0, FontWeight::NORMAL, palette.text_primary),
    );
    let response = reply.map(|r| {
        r.quote().map_or_else(
            || "Reply to a message".to_owned(),
            |quote| format!("Reply to “{}”", quote.preview()),
        )
    });
    let position = match preview {
        DraftPreviewPreference::Automatic => None,
        DraftPreviewPreference::Disabled => Some("Link preview off".to_owned()),
        DraftPreviewPreference::MediaAbove => Some("Preview above text".to_owned()),
    };
    for detail in [response, position, effect].into_iter().flatten() {
        Text(
            detail,
            Modifier::empty(),
            text_style(14.0, FontWeight::NORMAL, palette.text_secondary),
        );
    }
}
