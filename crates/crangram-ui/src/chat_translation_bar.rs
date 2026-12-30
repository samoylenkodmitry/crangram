//! Whole-chat live translation bar pinned above cloud conversations (`C06`, `README.md:963`).

use std::sync::Arc;

use crangram_client::{
    ChatAutoTranslateMode, ChatId, ChatMessage, PeerTranslationAction, TranslationPreferences,
    TranslationStatus, detect_language_hint, language_display_name,
};
use cranpose::{
    LaunchedEffect,
    prelude::{
        Box, BoxSpec, Color, LinearArrangement, Modifier, Row, RowSpec, TextWithOptions,
        VerticalAlignment, composable,
    },
    text::FontWeight,
};
use cranpose_coroflow::{Handle, StateFlowCollect};

use crate::{
    icons::{IconButtonSpec, IconKind, VectorIcon, VectorIconButtonWithModifier},
    presentation::ChatViewModel,
    theme::{CrangramPalette, text_style},
    widgets::{PillButton, single_line_options},
};

const LIVE_TRANSLATE_BATCH_LIMIT: usize = 20;

fn has_foreign_message(messages: &[ChatMessage], prefs: &TranslationPreferences) -> bool {
    messages.iter().rev().take(30).any(|msg| {
        if msg.is_service || msg.text.trim().is_empty() {
            return false;
        }
        let Some(detected) = detect_language_hint(&msg.text) else {
            return false;
        };
        detected != prefs.target_lang && !prefs.is_excluded(detected)
    })
}

#[composable]
pub(crate) fn ChatTranslationBar(
    chat_id: ChatId,
    messages: Arc<[ChatMessage]>,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    if chat_id.is_secret() {
        return;
    }
    let state = vm
        .get()
        .transcribe_translate()
        .collectAsStateWithLifecycle()
        .get();
    if !state.preferences.show_translate_button || state.active_chat_translations_disabled {
        return;
    }
    let auto_active = state.active_chat_auto_translate;
    let show_bar = auto_active || has_foreign_message(&messages, &state.preferences);
    if !show_bar {
        return;
    }

    let target_lang = state.preferences.target_lang.clone();
    let pending_batch: Vec<i64> = if auto_active {
        messages
            .iter()
            .rev()
            .filter(|m| !m.is_service && !m.text.trim().is_empty())
            .filter(|m| {
                !matches!(
                    state.translations.get(&(chat_id, m.id)),
                    Some(
                        TranslationStatus::Loading { target_lang: cur }
                            | TranslationStatus::Ready { target_lang: cur, .. }
                            | TranslationStatus::Failed { target_lang: cur, .. }
                    ) if cur == &target_lang
                )
            })
            .take(LIVE_TRANSLATE_BATCH_LIMIT)
            .map(|m| m.id)
            .collect()
    } else {
        Vec::new()
    };

    let batch_key = (
        chat_id,
        auto_active,
        target_lang.clone(),
        pending_batch.clone(),
    );
    LaunchedEffect(batch_key, async move |_| {
        if auto_active && !pending_batch.is_empty() {
            vm.get().on_translate_chat_messages(chat_id, pending_batch);
        }
    });

    let lang_name = language_display_name(&target_lang);
    let label = if auto_active {
        format!("Translating to {lang_name}")
    } else {
        format!("Translate to {lang_name}")
    };
    let toggle_text = if auto_active {
        "Show original".to_owned()
    } else {
        format!("Translate to {lang_name}")
    };

    Box(
        crate::glass::panel(
            Modifier::empty()
                .fill_max_width()
                .padding_symmetric(10.0, 4.0),
            20.0,
            palette.surface,
        )
        .test_tag("chat-translate-bar"),
        BoxSpec::new(),
        move || {
            let title = label.clone();
            let toggle = toggle_text.clone();
            Row(
                Modifier::empty()
                    .fill_max_width()
                    .padding_symmetric(12.0, 6.0),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    VectorIcon(IconKind::Eye, palette.accent_text, 15.0);
                    TextWithOptions(
                        title.clone(),
                        Modifier::empty().weight(1.0),
                        text_style(12.5, FontWeight::SEMI_BOLD, palette.text_primary),
                        single_line_options(),
                    );
                    PillButton(
                        toggle.clone(),
                        if auto_active {
                            palette.surface_elevated
                        } else {
                            palette.accent
                        },
                        if auto_active {
                            palette.text_primary
                        } else {
                            palette.text_on_accent
                        },
                        Modifier::empty().test_tag("chat-translate-toggle-btn"),
                        move || {
                            let next = if auto_active {
                                ChatAutoTranslateMode::Disabled
                            } else {
                                ChatAutoTranslateMode::Enabled
                            };
                            vm.get().on_set_chat_auto_translate(chat_id, next);
                        },
                    );
                    VectorIconButtonWithModifier(
                        IconKind::Close,
                        IconButtonSpec::compact(
                            Color::from_rgba_u8(0, 0, 0, 0),
                            palette.text_muted,
                            28.0,
                        ),
                        Modifier::empty()
                            .test_tag("chat-translate-disable-btn")
                            .content_description("Disable translations for this chat"),
                        move || {
                            vm.get().on_toggle_peer_translations(
                                chat_id,
                                PeerTranslationAction::Disable,
                            );
                        },
                    );
                },
            );
        },
    );
}
