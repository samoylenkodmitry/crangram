// Client RPC handlers for AI text editing (`messages.composeMessageWithAI`, L1132) and
// post/article summarization (`messages.summarizeText`, L1133).

use crangram_tl::{
    api::{enums, functions, types},
    wire::{TlDeserialize, TlReader},
};

use super::{PendingRpc, TelegramClient};
use crate::{
    AiComposeMode, AiComposeTone, AiEditRequest, AiFeatureAvailability, SummaryTarget,
    SummaryViewMode,
    model::{ChatId, DirtySlices},
};

pub(crate) fn handle_open_ai_editor(c: &mut TelegramClient, text: String) {
    c.ai_assist.edit.open = true;
    c.ai_assist.edit.source_text = text;
    c.ai_assist.edit.result_text = None;
    c.ai_assist.edit.diff_text = None;
    c.ai_assist.edit.loading = false;
    c.ai_assist.edit.cancelled = false;
    c.ai_assist.edit.error = None;
    c.ai_assist.edit.availability = AiFeatureAvailability::Available;
    if c.ai_assist.edit.translate_to_lang.is_empty() {
        "en".clone_into(&mut c.ai_assist.edit.translate_to_lang);
    }
    c.mark_dirty_slices(DirtySlices::TRANSCRIBE_TRANSLATE);
}

pub(crate) fn handle_close_ai_editor(c: &mut TelegramClient) {
    c.ai_assist.edit.active_seq = c.ai_assist.edit.active_seq.saturating_add(1);
    c.ai_assist.edit.open = false;
    c.ai_assist.edit.loading = false;
    c.mark_dirty_slices(DirtySlices::TRANSCRIBE_TRANSLATE);
}

pub(crate) fn handle_cancel_ai_edit(c: &mut TelegramClient) {
    c.ai_assist.edit.active_seq = c.ai_assist.edit.active_seq.saturating_add(1);
    c.ai_assist.edit.loading = false;
    c.ai_assist.edit.cancelled = true;
    c.ai_assist.edit.result_text = None;
    c.ai_assist.edit.diff_text = None;
    c.ai_assist.edit.error = None;
    c.mark_dirty_slices(DirtySlices::TRANSCRIBE_TRANSLATE);
}

pub(crate) fn handle_run_ai_edit(c: &mut TelegramClient, request: AiEditRequest) {
    let trimmed = request.source_text.trim();
    if trimmed.is_empty() {
        c.ai_assist.edit.error = Some("Select or type text before using AI editing.".into());
        c.mark_dirty_slices(DirtySlices::TRANSCRIBE_TRANSLATE);
        return;
    }
    c.ai_assist.edit.active_seq = c.ai_assist.edit.active_seq.saturating_add(1);
    let seq = c.ai_assist.edit.active_seq;
    c.ai_assist.edit.open = true;
    c.ai_assist
        .edit
        .source_text
        .clone_from(&request.source_text);
    c.ai_assist.edit.mode = request.mode;
    c.ai_assist.edit.tone = request.tone.clone();
    if let Some(ref lang) = request.translate_to_lang {
        c.ai_assist.edit.translate_to_lang.clone_from(lang);
    }
    c.ai_assist.edit.loading = true;
    c.ai_assist.edit.cancelled = false;
    c.ai_assist.edit.error = None;
    c.ai_assist.edit.availability = AiFeatureAvailability::Available;
    c.mark_dirty_slices(DirtySlices::TRANSCRIBE_TRANSLATE);

    let translate_to_lang = match request.mode {
        AiComposeMode::Translate => Some(
            request
                .translate_to_lang
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| "en".to_owned()),
        ),
        _ => None,
    };
    let tone = match request.mode {
        AiComposeMode::Rewrite => Some(match &request.tone {
            AiComposeTone::Custom(prompt) if !prompt.trim().is_empty() => {
                enums::InputAiComposeTone::SingleUse(types::InputAiComposeToneSingleUse {
                    custom_prompt: prompt.trim().to_owned(),
                })
            }
            other => enums::InputAiComposeTone::Default(types::InputAiComposeToneDefault {
                tone: other.wire_tone().unwrap_or("neutral").to_owned(),
            }),
        }),
        _ => None,
    };
    let req = functions::messages::ComposeMessageWithAi {
        proofread: matches!(request.mode, AiComposeMode::Proofread),
        emojify: matches!(request.mode, AiComposeMode::Emojify),
        text: types::TextWithEntities {
            text: request.source_text,
            entities: Vec::new(),
        },
        translate_to_lang,
        tone,
    };
    c.send_rpc_tracked(&req, PendingRpc::ComposeMessageWithAi { seq });
}

pub(crate) fn on_compose_ai_result(c: &mut TelegramClient, seq: u64, body: &[u8]) {
    if seq != c.ai_assist.edit.active_seq {
        return;
    }
    c.ai_assist.edit.loading = false;
    let mut r = TlReader::new(body);
    match types::messages::ComposedMessageWithAi::deserialize_boxed(&mut r) {
        Ok(composed) => {
            c.ai_assist.edit.result_text = Some(composed.result_text.text);
            c.ai_assist.edit.diff_text = composed.diff_text.map(|d| d.text);
            c.ai_assist.edit.error = None;
            c.ai_assist.edit.availability = AiFeatureAvailability::Available;
        }
        Err(err) => {
            c.ai_assist.edit.error = Some(format!("Failed to decode AI edit response: {err}"));
        }
    }
    c.mark_dirty_slices(DirtySlices::TRANSCRIBE_TRANSLATE);
}

pub(crate) fn on_compose_ai_error(c: &mut TelegramClient, seq: u64, message: &str) {
    if seq != c.ai_assist.edit.active_seq {
        return;
    }
    c.ai_assist.edit.loading = false;
    if is_ai_unavailable_error(message) {
        c.ai_assist.edit.availability = AiFeatureAvailability::Unavailable(
            "AI text editing is unavailable for this account on Telegram right now. Your original draft is unchanged.".into(),
        );
        c.ai_assist.edit.error = None;
    } else {
        c.ai_assist.edit.error = Some(message.to_owned());
    }
    c.mark_dirty_slices(DirtySlices::TRANSCRIBE_TRANSLATE);
}

pub(crate) fn handle_open_summary(
    c: &mut TelegramClient,
    target: SummaryTarget,
    original_text: String,
) {
    c.ai_assist.summary.active_seq = c.ai_assist.summary.active_seq.saturating_add(1);
    c.ai_assist.summary.open = true;
    c.ai_assist.summary.target = Some(target);
    c.ai_assist.summary.original_text = original_text;
    c.ai_assist.summary.summary_text = None;
    c.ai_assist.summary.view_mode = SummaryViewMode::Summary;
    c.ai_assist.summary.loading = false;
    c.ai_assist.summary.error = None;
    c.ai_assist.summary.availability = AiFeatureAvailability::Available;
    c.mark_dirty_slices(DirtySlices::TRANSCRIBE_TRANSLATE);
}

pub(crate) fn handle_close_summary(c: &mut TelegramClient) {
    c.ai_assist.summary.active_seq = c.ai_assist.summary.active_seq.saturating_add(1);
    c.ai_assist.summary.open = false;
    c.ai_assist.summary.loading = false;
    c.mark_dirty_slices(DirtySlices::TRANSCRIBE_TRANSLATE);
}

pub(crate) fn handle_set_summary_view(c: &mut TelegramClient, mode: SummaryViewMode) {
    c.ai_assist.summary.view_mode = mode;
    c.mark_dirty_slices(DirtySlices::TRANSCRIBE_TRANSLATE);
}

pub(crate) fn handle_run_summary(
    c: &mut TelegramClient,
    to_lang: Option<String>,
    tone: Option<String>,
) {
    let Some(target) = c.ai_assist.summary.target.clone() else {
        return;
    };
    c.ai_assist.summary.disclosure_acknowledged = true;
    c.ai_assist.summary.to_lang.clone_from(&to_lang);
    c.ai_assist.summary.tone.clone_from(&tone);
    c.ai_assist.summary.error = None;

    let backing: Option<(ChatId, i32)> = match &target {
        SummaryTarget::Message {
            chat, message_id, ..
        } => Some((*chat, *message_id)),
        SummaryTarget::Article {
            backing_message, ..
        } => *backing_message,
    };

    let Some((chat, message_id)) = backing else {
        c.ai_assist.summary.loading = false;
        c.ai_assist.summary.availability = AiFeatureAvailability::Unavailable(
            "Telegram server summarization requires a linked channel post; full original article text remains available below.".into(),
        );
        c.mark_dirty_slices(DirtySlices::TRANSCRIBE_TRANSLATE);
        return;
    };
    let Some(peer) = c.input_peer_for(chat) else {
        c.ai_assist.summary.loading = false;
        c.ai_assist.summary.availability = AiFeatureAvailability::Unavailable(
            "Unable to resolve post peer for summarization. Original text remains accessible."
                .into(),
        );
        c.mark_dirty_slices(DirtySlices::TRANSCRIBE_TRANSLATE);
        return;
    };

    c.ai_assist.summary.active_seq = c.ai_assist.summary.active_seq.saturating_add(1);
    let seq = c.ai_assist.summary.active_seq;
    c.ai_assist.summary.loading = true;
    c.ai_assist.summary.availability = AiFeatureAvailability::Available;
    c.mark_dirty_slices(DirtySlices::TRANSCRIBE_TRANSLATE);

    let req = functions::messages::SummarizeText {
        peer,
        id: message_id,
        to_lang: to_lang.filter(|s| !s.trim().is_empty()),
        tone: tone.filter(|s| !s.trim().is_empty()),
    };
    c.send_rpc_tracked(&req, PendingRpc::SummarizeText { seq });
}

pub(crate) fn on_summarize_result(c: &mut TelegramClient, seq: u64, body: &[u8]) {
    if seq != c.ai_assist.summary.active_seq {
        return;
    }
    c.ai_assist.summary.loading = false;
    let mut r = TlReader::new(body);
    match types::TextWithEntities::deserialize_boxed(&mut r) {
        Ok(res) => {
            c.ai_assist.summary.summary_text = Some(res.text);
            c.ai_assist.summary.view_mode = SummaryViewMode::Summary;
            c.ai_assist.summary.availability = AiFeatureAvailability::Available;
            c.ai_assist.summary.error = None;
        }
        Err(err) => {
            c.ai_assist.summary.error = Some(format!("Failed to decode summary response: {err}"));
        }
    }
    c.mark_dirty_slices(DirtySlices::TRANSCRIBE_TRANSLATE);
}

pub(crate) fn on_summarize_error(c: &mut TelegramClient, seq: u64, message: &str) {
    if seq != c.ai_assist.summary.active_seq {
        return;
    }
    c.ai_assist.summary.loading = false;
    if is_ai_unavailable_error(message) {
        c.ai_assist.summary.availability = AiFeatureAvailability::Unavailable(
            "Summarization is unavailable for this post or account on Telegram right now. You can still read the full original text.".into(),
        );
        c.ai_assist.summary.error = None;
    } else {
        c.ai_assist.summary.error = Some(message.to_owned());
    }
    c.mark_dirty_slices(DirtySlices::TRANSCRIBE_TRANSLATE);
}

pub(crate) fn clear_on_disconnect(c: &mut TelegramClient) {
    if c.ai_assist.edit.loading || c.ai_assist.summary.loading {
        c.ai_assist.edit.loading = false;
        c.ai_assist.summary.loading = false;
        c.mark_dirty_slices(DirtySlices::TRANSCRIBE_TRANSLATE);
    }
}

pub(crate) fn clear_on_auth_reset(c: &mut TelegramClient) {
    c.ai_assist = crate::AiAssistState::default();
    c.mark_dirty_slices(DirtySlices::TRANSCRIBE_TRANSLATE);
}

fn is_ai_unavailable_error(message: &str) -> bool {
    let upper = message.to_ascii_uppercase();
    upper.contains("PREMIUM_ACCOUNT_REQUIRED")
        || upper.contains("SUMMARY_UNAVAILABLE")
        || upper.contains("AI_COMPOSE")
        || upper.contains("METHOD_INVALID")
        || upper.contains("MESSAGE_ID_INVALID")
        || upper.contains("UNAVAILABLE")
}
