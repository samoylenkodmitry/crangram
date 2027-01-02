//! Telegram supplies a personal deadline. The group's interval alone says
//! nothing about the current member's exemptions or their last accepted send.

use std::collections::HashMap;

use crangram_mtproto::RpcErrorInfo;
use crangram_tl::api::types;
use cranpose_services::unix_time_ms;

use super::TelegramClient;
use crate::{ChatId, DirtySlices};

#[derive(Default)]
pub(super) struct SlowMode {
    deadlines: HashMap<ChatId, u64>,
}

impl SlowMode {
    pub(super) fn next_expiry(&self) -> Option<u64> {
        self.deadlines.values().copied().min()
    }
}

impl TelegramClient {
    /// Earliest known immediate send time for this account in a supergroup, in Unix milliseconds.
    #[must_use]
    pub fn slow_mode_until_ms(&self, chat: ChatId) -> Option<u64> {
        self.slow_mode
            .deadlines
            .get(&chat)
            .copied()
            .filter(|&at| at > unix_time_ms())
    }
}

fn set(c: &mut TelegramClient, chat: ChatId, deadline: Option<u64>) {
    let previous = match deadline {
        Some(at) => c.slow_mode.deadlines.insert(chat, at),
        None => c.slow_mode.deadlines.remove(&chat),
    };
    if previous != deadline && c.active_chat == Some(chat) {
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
}

// Ask Telegram for the member's deadline on entry or a confirmed send.
// A simultaneous reaction catalog request shares the full-channel read.
pub(super) fn refresh(c: &mut TelegramClient, chat: ChatId) {
    if c.active_chat == Some(chat)
        && let ChatId::Channel(id) = chat
        && c.chats
            .get(&id)
            .is_some_and(|row| row.is_megagroup && row.slow_mode_enabled)
        && let Some(channel) = c.input_channel_for(id)
    {
        super::chat_info::load_channel_metadata(c, id, channel);
    }
}

pub(super) fn observe(c: &mut TelegramClient, chat: ChatId, full: &types::ChannelFull) {
    if chat != ChatId::Channel(full.id) {
        return;
    }
    let at = full
        .slowmode_next_send_date
        .and_then(|date| u64::try_from(date).ok())
        .map(|date| date * 1000)
        .filter(|&at| at > unix_time_ms());
    let enabled = full.slowmode_seconds.is_some_and(|seconds| seconds > 0);
    if let Some(row) = c.chats.get_mut(&full.id) {
        row.slow_mode_enabled = enabled;
    }
    set(c, chat, at);
}

pub(super) fn changed(c: &mut TelegramClient, chat: ChatId, seconds: i32) {
    if let ChatId::Channel(id) = chat
        && let Some(row) = c.chats.get_mut(&id)
    {
        row.slow_mode_enabled = seconds > 0;
    }
    if seconds == 0 {
        set(c, chat, None);
    }
}

pub(super) fn rejected(c: &mut TelegramClient, chat: ChatId, error: &RpcErrorInfo) {
    if matches!(chat, ChatId::Channel(_))
        && let Some(seconds) = error.slow_mode_wait_secs()
    {
        let at = unix_time_ms().saturating_add(u64::from(seconds) * 1000);
        set(c, chat, Some(at));
    }
}

pub(super) fn expire(c: &mut TelegramClient, now_ms: u64) {
    let active = c.active_chat;
    let mut changed = false;
    c.slow_mode.deadlines.retain(|&chat, at| {
        let expired = *at <= now_ms;
        changed |= expired && active == Some(chat);
        !expired
    });
    if changed {
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
}

pub(super) fn restriction(c: &TelegramClient, chat: ChatId) -> Option<String> {
    let deadline = c.slow_mode_until_ms(chat)?;
    let time = c.localization.format_local_deadline(deadline);
    Some(format!("Slow mode. Try again at {time}."))
}

pub(super) fn reject(c: &mut TelegramClient, chat: ChatId) -> bool {
    let Some(reason) = restriction(c, chat) else {
        return false;
    };
    c.status_banner = Some(reason);
    c.mark_dirty_slices(DirtySlices::BANNER);
    true
}
