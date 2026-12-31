// Reactions lifecycle: allowed sets per chat, custom emoji resolution, recent choices,
// participant lists, and default quick reaction synchronization.

use crangram_mtproto::RpcErrorInfo;
use crangram_tl::{
    TlDeserialize, TlReader,
    api::{enums, functions, types},
};
use cranpose_services::unix_time_secs;

use super::{PendingRpc, TelegramClient, format_rpc_error, sync};
use crate::{
    AllowedReactions, ChatId, DirtySlices, MessageReaction, MessageReactionsListView,
    ReactionCatalogView, ReactionKind, ReactionOption, ReactionPeerView,
    reactions::fallback_options,
    storage,
    updates::{format_time_label, peer_to_chat_id},
};

const RECENT_REACTIONS_LIMIT: i32 = 24;
const PARTICIPANTS_PAGE_LIMIT: i32 = 50;
const MAX_RECENT_STORED: usize = 32;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ReactionListPageMode {
    Replace,
    Append,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ReactionToggleIntent {
    Add,
    Remove,
}

pub(crate) fn allowed_for_chat(c: &TelegramClient, chat: ChatId) -> AllowedReactions {
    if chat.is_secret() {
        return AllowedReactions::None;
    }
    c.chat_reactions
        .get(&chat.stable_key())
        .cloned()
        .unwrap_or_default()
}

pub(crate) fn record_chat_reactions(
    c: &mut TelegramClient,
    chat: ChatId,
    available: Option<&enums::ChatReactions>,
) {
    let parsed = AllowedReactions::from_tl(available);
    if let AllowedReactions::Some(ref list) = parsed {
        let custom_ids: Vec<i64> = list
            .iter()
            .filter_map(ReactionKind::custom_emoji_id)
            .collect();
        request_missing_custom_emojis(c, custom_ids);
    }
    let key = chat.stable_key();
    let changed = c.chat_reactions.get(&key) != Some(&parsed);
    c.chat_reactions.insert(key, parsed);
    if changed && c.active_chat == Some(chat) {
        c.mark_dirty_slices(DirtySlices::REACTIONS.union(DirtySlices::MESSAGES));
    }
}

pub(crate) fn request_missing_custom_emojis(
    c: &mut TelegramClient,
    ids: impl IntoIterator<Item = i64>,
) {
    if !c.link.is_ready() {
        return;
    }
    let mut missing = Vec::new();
    for id in ids {
        if id != 0
            && !c.custom_emoji_alts.contains_key(&id)
            && !c.inflight_custom_emojis.contains(&id)
            && !missing.contains(&id)
        {
            missing.push(id);
        }
    }
    if missing.is_empty() {
        return;
    }
    for &id in &missing {
        c.inflight_custom_emojis.insert(id);
    }
    let req = functions::messages::GetCustomEmojiDocuments {
        document_id: missing.clone(),
    };
    c.send_rpc_tracked(&req, PendingRpc::GetCustomEmojiDocuments { ids: missing });
}

const MAX_CUSTOM_EMOJI_BYTES: usize = 256 * 1024;

pub(super) fn keep_custom_thumbnail(c: &mut TelegramClient, doc: &types::Document) {
    if let Some(bytes) = super::expressions::extract_doc_stripped_thumb(doc.thumbs.as_deref()) {
        std::sync::Arc::make_mut(&mut c.effects_dice_emoji.state.inline_thumbnails)
            .entry(doc.id)
            .or_insert(bytes);
        c.mark_dirty_slices(DirtySlices::EFFECTS_DICE_EMOJI);
    }
    let is_animated = matches!(
        doc.mime_type.as_str(),
        "application/x-tgsticker" | "video/webm"
    );
    let size = usize::try_from(doc.size).unwrap_or(0);
    let dc_id = i16::try_from(doc.dc_id).unwrap_or(0);
    if !is_animated || dc_id <= 0 || !(1..=MAX_CUSTOM_EMOJI_BYTES).contains(&size) {
        return;
    }
    let cache_key = format!("custom_emoji_{}", doc.id);
    if let Ok(Some(cached)) = storage::load_media(&cache_key)
        && !cached.is_empty()
    {
        std::sync::Arc::make_mut(&mut c.effects_dice_emoji.state.inline_thumbnails)
            .insert(doc.id, crate::SharedBytes::from(cached));
        c.mark_dirty_slices(DirtySlices::EFFECTS_DICE_EMOJI);
        return;
    }
    c.media.enqueue_download(
        cache_key,
        crate::media::DownloadTarget::CustomEmojiAsset {
            doc_id: doc.id,
            access_hash: doc.access_hash,
            file_reference: doc.file_reference.clone(),
            dc_id,
            size,
        },
    );
}

pub(crate) fn on_custom_emoji_documents(c: &mut TelegramClient, ids: &[i64], body: &[u8]) {
    for id in ids {
        c.inflight_custom_emojis.remove(id);
    }
    let Ok(docs) = decode_document_vector(body) else {
        return;
    };
    let mut updated = false;
    for doc in docs {
        if let enums::Document::Document(doc) = doc {
            for attr in &doc.attributes {
                if let enums::DocumentAttribute::CustomEmoji(ce) = attr
                    && !ce.alt.is_empty()
                {
                    if !ids.contains(&doc.id) {
                        break;
                    }
                    keep_custom_thumbnail(c, &doc);
                    if c.custom_emoji_alts.get(&doc.id) != Some(&ce.alt) {
                        c.custom_emoji_alts.insert(doc.id, ce.alt.clone());
                        updated = true;
                    }
                    break;
                }
            }
        }
    }
    if updated {
        refresh_custom_emoji_labels(c);
        c.mark_dirty_slices(
            DirtySlices::REACTIONS
                .union(DirtySlices::MESSAGES)
                .union(DirtySlices::DISCUSSION),
        );
    }
}

pub(crate) fn on_custom_emoji_documents_error(c: &mut TelegramClient, ids: &[i64]) {
    for id in ids {
        c.inflight_custom_emojis.remove(id);
    }
}

pub(crate) fn handle_toggle_reaction(
    c: &mut TelegramClient,
    chat: ChatId,
    message_id: i64,
    reaction: ReactionKind,
) {
    if chat.is_secret() {
        return;
    }
    if matches!(chat, ChatId::User(uid) if Some(uid) == c.session.user_id)
        && let ReactionKind::Emoji(emoji) = reaction
    {
        super::saved::toggle_tag(c, message_id, emoji);
        return;
    }
    let allowed = allowed_for_chat(c, chat);
    if !allowed.allows(&reaction) {
        c.status_banner = Some(if allowed.is_disabled() {
            "Reactions are disabled in this chat".into()
        } else {
            "That reaction is not allowed in this chat".into()
        });
        c.mark_dirty();
        return;
    }
    let Some(peer) = c.input_peer_for(chat) else {
        return;
    };
    let already_chosen = c
        .messages
        .get(&chat.stable_key())
        .and_then(|list| list.iter().find(|msg| msg.id == message_id))
        .or_else(|| super::discussion::find_message(c, chat, message_id))
        .is_some_and(|msg| {
            msg.reactions
                .iter()
                .any(|r| r.chosen && r.reaction_kind() == reaction)
        });
    let wire_reactions = if already_chosen {
        Some(Vec::new())
    } else {
        Some(vec![reaction.to_tl()])
    };
    let label = match &reaction {
        ReactionKind::Emoji(e) => e.clone(),
        ReactionKind::CustomEmoji(id) => c
            .custom_emoji_alts
            .get(id)
            .cloned()
            .unwrap_or_else(|| "✨".to_owned()),
    };
    let req = functions::messages::SendReaction {
        big: false,
        add_to_recent: !already_chosen,
        peer,
        msg_id: message_id as i32,
        reaction: wire_reactions,
    };
    c.send_rpc_tracked(
        &req,
        PendingRpc::SendReaction {
            chat,
            message_id,
            reaction,
            intent: if already_chosen {
                ReactionToggleIntent::Remove
            } else {
                ReactionToggleIntent::Add
            },
        },
    );
    if !already_chosen {
        super::effects_dice_emoji::trigger_reaction_burst(
            c,
            chat,
            message_id,
            label,
            cranpose_services::unix_time_ms(),
        );
    }
}

pub(crate) fn on_send_reaction_result(
    c: &mut TelegramClient,
    chat: ChatId,
    message_id: i64,
    reaction: ReactionKind,
    intent: ReactionToggleIntent,
    body: &[u8],
    now_ms: u64,
) {
    let had_server_reaction_update = updates_contain_message_reactions(body, message_id);
    if enums::Updates::from_bytes(body).is_ok() {
        sync::handle_updates_bytes(c, body, now_ms);
    }
    if !had_server_reaction_update {
        let label = reaction.display_label(&c.custom_emoji_alts);
        apply_local_reaction(c, chat, message_id, &reaction, &label);
    }
    if intent == ReactionToggleIntent::Add {
        promote_recent_reaction(c, reaction);
    }
    c.mark_dirty_slices(DirtySlices::REACTIONS.union(DirtySlices::MESSAGES));
}

pub(crate) fn on_send_reaction_error(c: &mut TelegramClient, err: &RpcErrorInfo) {
    c.status_banner = Some(format!("Reaction failed: {}", format_rpc_error(err)));
    c.mark_dirty();
}

pub(crate) fn handle_load_catalog(c: &mut TelegramClient) {
    if !c.link.is_ready() {
        c.reaction_catalog_loading = false;
        c.reaction_catalog_error = Some("Reconnect to load reactions".into());
        c.mark_dirty_slices(DirtySlices::REACTIONS);
        return;
    }
    c.reaction_catalog_loading = true;
    c.reaction_catalog_error = None;
    c.mark_dirty_slices(DirtySlices::REACTIONS);

    let avail_req = functions::messages::GetAvailableReactions {
        hash: c.available_reactions_hash,
    };
    c.send_rpc_tracked(&avail_req, PendingRpc::GetAvailableReactions);

    let recent_req = functions::messages::GetRecentReactions {
        limit: RECENT_REACTIONS_LIMIT,
        hash: c.recent_reactions_hash,
    };
    c.send_rpc_tracked(&recent_req, PendingRpc::GetRecentReactions);

    // Ensure the active group/channel's allowed reactions policy is loaded even before ChatInfo opens.
    if let Some(chat) = c.active_chat
        && !c.chat_reactions.contains_key(&chat.stable_key())
    {
        match chat {
            ChatId::Group(cid) => {
                let req = functions::messages::GetFullChat { chat_id: cid };
                c.send_rpc_tracked(&req, PendingRpc::GetFullChat { chat });
            }
            ChatId::Channel(cid) => {
                if let Some(rec) = c.chats.get(&cid)
                    && rec.access_hash != 0
                {
                    let req = functions::channels::GetFullChannel {
                        channel: enums::InputChannel::InputChannel(types::InputChannel {
                            channel_id: cid,
                            access_hash: rec.access_hash,
                        }),
                    };
                    c.send_rpc_tracked(&req, PendingRpc::GetFullChannelInfo { chat });
                }
            }
            ChatId::User(_) | ChatId::Secret(_) => {}
        }
    }
}

pub(crate) fn on_available_reactions(c: &mut TelegramClient, body: &[u8]) {
    c.reaction_catalog_loading = false;
    let Ok(resp) = enums::messages::AvailableReactions::from_bytes(body) else {
        c.reaction_catalog_error = Some("Unexpected available reactions reply".into());
        c.mark_dirty_slices(DirtySlices::REACTIONS);
        return;
    };
    if let enums::messages::AvailableReactions::AvailableReactions(list) = resp {
        c.available_reactions_hash = list.hash;
        c.available_reactions = list
            .reactions
            .into_iter()
            .filter(|r| !r.inactive && !r.reaction.is_empty())
            .map(|r| ReactionOption {
                label: r.reaction.clone(),
                reaction: ReactionKind::Emoji(r.reaction),
                title: r.title,
                available_free: !r.premium,
            })
            .collect();
    }
    c.reaction_catalog_error = None;
    c.mark_dirty_slices(DirtySlices::REACTIONS);
}

pub(crate) fn on_recent_reactions(c: &mut TelegramClient, body: &[u8]) {
    c.reaction_catalog_loading = false;
    let Ok(resp) = enums::messages::Reactions::from_bytes(body) else {
        c.reaction_catalog_error = Some("Unexpected recent reactions reply".into());
        c.mark_dirty_slices(DirtySlices::REACTIONS);
        return;
    };
    if let enums::messages::Reactions::Reactions(list) = resp {
        c.recent_reactions_hash = list.hash;
        let mut parsed = Vec::with_capacity(list.reactions.len());
        let mut custom_ids = Vec::new();
        for item in &list.reactions {
            if let Some(kind) = ReactionKind::from_tl(item)
                && !parsed.contains(&kind)
            {
                if let Some(id) = kind.custom_emoji_id() {
                    custom_ids.push(id);
                }
                parsed.push(kind);
            }
        }
        c.recent_reactions = parsed;
        request_missing_custom_emojis(c, custom_ids);
    }
    c.reaction_catalog_error = None;
    c.mark_dirty_slices(DirtySlices::REACTIONS);
}

pub(crate) fn on_catalog_error(c: &mut TelegramClient, err: &RpcErrorInfo) {
    c.reaction_catalog_loading = false;
    c.reaction_catalog_error = Some(format_rpc_error(err));
    c.mark_dirty_slices(DirtySlices::REACTIONS);
}

pub(crate) fn handle_set_default_reaction(c: &mut TelegramClient, reaction: ReactionKind) {
    if !c.link.is_ready() {
        c.reaction_catalog_saving_default = false;
        c.reaction_catalog_error = Some("Reconnect before saving default quick reaction".into());
        c.mark_dirty_slices(DirtySlices::REACTIONS);
        return;
    }
    c.reaction_catalog_saving_default = true;
    c.reaction_catalog_error = None;
    c.mark_dirty_slices(DirtySlices::REACTIONS);
    let req = functions::messages::SetDefaultReaction {
        reaction: reaction.to_tl(),
    };
    c.send_rpc_tracked(&req, PendingRpc::SetDefaultReaction { reaction });
}

pub(crate) fn on_default_reaction_saved(
    c: &mut TelegramClient,
    reaction: ReactionKind,
    body: &[u8],
) {
    c.reaction_catalog_saving_default = false;
    if !matches!(bool::from_bytes(body), Ok(true)) {
        c.reaction_catalog_error = Some("Telegram rejected that default quick reaction".into());
        c.mark_dirty_slices(DirtySlices::REACTIONS);
        return;
    }
    if let Some(id) = reaction.custom_emoji_id() {
        request_missing_custom_emojis(c, [id]);
    }
    c.default_reaction = reaction.clone();
    if let Err(err) = storage::save_default_reaction_for_session(&c.session, &reaction) {
        log::warn!("failed to persist default reaction: {err}");
    }
    let label = reaction.display_label(&c.custom_emoji_alts);
    c.reaction_catalog_error = None;
    c.status_banner = Some(format!("Default quick reaction set to {label}"));
    c.mark_dirty_slices(DirtySlices::REACTIONS);
    c.mark_dirty();
}

pub(crate) fn on_default_reaction_error(c: &mut TelegramClient, err: &RpcErrorInfo) {
    c.reaction_catalog_saving_default = false;
    c.reaction_catalog_error = Some(format_rpc_error(err));
    c.mark_dirty_slices(DirtySlices::REACTIONS);
}

pub(crate) fn handle_load_message_reactions(
    c: &mut TelegramClient,
    chat: ChatId,
    message_id: i64,
    filter: Option<ReactionKind>,
    offset: Option<String>,
) {
    if chat.is_secret() {
        return;
    }
    let mode = if offset.is_some() {
        ReactionListPageMode::Append
    } else {
        ReactionListPageMode::Replace
    };
    let existing_entries = match mode {
        ReactionListPageMode::Append => c
            .message_reactions
            .as_ref()
            .filter(|v| v.chat == chat && v.message_id == message_id && v.filter == filter)
            .map_or_default(|v| v.entries.clone()),
        ReactionListPageMode::Replace => Vec::new(),
    };
    let existing_total = match mode {
        ReactionListPageMode::Append => c
            .message_reactions
            .as_ref()
            .filter(|v| v.chat == chat && v.message_id == message_id && v.filter == filter)
            .map_or(0, |v| v.total_count),
        ReactionListPageMode::Replace => 0,
    };
    if !c.link.is_ready() {
        c.message_reactions = Some(MessageReactionsListView {
            chat,
            message_id,
            filter,
            total_count: existing_total,
            entries: existing_entries,
            next_offset: offset,
            loading: false,
            error: Some("Reconnect to load reaction participants".into()),
        });
        c.mark_dirty_slices(DirtySlices::REACTIONS);
        return;
    }
    let Some(peer) = c.input_peer_for(chat) else {
        return;
    };
    c.message_reactions = Some(MessageReactionsListView {
        chat,
        message_id,
        filter: filter.clone(),
        total_count: existing_total,
        entries: existing_entries,
        next_offset: offset.clone(),
        loading: true,
        error: None,
    });
    c.mark_dirty_slices(DirtySlices::REACTIONS);

    let req = functions::messages::GetMessageReactionsList {
        peer,
        id: message_id as i32,
        reaction: filter.as_ref().map(ReactionKind::to_tl),
        offset,
        limit: PARTICIPANTS_PAGE_LIMIT,
    };
    c.send_rpc_tracked(
        &req,
        PendingRpc::GetMessageReactionsList {
            chat,
            message_id,
            filter,
            mode,
        },
    );
}

pub(crate) fn on_message_reactions_list(
    c: &mut TelegramClient,
    chat: ChatId,
    message_id: i64,
    filter: Option<ReactionKind>,
    mode: ReactionListPageMode,
    body: &[u8],
) {
    let stale = c
        .message_reactions
        .as_ref()
        .is_none_or(|v| v.chat != chat || v.message_id != message_id || v.filter != filter);
    if stale {
        return;
    }
    let Ok(resp) = types::messages::MessageReactionsList::from_bytes(body) else {
        if let Some(view) = c.message_reactions.as_mut() {
            view.loading = false;
            view.error = Some("Unexpected reaction participants response".into());
        }
        c.mark_dirty_slices(DirtySlices::REACTIONS);
        return;
    };
    sync::ingest_users_chats(c, &resp.users, &resp.chats);
    let now_secs = unix_time_secs() as i32;
    let mut custom_ids = Vec::new();
    let mut page_entries = Vec::with_capacity(resp.reactions.len());
    for item in &resp.reactions {
        let Some(kind) = ReactionKind::from_tl(&item.reaction) else {
            continue;
        };
        if let Some(id) = kind.custom_emoji_id() {
            custom_ids.push(id);
        }
        let peer_id = peer_to_chat_id(&item.peer_id);
        let display_name = display_name_for_peer(c, peer_id);
        let reaction_label = kind.display_label(&c.custom_emoji_alts);
        page_entries.push(ReactionPeerView {
            peer_id,
            display_name,
            reaction: kind,
            reaction_label,
            date: item.date,
            time_label: format_time_label(item.date, now_secs),
            is_self: item.my,
        });
    }
    request_missing_custom_emojis(c, custom_ids);

    if let Some(view) = c.message_reactions.as_mut() {
        view.total_count = u32::try_from(resp.count.max(0)).unwrap_or(0);
        match mode {
            ReactionListPageMode::Replace => view.entries = page_entries,
            ReactionListPageMode::Append => {
                for entry in page_entries {
                    if !view
                        .entries
                        .iter()
                        .any(|e| e.peer_id == entry.peer_id && e.reaction == entry.reaction)
                    {
                        view.entries.push(entry);
                    }
                }
            }
        }
        view.next_offset = resp.next_offset.filter(|s| !s.is_empty());
        view.loading = false;
        view.error = None;
    }
    c.mark_dirty_slices(DirtySlices::REACTIONS);
}

pub(crate) fn on_message_reactions_error(
    c: &mut TelegramClient,
    chat: ChatId,
    message_id: i64,
    err: &RpcErrorInfo,
) {
    if let Some(view) = c
        .message_reactions
        .as_mut()
        .filter(|v| v.chat == chat && v.message_id == message_id)
    {
        view.loading = false;
        view.error = Some(format_rpc_error(err));
        c.mark_dirty_slices(DirtySlices::REACTIONS);
    }
}

pub(crate) fn handle_clear_message_reactions(c: &mut TelegramClient) {
    if c.message_reactions.take().is_some() {
        c.mark_dirty_slices(DirtySlices::REACTIONS);
    }
}

pub(crate) fn snapshot_catalog(c: &TelegramClient) -> ReactionCatalogView {
    let available = if c.available_reactions.is_empty() {
        fallback_options()
    } else {
        c.available_reactions.clone()
    };
    let recent = c
        .recent_reactions
        .iter()
        .map(|kind| {
            let title = available.iter().find(|a| &a.reaction == kind).map_or_else(
                || match kind {
                    ReactionKind::Emoji(e) => e.clone(),
                    ReactionKind::CustomEmoji(id) => format!("Custom emoji {id}"),
                },
                |a| a.title.clone(),
            );
            ReactionOption {
                reaction: kind.clone(),
                label: kind.display_label(&c.custom_emoji_alts),
                title,
                available_free: matches!(kind, ReactionKind::Emoji(_)),
            }
        })
        .collect();
    ReactionCatalogView {
        default_reaction: c.default_reaction.clone(),
        default_label: c.default_reaction.display_label(&c.custom_emoji_alts),
        recent,
        available,
        loading: c.reaction_catalog_loading,
        saving_default: c.reaction_catalog_saving_default,
        error: c.reaction_catalog_error.clone(),
    }
}

pub(crate) fn on_disconnect(c: &mut TelegramClient) {
    let mut dirty = false;
    if c.reaction_catalog_loading || c.reaction_catalog_saving_default {
        c.reaction_catalog_loading = false;
        c.reaction_catalog_saving_default = false;
        c.reaction_catalog_error = Some("Disconnected from Telegram".into());
        dirty = true;
    }
    if let Some(view) = c.message_reactions.as_mut()
        && view.loading
    {
        view.loading = false;
        view.error = Some("Disconnected from Telegram".into());
        dirty = true;
    }
    c.inflight_custom_emojis.clear();
    if dirty {
        c.mark_dirty_slices(DirtySlices::REACTIONS);
    }
}

pub(crate) fn reset_memory(c: &mut TelegramClient) {
    c.chat_reactions.clear();
    c.available_reactions.clear();
    c.available_reactions_hash = 0;
    c.recent_reactions.clear();
    c.recent_reactions_hash = 0;
    c.custom_emoji_alts.clear();
    c.inflight_custom_emojis.clear();
    c.default_reaction = ReactionKind::default();
    c.reaction_catalog_loading = false;
    c.reaction_catalog_saving_default = false;
    c.reaction_catalog_error = None;
    c.message_reactions = None;
}

pub(crate) fn clear_state(c: &mut TelegramClient) {
    reset_memory(c);
    let _ = storage::clear_default_reaction();
}

pub(crate) fn apply_local_reaction(
    c: &mut TelegramClient,
    chat: ChatId,
    message_id: i64,
    reaction: &ReactionKind,
    label: &str,
) {
    super::discussion::on_local_reaction(c, chat, message_id, reaction, label);
    if let Some(list) = c.messages.get_mut(&chat.stable_key())
        && let Some(msg) = list.iter_mut().find(|m| m.id == message_id)
    {
        toggle_reaction_list(&mut msg.reactions, reaction, label);
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
}

pub(crate) fn toggle_reaction_list(
    reactions: &mut Vec<MessageReaction>,
    reaction: &ReactionKind,
    label: &str,
) {
    let was_chosen = reactions
        .iter()
        .any(|r| r.chosen && &r.reaction_kind() == reaction);
    if was_chosen {
        if let Some(pos) = reactions
            .iter()
            .position(|r| &r.reaction_kind() == reaction)
        {
            reactions[pos].chosen = false;
            reactions[pos].count = reactions[pos].count.saturating_sub(1);
            if reactions[pos].count == 0 {
                reactions.remove(pos);
            }
        }
        return;
    }
    // Single-reaction replacement on standard free accounts: un-choose any prior reaction.
    let mut i = 0;
    while i < reactions.len() {
        if reactions[i].chosen && &reactions[i].reaction_kind() != reaction {
            reactions[i].chosen = false;
            reactions[i].count = reactions[i].count.saturating_sub(1);
            if reactions[i].count == 0 {
                reactions.remove(i);
                continue;
            }
        }
        i += 1;
    }
    if let Some(pos) = reactions
        .iter()
        .position(|r| &r.reaction_kind() == reaction)
    {
        reactions[pos].chosen = true;
        reactions[pos].count += 1;
    } else {
        reactions.push(MessageReaction {
            emoji: label.to_owned(),
            custom_emoji_id: reaction.custom_emoji_id(),
            count: 1,
            chosen: true,
        });
    }
}

fn promote_recent_reaction(c: &mut TelegramClient, reaction: ReactionKind) {
    c.recent_reactions.retain(|r| r != &reaction);
    c.recent_reactions.insert(0, reaction);
    c.recent_reactions.truncate(MAX_RECENT_STORED);
}

fn refresh_custom_emoji_labels(c: &mut TelegramClient) {
    for list in c.messages.values_mut() {
        for msg in list {
            for rx in &mut msg.reactions {
                if let Some(id) = rx.custom_emoji_id
                    && let Some(alt) = c.custom_emoji_alts.get(&id)
                    && !alt.is_empty()
                {
                    rx.emoji.clone_from(alt);
                }
            }
        }
    }
    if let Some(view) = c.message_reactions.as_mut() {
        for entry in &mut view.entries {
            if let Some(id) = entry.reaction.custom_emoji_id()
                && let Some(alt) = c.custom_emoji_alts.get(&id)
                && !alt.is_empty()
            {
                entry.reaction_label.clone_from(alt);
            }
        }
    }
}

fn display_name_for_peer(c: &TelegramClient, peer: ChatId) -> String {
    match peer {
        ChatId::User(uid) => c.users.get(&uid).map_or_else(
            || format!("User {uid}"),
            super::super::updates::UserRecord::display_name,
        ),
        ChatId::Group(cid) | ChatId::Channel(cid) => c
            .chats
            .get(&cid)
            .map_or_else(|| format!("Chat {cid}"), |r| r.title.clone()),
        ChatId::Secret(sid) => format!("Secret {sid}"),
    }
}

fn updates_contain_message_reactions(body: &[u8], message_id: i64) -> bool {
    let Ok(updates) = enums::Updates::from_bytes(body) else {
        return false;
    };
    let list = match &updates {
        enums::Updates::Updates(u) => &u.updates,
        enums::Updates::Combined(u) => &u.updates,
        _ => return false,
    };
    list.iter().any(|u| {
        matches!(
            u,
            enums::Update::MessageReactions(r) if i64::from(r.msg_id) == message_id
        )
    })
}

fn decode_document_vector(body: &[u8]) -> Result<Vec<enums::Document>, crangram_tl::TlError> {
    let mut reader = TlReader::new(body);
    reader.read_vector()
}
