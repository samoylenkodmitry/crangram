//! Client orchestration for custom emoji pack search, animated reactions, message effects,
//! and interactive dice (`C08`).

use std::collections::{HashMap, HashSet};

use crangram_mtproto::RpcErrorInfo;
use crangram_tl::{
    TlDeserialize,
    api::{enums, functions, types},
};
use cranpose_services::unix_time_secs;

use super::{
    PendingRpc, TelegramClient, format_rpc_error,
    messaging::{self, MessageOrigin},
    random_i64,
};
use crate::{
    ActiveEffectBurst, AnimatedReactionBurst, ChatId, ChatMessage, CustomEmojiMatch,
    CustomEmojiPackSummary, DeliveryState, DirtySlices, EFFECT_BURST_DURATION_MS,
    EffectsDiceEmojiState, MessageAttachment, MessageEffectItem, is_supported_dice_emoticon,
    updates::format_time_label,
};

#[derive(Default)]
pub(crate) struct EffectsDiceEmojiStore {
    pub(crate) state: EffectsDiceEmojiState,
    pub(crate) effects_hash: i32,
    pub(super) preview_documents: HashMap<i64, crate::media::DownloadTarget>,
    pub(super) animation_documents: HashMap<i64, crate::media::DownloadTarget>,
    pub(super) awaiting_catalog: bool,
    playback_sequence: u64,
    pub(crate) installed_emoji_hash: i64,
    pub(crate) featured_emoji_hash: i64,
    pub(crate) pack_search_seq: u64,
    pub(crate) custom_emoji_search_seq: u64,
    pub(crate) message_effects_by_chat: HashMap<i64, Vec<(i64, i64)>>,
}

impl EffectsDiceEmojiStore {
    pub(crate) fn snapshot(&self, c: &TelegramClient) -> EffectsDiceEmojiState {
        let active_chat = c.active_chat;
        let mut out = self.state.clone();
        out.premium_effects_available = c.is_premium();
        out.selected_effect_id = active_chat.and_then(|chat| armed_effect_for_chat(c, chat));
        out.active_chat_message_effects = active_chat
            .and_then(|chat| self.message_effects_by_chat.get(&chat.stable_key()))
            .cloned()
            .unwrap_or_default();
        out
    }

    pub(crate) fn clear(&mut self) {
        self.state = EffectsDiceEmojiState::default();
        self.effects_hash = 0;
        self.preview_documents.clear();
        self.animation_documents.clear();
        self.awaiting_catalog = false;
        self.installed_emoji_hash = 0;
        self.featured_emoji_hash = 0;
        self.pack_search_seq = 0;
        self.custom_emoji_search_seq = 0;
        self.message_effects_by_chat.clear();
    }
}

pub(crate) fn handle_load_effects(c: &mut TelegramClient) {
    if !c.link.is_ready() || c.effects_dice_emoji.state.effects_loading {
        return;
    }
    c.effects_dice_emoji.state.effects_loading = true;
    c.effects_dice_emoji.state.error = None;
    let req = functions::messages::GetAvailableEffects {
        hash: c.effects_dice_emoji.effects_hash,
    };
    c.send_rpc_tracked(&req, PendingRpc::GetAvailableEffects);
    c.mark_dirty_slices(DirtySlices::EFFECTS_DICE_EMOJI);
}

pub(crate) fn on_available_effects(c: &mut TelegramClient, body: &[u8]) {
    c.effects_dice_emoji.state.effects_loading = false;
    let Ok(resp) = enums::messages::AvailableEffects::from_bytes(body) else {
        super::effect_playback::catalog_failed(c);
        c.mark_dirty_slices(DirtySlices::EFFECTS_DICE_EMOJI);
        return;
    };
    match resp {
        enums::messages::AvailableEffects::NotModified(_) => {}
        enums::messages::AvailableEffects::AvailableEffects(avail) => {
            c.effects_dice_emoji.effects_hash = avail.hash;
            super::effect_previews::catalog(
                &mut c.effects_dice_emoji,
                &avail.effects,
                avail.documents,
            );
            c.effects_dice_emoji.state.available_effects = avail
                .effects
                .into_iter()
                .map(|e| MessageEffectItem {
                    id: e.id,
                    emoticon: e.emoticon,
                    static_icon_id: e.static_icon_id,
                    effect_sticker_id: e.effect_sticker_id,
                    effect_animation_id: e.effect_animation_id,
                    premium_required: e.premium_required,
                })
                .collect();
            let catalog = &c.effects_dice_emoji.state.available_effects;
            let mut changed = false;
            for state in c.drafts.states.values_mut() {
                if state
                    .effect
                    .is_some_and(|id| !catalog.iter().any(|item| item.id == id))
                {
                    state.effect = None;
                    changed |= state.sync.is_some();
                }
            }
            if changed {
                persist_effects(c);
            }
        }
    }
    super::effect_playback::catalog_ready(c);
    c.mark_dirty_slices(DirtySlices::EFFECTS_DICE_EMOJI);
}

pub(super) fn validate_media_effect(
    c: &TelegramClient,
    chat: ChatId,
    effect_id: Option<i64>,
) -> Result<(), &'static str> {
    let Some(id) = effect_id else {
        return Ok(());
    };
    if !chat.is_other_user(c.session.user_id) {
        return Err("Choose a private chat to send a message effect");
    }
    allowed_effect(c, id)
}

pub(super) fn allowed_effect(c: &TelegramClient, id: i64) -> Result<(), &'static str> {
    let item = c
        .effects_dice_emoji
        .state
        .available_effects
        .iter()
        .find(|effect| effect.id == id)
        .ok_or("This effect is no longer available")?;
    if item.premium_required && !c.is_premium() {
        return Err("This message effect requires Telegram Premium");
    }
    Ok(())
}

pub(crate) fn handle_select_effect(c: &mut TelegramClient, effect_id: Option<i64>) {
    let Some(chat @ ChatId::User(_)) = c.active_chat else {
        return;
    };
    let error = effect_id.and_then(|id| allowed_effect(c, id).err());
    if error.is_none() && set_draft_effect(c, chat, effect_id) {
        super::DraftTarget::active(c, chat).sync_options(c);
    }
    c.effects_dice_emoji.state.error = error.map(str::to_owned);
    c.mark_dirty_slices(DirtySlices::EFFECTS_DICE_EMOJI);
}

pub(super) fn draft_effect(c: &TelegramClient, chat: ChatId) -> Option<i64> {
    c.drafts.states.get(&chat.stable_key())?.effect
}

pub(super) fn set_draft_effect(c: &mut TelegramClient, chat: ChatId, effect: Option<i64>) -> bool {
    if !matches!(chat, ChatId::User(_)) || draft_effect(c, chat) == effect {
        return false;
    }
    c.drafts.states.entry(chat.stable_key()).or_default().effect = effect;
    if c.active_chat == Some(chat) {
        ensure_draft_catalog(c, chat);
        c.mark_dirty_slices(DirtySlices::EFFECTS_DICE_EMOJI);
    }
    true
}

pub(super) fn ensure_draft_catalog(c: &mut TelegramClient, chat: ChatId) {
    if let Some(id) = draft_effect(c, chat)
        && !c
            .effects_dice_emoji
            .state
            .available_effects
            .iter()
            .any(|effect| effect.id == id)
    {
        handle_load_effects(c);
    }
}

pub(crate) fn armed_effect_for_chat(c: &TelegramClient, chat: ChatId) -> Option<i64> {
    let id = draft_effect(c, chat)?;
    allowed_effect(c, id).ok()?;
    Some(id)
}

fn persist_effects(c: &mut TelegramClient) {
    let result = crate::storage::save_drafts_for_session(&c.session, &c.drafts);
    super::draft_target::report_write(c, result);
}

fn consume_draft_effect(c: &mut TelegramClient, chat: ChatId, id: i64) {
    if let Some(state) = c.drafts.states.get_mut(&chat.stable_key())
        && state.effect == Some(id)
    {
        state.effect = None;
        if state.sync.is_some() {
            persist_effects(c);
        }
    }
}

pub(crate) fn consume_selected_effect(
    c: &mut TelegramClient,
    chat: ChatId,
    message_id: Option<i64>,
    effect_id: Option<i64>,
    now_ms: u64,
) {
    let Some(id) = effect_id else {
        return;
    };
    if let Some(message_id) = message_id {
        // Immediate sends clear the composer and persist its entire state once.
        record_message_effect(c, chat, message_id, id);
        if c.active_chat == Some(chat) {
            trigger_effect_burst(c, chat, message_id, id, now_ms);
        }
    } else {
        consume_draft_effect(c, chat, id);
    }
    c.mark_dirty_slices(DirtySlices::EFFECTS_DICE_EMOJI);
}

pub(crate) fn record_message_effect(
    c: &mut TelegramClient,
    chat: ChatId,
    message_id: i64,
    effect_id: i64,
) {
    if !matches!(chat, ChatId::User(_)) {
        return;
    }
    let entry = c
        .effects_dice_emoji
        .message_effects_by_chat
        .entry(chat.stable_key())
        .or_default();
    if let Some(existing) = entry.iter_mut().find(|(mid, _)| *mid == message_id) {
        if existing.1 == effect_id {
            return;
        }
        existing.1 = effect_id;
    } else {
        entry.push((message_id, effect_id));
    }
    if c.active_chat == Some(chat) {
        c.mark_dirty_slices(DirtySlices::EFFECTS_DICE_EMOJI);
    }
}

// Only the active timeline advances a read receipt to a visible message. History,
// edits and background read-all actions must never start a full-screen animation.
pub(super) fn on_read(c: &mut TelegramClient, chat: ChatId, previous: i32, visible: i32) {
    if c.active_chat != Some(chat) {
        return;
    }
    let key = chat.stable_key();
    let Some(effects) = c.effects_dice_emoji.message_effects_by_chat.get(&key) else {
        return;
    };
    let Some(messages) = c.messages.get(&key) else {
        return;
    };
    let selected = effects
        .iter()
        .copied()
        .filter(|(id, _)| *id > i64::from(previous) && *id <= i64::from(visible))
        .filter(|(id, _)| messages.iter().any(|msg| msg.id == *id && !msg.outgoing))
        .max_by_key(|(id, _)| *id);
    if let Some((id, effect)) = selected {
        trigger_effect_burst(c, chat, id, effect, cranpose_services::unix_time_ms());
    }
}

pub(crate) fn handle_replay_effect(
    c: &mut TelegramClient,
    chat: ChatId,
    message_id: i64,
    effect_id: i64,
    now_ms: u64,
) {
    if c.active_chat == Some(chat)
        && c.effects_dice_emoji
            .message_effects_by_chat
            .get(&chat.stable_key())
            .is_some_and(|items| items.contains(&(message_id, effect_id)))
        && c.messages
            .get(&chat.stable_key())
            .is_some_and(|rows| rows.iter().any(|m| m.id == message_id))
    {
        trigger_effect_burst(c, chat, message_id, effect_id, now_ms);
    }
}

fn trigger_effect_burst(
    c: &mut TelegramClient,
    chat: ChatId,
    message_id: i64,
    effect_id: i64,
    now_ms: u64,
) {
    let emoticon = c
        .effects_dice_emoji
        .state
        .available_effects
        .iter()
        .find(|e| e.id == effect_id)
        .map_or_else(|| "✨".to_owned(), |e| e.emoticon.clone());
    let store = &mut c.effects_dice_emoji;
    store.awaiting_catalog = false;
    store.playback_sequence = store.playback_sequence.wrapping_add(1);
    store.state.active_effect_burst = Some(ActiveEffectBurst {
        playback_id: store.playback_sequence,
        animation: None,
        chat,
        message_id,
        effect_id,
        emoticon,
        started_at_ms: now_ms,
    });
    c.mark_dirty_slices(DirtySlices::EFFECTS_DICE_EMOJI);
}

pub(crate) fn trigger_reaction_burst(
    c: &mut TelegramClient,
    chat: ChatId,
    message_id: i64,
    emoji: String,
    now_ms: u64,
) {
    if c.active_chat != Some(chat) {
        return;
    }
    c.effects_dice_emoji
        .state
        .active_reaction_bursts
        .retain(|b| !(b.chat == chat && b.message_id == message_id && b.emoji == emoji));
    c.effects_dice_emoji
        .state
        .active_reaction_bursts
        .push(AnimatedReactionBurst {
            chat,
            message_id,
            emoji,
            started_at_ms: now_ms,
        });
    c.mark_dirty_slices(DirtySlices::EFFECTS_DICE_EMOJI);
}

pub(crate) fn tick_bursts(c: &mut TelegramClient, now_ms: u64) {
    let before = c.effects_dice_emoji.state.active_reaction_bursts.len();
    c.effects_dice_emoji
        .state
        .active_reaction_bursts
        .retain(|b| now_ms.saturating_sub(b.started_at_ms) < EFFECT_BURST_DURATION_MS);
    if c.effects_dice_emoji.state.active_reaction_bursts.len() != before {
        c.mark_dirty_slices(DirtySlices::EFFECTS_DICE_EMOJI);
    }
}

pub(crate) fn handle_send_dice(
    c: &mut TelegramClient,
    chat: ChatId,
    emoticon: String,
    reply_to_id: Option<i64>,
) {
    let trimmed = emoticon.trim();
    if !is_supported_dice_emoticon(trimmed) {
        c.status_banner = Some("Unsupported interactive dice emoticon".to_owned());
        c.mark_dirty_slices(DirtySlices::BANNER);
        return;
    }
    if chat.is_secret() {
        c.status_banner = Some("Interactive dice are available in cloud chats only".to_owned());
        c.mark_dirty_slices(DirtySlices::BANNER);
        return;
    }
    let Some(peer) = c.input_peer_for(chat) else {
        return;
    };
    let random_id = random_i64();
    let target = super::DraftTarget::active(c, chat);
    let reply_to = target.reply_header(reply_to_id);
    let effect = armed_effect_for_chat(c, chat);
    let req = functions::messages::SendMedia {
        silent: false,
        background: false,
        clear_draft: false,
        noforwards: false,
        update_stickersets_order: false,
        invert_media: false,
        allow_paid_floodskip: false,
        peer,
        reply_to,
        media: enums::InputMedia::Dice(types::InputMediaDice {
            emoticon: trimmed.to_owned(),
        }),
        message: String::new(),
        random_id,
        reply_markup: None,
        entities: None,
        schedule_date: None,
        schedule_repeat_period: None,
        send_as: super::send_as::input_peer_for(c, chat),
        quick_reply_shortcut: None,
        effect,
        allow_paid_stars: None,
        suggested_post: None,
    };

    #[expect(
        clippy::cast_possible_truncation,
        reason = "Unix timestamps fit in i32 matching Telegram TL"
    )]
    let now_secs = unix_time_secs() as i32;
    let optimistic = ChatMessage {
        protected: crate::updates::chat_protected(chat, &c.chats),
        comments: None,
        id: random_id,
        sender_id: c.session.user_id.map(ChatId::User),
        sender_name: "You".to_owned(),
        outgoing: true,
        text: String::new(),
        entities: Vec::new(),
        date: now_secs,
        time_label: format_time_label(now_secs, now_secs),
        edited: false,
        pinned: false,
        forwarded_from: None,
        forwarded_from_chat: None,
        reply_to_id,
        reply_preview: None,
        delivery: DeliveryState::Pending,
        reactions: Vec::new(),
        attachment: Some(MessageAttachment::Dice {
            emoticon: trimmed.to_owned(),
            value: 0,
        }),
        ttl_seconds: 0,
        ttl_remaining_secs: None,
        is_service: false,
        views: None,
        post_author: None,
        grouped_id: None,
        fact_check: None,
    };
    messaging::append_message(c, chat, optimistic, MessageOrigin::Live);
    c.send_rpc_tracked(&req, PendingRpc::SendDice { chat, random_id });
    if let Some(id) = effect {
        consume_draft_effect(c, chat, id);
        c.mark_dirty_slices(DirtySlices::EFFECTS_DICE_EMOJI);
    }
}

pub(crate) fn on_send_dice_result(
    c: &mut TelegramClient,
    chat: ChatId,
    random_id: i64,
    body: &[u8],
    now_ms: u64,
) {
    if let Ok(updates) = enums::Updates::from_bytes(body) {
        super::sync::process_updates(c, updates, now_ms);
    }
    if let Some(list) = c.messages.get_mut(&chat.stable_key()) {
        // Remove the optimistic rolling placeholder if Telegram delivered the rolled server message.
        if let Some(pos) = list.iter().position(|m| m.id == random_id) {
            let has_real_dice = list.iter().any(|m| {
                m.id != random_id
                    && m.outgoing
                    && matches!(m.attachment, Some(MessageAttachment::Dice { value, .. }) if value > 0)
            });
            if has_real_dice {
                list.remove(pos);
            } else {
                list[pos].delivery = DeliveryState::Sent;
            }
        }
    }
    c.mark_dirty_slices(DirtySlices::MESSAGES.union(DirtySlices::DIALOGS));
}

pub(crate) fn on_send_dice_error(
    c: &mut TelegramClient,
    chat: ChatId,
    random_id: i64,
    error: &RpcErrorInfo,
) {
    if let Some(list) = c.messages.get_mut(&chat.stable_key())
        && let Some(msg) = list.iter_mut().find(|m| m.id == random_id)
    {
        msg.delivery = DeliveryState::Failed;
    }
    c.status_banner = Some(format_rpc_error(error));
    c.mark_dirty_slices(DirtySlices::MESSAGES.union(DirtySlices::BANNER));
}

// Catalog responses and search results can arrive in either order.
fn refresh_pack_loading(c: &mut TelegramClient) {
    let store = &mut c.effects_dice_emoji;
    let browsing = store.state.emoji_pack_search_query.is_empty();
    store.state.emoji_packs_loading = c.pending_rpcs.values().any(|rpc| match rpc {
        PendingRpc::GetEmojiStickers | PendingRpc::GetFeaturedEmojiStickers => browsing,
        PendingRpc::SearchEmojiStickerSets { seq } => !browsing && *seq == store.pack_search_seq,
        _ => false,
    });
}

pub(crate) fn handle_load_custom_emoji_packs(c: &mut TelegramClient) {
    if !c.link.is_ready() {
        return;
    }
    c.effects_dice_emoji.state.error = None;
    c.send_rpc_tracked(
        &functions::messages::GetEmojiStickers {
            hash: c.effects_dice_emoji.installed_emoji_hash,
        },
        PendingRpc::GetEmojiStickers,
    );
    c.send_rpc_tracked(
        &functions::messages::GetFeaturedEmojiStickers {
            hash: c.effects_dice_emoji.featured_emoji_hash,
        },
        PendingRpc::GetFeaturedEmojiStickers,
    );
    refresh_pack_loading(c);
    c.mark_dirty_slices(DirtySlices::EFFECTS_DICE_EMOJI);
}

pub(crate) fn on_emoji_stickers(c: &mut TelegramClient, body: &[u8]) {
    refresh_pack_loading(c);
    let Ok(resp) = enums::messages::AllStickers::from_bytes(body) else {
        c.mark_dirty_slices(DirtySlices::EFFECTS_DICE_EMOJI);
        return;
    };
    if let enums::messages::AllStickers::AllStickers(all) = resp {
        c.effects_dice_emoji.installed_emoji_hash = all.hash;
        c.effects_dice_emoji.state.installed_emoji_packs = all
            .sets
            .into_iter()
            .map(|s| CustomEmojiPackSummary {
                id: s.id,
                access_hash: s.access_hash,
                title: s.title,
                short_name: s.short_name,
                count: s.count,
                installed: true,
                sample_emojis: Vec::new(),
            })
            .collect();
        sync_installed_flags(c);
    }
    c.mark_dirty_slices(DirtySlices::EFFECTS_DICE_EMOJI);
}

pub(crate) fn on_featured_emoji_stickers(c: &mut TelegramClient, body: &[u8]) {
    refresh_pack_loading(c);
    let Ok(resp) = enums::messages::FeaturedStickers::from_bytes(body) else {
        c.mark_dirty_slices(DirtySlices::EFFECTS_DICE_EMOJI);
        return;
    };
    if let enums::messages::FeaturedStickers::FeaturedStickers(featured) = resp {
        c.effects_dice_emoji.featured_emoji_hash = featured.hash;
        let installed = installed_pack_ids(c);
        c.effects_dice_emoji.state.featured_emoji_packs = featured
            .sets
            .into_iter()
            .map(|covered| decode_covered_emoji_pack(covered, &installed))
            .collect();
    }
    c.mark_dirty_slices(DirtySlices::EFFECTS_DICE_EMOJI);
}

pub(crate) fn handle_search_custom_emoji_packs(c: &mut TelegramClient, query: String) {
    let trimmed = query.trim().to_owned();
    c.effects_dice_emoji.pack_search_seq = c.effects_dice_emoji.pack_search_seq.wrapping_add(1);
    let seq = c.effects_dice_emoji.pack_search_seq;
    c.effects_dice_emoji
        .state
        .emoji_pack_search_query
        .clone_from(&trimmed);
    c.effects_dice_emoji.state.error = None;
    c.effects_dice_emoji.state.searched_emoji_packs.clear();
    if !trimmed.is_empty() {
        if c.link.is_ready() {
            c.send_rpc_tracked(
                &functions::messages::SearchEmojiStickerSets {
                    exclude_featured: false,
                    q: trimmed,
                    hash: 0,
                },
                PendingRpc::SearchEmojiStickerSets { seq },
            );
        } else {
            c.effects_dice_emoji.state.error = Some("Reconnect to search emoji packs.".into());
        }
    }
    refresh_pack_loading(c);
    c.mark_dirty_slices(DirtySlices::EFFECTS_DICE_EMOJI);
}

pub(crate) fn on_search_emoji_packs(c: &mut TelegramClient, seq: u64, body: &[u8]) {
    if seq != c.effects_dice_emoji.pack_search_seq {
        return;
    }
    refresh_pack_loading(c);
    let Ok(resp) = enums::messages::FoundStickerSets::from_bytes(body) else {
        c.mark_dirty_slices(DirtySlices::EFFECTS_DICE_EMOJI);
        return;
    };
    if let enums::messages::FoundStickerSets::FoundStickerSets(found) = resp {
        let installed = installed_pack_ids(c);
        c.effects_dice_emoji.state.searched_emoji_packs = found
            .sets
            .into_iter()
            .map(|covered| decode_covered_emoji_pack(covered, &installed))
            .collect();
    }
    c.mark_dirty_slices(DirtySlices::EFFECTS_DICE_EMOJI);
}

pub(crate) fn handle_search_custom_emoji_by_emoticon(c: &mut TelegramClient, emoticon: String) {
    let trimmed = emoticon.trim().to_owned();
    c.effects_dice_emoji.custom_emoji_search_seq =
        c.effects_dice_emoji.custom_emoji_search_seq.wrapping_add(1);
    let seq = c.effects_dice_emoji.custom_emoji_search_seq;
    c.effects_dice_emoji
        .state
        .custom_emoji_query
        .clone_from(&trimmed);
    c.effects_dice_emoji.state.error = None;
    if trimmed.is_empty() {
        c.effects_dice_emoji.state.matched_custom_emojis.clear();
        c.mark_dirty_slices(DirtySlices::EFFECTS_DICE_EMOJI);
        return;
    }
    if !c.link.is_ready() {
        return;
    }
    c.send_rpc_tracked(
        &functions::messages::SearchCustomEmoji {
            emoticon: trimmed,
            hash: 0,
        },
        PendingRpc::SearchCustomEmoji { seq },
    );
    c.mark_dirty_slices(DirtySlices::EFFECTS_DICE_EMOJI);
}

pub(crate) fn on_search_custom_emoji(c: &mut TelegramClient, seq: u64, body: &[u8]) {
    if seq != c.effects_dice_emoji.custom_emoji_search_seq {
        return;
    }
    let Ok(resp) = enums::EmojiList::from_bytes(body) else {
        c.mark_dirty_slices(DirtySlices::EFFECTS_DICE_EMOJI);
        return;
    };
    let enums::EmojiList::EmojiList(list) = resp else {
        return;
    };
    let fallback_alt = if c.effects_dice_emoji.state.custom_emoji_query.is_empty() {
        "✨".to_owned()
    } else {
        c.effects_dice_emoji.state.custom_emoji_query.clone()
    };
    let mut missing_docs = Vec::new();
    let mut matches = Vec::with_capacity(list.document_id.len());
    for doc_id in list.document_id {
        let alt = if let Some(cached) = c.custom_emoji_alts.get(&doc_id) {
            cached.clone()
        } else {
            missing_docs.push(doc_id);
            fallback_alt.clone()
        };
        matches.push(CustomEmojiMatch {
            document_id: doc_id,
            alt,
        });
    }
    c.effects_dice_emoji.state.matched_custom_emojis = matches;
    if !missing_docs.is_empty() && c.link.is_ready() {
        c.send_rpc_tracked(
            &functions::messages::GetCustomEmojiDocuments {
                document_id: missing_docs,
            },
            PendingRpc::ResolveSearchedCustomEmojis { seq },
        );
    }
    c.mark_dirty_slices(DirtySlices::EFFECTS_DICE_EMOJI);
}

pub(crate) fn on_resolved_searched_custom_emojis(c: &mut TelegramClient, seq: u64, body: &[u8]) {
    let Ok(docs) = Vec::<enums::Document>::from_bytes(body) else {
        return;
    };
    for doc in docs {
        let enums::Document::Document(d) = doc else {
            continue;
        };
        let alt = d
            .attributes
            .iter()
            .find_map(|attr| match attr {
                enums::DocumentAttribute::CustomEmoji(ce) if !ce.alt.is_empty() => {
                    Some(ce.alt.clone())
                }
                enums::DocumentAttribute::Sticker(st) if !st.alt.is_empty() => Some(st.alt.clone()),
                _ => None,
            })
            .unwrap_or_default();
        if !alt.is_empty() {
            super::reactions::keep_custom_thumbnail(c, &d);
            c.custom_emoji_alts.insert(d.id, alt);
        }
    }
    if seq == c.effects_dice_emoji.custom_emoji_search_seq {
        for item in &mut c.effects_dice_emoji.state.matched_custom_emojis {
            if let Some(alt) = c.custom_emoji_alts.get(&item.document_id) {
                item.alt.clone_from(alt);
            }
        }
        c.mark_dirty_slices(DirtySlices::EFFECTS_DICE_EMOJI);
    }
}

pub(crate) fn handle_install_custom_emoji_pack(
    c: &mut TelegramClient,
    set_id: i64,
    access_hash: i64,
    short_name: String,
) {
    if !c.link.is_ready() {
        return;
    }
    // The picker can clear its search results before Telegram confirms the install.
    let pack = c
        .effects_dice_emoji
        .state
        .searched_emoji_packs
        .iter()
        .chain(c.effects_dice_emoji.state.featured_emoji_packs.iter())
        .find(|p| {
            (set_id != 0 && p.id == set_id)
                || (set_id == 0 && !short_name.is_empty() && p.short_name == short_name)
        })
        .cloned();
    let stickerset = if set_id != 0 {
        enums::InputStickerSet::Id(types::InputStickerSetId {
            id: set_id,
            access_hash,
        })
    } else {
        enums::InputStickerSet::ShortName(types::InputStickerSetShortName { short_name })
    };
    c.send_rpc_tracked(
        &functions::messages::InstallStickerSet {
            stickerset,
            archived: false,
        },
        PendingRpc::InstallCustomEmojiPack { pack },
    );
}

pub(crate) fn on_install_custom_emoji_pack(
    c: &mut TelegramClient,
    pack: Option<CustomEmojiPackSummary>,
    body: &[u8],
) {
    let Ok(result) = enums::messages::StickerSetInstallResult::from_bytes(body) else {
        return;
    };
    let Some(mut pack) = pack else {
        handle_load_custom_emoji_packs(c);
        return;
    };
    let installed = &mut c.effects_dice_emoji.state.installed_emoji_packs;
    if !installed.iter().any(|p| p.id == pack.id) {
        pack.installed = true;
        installed.insert(0, pack);
    }
    if !matches!(result, enums::messages::StickerSetInstallResult::Success(_)) {
        handle_load_custom_emoji_packs(c);
    }
    sync_installed_flags(c);
    c.mark_dirty_slices(DirtySlices::EFFECTS_DICE_EMOJI);
}

pub(crate) fn handle_uninstall_custom_emoji_pack(
    c: &mut TelegramClient,
    set_id: i64,
    access_hash: i64,
) {
    if !c.link.is_ready() {
        return;
    }
    c.send_rpc_tracked(
        &functions::messages::UninstallStickerSet {
            stickerset: enums::InputStickerSet::Id(types::InputStickerSetId {
                id: set_id,
                access_hash,
            }),
        },
        PendingRpc::UninstallCustomEmojiPack { set_id },
    );
}

pub(crate) fn on_uninstall_custom_emoji_pack(c: &mut TelegramClient, set_id: i64) {
    c.effects_dice_emoji
        .state
        .installed_emoji_packs
        .retain(|p| p.id != set_id);
    sync_installed_flags(c);
    c.mark_dirty_slices(DirtySlices::EFFECTS_DICE_EMOJI);
}

pub(crate) fn on_rpc_error(c: &mut TelegramClient, error: &RpcErrorInfo) {
    refresh_pack_loading(c);
    let msg = format_rpc_error(error);
    c.effects_dice_emoji.state.error = Some(msg.clone());
    c.status_banner = Some(msg);
    c.mark_dirty_slices(DirtySlices::EFFECTS_DICE_EMOJI.union(DirtySlices::BANNER));
}

fn installed_pack_ids(c: &TelegramClient) -> HashSet<i64> {
    c.effects_dice_emoji
        .state
        .installed_emoji_packs
        .iter()
        .map(|p| p.id)
        .collect()
}

fn sync_installed_flags(c: &mut TelegramClient) {
    let installed = installed_pack_ids(c);
    for pack in &mut c.effects_dice_emoji.state.featured_emoji_packs {
        pack.installed = installed.contains(&pack.id);
    }
    for pack in &mut c.effects_dice_emoji.state.searched_emoji_packs {
        pack.installed = installed.contains(&pack.id);
    }
}

fn decode_covered_emoji_pack(
    covered: enums::StickerSetCovered,
    installed: &HashSet<i64>,
) -> CustomEmojiPackSummary {
    let (set, docs): (types::StickerSet, Vec<enums::Document>) = match covered {
        enums::StickerSetCovered::StickerSetCovered(c) => (c.set, vec![c.cover]),
        enums::StickerSetCovered::StickerSetMultiCovered(c) => (c.set, c.covers),
        enums::StickerSetCovered::StickerSetFullCovered(c) => (c.set, c.documents),
        enums::StickerSetCovered::StickerSetNoCovered(c) => (c.set, Vec::new()),
    };
    let mut sample_emojis = Vec::new();
    for doc in docs.into_iter().take(6) {
        let enums::Document::Document(d) = doc else {
            continue;
        };
        let alt = d.attributes.iter().find_map(|attr| match attr {
            enums::DocumentAttribute::CustomEmoji(ce) if !ce.alt.is_empty() => Some(ce.alt.clone()),
            enums::DocumentAttribute::Sticker(st) if !st.alt.is_empty() => Some(st.alt.clone()),
            _ => None,
        });
        if let Some(emoji) = alt {
            sample_emojis.push(emoji);
        }
    }
    let id = set.id;
    CustomEmojiPackSummary {
        id,
        access_hash: set.access_hash,
        title: set.title,
        short_name: set.short_name,
        count: set.count,
        installed: installed.contains(&id),
        sample_emojis,
    }
}
