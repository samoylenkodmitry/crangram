//! Whole-chat live translation of cloud conversations (`C06`, `README.md:963`). The menu of the
//! chat turns it on and off.

use std::sync::Arc;

use crangram_client::{
    ChatAutoTranslateMode, ChatId, ChatMessage, TranscribeTranslateState, TranslationPreferences,
    TranslationStatus, detect_language_hint, language_display_name,
};
use cranpose::{LaunchedEffect, prelude::composable};
use cranpose_coroflow::Handle;

use crate::presentation::ChatViewModel;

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

/// What the menu of a chat offers about its translation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ChatTranslation {
    is_on: bool,
    language: String,
}

impl ChatTranslation {
    /// A chat in another language offers one. A chat with translations turned off has none.
    pub(crate) fn of(
        chat: ChatId,
        messages: &[ChatMessage],
        state: &TranscribeTranslateState,
    ) -> Option<Self> {
        if chat.is_secret()
            || !state.preferences.show_translate_button
            || state.active_chat_translations_disabled
        {
            return None;
        }
        let is_on = state.active_chat_auto_translate;
        (is_on || has_foreign_message(messages, &state.preferences)).then(|| Self {
            is_on,
            language: language_display_name(&state.preferences.target_lang),
        })
    }

    pub(crate) fn label(&self) -> String {
        if self.is_on {
            "Show original".to_owned()
        } else {
            format!("Translate to {}", self.language)
        }
    }

    /// What a tap turns the translation to.
    pub(crate) fn turned(&self) -> ChatAutoTranslateMode {
        if self.is_on {
            ChatAutoTranslateMode::Disabled
        } else {
            ChatAutoTranslateMode::Enabled
        }
    }
}

/// Translates the messages of a chat as they come in while its translation is on.
#[composable]
pub(crate) fn TranslateArrivals(
    chat_id: ChatId,
    messages: Arc<[ChatMessage]>,
    state: Arc<TranscribeTranslateState>,
    vm: Handle<ChatViewModel>,
) {
    let is_on = ChatTranslation::of(chat_id, &messages, &state).is_some_and(|offer| offer.is_on);
    let target_lang = state.preferences.target_lang.clone();
    let pending_batch: Vec<i64> = if is_on {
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

    let batch_key = (chat_id, is_on, target_lang, pending_batch.clone());
    LaunchedEffect(batch_key, async move |_| {
        if is_on && !pending_batch.is_empty() {
            vm.get().on_translate_chat_messages(chat_id, pending_batch);
        }
    });
}
