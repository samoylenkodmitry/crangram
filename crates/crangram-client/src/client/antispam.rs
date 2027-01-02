//! Native Telegram anti-spam configuration shared by the log and the administrator list.
use crangram_tl::{
    TlDeserialize,
    api::{
        enums::{JsonValue, help::AppConfig},
        functions, types,
    },
};

use super::{PendingRpc, TelegramClient, tracked_rpc};
use crate::{ChatId, DirtySlices};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AntiSpamSetting {
    Disabled,
    Enabled,
}

impl From<bool> for AntiSpamSetting {
    fn from(enabled: bool) -> Self {
        if enabled {
            Self::Enabled
        } else {
            Self::Disabled
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Request {
    Log { chat: ChatId, generation: u64 },
    Administrators { chat: ChatId, generation: u64 },
}

pub(super) fn load(c: &mut TelegramClient, target: Request) {
    // Missing optional configuration must not block the log or the participant pages.
    let _ = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &functions::help::GetAppConfig { hash: 0 },
        PendingRpc::AntiSpamConfig(target),
    );
}

pub(super) fn observe(c: &mut TelegramClient, chat: ChatId, setting: AntiSpamSetting) {
    if c.group_moderation.chat != Some(chat) {
        return;
    }
    c.moderation_antispam_generation = c.moderation_antispam_generation.wrapping_add(1);
    c.group_moderation.antispam_user_id = None;
    if setting == AntiSpamSetting::Enabled && !c.group_moderation.is_broadcast {
        if c.admin_log.chat == Some(chat) && c.admin_log.antispam_user_id.is_some() {
            c.group_moderation.antispam_user_id = c.admin_log.antispam_user_id;
        } else {
            let generation = c.moderation_antispam_generation;
            load(c, Request::Administrators { chat, generation });
        }
    }
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

fn bot_id(fields: &[types::JsonObjectValue]) -> Option<i64> {
    let mut ids = fields
        .iter()
        .filter(|field| field.key == "telegram_antispam_user_id");
    let JsonValue::JsonString(id) = &ids.next()?.value else {
        return None;
    };
    if ids.next().is_some() {
        return None;
    }
    id.value.parse::<i64>().ok().filter(|id| *id > 0)
}

pub(super) fn finish(c: &mut TelegramClient, request: Request, body: &[u8]) {
    let Ok(AppConfig::AppConfig(config)) = AppConfig::from_bytes(body) else {
        return;
    };
    let JsonValue::JsonObject(object) = config.config else {
        return;
    };
    match request {
        Request::Log { chat, generation }
            if generation == c.admin_log_load_gen && c.admin_log.chat == Some(chat) =>
        {
            c.admin_log.antispam_user_id = bot_id(&object.value);
            c.admin_log.antispam_group_size_min =
                crate::account_limits::quota(&object.value, "telegram_antispam_group_size_min");
        }
        Request::Administrators { chat, generation }
            if generation == c.moderation_antispam_generation
                && c.group_moderation.chat == Some(chat)
                && !c.group_moderation.is_broadcast =>
        {
            c.group_moderation.antispam_user_id = bot_id(&object.value);
        }
        _ => return,
    }
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}
