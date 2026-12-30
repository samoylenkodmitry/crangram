//! Voice/video transcription and message/caption translation models and preferences (`C06`).

use std::collections::BTreeMap;

use crate::{ChatId, MessageAttachment};

/// Curated list of supported ISO-639-1 language codes and human-readable names.
pub const TRANSLATION_LANGUAGES: &[(&str, &str)] = &[
    ("en", "English"),
    ("ru", "Russian"),
    ("es", "Spanish"),
    ("de", "German"),
    ("fr", "French"),
    ("it", "Italian"),
    ("pt", "Portuguese"),
    ("uk", "Ukrainian"),
    ("sr", "Serbian"),
    ("tr", "Turkish"),
    ("pl", "Polish"),
    ("nl", "Dutch"),
    ("zh", "Chinese"),
    ("ja", "Japanese"),
    ("ko", "Korean"),
    ("ar", "Arabic"),
    ("hi", "Hindi"),
];

/// Feedback rating submitted via `messages.rateTranscribedAudio`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TranscriptionRating {
    /// Positive accuracy rating (`good: true`).
    Good,
    /// Negative accuracy rating (`good: false`).
    Bad,
}

/// Action toggling a language inside [`TranslationPreferences::excluded_langs`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExcludedLanguageAction {
    /// Add the language code to the "Do Not Translate" list.
    Exclude,
    /// Remove the language code from the "Do Not Translate" list.
    Include,
}

/// Action toggling per-chat translation availability via `messages.togglePeerTranslations`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PeerTranslationAction {
    /// Hide / disable translations for this chat (`disabled: true`).
    Disable,
    /// Re-enable translations for this chat (`disabled: false`).
    Enable,
}

/// Whole-chat live translation bar toggle for the active cloud conversation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChatAutoTranslateMode {
    /// Automatically batch-translate visible and incoming messages in this chat.
    Enabled,
    /// Stop whole-chat translation and show original messages.
    Disabled,
}

/// Lifecycle state of an audio or round-video transcription request (`messages.transcribeAudio`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TranscriptionStatus {
    /// Initial `messages.transcribeAudio` RPC is in flight.
    Loading,
    /// Server accepted transcription and is streaming incremental updates via `updateTranscribedAudio`.
    Pending {
        /// Telegram transcription job ID.
        transcription_id: i64,
        /// Partial transcript text received so far (may be empty while processing).
        text: String,
    },
    /// Completed transcription ready for display and optional accuracy rating.
    Ready {
        /// Telegram transcription job ID.
        transcription_id: i64,
        /// Completed transcript text.
        text: String,
        /// Submitted feedback rating, if the user already rated this transcript.
        rated: Option<TranscriptionRating>,
    },
    /// Transcription failed or the account has no remaining free transcription eligibility.
    Failed {
        /// User-facing explanation (never prompts for unauthorized paid purchases).
        message: String,
        /// True when Telegram indicated free trial/Premium eligibility is required or exhausted.
        quota_exhausted: bool,
    },
}

/// Free transcription trial quota reported by Telegram in `messages.transcribedAudio`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TranscriptionQuota {
    /// Remaining free transcriptions in the current period, when reported by Telegram.
    pub trial_remains_num: Option<i32>,
    /// Unix timestamp in seconds when the free quota resets, when reported.
    pub trial_remains_until_date: Option<i32>,
}

/// Lifecycle state of a message or caption translation (`messages.translateText`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TranslationStatus {
    /// `messages.translateText` RPC is currently in flight.
    Loading {
        /// Normalized ISO language code requested.
        target_lang: String,
    },
    /// Translation completed and ready to display below the original message or caption.
    Ready {
        /// Normalized ISO language code of the translated result.
        target_lang: String,
        /// Translated message text or media caption.
        text: String,
    },
    /// Translation request failed or was rejected by server/local policy.
    Failed {
        /// Normalized ISO language code that was requested.
        target_lang: String,
        /// User-facing error message.
        message: String,
    },
}

/// Persisted translation preferences and "Do Not Translate" language exclusions (`C06`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TranslationPreferences {
    /// Default destination language code (e.g. `"en"`).
    pub target_lang: String,
    /// Languages excluded from translation suggestions ("Do Not Translate").
    pub excluded_langs: Vec<String>,
    /// Whether the inline Translate action is shown in message context menus.
    pub show_translate_button: bool,
}

impl Default for TranslationPreferences {
    fn default() -> Self {
        Self {
            target_lang: "en".to_owned(),
            excluded_langs: vec!["en".to_owned()],
            show_translate_button: true,
        }
    }
}

impl TranslationPreferences {
    /// Whether `lang` is currently listed in [`Self::excluded_langs`].
    #[must_use]
    pub fn is_excluded(&self, lang: &str) -> bool {
        let Some(norm) = normalize_language_code(lang) else {
            return false;
        };
        self.excluded_langs.iter().any(|code| code == &norm)
    }

    /// Whether a message with `text` should offer a Translate suggestion under current exclusions.
    #[must_use]
    pub fn should_suggest_translation(&self, text: &str) -> bool {
        if !self.show_translate_button || text.trim().is_empty() {
            return false;
        }
        if let Some(detected) = detect_language_hint(text) {
            return !self.is_excluded(detected);
        }
        true
    }
}

/// Public snapshot slice for voice/video transcription and message/caption translation (`C06`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TranscribeTranslateState {
    /// Active transcription entries keyed by `(ChatId, message_id)` for the active chat.
    pub transcriptions: BTreeMap<(ChatId, i64), TranscriptionStatus>,
    /// Active translation entries keyed by `(ChatId, message_id)` for the active chat.
    pub translations: BTreeMap<(ChatId, i64), TranslationStatus>,
    /// Free transcription trial quota reported by Telegram, when available.
    pub transcription_quota: TranscriptionQuota,
    /// User translation preferences and excluded languages.
    pub preferences: TranslationPreferences,
    /// Whether translations are disabled on the currently open chat (`translations_disabled`).
    pub active_chat_translations_disabled: bool,
    /// Whether whole-chat automatic translation is currently enabled on the active chat.
    pub active_chat_auto_translate: bool,
}

/// Validates and normalizes an ISO-639 language code (`2..=5` ASCII letters, lowercase).
#[must_use]
pub fn normalize_language_code(raw: &str) -> Option<String> {
    let trimmed = raw.trim().to_ascii_lowercase();
    let base = trimmed.split(['-', '_']).next().unwrap_or(trimmed.as_str());
    if (2..=5).contains(&base.len()) && base.bytes().all(|b| b.is_ascii_alphabetic()) {
        Some(base.to_owned())
    } else {
        None
    }
}

/// Human-readable display name for a language code, falling back to uppercase code.
#[must_use]
pub fn language_display_name(code: &str) -> String {
    let norm = code.trim().to_ascii_lowercase();
    TRANSLATION_LANGUAGES
        .iter()
        .find(|(c, _)| *c == norm)
        .map_or_else(|| norm.to_ascii_uppercase(), |(_, name)| (*name).to_owned())
}

/// Whether a [`MessageAttachment`] is eligible for Telegram speech transcription
/// (voice notes and circular video notes).
#[must_use]
pub const fn attachment_supports_transcription(attachment: Option<&MessageAttachment>) -> bool {
    matches!(
        attachment,
        Some(MessageAttachment::VoiceNote { .. } | MessageAttachment::Video { is_round: true, .. })
    )
}

/// Deterministic lightweight script/language hint used for "Do Not Translate" exclusion filtering.
#[must_use]
pub fn detect_language_hint(text: &str) -> Option<&'static str> {
    let mut cyrillic = 0usize;
    let mut serbian_unique = 0usize;
    let mut ukrainian_unique = 0usize;
    let mut cjk = 0usize;
    let mut kana = 0usize;
    let mut hangul = 0usize;
    let mut arabic = 0usize;
    let mut devanagari = 0usize;
    let mut latin = 0usize;

    for ch in text.chars() {
        match ch {
            '\u{0400}'..='\u{04FF}' => {
                cyrillic += 1;
                if matches!(
                    ch,
                    'ђ' | 'Ђ' | 'ј' | 'Ј' | 'љ' | 'Љ' | 'њ' | 'Њ' | 'ћ' | 'Ћ' | 'џ' | 'Џ'
                ) {
                    serbian_unique += 1;
                }
                if matches!(ch, 'ї' | 'Ї' | 'є' | 'Є' | 'ґ' | 'Ґ' | 'і' | 'І') {
                    ukrainian_unique += 1;
                }
            }
            '\u{3040}'..='\u{30FF}' => kana += 1,
            '\u{AC00}'..='\u{D7AF}' => hangul += 1,
            '\u{4E00}'..='\u{9FFF}' => cjk += 1,
            '\u{0600}'..='\u{06FF}' => arabic += 1,
            '\u{0900}'..='\u{097F}' => devanagari += 1,
            'a'..='z' | 'A'..='Z' | '\u{00C0}'..='\u{024F}' => latin += 1,
            _ => {}
        }
    }

    if kana > 0 {
        return Some("ja");
    }
    if hangul > 0 {
        return Some("ko");
    }
    if cjk > 0 {
        return Some("zh");
    }
    if arabic > 0 {
        return Some("ar");
    }
    if devanagari > 0 {
        return Some("hi");
    }
    if cyrillic > 0 && cyrillic >= latin {
        if serbian_unique > 0 {
            return Some("sr");
        }
        if ukrainian_unique > 0 {
            return Some("uk");
        }
        return Some("ru");
    }
    if latin >= 3 {
        let lower = text.to_ascii_lowercase();
        let words: Vec<&str> = lower
            .split(|c: char| !c.is_alphabetic())
            .filter(|w| !w.is_empty())
            .collect();
        let score = |dict: &[&str]| words.iter().filter(|w| dict.contains(w)).count();
        let en = score(&[
            "the", "and", "is", "are", "you", "this", "that", "with", "for", "from", "have",
            "hello",
        ]);
        let es = score(&[
            "el", "la", "los", "las", "que", "con", "para", "hola", "como", "esta", "por",
        ]);
        let de = score(&[
            "der", "die", "das", "und", "ist", "nicht", "mit", "ein", "eine", "hallo", "ich",
        ]);
        let fr = score(&[
            "le", "la", "les", "des", "est", "avec", "pour", "bonjour", "dans", "pas", "une",
        ]);
        let best = [("en", en), ("es", es), ("de", de), ("fr", fr)]
            .into_iter()
            .max_by_key(|(_, count)| *count);
        if let Some((lang, count)) = best
            && count > 0
        {
            return Some(lang);
        }
    }
    None
}
