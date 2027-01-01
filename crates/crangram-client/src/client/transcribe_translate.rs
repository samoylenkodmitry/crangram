//! Client state, bounded caches, and Telegram RPC orchestration for speech transcription
//! (`messages.transcribeAudio`, `updateTranscribedAudio`, `messages.rateTranscribedAudio`)
//! and message/caption translation (`messages.translateText`, `messages.togglePeerTranslations`) (`C06`).

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

use crangram_mtproto::RpcErrorInfo;
use crangram_tl::{
    TlDeserialize,
    api::{functions, types},
};

use super::{PendingRpc, TelegramClient, format_rpc_error, tracked_rpc};
use crate::{
    ChatAutoTranslateMode, ChatId, DirtySlices, ExcludedLanguageAction, PeerTranslationAction,
    TranscribeTranslateState, TranscriptionQuota, TranscriptionRating, TranscriptionStatus,
    TranslationPreferences, TranslationStatus,
    transcribe_translate::{attachment_supports_transcription, normalize_language_code},
    updates::peer_to_chat_id,
};

const MAX_TRANSCRIPTIONS: usize = 64;
const MAX_TRANSLATIONS: usize = 128;
const MAX_EXCLUDED_LANGS: usize = 32;
const MAX_BATCH_TRANSLATE_IDS: usize = 20;

#[derive(Default)]
pub(crate) struct TranscribeTranslateStore {
    transcriptions: HashMap<(ChatId, i64), TranscriptionStatus>,
    transcription_generations: HashMap<(ChatId, i64), u64>,
    transcription_order: VecDeque<(ChatId, i64)>,
    by_transcription_id: HashMap<i64, (ChatId, i64)>,
    translations: HashMap<(ChatId, i64), TranslationStatus>,
    translation_generations: HashMap<(ChatId, i64), u64>,
    translation_order: VecDeque<(ChatId, i64)>,
    quota: TranscriptionQuota,
    preferences: TranslationPreferences,
    peer_disabled: HashSet<ChatId>,
    auto_translate_chats: HashSet<ChatId>,
    seq: u64,
}

impl TranscribeTranslateStore {
    pub(crate) fn load_preferences(&mut self, prefs: TranslationPreferences) {
        self.preferences = prefs;
    }

    pub(crate) fn preferences(&self) -> &TranslationPreferences {
        &self.preferences
    }

    pub(crate) fn set_peer_translations_state(
        &mut self,
        chat: ChatId,
        action: PeerTranslationAction,
    ) {
        match action {
            PeerTranslationAction::Disable => {
                self.peer_disabled.insert(chat);
            }
            PeerTranslationAction::Enable => {
                self.peer_disabled.remove(&chat);
            }
        }
    }

    fn insert_transcription(&mut self, key: (ChatId, i64), status: TranscriptionStatus) {
        if let Some(old) = self.transcriptions.get(&key)
            && let Some(old_id) = transcription_id_of(old)
            && self.by_transcription_id.get(&old_id) == Some(&key)
        {
            self.by_transcription_id.remove(&old_id);
        }
        if !self.transcriptions.contains_key(&key) {
            while self.transcription_order.len() >= MAX_TRANSCRIPTIONS {
                if let Some(evicted) = self.transcription_order.pop_front()
                    && let Some(old_status) = self.transcriptions.remove(&evicted)
                    && let Some(old_id) = transcription_id_of(&old_status)
                    && self.by_transcription_id.get(&old_id) == Some(&evicted)
                {
                    self.by_transcription_id.remove(&old_id);
                }
            }
            self.transcription_order.push_back(key);
        }
        if let Some(tid) = transcription_id_of(&status) {
            self.by_transcription_id.insert(tid, key);
        }
        self.transcriptions.insert(key, status);
    }

    fn remove_transcription(&mut self, key: (ChatId, i64)) -> bool {
        let had_gen = self.transcription_generations.remove(&key).is_some();
        if let Some(old) = self.transcriptions.remove(&key) {
            if let Some(old_id) = transcription_id_of(&old)
                && self.by_transcription_id.get(&old_id) == Some(&key)
            {
                self.by_transcription_id.remove(&old_id);
            }
            self.transcription_order.retain(|k| k != &key);
            true
        } else {
            had_gen
        }
    }

    fn insert_translation(&mut self, key: (ChatId, i64), status: TranslationStatus) {
        if !self.translations.contains_key(&key) {
            while self.translation_order.len() >= MAX_TRANSLATIONS {
                if let Some(evicted) = self.translation_order.pop_front() {
                    self.translations.remove(&evicted);
                    self.translation_generations.remove(&evicted);
                }
            }
            self.translation_order.push_back(key);
        }
        self.translations.insert(key, status);
    }

    fn remove_translation(&mut self, key: (ChatId, i64)) -> bool {
        let had_gen = self.translation_generations.remove(&key).is_some();
        if self.translations.remove(&key).is_some() {
            self.translation_order.retain(|k| k != &key);
            true
        } else {
            had_gen
        }
    }

    pub(super) fn evict_matching(&mut self, removed: impl Fn(ChatId, i64) -> bool) {
        let affected: Vec<_> = self
            .translations
            .keys()
            .chain(self.transcriptions.keys())
            .copied()
            .filter(|&(chat, id)| removed(chat, id))
            .collect();
        for (chat, id) in affected {
            self.evict_message(chat, id);
        }
    }

    pub(crate) fn evict_message(&mut self, chat: ChatId, message_id: i64) -> bool {
        let key = (chat, message_id);
        let a = self.remove_translation(key);
        let b = self.remove_transcription(key);
        a || b
    }

    pub(crate) fn evict_translation(&mut self, chat: ChatId, message_id: i64) -> bool {
        self.remove_translation((chat, message_id))
    }

    pub(crate) fn snapshot(&self, active_chat: Option<ChatId>) -> TranscribeTranslateState {
        let transcriptions: BTreeMap<(ChatId, i64), TranscriptionStatus> = self
            .transcriptions
            .iter()
            .filter(|((chat, _), _)| active_chat.is_none_or(|ac| ac == *chat))
            .map(|(k, v)| (*k, v.clone()))
            .collect();
        let translations: BTreeMap<(ChatId, i64), TranslationStatus> = self
            .translations
            .iter()
            .filter(|((chat, _), _)| active_chat.is_none_or(|ac| ac == *chat))
            .map(|(k, v)| (*k, v.clone()))
            .collect();
        let active_chat_translations_disabled =
            active_chat.is_some_and(|chat| chat.is_secret() || self.peer_disabled.contains(&chat));
        let active_chat_auto_translate = active_chat.is_some_and(|chat| {
            !chat.is_secret()
                && !self.peer_disabled.contains(&chat)
                && self.auto_translate_chats.contains(&chat)
        });
        TranscribeTranslateState {
            transcriptions,
            translations,
            transcription_quota: self.quota,
            preferences: self.preferences.clone(),
            active_chat_translations_disabled,
            active_chat_auto_translate,
        }
    }

    pub(crate) fn clear_session(&mut self) {
        self.seq = self.seq.wrapping_add(1);
        self.transcriptions.clear();
        self.transcription_generations.clear();
        self.transcription_order.clear();
        self.by_transcription_id.clear();
        self.translations.clear();
        self.translation_generations.clear();
        self.translation_order.clear();
        self.quota = TranscriptionQuota::default();
        self.peer_disabled.clear();
        self.auto_translate_chats.clear();
    }
}

const fn transcription_id_of(status: &TranscriptionStatus) -> Option<i64> {
    match status {
        TranscriptionStatus::Pending {
            transcription_id, ..
        }
        | TranscriptionStatus::Ready {
            transcription_id, ..
        } => Some(*transcription_id),
        TranscriptionStatus::Loading | TranscriptionStatus::Failed { .. } => None,
    }
}

pub(crate) fn handle_transcribe_audio(c: &mut TelegramClient, chat: ChatId, message_id: i64) {
    let key = (chat, message_id);
    if matches!(
        c.transcribe_translate.transcriptions.get(&key),
        Some(TranscriptionStatus::Loading | TranscriptionStatus::Pending { .. })
    ) {
        return;
    }
    if chat.is_secret() {
        c.transcribe_translate.insert_transcription(
            key,
            TranscriptionStatus::Failed {
                message: "Secret chat audio stays end-to-end encrypted and is not sent for cloud transcription.".into(),
                quota_exhausted: false,
            },
        );
        c.mark_dirty_slices(DirtySlices::TRANSCRIBE_TRANSLATE);
        return;
    }
    let eligible = c
        .messages
        .get(&chat.stable_key())
        .and_then(|list| list.iter().find(|m| m.id == message_id))
        .is_some_and(|m| attachment_supports_transcription(m.attachment.as_ref()));
    if !eligible {
        c.transcribe_translate.insert_transcription(
            key,
            TranscriptionStatus::Failed {
                message: "Only voice messages and round video notes can be transcribed.".into(),
                quota_exhausted: false,
            },
        );
        c.mark_dirty_slices(DirtySlices::TRANSCRIBE_TRANSLATE);
        return;
    }
    let Ok(msg_id) = i32::try_from(message_id) else {
        return;
    };
    let Some(peer) = c.input_peer_for(chat) else {
        c.transcribe_translate.insert_transcription(
            key,
            TranscriptionStatus::Failed {
                message: "Chat peer is unavailable for transcription.".into(),
                quota_exhausted: false,
            },
        );
        c.mark_dirty_slices(DirtySlices::TRANSCRIBE_TRANSLATE);
        return;
    };

    c.transcribe_translate.seq = c.transcribe_translate.seq.wrapping_add(1);
    let seq = c.transcribe_translate.seq;
    c.transcribe_translate
        .transcription_generations
        .insert(key, seq);
    c.transcribe_translate
        .insert_transcription(key, TranscriptionStatus::Loading);
    let req = functions::messages::TranscribeAudio { peer, msg_id };
    if let Err(err) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::TranscribeAudio {
            seq,
            chat,
            message_id,
        },
    ) {
        c.transcribe_translate
            .transcription_generations
            .remove(&key);
        c.transcribe_translate.insert_transcription(
            key,
            TranscriptionStatus::Failed {
                message: err,
                quota_exhausted: false,
            },
        );
    }
    c.mark_dirty_slices(DirtySlices::TRANSCRIBE_TRANSLATE);
}

pub(crate) fn on_transcribe_audio_result(
    c: &mut TelegramClient,
    seq: u64,
    chat: ChatId,
    message_id: i64,
    body: &[u8],
) {
    let key = (chat, message_id);
    if c.transcribe_translate.transcription_generations.get(&key) != Some(&seq) {
        return;
    }
    c.transcribe_translate
        .transcription_generations
        .remove(&key);
    let Ok(resp) = types::messages::TranscribedAudio::from_bytes(body) else {
        c.transcribe_translate.insert_transcription(
            key,
            TranscriptionStatus::Failed {
                message: "Unexpected transcription reply from Telegram.".into(),
                quota_exhausted: false,
            },
        );
        c.mark_dirty_slices(DirtySlices::TRANSCRIBE_TRANSLATE);
        return;
    };
    if resp.trial_remains_num.is_some() || resp.trial_remains_until_date.is_some() {
        c.transcribe_translate.quota = TranscriptionQuota {
            trial_remains_num: resp.trial_remains_num,
            trial_remains_until_date: resp.trial_remains_until_date,
        };
    }
    let status = if resp.pending {
        TranscriptionStatus::Pending {
            transcription_id: resp.transcription_id,
            text: resp.text,
        }
    } else {
        TranscriptionStatus::Ready {
            transcription_id: resp.transcription_id,
            text: resp.text,
            rated: None,
        }
    };
    c.transcribe_translate.insert_transcription(key, status);
    c.mark_dirty_slices(DirtySlices::TRANSCRIBE_TRANSLATE);
}

pub(crate) fn on_transcribe_audio_error(
    c: &mut TelegramClient,
    seq: u64,
    chat: ChatId,
    message_id: i64,
    err: &RpcErrorInfo,
) {
    let key = (chat, message_id);
    if c.transcribe_translate.transcription_generations.get(&key) != Some(&seq) {
        return;
    }
    c.transcribe_translate
        .transcription_generations
        .remove(&key);
    let quota_exhausted = err.message.contains("PREMIUM_ACCOUNT_REQUIRED")
        || err.message.contains("TRANSCRIPTION_QUOTA")
        || err.message.contains("TRIAL_EXPIRED");
    let message = if quota_exhausted {
        "Free voice/video transcription quota reached on Telegram (Premium is not authorized in CranGram).".into()
    } else {
        format_rpc_error(err)
    };
    c.transcribe_translate.insert_transcription(
        key,
        TranscriptionStatus::Failed {
            message,
            quota_exhausted,
        },
    );
    c.mark_dirty_slices(DirtySlices::TRANSCRIBE_TRANSLATE);
}

pub(crate) fn on_update_transcribed_audio(
    c: &mut TelegramClient,
    u: &types::UpdateTranscribedAudio,
) {
    let key = c
        .transcribe_translate
        .by_transcription_id
        .get(&u.transcription_id)
        .copied()
        .unwrap_or_else(|| (peer_to_chat_id(&u.peer), i64::from(u.msg_id)));

    // Ignore unsolicited transcription updates unless this message has an active entry or matches peer/msg_id.
    let status = if u.pending {
        TranscriptionStatus::Pending {
            transcription_id: u.transcription_id,
            text: u.text.clone(),
        }
    } else {
        TranscriptionStatus::Ready {
            transcription_id: u.transcription_id,
            text: u.text.clone(),
            rated: None,
        }
    };
    c.transcribe_translate.insert_transcription(key, status);
    c.mark_dirty_slices(DirtySlices::TRANSCRIBE_TRANSLATE);
}

pub(crate) fn handle_rate_transcription(
    c: &mut TelegramClient,
    chat: ChatId,
    message_id: i64,
    rating: TranscriptionRating,
) {
    let key = (chat, message_id);
    let Some(TranscriptionStatus::Ready {
        transcription_id,
        rated,
        ..
    }) = c.transcribe_translate.transcriptions.get(&key)
    else {
        return;
    };
    if *rated == Some(rating) || *transcription_id == 0 {
        return;
    }
    let tid = *transcription_id;
    let Ok(msg_id) = i32::try_from(message_id) else {
        return;
    };
    let Some(peer) = c.input_peer_for(chat) else {
        return;
    };
    let req = functions::messages::RateTranscribedAudio {
        peer,
        msg_id,
        transcription_id: tid,
        good: rating == TranscriptionRating::Good,
    };
    if tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::RateTranscribedAudio,
    )
    .is_ok()
    {
        if let Some(TranscriptionStatus::Ready { rated, .. }) =
            c.transcribe_translate.transcriptions.get_mut(&key)
        {
            *rated = Some(rating);
        }
        c.mark_dirty_slices(DirtySlices::TRANSCRIBE_TRANSLATE);
    }
}

pub(crate) fn handle_dismiss_transcription(c: &mut TelegramClient, chat: ChatId, message_id: i64) {
    if c.transcribe_translate
        .remove_transcription((chat, message_id))
    {
        c.mark_dirty_slices(DirtySlices::TRANSCRIBE_TRANSLATE);
    }
}

pub(crate) fn handle_translate_message(
    c: &mut TelegramClient,
    chat: ChatId,
    message_id: i64,
    to_lang: Option<String>,
) {
    let target_lang = to_lang
        .as_deref()
        .and_then(normalize_language_code)
        .unwrap_or_else(|| c.transcribe_translate.preferences.target_lang.clone());
    let key = (chat, message_id);

    if matches!(
        c.transcribe_translate.translations.get(&key),
        Some(TranslationStatus::Loading { target_lang: cur }) if cur == &target_lang
    ) {
        return;
    }

    if chat.is_secret() {
        c.transcribe_translate.insert_translation(
            key,
            TranslationStatus::Failed {
                target_lang,
                message: "Secret chats are end-to-end encrypted and are not sent to Telegram servers for translation.".into(),
            },
        );
        c.mark_dirty_slices(DirtySlices::TRANSCRIBE_TRANSLATE);
        return;
    }
    if c.transcribe_translate.peer_disabled.contains(&chat) {
        c.transcribe_translate.insert_translation(
            key,
            TranslationStatus::Failed {
                target_lang,
                message:
                    "Translations are disabled for this chat. Re-enable them from the chat menu."
                        .into(),
            },
        );
        c.mark_dirty_slices(DirtySlices::TRANSCRIBE_TRANSLATE);
        return;
    }

    let has_text = c
        .messages
        .get(&chat.stable_key())
        .and_then(|list| list.iter().find(|m| m.id == message_id))
        .is_some_and(|m| !m.text.trim().is_empty());
    if !has_text {
        c.transcribe_translate.insert_translation(
            key,
            TranslationStatus::Failed {
                target_lang,
                message: "This message has no text or caption to translate.".into(),
            },
        );
        c.mark_dirty_slices(DirtySlices::TRANSCRIBE_TRANSLATE);
        return;
    }

    let Ok(msg_id) = i32::try_from(message_id) else {
        return;
    };
    let Some(peer) = c.input_peer_for(chat) else {
        c.transcribe_translate.insert_translation(
            key,
            TranslationStatus::Failed {
                target_lang,
                message: "Chat peer is unavailable for translation.".into(),
            },
        );
        c.mark_dirty_slices(DirtySlices::TRANSCRIBE_TRANSLATE);
        return;
    };

    c.transcribe_translate.seq = c.transcribe_translate.seq.wrapping_add(1);
    let seq = c.transcribe_translate.seq;
    c.transcribe_translate
        .translation_generations
        .insert(key, seq);
    c.transcribe_translate.insert_translation(
        key,
        TranslationStatus::Loading {
            target_lang: target_lang.clone(),
        },
    );

    let req = functions::messages::TranslateText {
        peer: Some(peer),
        id: Some(vec![msg_id]),
        text: None,
        to_lang: target_lang.clone(),
        tone: None,
    };
    if let Err(err) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::TranslateMessage {
            seq,
            chat,
            message_id,
            target_lang: target_lang.clone(),
        },
    ) {
        c.transcribe_translate.translation_generations.remove(&key);
        c.transcribe_translate.insert_translation(
            key,
            TranslationStatus::Failed {
                target_lang,
                message: err,
            },
        );
    }
    c.mark_dirty_slices(DirtySlices::TRANSCRIBE_TRANSLATE);
}

pub(crate) fn on_translate_message_result(
    c: &mut TelegramClient,
    seq: u64,
    chat: ChatId,
    message_id: i64,
    target_lang: String,
    body: &[u8],
) {
    let key = (chat, message_id);
    // Drop reply if a newer request, edit, dismissal, or disconnect superseded this generation.
    if c.transcribe_translate.translation_generations.get(&key) != Some(&seq) {
        return;
    }
    match c.transcribe_translate.translations.get(&key) {
        Some(TranslationStatus::Loading { target_lang: cur }) if cur == &target_lang => {}
        _ => return,
    }
    c.transcribe_translate.translation_generations.remove(&key);
    let Ok(resp) = types::messages::TranslateResult::from_bytes(body) else {
        c.transcribe_translate.insert_translation(
            key,
            TranslationStatus::Failed {
                target_lang,
                message: "Unexpected translation reply from Telegram.".into(),
            },
        );
        c.mark_dirty_slices(DirtySlices::TRANSCRIBE_TRANSLATE);
        return;
    };
    let Some(first) = resp.result.into_iter().next() else {
        c.transcribe_translate.insert_translation(
            key,
            TranslationStatus::Failed {
                target_lang,
                message: "Telegram returned an empty translation.".into(),
            },
        );
        c.mark_dirty_slices(DirtySlices::TRANSCRIBE_TRANSLATE);
        return;
    };
    c.transcribe_translate.insert_translation(
        key,
        TranslationStatus::Ready {
            target_lang,
            text: first.text,
        },
    );
    c.mark_dirty_slices(DirtySlices::TRANSCRIBE_TRANSLATE);
}

pub(crate) fn on_translate_message_error(
    c: &mut TelegramClient,
    seq: u64,
    chat: ChatId,
    message_id: i64,
    target_lang: String,
    err: &RpcErrorInfo,
) {
    let key = (chat, message_id);
    if c.transcribe_translate.translation_generations.get(&key) != Some(&seq) {
        return;
    }
    if !matches!(
        c.transcribe_translate.translations.get(&key),
        Some(TranslationStatus::Loading { target_lang: cur }) if cur == &target_lang
    ) {
        return;
    }
    c.transcribe_translate.translation_generations.remove(&key);
    c.transcribe_translate.insert_translation(
        key,
        TranslationStatus::Failed {
            target_lang,
            message: format_rpc_error(err),
        },
    );
    c.mark_dirty_slices(DirtySlices::TRANSCRIBE_TRANSLATE);
}

pub(crate) fn handle_dismiss_translation(c: &mut TelegramClient, chat: ChatId, message_id: i64) {
    if c.transcribe_translate
        .remove_translation((chat, message_id))
    {
        c.mark_dirty_slices(DirtySlices::TRANSCRIBE_TRANSLATE);
    }
}

pub(crate) fn handle_set_target_language(c: &mut TelegramClient, lang: String) {
    let Some(norm) = normalize_language_code(&lang) else {
        return;
    };
    if c.transcribe_translate.preferences.target_lang == norm {
        return;
    }
    c.transcribe_translate.preferences.target_lang = norm;
    let _ = crate::storage::save_translation_prefs_for_session(
        &c.session,
        c.transcribe_translate.preferences(),
    );
    if let Some(chat) = c.active_chat
        && c.transcribe_translate.auto_translate_chats.contains(&chat)
    {
        let ids = collect_auto_translate_ids(c, chat);
        handle_translate_chat_messages(c, chat, ids, None);
        return;
    }
    c.mark_dirty_slices(DirtySlices::TRANSCRIBE_TRANSLATE);
}

fn collect_auto_translate_ids(c: &TelegramClient, chat: ChatId) -> Vec<i64> {
    let Some(list) = c.messages.get(&chat.stable_key()) else {
        return Vec::new();
    };
    let prefs = c.transcribe_translate.preferences();
    let preferred: Vec<i64> = list
        .iter()
        .rev()
        .filter(|m| !m.is_service && prefs.should_suggest_translation(&m.text))
        .take(MAX_BATCH_TRANSLATE_IDS)
        .map(|m| m.id)
        .collect();
    if !preferred.is_empty() {
        return preferred;
    }
    list.iter()
        .rev()
        .filter(|m| !m.is_service && !m.text.trim().is_empty())
        .take(MAX_BATCH_TRANSLATE_IDS)
        .map(|m| m.id)
        .collect()
}

pub(crate) fn handle_set_chat_auto_translate(
    c: &mut TelegramClient,
    chat: ChatId,
    mode: ChatAutoTranslateMode,
) {
    if chat.is_secret() || c.transcribe_translate.peer_disabled.contains(&chat) {
        return;
    }
    match mode {
        ChatAutoTranslateMode::Enabled => {
            c.transcribe_translate.auto_translate_chats.insert(chat);
            let ids = collect_auto_translate_ids(c, chat);
            if ids.is_empty() {
                c.mark_dirty_slices(DirtySlices::TRANSCRIBE_TRANSLATE);
            } else {
                handle_translate_chat_messages(c, chat, ids, None);
            }
        }
        ChatAutoTranslateMode::Disabled => {
            c.transcribe_translate.auto_translate_chats.remove(&chat);
            c.transcribe_translate
                .translations
                .retain(|(ch, _), _| *ch != chat);
            c.transcribe_translate
                .translation_generations
                .retain(|(ch, _), _| *ch != chat);
            c.transcribe_translate
                .translation_order
                .retain(|(ch, _)| *ch != chat);
            c.mark_dirty_slices(DirtySlices::TRANSCRIBE_TRANSLATE);
        }
    }
}

pub(crate) fn maybe_auto_translate_incoming(c: &mut TelegramClient, chat: ChatId, message_id: i64) {
    if chat.is_secret()
        || c.transcribe_translate.peer_disabled.contains(&chat)
        || !c.transcribe_translate.auto_translate_chats.contains(&chat)
    {
        return;
    }
    handle_translate_chat_messages(c, chat, vec![message_id], None);
}

pub(crate) fn handle_translate_chat_messages(
    c: &mut TelegramClient,
    chat: ChatId,
    message_ids: Vec<i64>,
    to_lang: Option<String>,
) {
    if chat.is_secret() || c.transcribe_translate.peer_disabled.contains(&chat) {
        return;
    }
    let target_lang = to_lang
        .as_deref()
        .and_then(normalize_language_code)
        .unwrap_or_else(|| c.transcribe_translate.preferences.target_lang.clone());
    let Some(peer) = c.input_peer_for(chat) else {
        return;
    };
    let Some(list) = c.messages.get(&chat.stable_key()) else {
        return;
    };

    let mut batch_ids: Vec<i64> = Vec::new();
    let mut tl_ids: Vec<i32> = Vec::new();
    for msg_id in message_ids {
        if batch_ids.len() >= MAX_BATCH_TRANSLATE_IDS {
            break;
        }
        if batch_ids.contains(&msg_id) {
            continue;
        }
        let Ok(tl_id) = i32::try_from(msg_id) else {
            continue;
        };
        let has_text = list
            .iter()
            .find(|m| m.id == msg_id)
            .is_some_and(|m| !m.is_service && !m.text.trim().is_empty());
        if !has_text {
            continue;
        }
        let already_done = matches!(
            c.transcribe_translate.translations.get(&(chat, msg_id)),
            Some(
                TranslationStatus::Loading { target_lang: cur }
                    | TranslationStatus::Ready { target_lang: cur, .. }
            ) if cur == &target_lang
        );
        if already_done {
            continue;
        }
        batch_ids.push(msg_id);
        tl_ids.push(tl_id);
    }
    if batch_ids.is_empty() {
        c.mark_dirty_slices(DirtySlices::TRANSCRIBE_TRANSLATE);
        return;
    }

    c.transcribe_translate.seq = c.transcribe_translate.seq.wrapping_add(1);
    let seq = c.transcribe_translate.seq;
    for &msg_id in &batch_ids {
        let key = (chat, msg_id);
        c.transcribe_translate
            .translation_generations
            .insert(key, seq);
        c.transcribe_translate.insert_translation(
            key,
            TranslationStatus::Loading {
                target_lang: target_lang.clone(),
            },
        );
    }

    let req = functions::messages::TranslateText {
        peer: Some(peer),
        id: Some(tl_ids),
        text: None,
        to_lang: target_lang.clone(),
        tone: None,
    };
    if let Err(err) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::TranslateChatBatch {
            seq,
            chat,
            message_ids: batch_ids.clone(),
            target_lang: target_lang.clone(),
        },
    ) {
        for msg_id in batch_ids {
            let key = (chat, msg_id);
            c.transcribe_translate.translation_generations.remove(&key);
            c.transcribe_translate.insert_translation(
                key,
                TranslationStatus::Failed {
                    target_lang: target_lang.clone(),
                    message: err.clone(),
                },
            );
        }
    }
    c.mark_dirty_slices(DirtySlices::TRANSCRIBE_TRANSLATE);
}

pub(crate) fn on_translate_chat_batch_result(
    c: &mut TelegramClient,
    seq: u64,
    chat: ChatId,
    message_ids: Vec<i64>,
    target_lang: String,
    body: &[u8],
) {
    let Ok(resp) = types::messages::TranslateResult::from_bytes(body) else {
        let err_msg = "Unexpected batch translation reply from Telegram.".to_owned();
        mark_batch_failed(c, seq, chat, &message_ids, &target_lang, &err_msg);
        return;
    };
    let mut changed = false;
    let mut results = resp.result.into_iter();
    for msg_id in message_ids {
        let key = (chat, msg_id);
        if c.transcribe_translate.translation_generations.get(&key) != Some(&seq) {
            let _ = results.next();
            continue;
        }
        c.transcribe_translate.translation_generations.remove(&key);
        let status = match results.next() {
            Some(entry) if !entry.text.is_empty() => TranslationStatus::Ready {
                target_lang: target_lang.clone(),
                text: entry.text,
            },
            _ => TranslationStatus::Failed {
                target_lang: target_lang.clone(),
                message: "Telegram returned an empty translation.".into(),
            },
        };
        c.transcribe_translate.insert_translation(key, status);
        changed = true;
    }
    if changed {
        c.mark_dirty_slices(DirtySlices::TRANSCRIBE_TRANSLATE);
    }
}

pub(crate) fn on_translate_chat_batch_error(
    c: &mut TelegramClient,
    seq: u64,
    chat: ChatId,
    message_ids: Vec<i64>,
    target_lang: String,
    err: &RpcErrorInfo,
) {
    let err_msg = format_rpc_error(err);
    mark_batch_failed(c, seq, chat, &message_ids, &target_lang, &err_msg);
}

fn mark_batch_failed(
    c: &mut TelegramClient,
    seq: u64,
    chat: ChatId,
    message_ids: &[i64],
    target_lang: &str,
    message: &str,
) {
    let mut changed = false;
    for &msg_id in message_ids {
        let key = (chat, msg_id);
        if c.transcribe_translate.translation_generations.get(&key) != Some(&seq) {
            continue;
        }
        c.transcribe_translate.translation_generations.remove(&key);
        c.transcribe_translate.insert_translation(
            key,
            TranslationStatus::Failed {
                target_lang: target_lang.to_owned(),
                message: message.to_owned(),
            },
        );
        changed = true;
    }
    if changed {
        c.mark_dirty_slices(DirtySlices::TRANSCRIBE_TRANSLATE);
    }
}

pub(crate) fn handle_update_excluded_language(
    c: &mut TelegramClient,
    lang: String,
    action: ExcludedLanguageAction,
) {
    let Some(norm) = normalize_language_code(&lang) else {
        return;
    };
    let excluded = &mut c.transcribe_translate.preferences.excluded_langs;
    let changed = match action {
        ExcludedLanguageAction::Exclude => {
            if excluded.iter().any(|l| l == &norm) || excluded.len() >= MAX_EXCLUDED_LANGS {
                false
            } else {
                excluded.push(norm);
                excluded.sort();
                true
            }
        }
        ExcludedLanguageAction::Include => {
            let before = excluded.len();
            excluded.retain(|l| l != &norm);
            excluded.len() != before
        }
    };
    if changed {
        let _ = crate::storage::save_translation_prefs_for_session(
            &c.session,
            c.transcribe_translate.preferences(),
        );
        c.mark_dirty_slices(DirtySlices::TRANSCRIBE_TRANSLATE);
    }
}

pub(crate) fn handle_set_show_translate_button(
    c: &mut TelegramClient,
    visibility: TranslateButtonVisibility,
) {
    let show = visibility == TranslateButtonVisibility::Visible;
    if c.transcribe_translate.preferences.show_translate_button == show {
        return;
    }
    c.transcribe_translate.preferences.show_translate_button = show;
    let _ = crate::storage::save_translation_prefs_for_session(
        &c.session,
        c.transcribe_translate.preferences(),
    );
    c.mark_dirty_slices(DirtySlices::TRANSCRIBE_TRANSLATE);
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum TranslateButtonVisibility {
    Visible,
    Hidden,
}

pub(crate) fn handle_toggle_peer_translations(
    c: &mut TelegramClient,
    chat: ChatId,
    action: PeerTranslationAction,
) {
    if chat.is_secret() {
        return;
    }
    let Some(peer) = c.input_peer_for(chat) else {
        return;
    };
    let req = functions::messages::TogglePeerTranslations {
        disabled: action == PeerTranslationAction::Disable,
        peer,
    };
    if tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::TogglePeerTranslations { chat, action },
    )
    .is_ok()
    {
        c.mark_dirty_slices(DirtySlices::TRANSCRIBE_TRANSLATE);
    }
}

pub(crate) fn on_toggle_peer_translations_result(
    c: &mut TelegramClient,
    chat: ChatId,
    action: PeerTranslationAction,
    body: &[u8],
) {
    if bool::from_bytes(body).is_err() {
        return;
    }
    c.transcribe_translate
        .set_peer_translations_state(chat, action);
    if action == PeerTranslationAction::Disable {
        c.transcribe_translate.auto_translate_chats.remove(&chat);
        c.transcribe_translate
            .translations
            .retain(|(ch, _), _| *ch != chat);
        c.transcribe_translate
            .translation_generations
            .retain(|(ch, _), _| *ch != chat);
        c.transcribe_translate
            .translation_order
            .retain(|(ch, _)| *ch != chat);
    }
    c.mark_dirty_slices(DirtySlices::TRANSCRIBE_TRANSLATE);
}

pub(crate) fn on_disconnect(c: &mut TelegramClient) {
    let mut changed = false;
    c.transcribe_translate.seq = c.transcribe_translate.seq.wrapping_add(1);
    c.transcribe_translate.transcription_generations.clear();
    c.transcribe_translate.translation_generations.clear();
    for status in c.transcribe_translate.transcriptions.values_mut() {
        if matches!(status, TranscriptionStatus::Loading) {
            *status = TranscriptionStatus::Failed {
                message: "Connection lost while transcribing.".into(),
                quota_exhausted: false,
            };
            changed = true;
        }
    }
    for status in c.transcribe_translate.translations.values_mut() {
        if let TranslationStatus::Loading { target_lang } = status {
            *status = TranslationStatus::Failed {
                target_lang: target_lang.clone(),
                message: "Connection lost while translating.".into(),
            };
            changed = true;
        }
    }
    if changed {
        c.mark_dirty_slices(DirtySlices::TRANSCRIBE_TRANSLATE);
    }
}
