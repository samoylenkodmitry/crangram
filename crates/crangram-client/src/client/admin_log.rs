//! Client orchestration for channel/supergroup admin event log, moderation event filters,
//! `max_id` cursor pagination, antispam toggle, and false-positive reporting (`G07`).

use std::collections::HashMap;

use crangram_mtproto::RpcErrorInfo;
use crangram_tl::{
    TlDeserialize,
    api::{enums, functions, types},
};

use super::{PendingRpc, TelegramClient, format_rpc_error, sync, tracked_rpc};
use crate::{
    AdminLogActor, AdminLogCategory, AdminLogEntry, AdminLogFilter, AdminLogState, ChatId,
    DirtySlices,
};

const ADMIN_LOG_PAGE_LIMIT: i32 = 50;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AdminLogPageMode {
    Replace,
    Append,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AntiSpamSetting {
    Disabled,
    Enabled,
}

#[derive(Clone, Debug)]
pub(crate) struct AdminLogQueryPending {
    pub(crate) generation: u64,
    pub(crate) chat: ChatId,
    pub(crate) query: String,
    pub(crate) filter: AdminLogFilter,
    pub(crate) admin_ids: Vec<i64>,
    pub(crate) mode: AdminLogPageMode,
}

pub(crate) fn handle_open_or_filter(
    c: &mut TelegramClient,
    chat: ChatId,
    raw_query: String,
    filter: AdminLogFilter,
    admin_ids: Vec<i64>,
) {
    let ChatId::Channel(cid) = chat else {
        return;
    };
    let query = raw_query.trim().to_owned();
    let switching_chat = c.admin_log.chat != Some(chat);
    if switching_chat {
        c.admin_log_user_cache.clear();
        c.admin_log_reported.clear();
    }
    c.admin_log_load_gen = c.admin_log_load_gen.wrapping_add(1);
    let generation = c.admin_log_load_gen;
    let rec = c.chats.get(&cid).filter(|r| r.is_channel);
    let is_broadcast = rec.is_some_and(|r| r.is_broadcast);
    let can_manage_antispam = rec.is_some_and(|r| r.can_manage_antispam);
    let preserved_actors = if switching_chat {
        Vec::new()
    } else {
        c.admin_log.actors.clone()
    };
    let previous = (!switching_chat).then_some(&c.admin_log);
    let antispam_user_id = previous.and_then(|log| log.antispam_user_id);
    let antispam_group_size_min = previous.and_then(|log| log.antispam_group_size_min);
    let member_count = previous
        .and_then(|log| log.member_count)
        .or_else(|| rec.and_then(|r| r.participants_count));

    c.admin_log = AdminLogState {
        chat: Some(chat),
        query: query.clone(),
        filter,
        selected_admin_ids: admin_ids.clone(),
        actors: preserved_actors,
        loaded: false,
        loading: true,
        loading_more: false,
        busy: has_pending_mutations(&c.pending_rpcs, chat),
        error: None,
        status_message: None,
        antispam_enabled: previous.is_some_and(|log| log.antispam_enabled),
        antispam_user_id,
        antispam_group_size_min,
        member_count,
        can_manage_antispam,
        is_broadcast,
        events: Vec::new(),
        has_more: false,
    };

    if !c.link.is_ready() {
        c.admin_log.loading = false;
        c.admin_log.error = Some("Reconnect to load the admin event log".into());
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
        return;
    }

    let Some(channel) = c.input_channel_for(cid) else {
        c.admin_log.loading = false;
        c.admin_log.error = Some(crate::updates::CHANNEL_UNAVAILABLE.into());
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
        return;
    };

    let admins_param = if admin_ids.is_empty() {
        None
    } else {
        let mut resolved = Vec::with_capacity(admin_ids.len());
        for &uid in &admin_ids {
            let Some(input_user) = resolve_input_user(c, uid) else {
                c.admin_log.loading = false;
                c.admin_log.error = Some(
                    "Selected administrator identity is unavailable — reload log first".into(),
                );
                c.mark_dirty_slices(DirtySlices::CHAT_INFO);
                return;
            };
            resolved.push(input_user);
        }
        Some(resolved)
    };

    // Optional policy metadata must not hold up the log if it is unavailable.
    if !is_broadcast && antispam_user_id.is_none() {
        let _ = tracked_rpc(
            &mut c.link,
            &mut c.pending_rpcs,
            &functions::help::GetAppConfig { hash: 0 },
            PendingRpc::AdminLogConfig { chat, generation },
        );
    }
    let mut first_error: Option<String> = None;
    if switching_chat
        && let Err(err) = tracked_rpc(
            &mut c.link,
            &mut c.pending_rpcs,
            &functions::channels::GetFullChannel {
                channel: channel.clone(),
            },
            PendingRpc::GetAdminLogFull { chat, generation },
        )
    {
        first_error.get_or_insert(err);
    }

    let pending = AdminLogQueryPending {
        generation,
        chat,
        query: query.clone(),
        filter,
        admin_ids,
        mode: AdminLogPageMode::Replace,
    };
    if let Err(err) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &functions::channels::GetAdminLog {
            channel,
            q: query,
            events_filter: filter.to_tl(),
            admins: admins_param,
            max_id: 0,
            min_id: 0,
            limit: ADMIN_LOG_PAGE_LIMIT,
        },
        PendingRpc::GetAdminLog(Box::new(pending)),
    ) {
        first_error.get_or_insert(err);
    }

    c.admin_log.loading = has_pending_loads(&c.pending_rpcs, chat, generation);
    c.admin_log.error = first_error;
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

pub(crate) fn handle_close(c: &mut TelegramClient) {
    if c.admin_log.chat.is_some() {
        clear_state(c);
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
    }
}

pub(crate) fn handle_load_more(c: &mut TelegramClient, chat: ChatId) {
    if !require_loaded_target(c, chat) {
        return;
    }
    let ChatId::Channel(cid) = chat else {
        return;
    };
    let generation = c.admin_log_load_gen;
    if !c.admin_log.has_more || has_pending_loads(&c.pending_rpcs, chat, generation) {
        return;
    }
    let Some(max_id) = c.admin_log.events.iter().map(|e| e.id).min() else {
        return;
    };
    if !c.link.is_ready() {
        set_error(c, "Reconnect to load older admin log events");
        return;
    }
    let Some(channel) = c.input_channel_for(cid) else {
        set_error(c, crate::updates::CHANNEL_UNAVAILABLE);
        return;
    };

    let admins_param = if c.admin_log.selected_admin_ids.is_empty() {
        None
    } else {
        let mut resolved = Vec::with_capacity(c.admin_log.selected_admin_ids.len());
        for &uid in &c.admin_log.selected_admin_ids {
            let Some(input_user) = resolve_input_user(c, uid) else {
                set_error(c, "Selected administrator identity is unavailable");
                return;
            };
            resolved.push(input_user);
        }
        Some(resolved)
    };

    let query = c.admin_log.query.clone();
    let filter = c.admin_log.filter;
    let admin_ids = c.admin_log.selected_admin_ids.clone();
    c.admin_log.loading_more = true;
    c.admin_log.error = None;

    let pending = AdminLogQueryPending {
        generation,
        chat,
        query: query.clone(),
        filter,
        admin_ids,
        mode: AdminLogPageMode::Append,
    };
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &functions::channels::GetAdminLog {
            channel,
            q: query,
            events_filter: filter.to_tl(),
            admins: admins_param,
            max_id,
            min_id: 0,
            limit: ADMIN_LOG_PAGE_LIMIT,
        },
        PendingRpc::GetAdminLog(Box::new(pending)),
    ) {
        c.admin_log.loading_more = false;
        c.admin_log.error = Some(reason);
    }
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

pub(super) fn on_config_result(c: &mut TelegramClient, chat: ChatId, generation: u64, body: &[u8]) {
    use enums::{JsonValue, help::AppConfig};
    if generation != c.admin_log_load_gen || c.admin_log.chat != Some(chat) {
        return;
    }
    let Ok(AppConfig::AppConfig(config)) = AppConfig::from_bytes(body) else {
        return;
    };
    let JsonValue::JsonObject(object) = config.config else {
        return;
    };
    let mut ids = object
        .value
        .iter()
        .filter(|field| field.key == "telegram_antispam_user_id");
    if let Some(types::JsonObjectValue {
        value: JsonValue::JsonString(id),
        ..
    }) = ids.next()
        && ids.next().is_none()
    {
        c.admin_log.antispam_user_id = id.value.parse::<i64>().ok().filter(|id| *id > 0);
    }
    c.admin_log.antispam_group_size_min =
        crate::account_limits::quota(&object.value, "telegram_antispam_group_size_min");
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

pub(crate) fn on_full_result(c: &mut TelegramClient, chat: ChatId, generation: u64, body: &[u8]) {
    if generation != c.admin_log_load_gen || c.admin_log.chat != Some(chat) {
        return;
    }
    let Ok(resp) = types::messages::ChatFull::from_bytes(body) else {
        finish_load_error(
            c,
            chat,
            generation,
            "Unexpected channel metadata reply from Telegram".into(),
        );
        return;
    };
    cache_users(c, &resp.users);
    sync::ingest_users_chats(c, &resp.users, &resp.chats);

    if let enums::ChatFull::ChannelFull(full) = resp.full_chat {
        c.admin_log.antispam_enabled = full.antispam;
        c.admin_log.member_count = full.participants_count.or(c.admin_log.member_count);
    }
    finish_load_success(c, chat, generation, AdminLogPageMode::Replace);
}

pub(crate) fn on_admin_log_result(
    c: &mut TelegramClient,
    pending: AdminLogQueryPending,
    body: &[u8],
) {
    if pending.generation != c.admin_log_load_gen
        || c.admin_log.chat != Some(pending.chat)
        || c.admin_log.query != pending.query
        || c.admin_log.filter != pending.filter
        || c.admin_log.selected_admin_ids != pending.admin_ids
    {
        return;
    }

    let Ok(resp) = types::channels::AdminLogResults::from_bytes(body) else {
        finish_load_error(
            c,
            pending.chat,
            pending.generation,
            "Unexpected admin log reply from Telegram".into(),
        );
        return;
    };
    cache_users(c, &resp.users);
    sync::ingest_users_chats(c, &resp.users, &resp.chats);

    let raw_count = resp.events.len();
    let mut parsed = Vec::with_capacity(raw_count);
    for event in &resp.events {
        register_actor(c, event.user_id);
        parsed.push(decode_event(c, event));
    }

    let prev_len = c.admin_log.events.len();
    match pending.mode {
        AdminLogPageMode::Replace => {
            c.admin_log.events = parsed;
        }
        AdminLogPageMode::Append => {
            for entry in parsed {
                if !c.admin_log.events.iter().any(|e| e.id == entry.id) {
                    c.admin_log.events.push(entry);
                }
            }
        }
    }
    let progressed =
        pending.mode == AdminLogPageMode::Replace || c.admin_log.events.len() > prev_len;
    c.admin_log.has_more = raw_count >= ADMIN_LOG_PAGE_LIMIT as usize && progressed;
    finish_load_success(c, pending.chat, pending.generation, pending.mode);
}

pub(crate) fn on_load_error(
    c: &mut TelegramClient,
    chat: ChatId,
    generation: u64,
    err: &RpcErrorInfo,
) {
    if generation != c.admin_log_load_gen || c.admin_log.chat != Some(chat) {
        return;
    }
    finish_load_error(c, chat, generation, format_rpc_error(err));
}

pub(crate) fn handle_set_antispam(c: &mut TelegramClient, chat: ChatId, setting: AntiSpamSetting) {
    if !require_antispam_permission(c, chat) {
        return;
    }
    if c.admin_log.is_broadcast {
        set_error(c, "Aggressive Anti-Spam applies only to supergroups");
        return;
    }
    if setting == AntiSpamSetting::Enabled
        && let Some(minimum) = c.admin_log.unmet_antispam_minimum()
    {
        set_error(c, &format!("Anti-spam requires at least {minimum} members"));
        return;
    }
    let ChatId::Channel(cid) = chat else {
        return;
    };
    if !c.link.is_ready() {
        set_error(c, "Reconnect to update anti-spam settings");
        return;
    }
    let Some(channel) = c.input_channel_for(cid) else {
        set_error(c, crate::updates::CHANNEL_UNAVAILABLE);
        return;
    };

    c.admin_log.busy = true;
    c.admin_log.error = None;
    c.admin_log.status_message = None;
    let enabled = setting == AntiSpamSetting::Enabled;
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &functions::channels::ToggleAntiSpam { channel, enabled },
        PendingRpc::ToggleAntiSpam { chat, setting },
    ) {
        c.admin_log.busy = has_pending_mutations(&c.pending_rpcs, chat);
        c.admin_log.error = Some(reason);
    }
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

pub(crate) fn on_toggle_antispam_result(
    c: &mut TelegramClient,
    chat: ChatId,
    setting: AntiSpamSetting,
    body: &[u8],
    now_ms: u64,
) {
    if enums::Updates::from_bytes(body).is_err() {
        fail_mutation(c, chat, "Unexpected anti-spam reply from Telegram".into());
        return;
    }
    sync::handle_updates_bytes(c, body, now_ms);
    if c.admin_log.chat == Some(chat) {
        let enabled = setting == AntiSpamSetting::Enabled;
        c.admin_log.antispam_enabled = enabled;
        c.admin_log.error = None;
        c.admin_log.status_message = Some(if enabled {
            "Aggressive Anti-Spam enabled".into()
        } else {
            "Aggressive Anti-Spam disabled".into()
        });
        c.admin_log.busy = has_pending_mutations(&c.pending_rpcs, chat);
    }
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

pub(crate) fn handle_report_false_positive(c: &mut TelegramClient, chat: ChatId, msg_id: i32) {
    if !require_antispam_permission(c, chat) {
        return;
    }
    if !c.admin_log.events.iter().any(|entry| {
        !entry.false_positive_reported && c.admin_log.antispam_deletion(entry) == Some(msg_id)
    }) {
        set_error(
            c,
            "Choose an unreported deletion by Telegram’s anti-spam bot",
        );
        return;
    }
    let ChatId::Channel(cid) = chat else {
        return;
    };
    if !c.link.is_ready() {
        set_error(c, "Reconnect to report anti-spam false positives");
        return;
    }
    let Some(channel) = c.input_channel_for(cid) else {
        set_error(c, crate::updates::CHANNEL_UNAVAILABLE);
        return;
    };

    c.admin_log.busy = true;
    c.admin_log.error = None;
    c.admin_log.status_message = None;
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &functions::channels::ReportAntiSpamFalsePositive { channel, msg_id },
        PendingRpc::ReportAntiSpamFalsePositive { chat, msg_id },
    ) {
        c.admin_log.busy = has_pending_mutations(&c.pending_rpcs, chat);
        c.admin_log.error = Some(reason);
    }
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

pub(crate) fn on_report_false_positive_result(
    c: &mut TelegramClient,
    chat: ChatId,
    msg_id: i32,
    body: &[u8],
) {
    if !matches!(bool::from_bytes(body), Ok(true)) {
        fail_mutation(
            c,
            chat,
            "Telegram declined reporting this anti-spam false positive".into(),
        );
        return;
    }
    if c.admin_log.chat == Some(chat) {
        if let Some(bot) = c.admin_log.antispam_user_id {
            c.admin_log_reported.insert((bot, msg_id));
            for entry in &mut c.admin_log.events {
                if entry.actor_user_id == bot && entry.deleted_message_id == Some(msg_id) {
                    entry.false_positive_reported = true;
                }
            }
        }
        c.admin_log.error = None;
        c.admin_log.status_message = Some("Reported anti-spam false positive".into());
        c.admin_log.busy = has_pending_mutations(&c.pending_rpcs, chat);
    }
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

pub(crate) fn on_mutation_error(c: &mut TelegramClient, chat: ChatId, err: &RpcErrorInfo) {
    fail_mutation(c, chat, format_rpc_error(err));
}

pub(crate) fn on_disconnect(c: &mut TelegramClient) {
    if c.admin_log.loading || c.admin_log.loading_more || c.admin_log.busy {
        c.admin_log.loading = false;
        c.admin_log.loading_more = false;
        c.admin_log.busy = false;
        c.admin_log.error = Some("Disconnected from Telegram".into());
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
    }
}

pub(crate) fn clear_state(c: &mut TelegramClient) {
    c.admin_log_load_gen = c.admin_log_load_gen.wrapping_add(1);
    c.admin_log = AdminLogState::default();
    c.admin_log_user_cache.clear();
    c.admin_log_reported.clear();
}

fn finish_load_success(
    c: &mut TelegramClient,
    chat: ChatId,
    generation: u64,
    mode: AdminLogPageMode,
) {
    let still_loading = has_pending_loads(&c.pending_rpcs, chat, generation);
    c.admin_log.loading = still_loading && mode == AdminLogPageMode::Replace;
    c.admin_log.loading_more = still_loading && mode == AdminLogPageMode::Append;
    if !still_loading {
        c.admin_log.loaded = true;
    }
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

fn finish_load_error(c: &mut TelegramClient, chat: ChatId, generation: u64, message: String) {
    let still_loading = has_pending_loads(&c.pending_rpcs, chat, generation);
    c.admin_log.loading = still_loading;
    if !still_loading {
        c.admin_log.loading_more = false;
    }
    c.admin_log.error = Some(message);
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

fn fail_mutation(c: &mut TelegramClient, chat: ChatId, message: String) {
    if c.admin_log.chat == Some(chat) {
        c.admin_log.busy = has_pending_mutations(&c.pending_rpcs, chat);
        c.admin_log.error = Some(message);
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
    }
}

fn require_loaded_target(c: &mut TelegramClient, chat: ChatId) -> bool {
    if c.admin_log.chat != Some(chat) || !c.admin_log.loaded {
        set_error(c, "Wait for the admin log to finish loading");
        return false;
    }
    true
}

fn require_antispam_permission(c: &mut TelegramClient, chat: ChatId) -> bool {
    if !require_loaded_target(c, chat) {
        return false;
    }
    if c.admin_log.busy || has_pending_mutations(&c.pending_rpcs, chat) {
        set_error(c, "Wait for the previous anti-spam change to finish");
        return false;
    }
    if !c.admin_log.can_manage_antispam {
        set_error(c, "You do not have permission to manage anti-spam settings");
        return false;
    }
    true
}

fn set_error(c: &mut TelegramClient, message: &str) {
    c.admin_log.error = Some(message.to_owned());
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

fn decode_event(c: &TelegramClient, event: &types::ChannelAdminLogEvent) -> AdminLogEntry {
    let (actor_name, _) = user_display(c, event.user_id);
    let (category, summary, detail, deleted_message_id) = decode_action(c, &event.action);
    AdminLogEntry {
        id: event.id,
        date: event.date,
        actor_user_id: event.user_id,
        actor_name,
        category,
        summary,
        detail,
        deleted_message_id,
        false_positive_reported: deleted_message_id
            .is_some_and(|id| c.admin_log_reported.contains(&(event.user_id, id))),
    }
}

fn decode_action(
    c: &TelegramClient,
    action: &enums::ChannelAdminLogEventAction,
) -> (AdminLogCategory, String, Option<String>, Option<i32>) {
    match action {
        enums::ChannelAdminLogEventAction::ChangeTitle(a) => (
            AdminLogCategory::Settings,
            "Changed chat title".into(),
            Some(format!("\"{}\" -> \"{}\"", a.prev_value, a.new_value)),
            None,
        ),
        enums::ChannelAdminLogEventAction::ChangeAbout(a) => (
            AdminLogCategory::Settings,
            "Updated description".into(),
            Some(format!("\"{}\" -> \"{}\"", a.prev_value, a.new_value)),
            None,
        ),
        enums::ChannelAdminLogEventAction::ChangeUsername(a) => (
            AdminLogCategory::Settings,
            "Updated public username".into(),
            Some(format!("@{} -> @{}", a.prev_value, a.new_value)),
            None,
        ),
        enums::ChannelAdminLogEventAction::ChangePhoto(_) => (
            AdminLogCategory::Settings,
            "Changed chat photo".into(),
            None,
            None,
        ),
        enums::ChannelAdminLogEventAction::ToggleInvites(a) => (
            AdminLogCategory::Settings,
            if a.new_value {
                "Enabled member invites"
            } else {
                "Disabled member invites"
            }
            .into(),
            None,
            None,
        ),
        enums::ChannelAdminLogEventAction::ToggleSignatures(a) => (
            AdminLogCategory::Settings,
            if a.new_value {
                "Enabled post signatures"
            } else {
                "Disabled post signatures"
            }
            .into(),
            None,
            None,
        ),
        enums::ChannelAdminLogEventAction::ToggleSignatureProfiles(a) => (
            AdminLogCategory::Settings,
            if a.new_value {
                "Enabled signature author profiles"
            } else {
                "Disabled signature author profiles"
            }
            .into(),
            None,
            None,
        ),
        enums::ChannelAdminLogEventAction::TogglePreHistoryHidden(a) => (
            AdminLogCategory::Settings,
            if a.new_value {
                "Hid chat history for new members"
            } else {
                "Made chat history visible for new members"
            }
            .into(),
            None,
            None,
        ),
        enums::ChannelAdminLogEventAction::ToggleNoForwards(a) => (
            AdminLogCategory::Settings,
            if a.new_value {
                "Enabled content protection"
            } else {
                "Disabled content protection"
            }
            .into(),
            None,
            None,
        ),
        enums::ChannelAdminLogEventAction::ToggleSlowMode(a) => (
            AdminLogCategory::Settings,
            format!("Changed slow mode ({}s -> {}s)", a.prev_value, a.new_value),
            None,
            None,
        ),
        enums::ChannelAdminLogEventAction::ToggleAntiSpam(a) => (
            AdminLogCategory::AntiSpam,
            if a.new_value {
                "Enabled Aggressive Anti-Spam"
            } else {
                "Disabled Aggressive Anti-Spam"
            }
            .into(),
            None,
            None,
        ),
        enums::ChannelAdminLogEventAction::DefaultBannedRights(_) => (
            AdminLogCategory::Settings,
            "Updated default member permissions".into(),
            None,
            None,
        ),
        enums::ChannelAdminLogEventAction::ChangeHistoryTtl(a) => (
            AdminLogCategory::Settings,
            format!(
                "Changed auto-delete timer ({}s -> {}s)",
                a.prev_value, a.new_value
            ),
            None,
            None,
        ),
        enums::ChannelAdminLogEventAction::UpdatePinned(a) => (
            AdminLogCategory::Message,
            "Updated pinned message".into(),
            message_excerpt(&a.message),
            None,
        ),
        enums::ChannelAdminLogEventAction::EditMessage(a) => (
            AdminLogCategory::Message,
            "Edited a message".into(),
            match (
                message_excerpt(&a.prev_message),
                message_excerpt(&a.new_message),
            ) {
                (Some(prev), Some(next)) => Some(format!("\"{prev}\" -> \"{next}\"")),
                (_, next) => next,
            },
            None,
        ),
        enums::ChannelAdminLogEventAction::DeleteMessage(a) => (
            AdminLogCategory::Message,
            "Deleted a message".into(),
            message_excerpt(&a.message),
            message_id(&a.message),
        ),
        enums::ChannelAdminLogEventAction::SendMessage(a) => (
            AdminLogCategory::Message,
            "Sent a message".into(),
            message_excerpt(&a.message),
            None,
        ),
        enums::ChannelAdminLogEventAction::StopPoll(a) => (
            AdminLogCategory::Message,
            "Stopped a poll".into(),
            message_excerpt(&a.message),
            None,
        ),
        enums::ChannelAdminLogEventAction::ParticipantJoin(_) => (
            AdminLogCategory::Membership,
            "Joined the chat".into(),
            None,
            None,
        ),
        enums::ChannelAdminLogEventAction::ParticipantLeave(_) => (
            AdminLogCategory::Membership,
            "Left the chat".into(),
            None,
            None,
        ),
        enums::ChannelAdminLogEventAction::ParticipantInvite(a) => {
            let target = participant_label(c, &a.participant);
            (
                AdminLogCategory::Membership,
                format!("Invited {target}"),
                None,
                None,
            )
        }
        enums::ChannelAdminLogEventAction::ParticipantJoinByInvite(_) => (
            AdminLogCategory::Membership,
            "Joined via invite link".into(),
            None,
            None,
        ),
        enums::ChannelAdminLogEventAction::ParticipantJoinByRequest(a) => {
            let (approver, _) = user_display(c, a.approved_by);
            (
                AdminLogCategory::Membership,
                "Joined via approved request".into(),
                Some(format!("Approved by {approver}")),
                None,
            )
        }
        enums::ChannelAdminLogEventAction::ParticipantToggleBan(a) => {
            let target = participant_label(c, &a.new_participant);
            let headline = match &a.new_participant {
                enums::ChannelParticipant::Banned(b) if b.left || b.banned_rights.view_messages => {
                    format!("Banned {target}")
                }
                enums::ChannelParticipant::Banned(_) => format!("Restricted {target}"),
                _ => format!("Lifted restrictions for {target}"),
            };
            (AdminLogCategory::Restriction, headline, None, None)
        }
        enums::ChannelAdminLogEventAction::ParticipantToggleAdmin(a) => {
            let target = participant_label(c, &a.new_participant);
            let headline = match &a.new_participant {
                enums::ChannelParticipant::Admin(_) | enums::ChannelParticipant::Creator(_) => {
                    format!("Updated admin rights for {target}")
                }
                _ => format!("Removed admin rights for {target}"),
            };
            (AdminLogCategory::Admin, headline, None, None)
        }
        enums::ChannelAdminLogEventAction::ParticipantEditRank(a) => {
            let (target, _) = user_display(c, a.user_id);
            (
                AdminLogCategory::Admin,
                format!("Changed member tag for {target}"),
                Some(format!("\"{}\" -> \"{}\"", a.prev_rank, a.new_rank)),
                None,
            )
        }
        enums::ChannelAdminLogEventAction::ExportedInviteRevoke(_) => (
            AdminLogCategory::InviteLinks,
            "Revoked an invite link".into(),
            None,
            None,
        ),
        enums::ChannelAdminLogEventAction::ExportedInviteDelete(_) => (
            AdminLogCategory::InviteLinks,
            "Deleted an invite link".into(),
            None,
            None,
        ),
        enums::ChannelAdminLogEventAction::ExportedInviteEdit(_) => (
            AdminLogCategory::InviteLinks,
            "Edited an invite link".into(),
            None,
            None,
        ),
        enums::ChannelAdminLogEventAction::ToggleForum(a) => (
            AdminLogCategory::Forums,
            if a.new_value {
                "Enabled forum topics"
            } else {
                "Disabled forum topics"
            }
            .into(),
            None,
            None,
        ),
        enums::ChannelAdminLogEventAction::CreateTopic(_) => (
            AdminLogCategory::Forums,
            "Created a forum topic".into(),
            None,
            None,
        ),
        enums::ChannelAdminLogEventAction::EditTopic(_) => (
            AdminLogCategory::Forums,
            "Edited a forum topic".into(),
            None,
            None,
        ),
        enums::ChannelAdminLogEventAction::DeleteTopic(_) => (
            AdminLogCategory::Forums,
            "Deleted a forum topic".into(),
            None,
            None,
        ),
        enums::ChannelAdminLogEventAction::PinTopic(_) => (
            AdminLogCategory::Forums,
            "Changed pinned forum topic".into(),
            None,
            None,
        ),
        enums::ChannelAdminLogEventAction::StartGroupCall(_) => (
            AdminLogCategory::Calls,
            "Started a group call".into(),
            None,
            None,
        ),
        enums::ChannelAdminLogEventAction::DiscardGroupCall(_) => (
            AdminLogCategory::Calls,
            "Ended a group call".into(),
            None,
            None,
        ),
        enums::ChannelAdminLogEventAction::ParticipantMute(_) => (
            AdminLogCategory::Calls,
            "Muted a call participant".into(),
            None,
            None,
        ),
        enums::ChannelAdminLogEventAction::ParticipantUnmute(_) => (
            AdminLogCategory::Calls,
            "Unmuted a call participant".into(),
            None,
            None,
        ),
        enums::ChannelAdminLogEventAction::ToggleGroupCallSetting(_)
        | enums::ChannelAdminLogEventAction::ParticipantVolume(_) => (
            AdminLogCategory::Calls,
            "Updated group call settings".into(),
            None,
            None,
        ),
        _ => (
            AdminLogCategory::Settings,
            "Updated group settings".into(),
            None,
            None,
        ),
    }
}

fn message_excerpt(msg: &enums::Message) -> Option<String> {
    match msg {
        enums::Message::Message(m) if !m.message.trim().is_empty() => Some(m.message.clone()),
        enums::Message::Message(m) => Some(format!("Message #{}", m.id)),
        enums::Message::Service(m) => Some(format!("Service event #{}", m.id)),
        enums::Message::Empty(_) => None,
    }
}

fn message_id(msg: &enums::Message) -> Option<i32> {
    match msg {
        enums::Message::Message(m) => Some(m.id),
        enums::Message::Service(m) => Some(m.id),
        enums::Message::Empty(m) => Some(m.id),
    }
}

fn participant_label(c: &TelegramClient, part: &enums::ChannelParticipant) -> String {
    let uid = match part {
        enums::ChannelParticipant::ChannelParticipant(p) => Some(p.user_id),
        enums::ChannelParticipant::Self_(p) => Some(p.user_id),
        enums::ChannelParticipant::Creator(p) => Some(p.user_id),
        enums::ChannelParticipant::Admin(p) => Some(p.user_id),
        enums::ChannelParticipant::Banned(p) => match &p.peer {
            enums::Peer::User(u) => Some(u.user_id),
            _ => None,
        },
        enums::ChannelParticipant::Left(p) => match &p.peer {
            enums::Peer::User(u) => Some(u.user_id),
            _ => None,
        },
    };
    uid.map_or_else(|| "a member".into(), |id| user_display(c, id).0)
}

fn register_actor(c: &mut TelegramClient, user_id: i64) {
    if c.admin_log.actors.iter().any(|a| a.user_id == user_id) {
        return;
    }
    let (name, username) = user_display(c, user_id);
    c.admin_log.actors.push(AdminLogActor {
        user_id,
        name,
        username,
    });
}

fn cache_users(c: &mut TelegramClient, users: &[enums::User]) {
    for user in users {
        if let enums::User::User(u) = user
            && let Some(hash) = u.access_hash
            && hash != 0
        {
            c.admin_log_user_cache.insert(u.id, hash);
        }
    }
}

fn resolve_input_user(c: &TelegramClient, user_id: i64) -> Option<enums::InputUser> {
    if c.session.user_id == Some(user_id) {
        return Some(enums::InputUser::Self_(types::InputUserSelf));
    }
    let access_hash = c
        .admin_log_user_cache
        .get(&user_id)
        .copied()
        .filter(|&h| h != 0)
        .or_else(|| {
            c.users
                .get(&user_id)
                .map(|u| u.access_hash)
                .filter(|&h| h != 0)
        })?;
    Some(enums::InputUser::InputUser(types::InputUser {
        user_id,
        access_hash,
    }))
}

fn user_display(c: &TelegramClient, user_id: i64) -> (String, Option<String>) {
    c.users.get(&user_id).map_or_else(
        || (format!("User {user_id}"), None),
        |u| {
            let full = format!("{} {}", u.first_name, u.last_name)
                .trim()
                .to_owned();
            let name = if full.is_empty() {
                u.username
                    .as_deref()
                    .map_or_else(|| format!("User {user_id}"), |n| format!("@{n}"))
            } else {
                full
            };
            (name, u.username.clone())
        },
    )
}

fn has_pending_loads(pending: &HashMap<i64, PendingRpc>, chat: ChatId, generation: u64) -> bool {
    pending.values().any(|p| {
        matches!(
            p,
            PendingRpc::GetAdminLogFull {
                chat: target,
                generation: g
            } if *target == chat && *g == generation
        ) || matches!(
            p,
            PendingRpc::GetAdminLog(q) if q.chat == chat && q.generation == generation
        )
    })
}

fn has_pending_mutations(pending: &HashMap<i64, PendingRpc>, chat: ChatId) -> bool {
    pending.values().any(|p| {
        matches!(
            p,
            PendingRpc::ToggleAntiSpam { chat: target, .. }
                | PendingRpc::ReportAntiSpamFalsePositive { chat: target, .. }
                if *target == chat
        )
    })
}
