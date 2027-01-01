//! The pending edit remains local until the user selects a copy.
use std::sync::Arc;

use crangram_client::{
    ChatMessage, DraftReply, TextStyleKind,
    client::{DraftChoice, DraftConflict, DraftPreviewPreference, DraftTarget},
    rich_text::preview_text,
};
use cranpose::{
    prelude::{
        Column, ColumnSpec, LaunchedEffect, LinearArrangement, LinkedText, Modifier, ScrollState,
        Text, TextFieldState, composable, key, remember, rememberMutableStateOf,
    },
    text::FontWeight,
};
use cranpose_coroflow::{Handle, StateFlowCollect};

use crate::{
    list_actions::ActionDialog,
    presentation::ChatViewModel,
    switch_row::{SwitchLabel, SwitchRow},
    theme::{CrangramPalette, text_style},
    widgets::{Callback, FocusRef, PillButton, glass_modal_modifier},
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
                let focus = remember(FocusRef::new).with(Clone::clone);
                Text(
                    "Choose a draft",
                    Modifier::empty()
                        .heading()
                        .focus_requester(focus.as_requester())
                        .focusable(),
                    text_style(20.0, FontWeight::MEDIUM, palette.text_primary),
                );
                LaunchedEffect((), async move |_| focus.request_focus());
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
                let (reply, remote_reply, preview) = vm
                    .get()
                    .ui_state()
                    .collectAsStateWithLifecycle()
                    .read(|state| {
                        let messages = &state.messages;
                        let local = messages
                            .active_draft_reply
                            .clone()
                            .map(DraftReply::Local)
                            .or_else(|| {
                                messages
                                    .active_draft_external
                                    .clone()
                                    .map(DraftReply::External)
                            });
                        let label = |reply: &DraftReply| {
                            reply_description(reply, &messages.active_messages)
                        };
                        (
                            local.as_ref().map(label),
                            copy.reply.as_ref().map(label),
                            messages.active_draft_preview,
                        )
                    });
                DraftText(
                    "draft-local-spoilers",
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
                    "draft-telegram-spoilers",
                    label,
                    copy.text.clone(),
                    remote_reply,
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

fn reply_description(reply: &DraftReply, history: &[ChatMessage]) -> String {
    if let Some(quote) = reply.quote() {
        let label = match reply {
            DraftReply::Local(_) => "Reply to",
            DraftReply::External(_) => "Quote from another chat",
        };
        return format!("{label} “{}”", quote.preview());
    }
    if let DraftReply::Local(local) = reply
        && let Some(message) = history.iter().find(|m| m.id == local.message_id)
        && !message.protected
        && message.ttl_seconds == 0
        && message.ttl_remaining_secs.is_none()
    {
        let line = crangram_client::updates::message_preview(message);
        if !line.is_empty() {
            return format!("Reply to “{line}”");
        }
    }
    "Reply to a message".to_owned()
}

#[composable]
fn DraftBody(tag: &'static str, source: String, palette: CrangramPalette) {
    let style = text_style(16.0, FontWeight::NORMAL, palette.text_primary);
    let body = Modifier::empty().fill_max_width();
    if source.is_empty() {
        Text("No text", body, style);
        return;
    }
    let rich = crangram_client::parse_markdown(&source);
    let hidden = rich
        .entities
        .iter()
        .any(|span| span.kind == TextStyleKind::Spoiler);
    if hidden {
        let reveal = key((tag, source), || rememberMutableStateOf(|| false));
        SwitchRow(
            SwitchLabel::new("Show spoilers", tag),
            reveal.get(),
            palette,
            move |next| reveal.set(next),
        );
        if !reveal.get() {
            Text(
                preview_text(&rich.text, &rich.entities).into_owned(),
                body,
                style,
            );
            return;
        }
    }
    // Keep links inert while comparing edits. Equal labels can hide different destinations.
    let rendered =
        crate::media_cards::annotated_body(&rich.text, &rich.entities, palette, Vec::new());
    LinkedText(rendered, body, style, |_| {});
    for span in &rich.entities {
        if let TextStyleKind::Link(url) = &span.kind {
            Text(
                url.clone(),
                Modifier::empty().fill_max_width(),
                text_style(14.0, FontWeight::NORMAL, palette.text_secondary),
            );
        }
    }
}

#[composable]
fn DraftText(
    tag: &'static str,
    label: String,
    text: String,
    response: Option<String>,
    preview: DraftPreviewPreference,
    effect: Option<String>,
    palette: CrangramPalette,
) {
    Text(
        label,
        Modifier::empty(),
        text_style(14.0, FontWeight::MEDIUM, palette.accent_text),
    );
    DraftBody(tag, text, palette);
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
