//! Inline message bubble cards for voice/video transcription and message/caption translation (`C06`).

use crangram_client::{
    ChatId, TranscriptionRating, TranscriptionStatus, TranslationStatus, language_display_name,
};
use cranpose::{
    prelude::{
        Column, ColumnSpec, LinearArrangement, Modifier, Row, RowSpec, Text, VerticalAlignment,
        composable,
    },
    text::FontWeight,
    widgets::{CircularProgressIndicator, FlowRow, FlowSpec},
};
use cranpose_coroflow::{Handle, StateFlowCollect};

use crate::{
    presentation::ChatViewModel,
    theme::{CrangramPalette, text_style},
    widgets::PillButton,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum TranscriptionEligibility {
    Eligible,
    Ineligible,
}

#[composable]
pub(crate) fn MessageTranscribeTranslateSlot(
    chat: ChatId,
    message_id: i64,
    eligibility: TranscriptionEligibility,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    if chat.is_secret() {
        return;
    }
    let state = vm
        .get()
        .transcribe_translate()
        .collectAsStateWithLifecycle()
        .get();
    let transcription = state.transcriptions.get(&(chat, message_id)).cloned();
    let translation = state.translations.get(&(chat, message_id)).cloned();

    if eligibility == TranscriptionEligibility::Eligible || transcription.is_some() {
        MessageTranscriptionStrip(chat, message_id, transcription, palette, vm);
    }
    if let Some(trans) = translation {
        MessageTranslationCard(chat, message_id, trans, palette, vm);
    }
}

#[composable]
fn MessageTranscriptionStrip(
    chat: ChatId,
    message_id: i64,
    status: Option<TranscriptionStatus>,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    let Some(st) = status else {
        PillButton(
            "Transcribe".to_owned(),
            palette.surface_elevated,
            palette.accent_text,
            Modifier::empty().test_tag(format!("msg-transcribe-{message_id}")),
            move || vm.get().on_transcribe_audio(chat, message_id),
        );
        return;
    };

    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface)
            .rounded_corners(10.0)
            .padding_symmetric(10.0, 8.0)
            .test_tag(format!("msg-transcript-card-{message_id}")),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || match st.clone() {
            TranscriptionStatus::Loading => {
                Row(
                    Modifier::empty(),
                    RowSpec::new()
                        .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                        .vertical_alignment(VerticalAlignment::CenterVertically),
                    move || {
                        CircularProgressIndicator(
                            Modifier::empty().size_points(14.0, 14.0),
                            palette.accent,
                            2.0,
                        );
                        Text(
                            "Transcribing audio…",
                            Modifier::empty(),
                            text_style(12.0, FontWeight::MEDIUM, palette.text_secondary),
                        );
                    },
                );
            }
            TranscriptionStatus::Pending { text, .. } => {
                Row(
                    Modifier::empty(),
                    RowSpec::new()
                        .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
                        .vertical_alignment(VerticalAlignment::CenterVertically),
                    move || {
                        CircularProgressIndicator(
                            Modifier::empty().size_points(12.0, 12.0),
                            palette.accent,
                            2.0,
                        );
                        Text(
                            "Transcribing…",
                            Modifier::empty(),
                            text_style(11.5, FontWeight::SEMI_BOLD, palette.accent_text),
                        );
                    },
                );
                if !text.trim().is_empty() {
                    Text(
                        text,
                        Modifier::empty(),
                        text_style(13.0, FontWeight::NORMAL, palette.text_primary),
                    );
                }
            }
            TranscriptionStatus::Ready { text, rated, .. } => {
                Text(
                    "Transcript",
                    Modifier::empty(),
                    text_style(11.5, FontWeight::SEMI_BOLD, palette.accent_text),
                );
                Text(
                    if text.trim().is_empty() {
                        "(No speech detected)".to_owned()
                    } else {
                        text
                    },
                    Modifier::empty(),
                    text_style(13.0, FontWeight::NORMAL, palette.text_primary),
                );
                FlowRow(
                    Modifier::empty().fill_max_width(),
                    FlowSpec::new()
                        .main_axis_spacing(6.0)
                        .cross_axis_spacing(6.0),
                    move || {
                        PillButton(
                            if rated == Some(TranscriptionRating::Good) {
                                "✓ Helpful"
                            } else {
                                "Helpful"
                            }
                            .to_owned(),
                            if rated == Some(TranscriptionRating::Good) {
                                palette.accent
                            } else {
                                palette.surface_elevated
                            },
                            if rated == Some(TranscriptionRating::Good) {
                                palette.text_on_accent
                            } else {
                                palette.text_secondary
                            },
                            Modifier::empty().test_tag(format!("msg-transcript-good-{message_id}")),
                            move || {
                                vm.get().on_rate_transcription(
                                    chat,
                                    message_id,
                                    TranscriptionRating::Good,
                                );
                            },
                        );
                        PillButton(
                            if rated == Some(TranscriptionRating::Bad) {
                                "✓ Needs work"
                            } else {
                                "Needs work"
                            }
                            .to_owned(),
                            if rated == Some(TranscriptionRating::Bad) {
                                palette.accent
                            } else {
                                palette.surface_elevated
                            },
                            if rated == Some(TranscriptionRating::Bad) {
                                palette.text_on_accent
                            } else {
                                palette.text_secondary
                            },
                            Modifier::empty().test_tag(format!("msg-transcript-bad-{message_id}")),
                            move || {
                                vm.get().on_rate_transcription(
                                    chat,
                                    message_id,
                                    TranscriptionRating::Bad,
                                );
                            },
                        );
                        PillButton(
                            "Hide".to_owned(),
                            palette.surface_elevated,
                            palette.text_secondary,
                            Modifier::empty().test_tag(format!("msg-transcript-hide-{message_id}")),
                            move || vm.get().on_dismiss_transcription(chat, message_id),
                        );
                    },
                );
            }
            TranscriptionStatus::Failed {
                message,
                quota_exhausted,
            } => {
                Text(
                    message,
                    Modifier::empty(),
                    text_style(12.0, FontWeight::MEDIUM, palette.danger_red),
                );
                FlowRow(
                    Modifier::empty().fill_max_width(),
                    FlowSpec::new()
                        .main_axis_spacing(6.0)
                        .cross_axis_spacing(6.0),
                    move || {
                        if !quota_exhausted {
                            PillButton(
                                "Retry".to_owned(),
                                palette.accent_soft,
                                palette.accent_text,
                                Modifier::empty()
                                    .test_tag(format!("msg-transcript-retry-{message_id}")),
                                move || vm.get().on_transcribe_audio(chat, message_id),
                            );
                        }
                        PillButton(
                            "Dismiss".to_owned(),
                            palette.surface_elevated,
                            palette.text_secondary,
                            Modifier::empty().test_tag(format!("msg-transcript-hide-{message_id}")),
                            move || vm.get().on_dismiss_transcription(chat, message_id),
                        );
                    },
                );
            }
        },
    );
}

#[composable]
fn MessageTranslationCard(
    chat: ChatId,
    message_id: i64,
    status: TranslationStatus,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.code_bg)
            .rounded_corners(10.0)
            .padding_symmetric(10.0, 8.0)
            .test_tag(format!("msg-translation-card-{message_id}")),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(5.0)),
        move || match status.clone() {
            TranslationStatus::Loading { target_lang } => {
                Row(
                    Modifier::empty(),
                    RowSpec::new()
                        .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                        .vertical_alignment(VerticalAlignment::CenterVertically),
                    move || {
                        CircularProgressIndicator(
                            Modifier::empty().size_points(14.0, 14.0),
                            palette.accent,
                            2.0,
                        );
                        Text(
                            format!("Translating to {}…", language_display_name(&target_lang)),
                            Modifier::empty(),
                            text_style(12.0, FontWeight::MEDIUM, palette.text_secondary),
                        );
                    },
                );
            }
            TranslationStatus::Ready { target_lang, text } => {
                Row(
                    Modifier::empty().fill_max_width(),
                    RowSpec::new()
                        .horizontal_arrangement(LinearArrangement::SpaceBetween)
                        .vertical_alignment(VerticalAlignment::CenterVertically),
                    move || {
                        Text(
                            format!("Translated · {}", language_display_name(&target_lang)),
                            Modifier::empty(),
                            text_style(11.5, FontWeight::SEMI_BOLD, palette.accent_text),
                        );
                        PillButton(
                            "Show original".to_owned(),
                            palette.surface,
                            palette.text_secondary,
                            Modifier::empty()
                                .test_tag(format!("msg-translation-dismiss-{message_id}")),
                            move || vm.get().on_dismiss_translation(chat, message_id),
                        );
                    },
                );
                Text(
                    text,
                    Modifier::empty(),
                    text_style(13.5, FontWeight::NORMAL, palette.text_primary),
                );
            }
            TranslationStatus::Failed {
                target_lang,
                message,
            } => {
                Text(
                    message,
                    Modifier::empty(),
                    text_style(12.0, FontWeight::MEDIUM, palette.danger_red),
                );
                FlowRow(
                    Modifier::empty().fill_max_width(),
                    FlowSpec::new()
                        .main_axis_spacing(6.0)
                        .cross_axis_spacing(6.0),
                    move || {
                        let retry_lang = target_lang.clone();
                        PillButton(
                            "Retry".to_owned(),
                            palette.accent_soft,
                            palette.accent_text,
                            Modifier::empty()
                                .test_tag(format!("msg-translation-retry-{message_id}")),
                            move || {
                                vm.get().on_translate_message(
                                    chat,
                                    message_id,
                                    Some(retry_lang.clone()),
                                );
                            },
                        );
                        PillButton(
                            "Dismiss".to_owned(),
                            palette.surface,
                            palette.text_secondary,
                            Modifier::empty()
                                .test_tag(format!("msg-translation-dismiss-{message_id}")),
                            move || vm.get().on_dismiss_translation(chat, message_id),
                        );
                    },
                );
            }
        },
    );
}
