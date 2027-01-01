//! Initial sync, updates dispatch, history pagination, folder filtering, dialogs, and search.

use crangram_tl::{
    TlDeserialize,
    api::{enums, functions, types},
};
use cranpose_services::{PushPlatform, push_token, unix_time_secs};

use super::{
    PendingRpc, TelegramClient, auth, downloads,
    messaging::{self, MessageOrigin},
    secret, voip,
};
use crate::{
    model::{
        AuthStage, ChatId, ConnectionStatus, DeliveryState, DialogSummary, DirectorySearch,
        DirtySlices, FolderTab, SearchPhase, SharedBytes,
    },
    storage::{load_media, media_blob_key},
    updates::{
        AccountKind, SyncState, build_poll_attachment, extract_chat_record,
        extract_contact_summary, extract_dialog_filter_rule, extract_dialog_summary,
        extract_peer_avatar_target, extract_reactions_with_alts, extract_typing_label,
        extract_user_record, extract_webpage_from_page, format_user_status, message_date,
        peer_to_chat_id, pending_webpage_id,
    },
};

pub(super) const INITIAL_HISTORY_LIMIT: i32 = 40;
const DIALOGS_LIMIT: i32 = 60;
const CHANNEL_DIFF_LIMIT: i32 = 100;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DialogPageMode {
    Initial,
    Append,
    ArchivedInitial,
    ArchivedAppend,
}

impl DialogPageMode {
    const fn is_archived(self) -> bool {
        matches!(self, Self::ArchivedInitial | Self::ArchivedAppend)
    }
}

/// Resume at the existing cursors without resetting scroll positions or discarding pages.
pub(super) fn restore_foreground(c: &mut TelegramClient) {
    if !c.app_lock.visible() || !c.link.is_ready() || !matches!(c.auth_stage, AuthStage::Authorized)
    {
        return;
    }
    if !c
        .pending_rpcs
        .values()
        .any(|request| matches!(request, PendingRpc::GetState | PendingRpc::GetDifference))
    {
        c.send_rpc_tracked(&functions::updates::GetState, PendingRpc::GetState);
    }
    super::peer_refresh::resume(c);
    super::account_limits::resume(c);
    super::broadcast::refresh(c);
    let discussion = c
        .discussion
        .as_ref()
        .and_then(|thread| thread.view.group_chat);
    let active = c.active_chat;
    for chat in [active, discussion.filter(|chat| Some(*chat) != active)] {
        if let Some(ChatId::Channel(channel_id))=chat &&
            let Some(&pts)=c.channel_pts.get(&channel_id) && pts>0 &&
            !c.pending_rpcs.values().any(|request|matches!(request,PendingRpc::GetChannelDifference{channel_id:id} if *id==channel_id)){
            request_channel_difference(c,channel_id,pts);
        }
    }
    if let Some(chat) = active
        && c.outbox.is_some()
    {
        super::scheduled::dispatch(c, chat, crate::ScheduledAction::Refresh);
    }
    if !c.pending_rpcs.values().any(|request| {
        matches!(
            request,
            PendingRpc::GetDialogFilters
                | PendingRpc::UpdateDialogFilter { .. }
                | PendingRpc::UpdateDialogFiltersOrder { .. }
                | PendingRpc::ToggleDialogFilterTags(_)
        )
    }) {
        super::folders::on_update_dialog_filters(c);
    }
    if !c
        .pending_rpcs
        .values()
        .any(|rpc| matches!(rpc, PendingRpc::RegisterDevice { .. }))
    {
        c.push_request = None;
    }
    maybe_register_push(c);
    super::privacy::resume(c);
    super::notify_settings::resume(c);
    super::notifications::resume(c);
}

pub(crate) fn request_initial_sync(c: &mut TelegramClient) {
    if !c.link.is_ready() || !matches!(c.auth_stage, AuthStage::Authorized) {
        return;
    }
    maybe_register_push(c);
    super::notify_settings::load_missing(c);
    super::star_reaction::load_privacy(c);
    c.dialogs_loading = true;
    c.dialogs_offset_date = 0;
    c.dialogs_offset_id = 0;
    c.dialogs_offset_peer = enums::InputPeer::Empty(types::InputPeerEmpty);
    c.archived_dialogs_loading = true;
    c.archived_dialogs_loaded = false;
    c.has_more_archived_dialogs = false;
    c.archived_offset_date = 0;
    c.archived_offset_id = 0;
    c.archived_offset_peer = enums::InputPeer::Empty(types::InputPeerEmpty);
    c.send_rpc_tracked(&functions::updates::GetState, PendingRpc::GetState);
    let dialogs_req = functions::messages::GetDialogs {
        exclude_pinned: false,
        folder_id: Some(0),
        offset_date: 0,
        offset_id: 0,
        offset_peer: enums::InputPeer::Empty(types::InputPeerEmpty),
        limit: DIALOGS_LIMIT,
        hash: 0,
    };
    c.send_rpc_tracked(
        &dialogs_req,
        PendingRpc::GetDialogs {
            mode: DialogPageMode::Initial,
        },
    );
    let archived_req = functions::messages::GetDialogs {
        exclude_pinned: false,
        folder_id: Some(1),
        offset_date: 0,
        offset_id: 0,
        offset_peer: enums::InputPeer::Empty(types::InputPeerEmpty),
        limit: DIALOGS_LIMIT,
        hash: 0,
    };
    c.send_rpc_tracked(
        &archived_req,
        PendingRpc::GetDialogs {
            mode: DialogPageMode::ArchivedInitial,
        },
    );
    c.send_rpc_tracked(
        &functions::messages::GetDialogFilters,
        PendingRpc::GetDialogFilters,
    );
    c.send_rpc_tracked(
        &functions::contacts::GetContacts { hash: 0 },
        PendingRpc::GetContacts,
    );
    super::top_peers::fetch(c);
}

pub(crate) fn handle_load_more_dialogs(c: &mut TelegramClient) {
    if !c.link.is_ready() || !matches!(c.auth_stage, AuthStage::Authorized) {
        return;
    }
    if c.active_folder_id == 1 {
        if c.archived_dialogs_loading || !c.has_more_archived_dialogs {
            return;
        }
        c.archived_dialogs_loading = true;
        let req = functions::messages::GetDialogs {
            exclude_pinned: true,
            folder_id: Some(1),
            offset_date: c.archived_offset_date,
            offset_id: c.archived_offset_id,
            offset_peer: c.archived_offset_peer.clone(),
            limit: DIALOGS_LIMIT,
            hash: 0,
        };
        c.send_rpc_tracked(
            &req,
            PendingRpc::GetDialogs {
                mode: DialogPageMode::ArchivedAppend,
            },
        );
        c.mark_dirty();
        return;
    }
    if c.dialogs_loading || !c.has_more_dialogs {
        return;
    }
    c.dialogs_loading = true;
    let req = functions::messages::GetDialogs {
        exclude_pinned: true,
        folder_id: Some(0),
        offset_date: c.dialogs_offset_date,
        offset_id: c.dialogs_offset_id,
        offset_peer: c.dialogs_offset_peer.clone(),
        limit: DIALOGS_LIMIT,
        hash: 0,
    };
    c.send_rpc_tracked(
        &req,
        PendingRpc::GetDialogs {
            mode: DialogPageMode::Append,
        },
    );
    c.mark_dirty();
}

pub(crate) fn handle_open_chat(c: &mut TelegramClient, chat: Option<ChatId>) {
    open_chat(c, chat, None);
}

pub(super) fn open_chat(
    c: &mut TelegramClient,
    chat: Option<ChatId>,
    topic: Option<crate::TopicHistory>,
) {
    if c.active_chat != chat || c.topic_id() != topic.as_ref().map(|topic| topic.topic_id) {
        super::age_check::cover(c);
    }
    if c.active_chat != chat {
        super::paid_album::cancel(c);
        super::sponsored::leave(c);
        super::effect_playback::cancel(c);
        super::ephemeral_media::on_chat_left(c, chat);
        super::giveaway::leave(c);
        super::star_reaction::leave(c);
        super::payment_receipt::close(c);
        super::checkout::dismiss(c);
        super::discussion::close(c);
        super::scheduled::switch_chat(c, chat);
        super::chat_info::handle_close_chat_info(c);
        super::chat_tools::cancel_chat_navigation(c);
        c.message_read_by = None;
        c.active_topic = None;
        c.history_error = None;
        c.private_text = crate::PrivateTextState::default();
    }
    if c.active_chat != chat {
        super::forward_payment::clear(c);
    }
    c.active_chat = chat;
    super::private_text::update(c);
    c.first_unread_id = None;
    if let Some(chat_id) = chat {
        super::dialog_mark::clear(c, chat_id);
        let key = chat_id.stable_key();
        if let ChatId::Secret(secret_id) = chat_id {
            messaging::mark_secret_chat_read(c, secret_id);
            if let Some(dialog) = c.dialogs.get_mut(&key) {
                dialog.unread_count = 0;
            }
            recompute_folder_unreads(c);
            c.mark_dirty();
            return;
        }
        super::effects_dice_emoji::ensure_draft_catalog(c, chat_id);
        compute_first_unread_id(c, chat_id);
        queue_peer_avatar(c, chat_id);
        super::pinned::ensure_loaded(c, chat_id, None);
        super::send_as::ensure_loaded(c, chat_id);
        super::expressions::fetch_forum_topics(c, chat_id);
        if let Some(topic) = topic {
            super::expressions::show_topic(c, chat_id, Some(topic));
        } else if c.active_topic.is_none()
            && !c.history_pages.contains_key(&key)
            && c.history_loading != Some((chat_id, None))
        {
            fetch_history(c, chat_id, 0);
        }
    }
    if let Some(chat) = chat {
        super::contact_policy::ensure(c, chat);
        super::album_composer::resume(c, chat);
    }
    super::bot_interactions::on_open_chat(c, chat);
    super::sponsored::on_open(c, chat);
    c.mark_dirty_slices(DirtySlices::ACTIVE_CHAT.union(DirtySlices::MESSAGES));
}

pub(crate) fn handle_load_older_history(c: &mut TelegramClient) {
    let Some(chat) = c.active_chat else {
        return;
    };
    if chat.is_secret()
        || c.history_error.is_some()
        || c.history_loading == Some((chat, c.topic_id()))
    {
        return;
    }
    if let Some(topic) = &c.active_topic {
        if topic.has_more() {
            super::expressions::request_topic(c, chat);
        }
    } else if let Some(offset) = c
        .history_pages
        .get(&chat.stable_key())
        .copied()
        .unwrap_or_default()
        .offset()
    {
        fetch_history(c, chat, offset);
    }
}

pub(super) fn missing_history_peer(c: &mut TelegramClient, chat: ChatId, offset: i32) {
    if c.active_chat == Some(chat) && matches!(chat, ChatId::Channel(_)) {
        c.history_loading = None;
        c.history_error = Some((offset, crate::updates::CHANNEL_UNAVAILABLE.to_owned()));
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
}

pub(super) fn fetch_history(c: &mut TelegramClient, chat: ChatId, offset_id: i32) {
    let Some(peer) = c.input_peer_for(chat) else {
        if c.topic_id().is_none() {
            missing_history_peer(c, chat, offset_id);
        }
        return;
    };
    if c.active_chat == Some(chat) && c.topic_id().is_none() {
        c.history_error = None;
        c.history_loading = Some((chat, None));
    }
    let req = functions::messages::GetHistory {
        peer,
        offset_id,
        offset_date: 0,
        add_offset: 0,
        limit: INITIAL_HISTORY_LIMIT,
        max_id: 0,
        min_id: 0,
        hash: 0,
    };
    c.send_rpc_tracked(&req, PendingRpc::GetHistory { chat, offset_id });
}

fn compute_first_unread_id(c: &mut TelegramClient, chat: ChatId) {
    let key = chat.stable_key();
    let has_unread = c.dialogs.get(&key).is_some_and(|d| d.unread_count > 0);
    if !has_unread {
        c.first_unread_id = None;
        return;
    }
    let Some(&read_max) = c.dialog_read_inbox_max_id.get(&key) else {
        return;
    };
    c.first_unread_id = c.messages.get(&key).and_then(|list| {
        list.iter()
            .find(|m| !m.outgoing && m.id > i64::from(read_max))
            .map(|m| m.id)
    });
}

pub(crate) fn on_updates_state(c: &mut TelegramClient, body: &[u8]) {
    let Ok(state) = types::updates::State::from_bytes(body) else {
        return;
    };
    maybe_register_push(c);
    let has_cursor = c.sync.pts > 0 || c.sync.qts > 0 || c.sync.seq > 0;
    let behind = (c.sync.pts > 0 && state.pts > c.sync.pts)
        || (c.sync.qts > 0 && state.qts > c.sync.qts)
        || (c.sync.seq > 0 && state.seq > c.sync.seq);
    if has_cursor && behind {
        let diff_req = functions::updates::GetDifference {
            pts: c.sync.pts,
            pts_limit: None,
            pts_total_limit: None,
            date: c.sync.date.max(1),
            qts: c.sync.qts,
            qts_limit: None,
        };
        c.send_rpc_tracked(&diff_req, PendingRpc::GetDifference);
    } else {
        c.sync = SyncState {
            pts: state.pts,
            qts: state.qts,
            seq: state.seq,
            date: state.date,
        };
        c.persist_sync();
    }
    c.connection = ConnectionStatus::Connected;
    super::notifications::resume(c);
    c.mark_dirty();
}

pub(crate) fn on_updates_difference(c: &mut TelegramClient, body: &[u8], now_ms: u64) {
    let Ok(diff) = enums::updates::Difference::from_bytes(body) else {
        return;
    };
    let now_secs = unix_time_secs() as i32;
    match diff {
        enums::updates::Difference::Difference(d) => {
            ingest_users_chats(c, &d.users, &d.chats);
            for msg in &d.new_messages {
                ingest_message(c, msg, now_secs, MessageOrigin::Live);
            }
            for enc in &d.new_encrypted_messages {
                let _ = secret::handle_incoming_encrypted_message(c, enc, now_ms);
            }
            for upd in &d.other_updates {
                handle_single_update(c, upd, now_ms);
            }
            c.sync = SyncState {
                pts: d.state.pts,
                qts: d.state.qts,
                seq: d.state.seq,
                date: d.state.date,
            };
            c.persist_sync();
        }
        enums::updates::Difference::Slice(s) => {
            ingest_users_chats(c, &s.users, &s.chats);
            for msg in &s.new_messages {
                ingest_message(c, msg, now_secs, MessageOrigin::Live);
            }
            for enc in &s.new_encrypted_messages {
                let _ = secret::handle_incoming_encrypted_message(c, enc, now_ms);
            }
            for upd in &s.other_updates {
                handle_single_update(c, upd, now_ms);
            }
            c.sync = SyncState {
                pts: s.intermediate_state.pts,
                qts: s.intermediate_state.qts,
                seq: s.intermediate_state.seq,
                date: s.intermediate_state.date,
            };
            c.persist_sync();
            let next = functions::updates::GetDifference {
                pts: c.sync.pts,
                pts_limit: None,
                pts_total_limit: None,
                date: c.sync.date.max(1),
                qts: c.sync.qts,
                qts_limit: None,
            };
            c.send_rpc_tracked(&next, PendingRpc::GetDifference);
        }
        enums::updates::Difference::TooLong(t) => {
            c.sync.pts = t.pts;
            c.persist_sync();
            request_initial_sync(c);
        }
        enums::updates::Difference::Empty(_) => {}
    }
    c.mark_dirty();
}

pub(crate) fn on_channel_difference(
    c: &mut TelegramClient,
    channel_id: i64,
    body: &[u8],
    now_ms: u64,
) {
    let Ok(diff) = enums::updates::ChannelDifference::from_bytes(body) else {
        return;
    };
    let now_secs = unix_time_secs() as i32;
    match diff {
        enums::updates::ChannelDifference::Empty(e) => {
            record_channel_pts(c, channel_id, e.pts);
        }
        enums::updates::ChannelDifference::ChannelDifference(d) => {
            ingest_users_chats(c, &d.users, &d.chats);
            for msg in &d.new_messages {
                ingest_message(c, msg, now_secs, MessageOrigin::Live);
            }
            for upd in &d.other_updates {
                handle_single_update(c, upd, now_ms);
            }
            record_channel_pts(c, channel_id, d.pts);
            if !d.r#final {
                request_channel_difference(c, channel_id, d.pts);
            }
        }
        enums::updates::ChannelDifference::TooLong(t) => {
            ingest_users_chats(c, &t.users, &t.chats);
            for msg in &t.messages {
                ingest_message(c, msg, now_secs, MessageOrigin::History);
            }
            if let enums::Dialog::Dialog(ref d) = t.dialog
                && let Some(pts) = d.pts
            {
                record_channel_pts(c, channel_id, pts);
            }
        }
    }
    c.mark_dirty();
}

fn request_channel_difference(c: &mut TelegramClient, channel_id: i64, pts: i32) {
    let Some(rec) = c.chats.get(&channel_id) else {
        return;
    };
    if rec.access_hash == 0 {
        return;
    }
    let req = functions::updates::GetChannelDifference {
        force: false,
        channel: enums::InputChannel::InputChannel(types::InputChannel {
            channel_id,
            access_hash: rec.access_hash,
        }),
        filter: enums::ChannelMessagesFilter::Empty(types::ChannelMessagesFilterEmpty),
        pts: pts.max(1),
        limit: CHANNEL_DIFF_LIMIT,
    };
    c.send_rpc_tracked(&req, PendingRpc::GetChannelDifference { channel_id });
}

pub(super) fn record_channel_pts(c: &mut TelegramClient, channel_id: i64, pts: i32) {
    let slot = c.channel_pts.entry(channel_id).or_insert(0);
    if pts > *slot {
        *slot = pts;
    }
}

pub(crate) fn on_dialogs(c: &mut TelegramClient, body: &[u8], mode: DialogPageMode) {
    let archived = mode.is_archived();
    if archived {
        c.archived_dialogs_loading = false;
        c.archived_dialogs_loaded = true;
    } else {
        c.dialogs_loading = false;
    }
    let Ok(dialogs_enum) = enums::messages::Dialogs::from_bytes(body) else {
        super::notifications::resume(c);
        c.mark_dirty();
        return;
    };
    let (dialogs, messages, chats, users, topics, is_slice) = match dialogs_enum {
        enums::messages::Dialogs::Dialogs(d) => {
            (d.dialogs, d.messages, d.chats, d.users, d.topics, false)
        }
        enums::messages::Dialogs::Slice(d) => {
            (d.dialogs, d.messages, d.chats, d.users, d.topics, true)
        }
        enums::messages::Dialogs::NotModified(_) => {
            super::notifications::resume(c);
            c.mark_dirty();
            return;
        }
    };
    super::mutes::observe_topics(c, topics.as_deref().unwrap_or_default());
    let (ingested_count, last_cursor, pinned_in_page) =
        ingest_dialog_entries(c, &dialogs, &messages, &chats, &users, archived);
    if matches!(
        mode,
        DialogPageMode::Initial | DialogPageMode::ArchivedInitial
    ) {
        let folder_id = i32::from(archived);
        super::dialog_batch::record_server_pinned_order(c, folder_id, pinned_in_page);
    }
    let cursor_advanced = if let Some((offset_date, offset_id, offset_peer)) = last_cursor {
        if archived {
            let changed =
                offset_date != c.archived_offset_date || offset_id != c.archived_offset_id;
            c.archived_offset_date = offset_date;
            c.archived_offset_id = offset_id;
            c.archived_offset_peer = offset_peer;
            changed
        } else {
            let changed = offset_date != c.dialogs_offset_date || offset_id != c.dialogs_offset_id;
            c.dialogs_offset_date = offset_date;
            c.dialogs_offset_id = offset_id;
            c.dialogs_offset_peer = offset_peer;
            changed
        }
    } else {
        false
    };
    let has_more = is_slice && ingested_count > 0 && cursor_advanced;
    if archived {
        c.has_more_archived_dialogs = has_more;
    } else {
        c.has_more_dialogs = has_more;
    }
    if mode == DialogPageMode::Initial {
        secret::seed_secret_dialogs(c);
        super::device_locations::resume(c);
    }
    recompute_folder_unreads(c);
    c.connection = ConnectionStatus::Connected;
    super::notifications::resume(c);
    c.mark_dirty();
}

pub(crate) fn on_peer_dialogs(c: &mut TelegramClient, body: &[u8]) {
    let Ok(resp) = types::messages::PeerDialogs::from_bytes(body) else {
        return;
    };
    let (_, _, _) = ingest_dialog_entries(
        c,
        &resp.dialogs,
        &resp.messages,
        &resp.chats,
        &resp.users,
        false,
    );
    recompute_folder_unreads(c);
    super::notifications::resume(c);
    c.mark_dirty_slices(DirtySlices::DIALOGS);
}

fn ingest_dialog_entries(
    c: &mut TelegramClient,
    dialogs: &[enums::Dialog],
    messages: &[enums::Message],
    chats: &[enums::Chat],
    users: &[enums::User],
    force_archived: bool,
) -> (usize, Option<(i32, i32, enums::InputPeer)>, Vec<ChatId>) {
    ingest_users_chats(c, users, chats);
    let now_secs = unix_time_secs() as i32;
    let mut top_dates = std::collections::HashMap::with_capacity(messages.len());
    for msg in messages {
        if let Some((chat, id, date)) = dialog_message_date(c, msg) {
            top_dates.insert((chat.stable_key(), id), date);
        }
        ingest_message(c, msg, now_secs, MessageOrigin::History);
    }
    let mut count = 0usize;
    let mut last_unpinned: Option<(i32, i32, enums::InputPeer)> = None;
    let mut last_any: Option<(i32, i32, enums::InputPeer)> = None;
    let mut pinned_in_page = Vec::new();
    for dialog in dialogs {
        let enums::Dialog::Dialog(raw) = dialog else {
            if !force_archived && !c.archived_dialogs_loaded && !c.archived_dialogs_loading {
                c.archived_dialogs_loading = true;
                let archived_req = functions::messages::GetDialogs {
                    exclude_pinned: false,
                    folder_id: Some(1),
                    offset_date: 0,
                    offset_id: 0,
                    offset_peer: enums::InputPeer::Empty(types::InputPeerEmpty),
                    limit: DIALOGS_LIMIT,
                    hash: 0,
                };
                c.send_rpc_tracked(
                    &archived_req,
                    PendingRpc::GetDialogs {
                        mode: DialogPageMode::ArchivedInitial,
                    },
                );
            }
            continue;
        };
        let chat_id = peer_to_chat_id(&raw.peer);
        let key = chat_id.stable_key();
        super::history_cleanup::record_peer_ttl(c, chat_id, raw.ttl_period);
        c.posted_alerts
            .read(chat_id, None, Some(raw.read_inbox_max_id));
        c.dialog_read_inbox_max_id
            .insert(key, raw.read_inbox_max_id);
        let unread_mentions = u32::try_from(raw.unread_mentions_count).unwrap_or(0);
        if unread_mentions > 0 {
            c.dialog_unread_mentions.insert(key, unread_mentions);
        } else {
            c.dialog_unread_mentions.remove(&key);
        }
        if let ChatId::Channel(cid) = chat_id
            && let Some(pts) = raw.pts
        {
            record_channel_pts(c, cid, pts);
        }
        let top = c
            .messages
            .get(&key)
            .and_then(|list| list.iter().find(|m| m.id == i64::from(raw.top_message)));
        if let Some(mut summary) = extract_dialog_summary(dialog, top, &c.users, &c.chats, now_secs)
        {
            if summary.last_date == 0
                && let Some(&date) = top_dates.get(&(key, raw.top_message))
            {
                summary.last_date = date;
                summary.time_label = crate::updates::format_time_label(date, now_secs);
            }
            if force_archived {
                summary.folder_id = 1;
            }
            if let Some(cached) = c.avatar_cache.get(&key) {
                summary.avatar_bytes = Some(cached.clone());
            }
            super::DraftTarget {
                chat: chat_id,
                topic_id: None,
            }
            .seed_options(c, raw.draft.as_ref());
            if c.drafts.pending_clear(&key) {
                summary.draft = None;
            } else if let Some(local_draft) = c.drafts.get(&key) {
                summary.draft = Some(local_draft.clone());
            }
            if summary.last_date > 0
                && let Some(peer) = c.input_peer_for(chat_id)
            {
                let cursor = (summary.last_date, raw.top_message, peer);
                if !summary.pinned {
                    last_unpinned = Some(cursor.clone());
                }
                last_any = Some(cursor);
            }
            super::notify_settings::observe_dialog_settings(
                c,
                chat_id,
                raw.notify_settings.clone(),
            );
            summary.muted = super::notify_settings::effective_muted(c, chat_id, None, now_secs);
            if let Some(existing) = c.dialogs.get(&key)
                && summary.unread_mark != existing.unread_mark
                && super::dialog_mark::pending(c, chat_id)
            {
                summary.unread_mark = existing.unread_mark;
            }
            super::unread_alerts::sync_dialog_counts(
                c,
                chat_id,
                summary.unread_mentions_count,
                summary.unread_reactions_count,
            );
            if summary.pinned {
                pinned_in_page.push(chat_id);
            }
            c.dialogs.insert(key, summary);
            queue_peer_avatar(c, chat_id);
            count += 1;
        }
    }
    (count, last_unpinned.or(last_any), pinned_in_page)
}

pub(crate) fn on_dialog_filters(c: &mut TelegramClient, body: &[u8]) {
    let Ok(resp) = types::messages::DialogFilters::from_bytes(body) else {
        return;
    };
    c.folder_editor.tags_enabled = resp.tags_enabled;
    c.dialog_filters.clear();
    c.folder_editor.all_chats_position = 0;
    let mut missing_input_peers: Vec<enums::InputDialogPeer> = Vec::new();
    let mut seen_missing: std::collections::HashSet<i64> = std::collections::HashSet::new();
    for filter in &resp.filters {
        super::folders::remember_filter_peers(c, filter);
        if matches!(filter, enums::DialogFilter::Default(_)) {
            c.folder_editor.all_chats_position = c.dialog_filters.len();
        } else if let Some(rule) = extract_dialog_filter_rule(filter, c.session.user_id)
            && rule.id() > 1
        {
            c.dialog_filters.push(rule);
        }
        let raw_peers: Vec<&enums::InputPeer> = match filter {
            enums::DialogFilter::DialogFilter(f) => f
                .pinned_peers
                .iter()
                .chain(f.include_peers.iter())
                .collect(),
            enums::DialogFilter::Chatlist(f) => f
                .pinned_peers
                .iter()
                .chain(f.include_peers.iter())
                .collect(),
            enums::DialogFilter::Default(_) => Vec::new(),
        };
        for peer in raw_peers {
            let Some(chat_id) = crate::updates::input_peer_to_chat_id(peer, c.session.user_id)
            else {
                continue;
            };
            let key = chat_id.stable_key();
            if !c.dialogs.contains_key(&key) && seen_missing.insert(key) {
                missing_input_peers.push(enums::InputDialogPeer::InputDialogPeer(
                    types::InputDialogPeer { peer: peer.clone() },
                ));
            }
        }
    }
    for chunk in missing_input_peers.chunks(40) {
        let req = functions::messages::GetPeerDialogs {
            peers: chunk.to_vec(),
        };
        c.send_rpc_tracked(&req, PendingRpc::GetPeerDialogs);
    }
    super::shared_folders::refresh_chatlist_filter_ids(c);
    recompute_folder_unreads(c);
    if c.default_folder_id
        .is_some_and(|id| !c.folders.iter().any(|tab| tab.id == id))
    {
        c.default_folder_id = None;
        let _ = crate::storage::save_default_launch_folder_for_session(&c.session, None);
    }
    if !c.folder_manually_selected || !c.folders.iter().any(|tab| tab.id == c.active_folder_id) {
        c.active_folder_id = c
            .default_folder_id
            .or_else(|| c.folders.first().map(|tab| tab.id))
            .unwrap_or_default();
    }
    c.mark_dirty();
}

pub(crate) fn recompute_folder_unreads(c: &mut TelegramClient) {
    let all_unread = c
        .dialogs
        .values()
        .filter(|d| d.folder_id != 1 && !d.muted && d.is_unread())
        .count() as u32;
    let archived_unread = c
        .dialogs
        .values()
        .filter(|d| d.folder_id == 1 && !d.muted && d.is_unread())
        .count() as u32;
    let has_archived = c.dialogs.values().any(|d| d.folder_id == 1);

    let mut tabs = Vec::with_capacity(c.dialog_filters.len() + 1 + usize::from(has_archived));
    for rule in &c.dialog_filters {
        let unread_count = c
            .dialogs
            .values()
            .filter(|d| !d.muted && d.is_unread() && dialog_matches_rule(c, d, rule))
            .count() as u32;
        tabs.push(FolderTab {
            id: rule.id(),
            title: rule.tab_title(),
            unread_count,
        });
    }
    // The Archive tab belongs beside All Chats and never enters Telegram's filter order.
    let all = c.folder_editor.all_chats_position.min(tabs.len());
    tabs.insert(
        all,
        FolderTab {
            id: 0,
            title: "All Chats".to_owned(),
            unread_count: all_unread,
        },
    );
    if has_archived {
        tabs.insert(
            all + 1,
            FolderTab {
                id: 1,
                title: "Archived".to_owned(),
                unread_count: archived_unread,
            },
        );
    }
    c.folders = tabs;
}

pub(crate) fn dialog_in_folder(c: &TelegramClient, dialog: &DialogSummary, folder_id: i32) -> bool {
    match folder_id {
        0 => dialog.folder_id != 1,
        1 => dialog.folder_id == 1,
        custom_id => c
            .dialog_filters
            .iter()
            .find(|r| r.id() == custom_id)
            .is_some_and(|rule| dialog_matches_rule(c, dialog, rule)),
    }
}

fn dialog_matches_rule(
    c: &TelegramClient,
    dialog: &DialogSummary,
    rule: &crate::updates::DialogFilterRule,
) -> bool {
    let secret_peer = match dialog.id {
        ChatId::Secret(sid) => c
            .secret_chats
            .iter()
            .find(|s| s.id().0 == sid)
            .map(crangram_secret::SecretChat::peer_user_id),
        _ => None,
    };
    rule.matches(dialog, &c.users, &c.chats, secret_peer)
}

pub(crate) fn on_contacts(c: &mut TelegramClient, body: &[u8]) {
    let Ok(enums::contacts::Contacts::Contacts(data)) = enums::contacts::Contacts::from_bytes(body)
    else {
        return;
    };
    ingest_users_chats(c, &data.users, &[]);
    c.contacts = data
        .contacts
        .iter()
        .filter_map(|entry| c.users.get(&entry.user_id).map(extract_contact_summary))
        .collect();
    c.mark_dirty();
}

pub(super) fn send_directory_search(
    c: &mut TelegramClient,
    req: &impl crangram_tl::TlFunction,
    rpc: PendingRpc,
) -> SearchPhase {
    match super::tracked_rpc(&mut c.link, &mut c.pending_rpcs, req, rpc) {
        Ok(_) => SearchPhase::Loading,
        Err(_) => SearchPhase::Failed,
    }
}

pub(super) fn directory_error(c: &mut TelegramClient, rpc: &PendingRpc) {
    match rpc {
        PendingRpc::SearchGlobal => c.dialog_search.phase = SearchPhase::Failed,
        PendingRpc::SearchDirectory => c.dialog_search.directory = Some(SearchPhase::Failed),
        PendingRpc::SearchContacts => c.contact_search.phase = SearchPhase::Failed,
        _ => return,
    }
    c.mark_dirty_slices(DirtySlices::DIALOGS);
}

pub(crate) fn handle_search_contacts(c: &mut TelegramClient, query: String) {
    c.pending_rpcs
        .retain(|_, rpc| !matches!(rpc, PendingRpc::SearchContacts));
    c.contact_search_results.clear();
    c.contact_search = DirectorySearch::start(query.trim().trim_start_matches('@').to_owned());
    if !c.contact_search.query.is_empty()
        && c.link.is_ready()
        && matches!(c.auth_stage, AuthStage::Authorized)
    {
        let req = functions::contacts::Search {
            broadcasts: false,
            bots: false,
            q: c.contact_search.query.clone(),
            limit: 20,
        };
        c.contact_search.phase = send_directory_search(c, &req, PendingRpc::SearchContacts);
    }
    c.mark_dirty_slices(DirtySlices::DIALOGS);
}

pub(crate) fn on_contact_search(c: &mut TelegramClient, body: &[u8]) {
    let Ok(found) = types::contacts::Found::from_bytes(body) else {
        directory_error(c, &PendingRpc::SearchContacts);
        return;
    };
    ingest_users_chats(c, &found.users, &found.chats);
    let mut results = Vec::new();
    for peer in found.my_results.iter().chain(found.results.iter()) {
        if let enums::Peer::User(u) = peer
            && !results
                .iter()
                .any(|ct: &crate::model::ContactSummary| ct.user_id == u.user_id)
            && let Some(rec) = c.users.get(&u.user_id)
        {
            results.push(extract_contact_summary(rec));
        }
    }
    c.contact_search.phase = SearchPhase::Ready;
    c.contact_search_results = results;
    c.mark_dirty();
}

pub(crate) fn handle_update_profile(
    c: &mut TelegramClient,
    first_name: String,
    last_name: String,
    about: String,
) {
    let first = first_name.trim().to_owned();
    let last = last_name.trim().to_owned();
    let bio = about.trim().to_owned();
    let req = functions::account::UpdateProfile {
        first_name: Some(first.clone()),
        last_name: Some(last.clone()),
        about: Some(bio),
    };
    c.send_rpc_tracked(
        &req,
        PendingRpc::UpdateProfile {
            first_name: first,
            last_name: last,
        },
    );
}

pub(crate) fn on_profile_updated(
    c: &mut TelegramClient,
    first_name: String,
    last_name: String,
    body: &[u8],
) {
    if let Ok(user) = enums::User::from_bytes(body)
        && let Some(rec) = extract_user_record(&user, unix_time_secs() as i32)
    {
        c.users.insert(rec.id, rec);
    } else if let Some(uid) = c.session.user_id
        && let Some(rec) = c.users.get_mut(&uid)
    {
        rec.first_name = first_name;
        rec.last_name = last_name;
    }
    c.status_banner = Some("Profile updated".to_owned());
    c.mark_dirty();
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PinState {
    Pinned,
    Unpinned,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MuteState {
    Muted,
    Unmuted,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ArchiveState {
    Archived,
    Active,
}

pub(crate) fn handle_mute_dialog(c: &mut TelegramClient, chat: ChatId, state: MuteState) {
    let muted = state == MuteState::Muted;
    let until = if muted { i32::MAX } else { 0 };
    super::notify_settings::record_quick_mute(c, chat, until);
    if let Some(dialog) = c.dialogs.get_mut(&chat.stable_key()) {
        dialog.muted = muted;
    }
    if !chat.is_secret()
        && let Some(peer) = c.input_peer_for(chat)
    {
        let target = enums::InputNotifyPeer::InputNotifyPeer(types::InputNotifyPeer { peer });
        let req = super::mutes::request(c, chat, target, until);
        if let Err(err) = c.link.send_rpc(&req) {
            log::debug!("failed to update notify settings: {err}");
        }
    }
    recompute_folder_unreads(c);
    c.mark_dirty();
}

pub(crate) fn handle_archive_dialog(c: &mut TelegramClient, chat: ChatId, state: ArchiveState) {
    let folder_id = i32::from(state == ArchiveState::Archived);
    if let Some(dialog) = c.dialogs.get_mut(&chat.stable_key()) {
        dialog.folder_id = folder_id;
    }
    if !chat.is_secret()
        && let Some(peer) = c.input_peer_for(chat)
    {
        let req = functions::folders::EditPeerFolders {
            folder_peers: vec![types::InputFolderPeer { peer, folder_id }],
        };
        if let Err(err) = c.link.send_rpc(&req) {
            log::debug!("failed to archive dialog: {err}");
        }
    }
    recompute_folder_unreads(c);
    c.mark_dirty();
}

pub(super) fn fetch_peek_history(c: &mut TelegramClient, chat: ChatId) {
    c.peek_chat = Some(chat);
    c.peek_error = None;
    if chat.is_secret() {
        c.peek_loading = false;
        c.mark_dirty_slices(DirtySlices::DIALOGS);
        return;
    }
    let Some(peer) = c.input_peer_for(chat) else {
        c.peek_loading = false;
        c.peek_error = Some("Unable to resolve chat preview".to_owned());
        c.mark_dirty_slices(DirtySlices::DIALOGS);
        return;
    };
    c.peek_loading = true;
    let req = functions::messages::GetHistory {
        peer,
        offset_id: 0,
        offset_date: 0,
        add_offset: 0,
        limit: 30,
        max_id: 0,
        min_id: 0,
        hash: 0,
    };
    c.send_rpc_tracked(&req, PendingRpc::PeekHistory { chat });
    c.mark_dirty_slices(DirtySlices::DIALOGS);
}

pub(crate) fn clear_peek(c: &mut TelegramClient) {
    if c.peek_chat.is_some() || c.peek_loading || c.peek_error.is_some() {
        c.peek_chat = None;
        c.peek_loading = false;
        c.peek_error = None;
        c.mark_dirty_slices(DirtySlices::DIALOGS);
    }
}

pub(crate) fn on_peek_history(c: &mut TelegramClient, chat: ChatId, body: &[u8]) {
    if c.peek_chat == Some(chat) {
        c.peek_loading = false;
        c.peek_error = None;
    }
    if ingest_history_body(c, chat, body) && c.active_chat == Some(chat) {
        compute_first_unread_id(c, chat);
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
    if c.peek_chat == Some(chat) {
        c.mark_dirty_slices(DirtySlices::DIALOGS);
    }
}

pub(crate) fn on_peek_history_error(c: &mut TelegramClient, chat: ChatId, reason: String) {
    if c.peek_chat == Some(chat) {
        c.peek_loading = false;
        c.peek_error = Some(reason);
        c.mark_dirty_slices(DirtySlices::DIALOGS);
    }
}

fn ingest_history_body(c: &mut TelegramClient, chat: ChatId, body: &[u8]) -> bool {
    let Ok(resp) = enums::messages::Messages::from_bytes(body) else {
        return false;
    };
    let extent = if matches!(resp, enums::messages::Messages::Messages(_)) {
        crate::HistoryExtent::Complete
    } else {
        crate::HistoryExtent::Slice
    };
    let (messages, chats, users) = match resp {
        enums::messages::Messages::Messages(m) => (m.messages, m.chats, m.users),
        enums::messages::Messages::Slice(m) => (m.messages, m.chats, m.users),
        enums::messages::Messages::ChannelMessages(m) => {
            if let ChatId::Channel(cid) = chat {
                record_channel_pts(c, cid, m.pts);
            }
            (m.messages, m.chats, m.users)
        }
        enums::messages::Messages::NotModified(_) => return false,
    };
    c.history_pages
        .entry(chat.stable_key())
        .or_default()
        .advance(chat, &messages, extent);
    ingest_users_chats(c, &users, &chats);
    let now_secs = unix_time_secs() as i32;
    for msg in &messages {
        ingest_message(c, msg, now_secs, MessageOrigin::History);
    }
    true
}

pub(crate) fn on_history(c: &mut TelegramClient, chat: ChatId, body: &[u8]) {
    if c.history_loading == Some((chat, None)) {
        c.history_loading = None;
    }
    if !ingest_history_body(c, chat, body) {
        c.mark_dirty();
        return;
    }
    if c.active_chat == Some(chat) {
        compute_first_unread_id(c, chat);
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
}

pub(crate) fn handle_updates_bytes(c: &mut TelegramClient, bytes: &[u8], now_ms: u64) {
    if let Ok(updates) = enums::Updates::from_bytes(bytes) {
        process_updates(c, updates, now_ms);
    }
}

pub(crate) fn process_updates(c: &mut TelegramClient, updates: enums::Updates, now_ms: u64) {
    let now_secs = unix_time_secs() as i32;
    match updates {
        enums::Updates::Updates(u) => {
            ingest_users_chats(c, &u.users, &u.chats);
            c.sync.apply_seq(u.seq);
            c.sync.apply_date(u.date);
            for upd in &u.updates {
                handle_single_update(c, upd, now_ms);
            }
            c.persist_sync();
        }
        enums::Updates::Combined(u) => {
            ingest_users_chats(c, &u.users, &u.chats);
            c.sync.apply_seq(u.seq);
            c.sync.apply_date(u.date);
            for upd in &u.updates {
                handle_single_update(c, upd, now_ms);
            }
            c.persist_sync();
        }
        enums::Updates::UpdateShort(s) => {
            c.sync.apply_date(s.date);
            handle_single_update(c, &s.update, now_ms);
            c.persist_sync();
        }
        enums::Updates::UpdateShortMessage(m) => {
            messaging::ingest_short_user_message(c, *m, now_secs);
        }
        enums::Updates::UpdateShortChatMessage(m) => {
            messaging::ingest_short_chat_message(c, *m, now_secs);
        }
        enums::Updates::TooLong(_) => {
            c.send_rpc_tracked(&functions::updates::GetState, PendingRpc::GetState);
        }
        enums::Updates::UpdateShortSentMessage(_) => {}
    }
}

pub(crate) fn handle_single_update(c: &mut TelegramClient, upd: &enums::Update, now_ms: u64) {
    let now_secs = unix_time_secs() as i32;
    match upd {
        enums::Update::QuickReplies(_)
        | enums::Update::NewQuickReply(_)
        | enums::Update::DeleteQuickReply(_)
        | enums::Update::QuickReplyMessage(_)
        | enums::Update::DeleteQuickReplyMessages(_) => super::quick_replies::invalidate(c),
        enums::Update::StarGiftAuctionState(update) => {
            super::gift_shop::auction::changed(c, update);
        }
        enums::Update::StarGiftAuctionUserState(update) => {
            super::gift_shop::auction::user_changed(c, update);
        }
        enums::Update::StarsBalance(update) => super::stars_balance::changed(c, &update.balance),
        enums::Update::StarsRevenueStatus(update) => super::channel_revenue::changed(c, update),
        enums::Update::Story(update) => super::stories::live::update(c, update),
        enums::Update::NewStoryReaction(update) => super::stories::reactions::incoming(c, update),
        enums::Update::SentStoryReaction(update) => super::stories::reactions::sent(c, update),
        enums::Update::ReadStories(update) => {
            super::stories::live::read(c, peer_to_chat_id(&update.peer), update.max_id);
        }
        enums::Update::NewScheduledMessage(_) | enums::Update::DeleteScheduledMessages(_) => {
            super::scheduled::on_update(c, upd);
        }
        enums::Update::ReadChannelDiscussionInbox(u) => {
            super::expressions::apply_topic_read(
                c,
                ChatId::Channel(u.channel_id),
                u.top_msg_id,
                u.read_max_id,
            );
        }
        enums::Update::PeerBlocked(u) => super::blocked::on_update(c, u),
        enums::Update::PeerWallpaper(u) => super::appearance_prefs::on_peer_wallpaper_update(c, u),
        enums::Update::ReadMonoForumInbox(u) => {
            super::channel_direct_messages::on_read_monoforum_inbox_update(c, u);
        }
        enums::Update::ReadMonoForumOutbox(u) => {
            super::channel_direct_messages::on_read_monoforum_outbox_update(c, u);
        }
        enums::Update::NewEphemeralMessage(u) => {
            super::group_ephemeral::on_new_or_edit_update(c, &u.message);
        }
        enums::Update::EditEphemeralMessage(u) => {
            super::group_ephemeral::on_new_or_edit_update(c, &u.message);
        }
        enums::Update::DeleteEphemeralMessages(u) => {
            super::group_ephemeral::on_delete_update(c, u);
        }
        enums::Update::UserName(u) => super::peer_refresh::names(c, u),
        enums::Update::User(u) => super::peer_refresh::refresh(c, ChatId::User(u.user_id)),
        enums::Update::Channel(u) => super::peer_refresh::refresh(c, ChatId::Channel(u.channel_id)),
        enums::Update::ChatParticipant(u) => {
            super::peer_refresh::refresh(c, ChatId::Group(u.chat_id))
        }
        enums::Update::ChatParticipantAdmin(u) => {
            super::peer_refresh::refresh(c, ChatId::Group(u.chat_id))
        }
        enums::Update::ChatParticipantAdd(u) => {
            super::peer_refresh::refresh(c, ChatId::Group(u.chat_id))
        }
        enums::Update::ChatParticipantDelete(u) => {
            super::peer_refresh::refresh(c, ChatId::Group(u.chat_id))
        }
        enums::Update::ChannelParticipant(u) => {
            super::peer_refresh::refresh(c, ChatId::Channel(u.channel_id))
        }
        enums::Update::ChatDefaultBannedRights(u) => {
            let chat = peer_to_chat_id(&u.peer);
            if let ChatId::Group(id) | ChatId::Channel(id) = chat
                && let Some(rec) = c.chats.get_mut(&id)
            {
                rec.default_banned_rights =
                    Some(crate::MemberRestrictions::from_tl(&u.default_banned_rights));
                super::group_moderation::refresh_rights(c, chat);
                super::peer_refresh::refresh(c, chat);
            }
        }
        enums::Update::LangPack(u) => super::localization::on_lang_pack_update(c, u),
        enums::Update::LangPackTooLong(u) => super::localization::on_lang_pack_too_long(c, u),
        enums::Update::DraftMessage(update) => super::DraftTarget::receive(c, update),
        enums::Update::DialogUnreadMark(u) => super::dialog_mark::on_update(c, u),
        enums::Update::NotifySettings(u) => super::mutes::on_update(c, u, now_secs),
        enums::Update::SavedRingtones(_) => super::ringtones::on_live_saved_ringtones(c),
        enums::Update::MessageId(u) => {
            messaging::on_message_id(c, u.random_id, i64::from(u.id));
        }
        enums::Update::LoginToken(_) => {
            auth::handle_update_login_token(c);
        }
        enums::Update::NewMessage(u) => {
            ingest_message(c, &u.message, now_secs, MessageOrigin::Live);
            c.sync.apply_pts(u.pts);
            if let enums::Message::Message(ref m) = u.message {
                let chat = crate::updates::replies::inbox(m, &c.users)
                    .unwrap_or_else(|| peer_to_chat_id(&m.peer_id));
                super::transcribe_translate::maybe_auto_translate_incoming(
                    c,
                    chat,
                    i64::from(m.id),
                );
            }
        }
        enums::Update::NewChannelMessage(u) => {
            if let enums::Message::Message(ref m) = u.message
                && let enums::Peer::Channel(ref ch) = m.peer_id
            {
                record_channel_pts(c, ch.channel_id, u.pts);
            }
            ingest_message(c, &u.message, now_secs, MessageOrigin::Live);
            if let enums::Message::Message(ref m) = u.message {
                super::transcribe_translate::maybe_auto_translate_incoming(
                    c,
                    peer_to_chat_id(&m.peer_id),
                    i64::from(m.id),
                );
            }
        }
        enums::Update::EditMessage(u) => {
            if let enums::Message::Message(ref m) = u.message {
                let chat = crate::updates::replies::inbox(m, &c.users)
                    .unwrap_or_else(|| peer_to_chat_id(&m.peer_id));
                let msg_id = i64::from(m.id);
                invalidate_replaced_media(c, chat, msg_id, m.media.as_ref());
                if c.transcribe_translate.evict_translation(chat, msg_id) {
                    c.mark_dirty_slices(DirtySlices::TRANSCRIBE_TRANSLATE);
                }
            }
            ingest_message(c, &u.message, now_secs, MessageOrigin::History);
            c.sync.apply_pts(u.pts);
        }
        enums::Update::EditChannelMessage(u) => {
            if let enums::Message::Message(ref m) = u.message {
                let chat = peer_to_chat_id(&m.peer_id);
                let msg_id = i64::from(m.id);
                invalidate_replaced_media(c, chat, msg_id, m.media.as_ref());
                if let enums::Peer::Channel(ref ch) = m.peer_id {
                    record_channel_pts(c, ch.channel_id, u.pts);
                }
                if c.transcribe_translate.evict_translation(chat, msg_id) {
                    c.mark_dirty_slices(DirtySlices::TRANSCRIBE_TRANSLATE);
                }
            }
            ingest_message(c, &u.message, now_secs, MessageOrigin::History);
        }
        enums::Update::TranscribedAudio(u) => {
            super::transcribe_translate::on_update_transcribed_audio(c, u);
        }
        enums::Update::DeleteMessages(u) => {
            super::revocation::messages(c, None, &u.messages);
            c.sync.apply_pts(u.pts);
        }
        enums::Update::ChannelAvailableMessages(u) => {
            super::revocation::hide_history(c, u.channel_id, u.available_min_id);
        }
        enums::Update::DeleteChannelMessages(u) => {
            super::revocation::messages(c, Some(u.channel_id), &u.messages);
            record_channel_pts(c, u.channel_id, u.pts);
        }
        enums::Update::ReadHistoryInbox(u) => {
            let chat = peer_to_chat_id(&u.peer);
            c.posted_alerts.read(chat, None, Some(u.max_id));
            let key = chat.stable_key();
            c.dialog_read_inbox_max_id.insert(key, u.max_id);
            let still = u32::try_from(u.still_unread_count.max(0)).unwrap_or(0);
            if let Some(d) = c.dialogs.get_mut(&key) {
                d.unread_count = still;
            }
            if still == 0 {
                c.dialog_unread_mentions.remove(&key);
            }
            c.sync.apply_pts(u.pts);
            recompute_folder_unreads(c);
            c.mark_dirty();
        }
        enums::Update::ReadHistoryOutbox(u) => {
            let key = peer_to_chat_id(&u.peer).stable_key();
            mark_outgoing_read(c, key, i64::from(u.max_id));
            c.sync.apply_pts(u.pts);
        }
        enums::Update::ReadChannelInbox(u) => {
            let chat = ChatId::Channel(u.channel_id);
            c.posted_alerts.read(chat, None, Some(u.max_id));
            let key = chat.stable_key();
            c.dialog_read_inbox_max_id.insert(key, u.max_id);
            let still = u32::try_from(u.still_unread_count.max(0)).unwrap_or(0);
            if let Some(d) = c.dialogs.get_mut(&key) {
                d.unread_count = still;
            }
            if still == 0 {
                c.dialog_unread_mentions.remove(&key);
            }
            record_channel_pts(c, u.channel_id, u.pts);
            recompute_folder_unreads(c);
            c.mark_dirty();
        }
        enums::Update::ReadChannelOutbox(u) => {
            mark_outgoing_read(
                c,
                ChatId::Channel(u.channel_id).stable_key(),
                i64::from(u.max_id),
            );
        }
        enums::Update::ReadMessagesContents(u) => {
            super::unread_alerts::on_read_messages_contents(c, &u.messages);
            super::ephemeral_media::on_read_messages_contents(c, &u.messages);
            c.sync.apply_pts(u.pts);
        }
        enums::Update::ChannelReadMessagesContents(u) => {
            super::unread_alerts::on_channel_read_messages_contents(
                c,
                u.channel_id,
                u.top_msg_id,
                &u.messages,
            );
        }
        enums::Update::PinnedMessages(u) => {
            let chat = peer_to_chat_id(&u.peer);
            let action = if u.pinned {
                crate::model::MessagePinAction::Pin
            } else {
                crate::model::MessagePinAction::Unpin
            };
            super::pinned::apply_pin_change(c, chat, &u.messages, action);
            c.sync.apply_pts(u.pts);
        }
        enums::Update::PinnedChannelMessages(u) => {
            let chat = ChatId::Channel(u.channel_id);
            let action = if u.pinned {
                crate::model::MessagePinAction::Pin
            } else {
                crate::model::MessagePinAction::Unpin
            };
            super::pinned::apply_pin_change(c, chat, &u.messages, action);
            record_channel_pts(c, u.channel_id, u.pts);
        }
        enums::Update::NewAuthorization(login) => {
            if login.unconfirmed {
                c.status_banner =
                    Some("Review a new login in Settings under Active Sessions".into());
                c.mark_dirty_slices(DirtySlices::BANNER);
            }
            super::devices::load(c);
        }
        enums::Update::PeerHistoryTtl(u) => {
            super::history_cleanup::record_peer_ttl(c, peer_to_chat_id(&u.peer), u.ttl_period);
            c.mark_dirty();
        }
        enums::Update::DialogPinned(u) => {
            if let enums::DialogPeer::DialogPeer(dp) = &u.peer {
                let chat = peer_to_chat_id(&dp.peer);
                let key = chat.stable_key();
                if let Some(d) = c.dialogs.get_mut(&key) {
                    d.pinned = u.pinned;
                    let folder_id = d.folder_id;
                    let order = c.pinned_order.entry(folder_id).or_default();
                    order.retain(|&id| id != chat);
                    if u.pinned {
                        order.insert(0, chat);
                    }
                    c.mark_dirty();
                }
            }
        }
        enums::Update::DialogFilter(u) => {
            super::folders::on_update_dialog_filter(c, u.id, u.filter.as_ref());
        }
        enums::Update::DialogFilterOrder(u) => {
            super::folders::on_update_dialog_filter_order(c, &u.order);
        }
        enums::Update::DialogFilters(_) => {
            super::folders::on_update_dialog_filters(c);
        }
        enums::Update::Privacy(u) => {
            super::privacy::on_update_privacy(c, u);
        }
        enums::Update::PendingJoinRequests(u) => {
            super::invite_links::on_update_pending_join_requests(c, u);
        }
        enums::Update::PinnedDialogs(u) => {
            let folder_id = u.folder_id.unwrap_or(0);
            let pinned_chats: Vec<ChatId> = u
                .order
                .as_deref()
                .unwrap_or(&[])
                .iter()
                .filter_map(|dp| match dp {
                    enums::DialogPeer::DialogPeer(inner) => Some(peer_to_chat_id(&inner.peer)),
                    _ => None,
                })
                .collect();
            let pinned_keys: Vec<i64> = pinned_chats.iter().map(|c| c.stable_key()).collect();
            for (&key, dialog) in &mut c.dialogs {
                if dialog.folder_id == folder_id {
                    dialog.pinned = pinned_keys.contains(&key);
                }
            }
            super::dialog_batch::record_server_pinned_order(c, folder_id, pinned_chats);
            c.mark_dirty();
        }
        enums::Update::ChannelTooLong(u) => {
            let local_pts = c
                .channel_pts
                .get(&u.channel_id)
                .copied()
                .or(u.pts)
                .unwrap_or(1);
            request_channel_difference(c, u.channel_id, local_pts);
        }
        enums::Update::UserTyping(u) => {
            let chat = ChatId::User(u.user_id);
            match &u.action {
                enums::SendMessageAction::SendMessageEmojiInteraction(act) => {
                    messaging::on_peer_emoji_interaction(
                        c,
                        chat,
                        act.msg_id,
                        act.emoticon.clone(),
                        now_ms,
                    );
                }
                enums::SendMessageAction::SendMessageEmojiInteractionSeen(act) => {
                    messaging::on_peer_emoji_interaction_seen(c, chat, &act.emoticon, now_ms);
                }
                _ => {
                    messaging::update_typing(
                        c,
                        chat.stable_key(),
                        extract_typing_label(&u.action),
                        now_ms,
                    );
                }
            }
        }
        enums::Update::ChatUserTyping(u) => {
            messaging::update_typing(
                c,
                ChatId::Group(u.chat_id).stable_key(),
                extract_typing_label(&u.action),
                now_ms,
            );
        }
        enums::Update::ChannelUserTyping(u) => {
            messaging::update_typing(
                c,
                ChatId::Channel(u.channel_id).stable_key(),
                extract_typing_label(&u.action),
                now_ms,
            );
        }
        enums::Update::UserEmojiStatus(update) => {
            super::emoji_status::changed(c, update.user_id, &update.emoji_status);
        }
        enums::Update::UserStatus(u) => {
            let online = matches!(u.status, enums::UserStatus::Online(_));
            let kind = if c.users.get(&u.user_id).is_some_and(|usr| usr.is_bot) {
                AccountKind::Bot
            } else {
                AccountKind::Human
            };
            let status_label = format_user_status(Some(&u.status), kind, now_secs);
            if let Some(user) = c.users.get_mut(&u.user_id) {
                user.online = online;
                user.visible_offline = crate::updates::visible_offline(Some(&u.status));
                user.status_label.clone_from(&status_label);
            }
            if let Some(dialog) = c.dialogs.get_mut(&ChatId::User(u.user_id).stable_key()) {
                dialog.online = online;
                dialog.status_subtitle = c
                    .users
                    .get(&u.user_id)
                    .map_or(status_label, crate::updates::UserRecord::chat_subtitle);
            }
            if let Some(contact) = c.contacts.iter_mut().find(|ct| ct.user_id == u.user_id) {
                contact.online = online;
            }
            c.mark_dirty();
        }
        enums::Update::MessagePoll(u) => {
            let mut updated = false;
            for list in c.messages.values_mut() {
                for msg in list.iter_mut() {
                    let is_match = matches!(
                        msg.attachment,
                        Some(crate::model::MessageAttachment::Poll { poll_id, .. })
                            if poll_id == u.poll_id
                    );
                    if !is_match {
                        continue;
                    }
                    if let Some(ref poll) = u.poll {
                        let existing_attached = match &msg.attachment {
                            Some(crate::model::MessageAttachment::Poll {
                                attached_media, ..
                            }) => attached_media.as_deref().cloned(),
                            _ => None,
                        };
                        msg.attachment =
                            Some(build_poll_attachment(poll, &u.results, existing_attached));
                        updated = true;
                    } else if let Some(crate::model::MessageAttachment::Poll {
                        ref mut options,
                        ref mut total_voters,
                        ref mut solution,
                        ref mut solution_entities,
                        ref mut solution_media,
                        ..
                    }) = msg.attachment
                    {
                        if let Some(total) = u.results.total_voters {
                            *total_voters = total;
                        }
                        if let Some(ref sol) = u.results.solution
                            && !sol.is_empty()
                        {
                            *solution = Some(sol.clone());
                            *solution_entities = u
                                .results
                                .solution_entities
                                .as_deref()
                                .map_or_else(Vec::new, |ents| {
                                    crate::updates::parse_entities(sol, ents)
                                });
                        }
                        if let Some(ref media) = u.results.solution_media {
                            *solution_media =
                                crate::updates::extract_poll_embedded_media(media.as_ref())
                                    .map(Box::new);
                        }
                        if let Some(ref res_list) = u.results.results {
                            for opt in options.iter_mut() {
                                if let Some(tally) =
                                    res_list.iter().find(|v| v.option == opt.option)
                                {
                                    opt.voters = tally.voters;
                                    opt.chosen = tally.chosen;
                                    opt.correct = tally.correct;
                                }
                            }
                        }
                        updated = true;
                    }
                }
            }
            if super::discussion::on_poll_update(c, u) {
                updated = true;
            }
            if updated {
                c.mark_dirty();
            }
        }
        enums::Update::PaidReactionPrivacy(update) => {
            super::star_reaction::privacy(c, &update.private);
        }
        enums::Update::SavedReactionTags(_) => super::saved::refresh_tags(c),
        enums::Update::MessageReactions(u) => {
            let chat = peer_to_chat_id(&u.peer);
            let reactions = extract_reactions_with_alts(&u.reactions, &c.custom_emoji_alts);
            let custom_ids: Vec<i64> = reactions
                .iter()
                .filter_map(crate::MessageReaction::custom_emoji_id)
                .collect();
            if let Some(list) = c.messages.get_mut(&chat.stable_key())
                && let Some(msg) = list.iter_mut().find(|m| m.id == i64::from(u.msg_id))
            {
                msg.reactions.clone_from(&reactions);
                c.mark_dirty();
            }
            super::unread_alerts::observe_reactions_update(
                c,
                chat,
                u.top_msg_id,
                u.msg_id,
                &u.reactions,
            );
            super::discussion::on_remote_reactions(c, chat, i64::from(u.msg_id), &reactions);
            super::reactions::request_missing_custom_emojis(c, custom_ids);
        }
        enums::Update::MessageExtendedMedia(update) => apply_paid_media(c, update),
        enums::Update::WebPage(u) => {
            c.sync.apply_pts(u.pts);
            apply_webpage_update(c, &u.webpage);
        }
        enums::Update::ChannelWebPage(u) => {
            record_channel_pts(c, u.channel_id, u.pts);
            apply_webpage_update(c, &u.webpage);
        }
        enums::Update::Encryption(u) => secret::handle_update_encryption(c, &u.chat),
        enums::Update::NewEncryptedMessage(u) => {
            if secret::handle_incoming_encrypted_message(c, &u.message, now_ms) {
                c.sync.apply_qts(u.qts);
            }
        }
        enums::Update::PhoneCall(u) => voip::handle_phone_call(c, &u.phone_call, now_ms),
        enums::Update::GroupCall(u) => super::group_calls::on_live_group_call_update(c, u),
        enums::Update::GroupCallParticipants(u) => {
            super::group_calls::on_live_participants_update(c, u);
        }
        enums::Update::GroupCallChainBlocks(update) => super::conference::blocks(c, update),
        enums::Update::GroupCallEncryptedMessage(update) => super::conference::incoming(c, update),
        enums::Update::GroupCallMessage(u) => {
            super::group_call_stream::on_live_comment_update(c, u);
        }
        enums::Update::DeleteGroupCallMessages(u) => {
            super::group_call_stream::on_live_comments_deleted(c, u);
        }
        enums::Update::PhoneCallSignalingData(u) => {
            voip::handle_signaling_data(c, u.phone_call_id, &u.data, now_ms);
        }
        enums::Update::EditForumTopic(u) => super::forum_manage::on_update_edit_topic(c, u),
        enums::Update::PinnedForumTopic(u) => super::forum_manage::on_update_pinned_topic(c, u),
        enums::Update::PinnedForumTopics(u) => super::forum_manage::on_update_pinned_topics(c, u),
        enums::Update::ReadFeaturedStickers(_) => {
            super::stickers_gifs::on_update_read_featured_stickers(c);
        }
        enums::Update::RecentStickers(_) => {
            super::stickers_gifs::on_update_recent_stickers(c);
        }
        enums::Update::FavedStickers(_) => {
            super::stickers_gifs::on_update_faved_stickers(c);
        }
        _ => {}
    }
}

fn apply_paid_media(c: &mut TelegramClient, update: &types::UpdateMessageExtendedMedia) {
    let chat = peer_to_chat_id(&update.peer);
    let id = i64::from(update.msg_id);
    let key = (chat.stable_key(), id);
    if c.message_media_ids.get(&key) != Some(&super::MediaObjectId::PaidPreview) {
        super::invoice_photos::deliver(c, chat, id, &update.extended_media);
        return;
    }
    let Some(list) = c.messages.get_mut(&key.0) else {
        return;
    };
    let Some(index) = list.iter().position(|message| {
        message.id == id && message.protected
            && matches!(&message.attachment, Some(crate::MessageAttachment::PaidPreview { items, .. })
                if items.len() == update.extended_media.len())
    }) else {
        return;
    };
    let replacement = if let Some(items) = crate::paid_media::previews(&update.extended_media) {
        if let Some(crate::MessageAttachment::PaidPreview { items: current, .. }) =
            &mut list[index].attachment
        {
            *current = items;
        }
        true
    } else if let Some(album) = crate::PaidAlbum::from_extended(chat, id, &update.extended_media) {
        list[index].attachment = Some(crate::MessageAttachment::PaidAlbum(album));
        c.message_media_ids
            .insert(key, super::MediaObjectId::PaidAlbum);
        true
    } else {
        false
    };
    if replacement {
        let revealed = matches!(
            list[index].attachment,
            Some(crate::MessageAttachment::PaidAlbum(_))
        );
        c.paid_recovery.received(key);
        if c.discussion.is_some() {
            let attachment = list[index].attachment.clone();
            super::discussion::for_message_mut(c, chat, id, |message| {
                message.attachment.clone_from(&attachment);
                message.protected = true;
            });
        }
        if revealed {
            super::checkout::revealed(c, chat, id);
        }
        c.mark_dirty_slices(DirtySlices::MESSAGES);
        return;
    }
    let Some(media) = crate::paid_media::single(&update.extended_media) else {
        return;
    };
    let Some(object) = media_object_id(Some(media)) else {
        return;
    };
    let (attachment, auto_download, deferred_download) =
        crate::updates::extract_media(chat, id, media, &c.users, &c.chats);
    // Register the new targets with the same cache and transfer rules as history.
    let mut extracted = crate::updates::ExtractedMessage {
        chat,
        message: list.swap_remove(index),
        own_protected: true,
        auto_download,
        deferred_download,
        ephemeral_download: None,
    };
    extracted.message.attachment = attachment;
    register_extracted_media(c, &mut extracted);
    super::checkout::revealed(c, chat, id);
    super::discussion::for_message_mut(c, chat, id, |msg| {
        msg.attachment.clone_from(&extracted.message.attachment);
        msg.protected = true;
    });
    let list = c.messages.entry(key.0).or_default();
    let last = list.len();
    list.push(extracted.message);
    list.swap(index, last);
    c.paid_recovery.received(key);
    c.message_media_ids.insert(key, object);
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

fn apply_webpage_update(c: &mut TelegramClient, update: &enums::WebPage) {
    use crate::MessageAttachment::WebPage;
    let (id, page) = match update {
        enums::WebPage::WebPage(page) => {
            super::instant_view::cache_webpage(c, page);
            (page.id, Some(page))
        }
        enums::WebPage::Empty(empty) => (empty.id, None),
        enums::WebPage::Pending(_) | enums::WebPage::NotModified(_) => return,
    };
    // A URL in the body is insufficient. The user may have disabled the card
    // or chosen a different page by the time this update arrives.
    super::composer_card::update(c, id, page.map(AsRef::as_ref));
    let targets = c.pending_webpages.remove(&id).unwrap_or_default();
    let mut updated = false;
    for (chat, msg_id) in targets {
        let key = chat.stable_key();
        let mut download = None;
        let mut apply = |msg: &mut crate::ChatMessage| {
            let Some(WebPage {
                page_id, layout, ..
            }) = &msg.attachment
            else {
                return;
            };
            if *page_id != id {
                return;
            }
            let chosen = *layout;
            msg.attachment = page.map(|page| {
                let (mut next, photo) = extract_webpage_from_page(chat, msg_id, page);
                download = photo;
                if let WebPage { layout, .. } = &mut next {
                    *layout = chosen;
                }
                next
            });
            updated = true;
        };
        if let Some(msg) = c
            .messages
            .get_mut(&key)
            .and_then(|list| list.iter_mut().find(|msg| msg.id == msg_id))
        {
            apply(msg);
        }
        super::discussion::for_message_mut(c, chat, msg_id, apply);
        if let Some(target) = download {
            c.media
                .enqueue_download(format!("cloud_{key}_{msg_id}"), target);
        }
    }
    if updated {
        c.mark_dirty();
    }
}

fn mark_outgoing_read(c: &mut TelegramClient, chat_key: i64, max_id: i64) {
    let mut changed = false;
    if let Some(list) = c.messages.get_mut(&chat_key) {
        for msg in list {
            if msg.outgoing && msg.id <= max_id && msg.delivery == DeliveryState::Sent {
                msg.delivery = DeliveryState::Read;
                changed = true;
            }
        }
    }
    if changed {
        c.mark_dirty();
    }
}

pub(crate) fn ingest_users_chats(
    c: &mut TelegramClient,
    users: &[enums::User],
    chats: &[enums::Chat],
) {
    ingest_profiles(c, users, chats, None);
}

pub(super) fn ingest_full_profile(c: &mut TelegramClient, response: &types::users::UserFull) {
    let chat = ChatId::User(response.full_user.id);
    ingest_profiles(c, &response.users, &response.chats, Some(chat));
    super::contact_policy::resolve(c, chat, &response.full_user);
}

fn ingest_profiles(
    c: &mut TelegramClient,
    users: &[enums::User],
    chats: &[enums::Chat],
    resolving: Option<ChatId>,
) {
    let now_secs = unix_time_secs() as i32;
    let self_uid = c.session.user_id;
    super::age_check::observe(c, users, chats);
    for user in users {
        if let Some(mut rec) = extract_user_record(user, now_secs) {
            let uid = rec.id;
            let is_self = rec.is_self || self_uid == Some(uid);
            if self_uid == Some(uid)
                && c.users
                    .get(&uid)
                    .is_none_or(|previous| previous.premium != rec.premium)
            {
                super::account_limits::plan_changed(c, &rec);
            }
            let mut changed = true;
            if let Some(prev) = c.users.get(&uid) {
                rec.can_pin = prev.can_pin;
                if matches!(user, enums::User::User(u) if u.min) {
                    rec.is_contact = prev.is_contact;
                    rec.contact_hint = prev.contact_hint;
                    rec.access_hash = prev.access_hash;
                    if prev.is_replies() && !rec.is_replies() {
                        rec.username.clone_from(&prev.username);
                        rec.usernames.clone_from(&prev.usernames);
                    }
                }
                changed = rec.is_replies() != prev.is_replies()
                    || rec.contact_hint != prev.contact_hint
                    || rec.is_contact != prev.is_contact;
                if !changed {
                    rec.contact_policy = prev.contact_policy;
                }
            }
            if !matches!(user,enums::User::User(u) if u.min)
                && c.users
                    .get(&uid)
                    .is_some_and(|old| old.photo_id != rec.photo_id)
            {
                super::peer_refresh::invalidate_photo(c, ChatId::User(uid));
            }
            super::bot_management::record_special_bot_user(c, &rec);
            let chat = ChatId::User(uid);
            if rec.is_replies()
                && let Some(dialog) = c.dialogs.get_mut(&chat.stable_key())
            {
                dialog.can_post = false;
                dialog.supports_calls = false;
                dialog.status_subtitle = rec.chat_subtitle();
            }
            c.users.insert(uid, rec);
            if changed && resolving != Some(chat) && c.active_chat == Some(chat) {
                super::private_text::update(c);
                super::contact_policy::ensure(c, chat);
                c.mark_dirty_slices(DirtySlices::MESSAGES);
            }
            if is_self || c.dialogs.contains_key(&chat.stable_key()) || c.active_chat == Some(chat)
            {
                queue_peer_avatar(c, chat);
            }
        }
    }
    for chat in chats {
        if let Some(rec) = extract_chat_record(chat) {
            let cid = if rec.is_channel {
                ChatId::Channel(rec.id)
            } else {
                ChatId::Group(rec.id)
            };
            if rec.is_channel
                && !rec.history_forbidden
                && rec.access_hash == 0
                && c.chats
                    .get(&rec.id)
                    .is_some_and(|known| known.is_channel && known.access_hash != 0)
            {
                continue;
            }
            if c.chats
                .get(&rec.id)
                .is_some_and(|old| old.photo_id != rec.photo_id)
            {
                super::peer_refresh::invalidate_photo(c, cid);
            }
            if let Some(info) = c.chat_info.as_mut().filter(|info| info.chat == cid) {
                info.title.clone_from(&rec.title);
                info.username.clone_from(&rec.username);
                info.verified = rec.verified;
                if rec.participants_count.is_some() {
                    info.member_count = rec.participants_count;
                }
                c.mark_dirty_slices(DirtySlices::CHAT_INFO);
            }
            let prev_protected = c.chats.get(&rec.id).map(|known| known.protected);
            let new_protected = rec.protected;
            if c.admin_log.chat == Some(cid) {
                c.admin_log.is_broadcast = rec.is_broadcast;
                c.admin_log.can_manage_antispam = rec.can_manage_antispam;
                c.mark_dirty_slices(DirtySlices::CHAT_INFO);
            }
            c.chats.insert(rec.id, rec);
            super::channel_revenue::check_owner(c, cid);
            super::channel_direct_messages::refresh_price(c, cid);
            super::group_moderation::refresh_rights(c, cid);
            super::history_cleanup::refresh_chat_info_capabilities(c, cid);
            super::invite_links::refresh_approval(c, cid, chat);
            if prev_protected != Some(new_protected) {
                let protection = if new_protected {
                    super::chat_settings::ContentProtection::Protected
                } else {
                    super::chat_settings::ContentProtection::Allowed
                };
                super::chat_settings::sync_chat_message_protection(c, cid, protection);
            }
            if c.dialogs.contains_key(&cid.stable_key()) || c.active_chat == Some(cid) {
                queue_peer_avatar(c, cid);
            }
        }
    }
    if !chats.is_empty() {
        super::chat_info::resume_preview(c);
    }
}

pub(super) fn apply_peer_avatar(c: &mut TelegramClient, chat: ChatId, bytes: &SharedBytes) {
    let key = chat.stable_key();
    c.avatar_cache.insert(key, bytes.clone());
    if let Some(info) = c.chat_info.as_mut().filter(|info| info.chat == chat) {
        info.avatar_bytes = Some(bytes.clone());
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
    }
    if let Some(dialog) = c.dialogs.get_mut(&key) {
        dialog.avatar_bytes = Some(bytes.clone());
    }
    if let Some(peer) = c
        .top_peers
        .peers
        .iter_mut()
        .find(|peer| peer.chat_id == chat)
    {
        peer.avatar_bytes = Some(bytes.clone());
    }
}

pub(crate) fn queue_peer_avatar(c: &mut TelegramClient, chat: ChatId) {
    if c.avatar_cache.contains_key(&chat.stable_key()) {
        return;
    }
    let Some((cache_key, target)) = extract_peer_avatar_target(chat, &c.users, &c.chats) else {
        return;
    };
    if c.queued_avatars.contains(&cache_key) {
        return;
    }
    c.queued_avatars.insert(cache_key.clone());
    let blob_key = media_blob_key(&cache_key);
    if c.cached_media_keys.contains(&blob_key)
        && let Ok(Some(bytes)) = load_media(&cache_key)
    {
        apply_peer_avatar(c, chat, &SharedBytes::from(bytes));
        c.mark_dirty_slices(DirtySlices::DIALOGS);
        return;
    }
    c.media
        .enqueue_download_with_cache(cache_key, target, crate::media::CacheLookup::SkipDisk);
}

pub(crate) fn register_extracted_media(
    c: &mut TelegramClient,
    extracted: &mut crate::updates::ExtractedMessage,
) {
    let cache_key = format!(
        "cloud_{}_{}",
        extracted.chat.stable_key(),
        extracted.message.id
    );
    if let Some(target) = extracted.auto_download.take()
        && !downloads::preload_animation(c, &target, extracted.chat, &extracted.message)
    {
        let dl_key = match target {
            crate::media::DownloadTarget::CloudDocumentThumb { .. } => {
                crate::storage::cloud_thumb_cache_key(
                    extracted.chat.stable_key(),
                    extracted.message.id,
                )
            }
            _ => target
                .photo_cache_key()
                .unwrap_or_else(|| cache_key.clone()),
        };
        let lookup = if c.cached_media_keys.contains(&media_blob_key(&dl_key)) {
            crate::media::CacheLookup::CheckDisk
        } else {
            crate::media::CacheLookup::SkipDisk
        };
        c.media.enqueue_download_with_cache(dl_key, target, lookup);
    }
    if extracted.message.protected || extracted.message.ttl_seconds > 0 {
        downloads::restore::forget(c, |chat, id| {
            chat == extracted.chat && id == extracted.message.id
        });
    }
    if let Some(target) = extracted.ephemeral_download.take() {
        super::ephemeral_media::register_download(c, extracted.chat, extracted.message.id, target);
    }
    if let Some(target) = extracted.deferred_download.take() {
        let doc_key = (extracted.chat.stable_key(), extracted.message.id);
        if downloads::uses_parts(c, extracted.chat, &extracted.message) {
            downloads::mark_known(c, &target, extracted.chat, &mut extracted.message);
        } else {
            messaging::mark_media_downloaded_from_cache(
                c,
                &cache_key,
                &mut extracted.message.attachment,
            );
        }
        c.pending_doc_downloads.insert(doc_key, target);
    }
}

pub(crate) fn media_object_id(media: Option<&enums::MessageMedia>) -> Option<super::MediaObjectId> {
    let media = match media {
        Some(enums::MessageMedia::PaidMedia(post))
            if !post.extended_media.is_empty()
                && post
                    .extended_media
                    .iter()
                    .all(|item| matches!(item, enums::MessageExtendedMedia::Preview(_))) =>
        {
            return Some(super::MediaObjectId::PaidPreview);
        }
        Some(enums::MessageMedia::PaidMedia(post)) if post.extended_media.len() > 1 => {
            return Some(super::MediaObjectId::PaidAlbum);
        }
        Some(enums::MessageMedia::PaidMedia(post)) => {
            crate::paid_media::single(&post.extended_media)
        }
        other => other,
    };
    match media {
        Some(enums::MessageMedia::Photo(p)) => match p.photo.as_ref() {
            Some(enums::Photo::Photo(photo)) => Some(super::MediaObjectId::Photo(photo.id)),
            _ => None,
        },
        Some(enums::MessageMedia::Document(d)) => match d.document.as_ref() {
            Some(enums::Document::Document(doc)) => Some(super::MediaObjectId::Document(doc.id)),
            _ => None,
        },
        Some(enums::MessageMedia::WebPage(wp)) => match &wp.webpage {
            enums::WebPage::WebPage(page) => match page.photo.as_ref() {
                Some(enums::Photo::Photo(photo)) => {
                    Some(super::MediaObjectId::WebPagePhoto(photo.id))
                }
                _ => None,
            },
            _ => None,
        },
        _ => None,
    }
}

pub(super) fn invalidate_replaced_media(
    c: &mut TelegramClient,
    chat: ChatId,
    msg_id: i64,
    media: Option<&enums::MessageMedia>,
) {
    let key = (chat.stable_key(), msg_id);
    let next_id = media_object_id(media);
    let prev_id = c.message_media_ids.get(&key).copied();
    let motion = c
        .pending_doc_downloads
        .get(&key)
        .and_then(|target| match target {
            crate::media::DownloadTarget::CloudDocument {
                doc_id,
                kind: crate::media::CloudDocKind::Motion { .. },
                ..
            } => Some(*doc_id),
            _ => None,
        });
    let next_motion = match media {
        Some(enums::MessageMedia::Photo(photo)) => match &photo.video {
            Some(enums::Document::Document(doc)) => Some(doc.id),
            _ => None,
        },
        _ => None,
    };
    let changed = prev_id != next_id || motion != next_motion;
    if !changed {
        return;
    }
    if let Some(list) = c.messages.get_mut(&chat.stable_key())
        && let Some(existing) = list.iter_mut().find(|m| m.id == msg_id)
    {
        existing.attachment = None;
    }
    super::discussion::for_message_mut(c, chat, msg_id, |existing| {
        existing.attachment = None;
    });
    if let Some(target) = c.pending_doc_downloads.remove(&key)
        && let Some(clip) = target.motion_cache_key()
    {
        crate::storage::remove_media(&clip);
        c.cached_media_keys.remove(&media_blob_key(&clip));
    }
    let next_doc_id = match next_id {
        Some(super::MediaObjectId::Document(id)) => Some(id),
        _ => None,
    };
    downloads::on_media_replaced(c, chat, msg_id, next_doc_id);
    if c.voice_player
        .state()
        .is_some_and(|(play_chat, play_msg, _)| play_chat == chat && play_msg == msg_id)
    {
        c.voice_player.stop(&mut c.audio);
    }
    c.media.cancel_message_downloads(chat, msg_id);
    let msg_key = crate::storage::message_media_cache_key(chat, msg_id);
    crate::storage::remove_media(&msg_key);
    c.cached_media_keys.remove(&media_blob_key(&msg_key));
    let thumb_key = crate::storage::cloud_thumb_cache_key(chat.stable_key(), msg_id);
    crate::storage::remove_media(&thumb_key);
    c.cached_media_keys.remove(&media_blob_key(&thumb_key));
}

fn dialog_message_date(c: &TelegramClient, msg: &enums::Message) -> Option<(ChatId, i32, i32)> {
    let (chat, id, date) = message_date(msg)?;
    let peer = match msg {
        enums::Message::Message(m) => crate::updates::replies::inbox(m, &c.users).unwrap_or(chat),
        _ => chat,
    };
    Some((peer, id, date))
}

pub(super) fn visible_message(
    c: &TelegramClient,
    msg: &enums::Message,
    now_secs: i32,
) -> Option<crate::updates::ExtractedMessage> {
    let (chat, id, _) = dialog_message_date(c, msg)?;
    let restrictions = c
        .restricted_peers
        .get(&chat)
        .map(Vec::as_slice)
        .unwrap_or_default();
    if !available(c, chat, id)
        || (!restrictions.is_empty() && matches!(msg, enums::Message::Service(_)))
    {
        return None;
    }
    crate::updates::extract_scoped_message(msg, &c.users, &c.chats, now_secs, restrictions)
}

pub(super) fn available(c: &TelegramClient, chat: ChatId, id: i32) -> bool {
    match chat {
        ChatId::Channel(channel) => c
            .hidden_through
            .get(&channel)
            .is_none_or(|limit| id > *limit),
        _ => true,
    }
}

pub(crate) fn ingest_message(
    c: &mut TelegramClient,
    msg: &enums::Message,
    now_secs: i32,
    origin: MessageOrigin,
) {
    let Some(mut extracted) = visible_message(c, msg, now_secs) else {
        return;
    };
    super::device_locations::observe(c, extracted.chat, &extracted.message);
    c.covered_messages
        .remove(&(extracted.chat, extracted.message.id));
    if matches!(
        extracted.message.attachment,
        Some(crate::MessageAttachment::Restricted)
    ) {
        let chat = extracted.chat;
        let id = extracted.message.id;
        invalidate_replaced_media(c, chat, id, None);
        super::chat_settings::record_own_protection(c, &extracted);
        messaging::append_message(c, chat, extracted.message, origin);
        return;
    }
    if let enums::Message::Message(m) = msg {
        let key = (extracted.chat.stable_key(), extracted.message.id);
        c.paid_recovery.received(key);
        match media_object_id(m.media.as_ref()) {
            Some(id) => {
                c.message_media_ids.insert(key, id);
            }
            None => {
                c.message_media_ids.remove(&key);
            }
        }
    }
    let mut missing_custom = Vec::new();
    for rx in &mut extracted.message.reactions {
        if let Some(id) = rx.custom_emoji_id() {
            if let Some(alt) = c.custom_emoji_alts.get(&id)
                && !alt.is_empty()
            {
                rx.emoji.clone_from(alt);
            } else if !missing_custom.contains(&id) {
                missing_custom.push(id);
            }
        }
    }
    if !missing_custom.is_empty() {
        super::reactions::request_missing_custom_emojis(c, missing_custom);
    }
    super::chat_settings::record_own_protection(c, &extracted);
    if let enums::Message::Message(m) = msg {
        if let Some(effect_id) = m.effect {
            super::effects_dice_emoji::record_message_effect(
                c,
                extracted.chat,
                extracted.message.id,
                effect_id,
            );
        }
        super::bot_interactions::ingest_message_markup(c, extracted.chat, extracted.message.id, m);
        super::rich_documents::ingest_message_rich_doc(
            c,
            extracted.chat,
            extracted.message.id,
            m.rich_message.as_ref(),
        );
        if m.guestchat_via_from.is_some() {
            super::bot_management::record_guest_bot_message(
                c,
                extracted.chat,
                extracted.message.id,
                m.guestchat_via_from.as_ref(),
            );
        }
        if let Some(wp_id) = pending_webpage_id(m.media.as_ref()) {
            c.pending_webpages
                .entry(wp_id)
                .or_default()
                .push((extracted.chat, extracted.message.id));
        }
        if let Some(enums::MessageMedia::WebPage(wp)) = m.media.as_ref()
            && let enums::WebPage::WebPage(page) = &wp.webpage
        {
            super::instant_view::cache_webpage(c, page);
        }
    }
    if let Some(topic) = &mut c.active_topic {
        topic.observe(msg);
    }
    register_extracted_media(c, &mut extracted);
    super::discussion::on_message(c, msg, &extracted.message, origin);
    // Nonmembers get the same comment twice. The discussion view consumes the group copy.
    // The service inbox owns the dialog unread count and notification.
    if origin == MessageOrigin::Live
        && let ChatId::Channel(id) = extracted.chat
        && c.chats
            .get(&id)
            .is_some_and(|r| r.left && r.is_megagroup && r.has_discussion)
        && !c.dialogs.contains_key(&extracted.chat.stable_key())
        && c.active_chat != Some(extracted.chat)
        && super::notifications::thread::root(msg).is_some()
    {
        return;
    }
    let mentioned_incoming = matches!(
        msg,
        enums::Message::Message(m) if m.mentioned && !m.out
    );
    if origin == MessageOrigin::Live {
        let live_topic = match extracted.chat {
            ChatId::Channel(cid) if c.chats.get(&cid).is_some_and(|record| record.is_forum) => {
                Some(crate::forum::topic_of(msg))
            }
            _ => None,
        };
        super::unread_alerts::observe_live_message(c, msg, extracted.chat, live_topic);
        super::expressions::observe_topic_message(c, msg, extracted.chat, &extracted.message);
    }
    let origin = match extracted.chat {
        chat if origin == MessageOrigin::Live
            && chat.is_saved_messages(c.session.user_id)
            && matches!(msg, enums::Message::Message(m) if m.from_scheduled) =>
        {
            MessageOrigin::Reminder
        }
        ChatId::Channel(cid)
            if origin == MessageOrigin::Live
                && c.chats.get(&cid).is_some_and(|record| record.is_forum) =>
        {
            MessageOrigin::ForumTopic(crate::forum::topic_of(msg))
        }
        ChatId::Channel(cid)
            if origin == MessageOrigin::Live
                && c.chats
                    .get(&cid)
                    .is_some_and(|r| r.is_megagroup && r.has_discussion) =>
        {
            super::notifications::thread::root(msg).map_or(origin, MessageOrigin::GroupReply)
        }
        _ => origin,
    };
    let bumped_unread = messaging::append_message(c, extracted.chat, extracted.message, origin);
    if bumped_unread && mentioned_incoming {
        let count = c
            .dialog_unread_mentions
            .entry(extracted.chat.stable_key())
            .or_insert(0);
        *count = count.saturating_add(1);
        c.mark_dirty_slices(DirtySlices::DIALOGS);
    }
}

fn push_type(platform: PushPlatform) -> Option<i32> {
    match platform {
        PushPlatform::Apns => Some(1),
        PushPlatform::Fcm => Some(2),
        PushPlatform::ApnsVoip => Some(9),
        PushPlatform::WebPush => Some(10),
        PushPlatform::LocalOnly => None,
    }
}

fn other_push_accounts(c: &TelegramClient) -> Vec<i64> {
    c.accounts
        .accounts
        .iter()
        .map(|account| account.key)
        .filter(|key| key.env == c.session.env && Some(key.user_id) != c.session.user_id)
        .map(|key| key.user_id)
        .collect()
}

pub(super) fn unregister_push(c: &mut TelegramClient) {
    let Some(token) = c.registered_push_token.take() else {
        return;
    };
    let Some(token_type) = push_type(token.platform) else {
        return;
    };
    // Sign-out must still clear local data if the server cannot be reached.
    let request = functions::account::UnregisterDevice {
        token_type,
        token: token.token,
        other_uids: other_push_accounts(c),
    };
    if super::request_id(&mut c.link, &request).is_err() {
        log::warn!("Could not send push removal before sign-out");
    }
}

pub(super) fn accounts_changed(c: &mut TelegramClient) {
    c.registered_push_token = None;
    c.push_request = None;
    maybe_register_push(c);
}

pub(crate) fn maybe_register_push(c: &mut TelegramClient) {
    if !matches!(c.auth_stage, AuthStage::Authorized) || !c.link.is_ready() {
        return;
    }
    let Some(tok) = push_token() else {
        return;
    };
    if tok.token.trim().is_empty()
        || c.registered_push_token.as_ref() == Some(&tok)
        || c.push_request.as_ref() == Some(&tok)
        || c.pending_rpcs
            .values()
            .any(|rpc| matches!(rpc, PendingRpc::RegisterDevice { .. }))
    {
        return;
    }
    let Some(token_type) = push_type(tok.platform) else {
        return;
    };
    let req = functions::account::RegisterDevice {
        no_muted: false,
        token_type,
        token: tok.token.clone(),
        app_sandbox: false,
        secret: Vec::new(),
        other_uids: other_push_accounts(c),
    };
    c.push_request = Some(tok.clone());
    c.send_rpc_tracked(&req, PendingRpc::RegisterDevice { token: tok });
    c.mark_dirty_slices(DirtySlices::PROFILE);
}

pub(super) fn push_result(
    c: &mut TelegramClient,
    token: cranpose_services::PushToken,
    response: Option<&[u8]>,
) {
    if c.push_request.as_ref() != Some(&token) {
        // An account was removed while the server processed the old list.
        maybe_register_push(c);
        return;
    }
    if response.is_some_and(|body| bool::from_bytes(body).unwrap_or(false)) {
        c.registered_push_token = Some(token);
    }
    // A rotation may have arrived while the previous request was outstanding.
    maybe_register_push(c);
    c.mark_dirty_slices(DirtySlices::PROFILE);
}

pub(super) fn display_name_for_peer(c: &TelegramClient, peer: ChatId) -> String {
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
