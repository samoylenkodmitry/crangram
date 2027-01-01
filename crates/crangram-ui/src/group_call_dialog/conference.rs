//! Standalone conferences have a separate, visit-scoped encrypted conversation.
mod reactions;

use crangram_client::{
    ConferenceChat, ConferenceMessage, ConferenceVerification, SendDeliveryMode, TextStyleKind,
    rich_text::{ComposeSyntax, preview_text},
};
use cranpose::{
    LaunchedEffect, TextFieldBuffer,
    prelude::{
        ImeAction, LinearArrangement, Modifier, Row, RowSpec, Text, TextFieldState,
        VerticalAlignment, composable, key, remember, rememberMutableStateOf,
    },
    text::{AnnotatedString, FontWeight},
};
use cranpose_coroflow::{Handle, StateFlowCollect};

use crate::{
    composer_assist::{ComposerFormatStrip, try_format_shortcut_for},
    presentation::GroupCallViewModel,
    theme::{CrangramPalette, text_style},
    widgets::{Callback, InputFieldSpec, PillButtonEnabled, StyledTextField},
};

#[composable]
pub(super) fn ConferencePanel(
    chat: Option<&ConferenceChat>,
    busy: bool,
    vm: Handle<GroupCallViewModel>,
    palette: CrangramPalette,
) {
    // Keep only the editor across an automatic rejoin. The draft is never
    // persisted, sent automatically or shared with the next manual join.
    let field = remember(|| TextFieldState::new("")).with(|state| *state);
    let Some(chat) = chat else {
        Text(
            "Choose text only or join with audio muted. Closing this panel leaves the conference and clears its local messages.",
            Modifier::empty()
                .fill_max_width()
                .test_tag("group-call-conference-note"),
            text_style(13.0, FontWeight::NORMAL, palette.text_secondary),
        );
        PillButtonEnabled(
            "Join encrypted chat".to_owned(),
            palette.accent,
            palette.text_on_accent,
            !busy,
            Modifier::empty().test_tag("group-call-join-conference-chat"),
            move || vm.get().on_join_conference_chat(),
        );
        PillButtonEnabled(
            "Join with audio muted".to_owned(),
            palette.surface_elevated,
            palette.accent_text,
            !busy,
            Modifier::empty().test_tag("group-call-join-conference-audio"),
            move || vm.get().on_join_conference_audio(),
        );
        return;
    };
    key(chat.visit, move || {
        Text(
            format!("Participants: {}", chat.participants),
            Modifier::empty(),
            text_style(13.0, FontWeight::BOLD, palette.accent_text),
        );
        if chat.refresh_delayed {
            Text(
                "Conference updates are delayed. CranGram will retry automatically.",
                Modifier::empty()
                    .test_tag("conference-refresh-delayed")
                    .live_region(cranpose::LiveRegionMode::Polite),
                text_style(14.0, FontWeight::MEDIUM, palette.text_primary),
            );
        }
        if let Some(symbols) = chat.emojis {
            crate::call_verification::VerificationCard(
                symbols,
                "Compare these symbols with everyone in the call",
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("conference-fingerprint"),
                palette.surface_elevated,
                palette.text_primary,
            );
        } else {
            let status = match chat.verification {
                Some(ConferenceVerification::Commitments(count)) => {
                    format!("Checking keys · {count} of {} responses", chat.participants)
                }
                Some(ConferenceVerification::Confirmations(count)) => format!(
                    "Confirming keys · {count} of {} responses",
                    chat.participants
                ),
                None => "Catching up on conference updates…".to_owned(),
            };
            Text(
                status,
                Modifier::empty()
                    .test_tag("conference-verification-pending")
                    .live_region(cranpose::LiveRegionMode::Polite),
                text_style(15.0, FontWeight::NORMAL, palette.text_primary),
            );
        }
        PillButtonEnabled(
            "Leave encrypted chat".to_owned(),
            palette.surface_elevated,
            palette.danger_red,
            true,
            Modifier::empty().test_tag("group-call-leave"),
            move || vm.get().on_leave(),
        );
        let art = vm.get().emoji_media().collectAsStateWithLifecycle().get();
        for (index, message) in chat.messages.iter().enumerate() {
            if let Some(reaction) = message.reaction(&chat.reactions) {
                // Earlier reactions retain their glyph without running a decoder per row.
                let media = (index + 1 == chat.messages.len()).then_some(art.as_ref());
                reactions::Effect(message, reaction, media, palette);
            } else {
                ConferenceLine(message, palette);
            }
        }
        reactions::Picker(chat, art, busy, vm, palette);
        Composer(chat, field, busy, vm, palette);
    });
}

#[composable]
fn ConferenceLine(message: &ConferenceMessage, palette: CrangramPalette) {
    key((message.sender, message.random_id), move || {
        Text(
            message.name.clone(),
            Modifier::empty(),
            text_style(13.0, FontWeight::BOLD, palette.accent_text),
        );
        let revealed = rememberMutableStateOf(|| false);
        let hidden = message
            .entities
            .iter()
            .any(|span| matches!(span.kind, TextStyleKind::Spoiler));
        if hidden {
            let label = if revealed.get() {
                "Hide spoilers"
            } else {
                "Show spoilers"
            };
            PillButtonEnabled(
                label.to_owned(),
                palette.surface_elevated,
                palette.text_primary,
                true,
                Modifier::empty().content_description(label),
                move || revealed.update(|shown| *shown = !*shown),
            );
        }
        if hidden && !revealed.get() {
            Text(
                preview_text(&message.text, &message.entities).into_owned(),
                Modifier::empty(),
                text_style(15.0, FontWeight::NORMAL, palette.text_primary),
            );
        } else {
            let mut body = AnnotatedString::builder().append(&message.text);
            for span in &message.entities {
                if !matches!(span.kind, TextStyleKind::Spoiler) {
                    body = body.add_style(
                        crate::message_content::document_entity_style(&span.kind, palette),
                        span.start..span.end,
                    );
                }
            }
            Text(
                body.to_annotated_string(),
                Modifier::empty(),
                text_style(15.0, FontWeight::NORMAL, palette.text_primary),
            );
        }
    });
}

#[composable]
fn Composer(
    chat: &ConferenceChat,
    field: TextFieldState,
    busy: bool,
    vm: Handle<GroupCallViewModel>,
    palette: CrangramPalette,
) {
    // A replacement draft can have the same text as the sent one.
    let pending = rememberMutableStateOf(|| None::<(Option<i64>, u64)>);
    let sent = chat.sent;
    LaunchedEffect(sent, async move |_| {
        if let Some((before, revision)) = pending.get_non_reactive()
            && before != sent
        {
            if field.text_revision() == revision {
                field.edit(TextFieldBuffer::clear);
            }
            pending.set(None);
        }
    });
    let visit = chat.visit;
    let sending = chat.sending;
    let ready = !sending && !busy && chat.emojis.is_some();
    let enabled = ready && !field.text().trim().is_empty();
    let submit = Callback::new(move || {
        let draft = field.text();
        if !ready || draft.trim().is_empty() {
            return;
        }
        pending.set(Some((sent, field.text_revision())));
        vm.get().on_send_conference_text(visit, draft);
    });
    ComposerFormatStrip(
        field,
        ComposeSyntax::Conference,
        SendDeliveryMode::Normal,
        None,
        None,
        palette,
    );
    Row(
        Modifier::empty().fill_max_width(),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            StyledTextField(
                field,
                InputFieldSpec::single_line("Encrypted message…")
                    .with_ime_action(ImeAction::Send)
                    .with_submit(submit.clone()),
                Modifier::empty()
                    .weight(1.0)
                    .test_tag("conference-message-input")
                    .on_preview_key_event(move |event| {
                        try_format_shortcut_for(event, field, ComposeSyntax::Conference)
                    }),
                palette,
            );
            let send = submit.clone();
            PillButtonEnabled(
                if sending { "Sending…" } else { "Send" }.to_owned(),
                palette.accent,
                palette.text_on_accent,
                enabled,
                Modifier::empty().test_tag("conference-message-send"),
                move || send.call(),
            );
        },
    );
}
