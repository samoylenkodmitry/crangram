// Client orchestration for delegated bot management, bot-to-bot permissions, guest bot
// attributions, and automated group guard-bot moderation (L1128-L1131).

use crangram_tl::{
    api::{enums, functions, types},
    wire::{TlDeserialize, TlReader},
};

use super::{PendingRpc, TelegramClient, sync};
use crate::{
    AssignGuardBotRequest, BotSettingToggle, BotTokenAction, CreateDelegatedBotRequest,
    GuardJoinPolicy, GuestBotCandidate, GuestBotReplyAttribution, ManagedBotItem,
    UpdateBotPermissionsRequest, UpdateBotProfileRequest,
    bot_management::validate_bot_username,
    model::{ChatId, DirtySlices},
    updates::peer_to_chat_id,
};

const MAX_GUEST_REPLY_ATTRIBUTIONS: usize = 256;

pub(crate) fn record_special_bot_user(c: &mut TelegramClient, user: &crate::updates::UserRecord) {
    if !user.is_bot {
        return;
    }
    if !(user.bot_guestchat || user.bot_guard) {
        return;
    }
    let Some(ref uname) = user.username else {
        return;
    };
    let entry = GuestBotCandidate {
        bot_id: user.id,
        name: user.display_name(),
        username: uname.clone(),
        is_guard: user.bot_guard,
    };
    if let Some(existing) = c
        .bot_management
        .known_special_bots
        .iter_mut()
        .find(|b| b.bot_id == user.id)
    {
        *existing = entry;
    } else {
        c.bot_management.known_special_bots.push(entry);
    }
}

pub(crate) fn record_guest_bot_message(
    c: &mut TelegramClient,
    chat: ChatId,
    message_id: i64,
    via_peer: Option<&enums::Peer>,
) {
    let Some(peer) = via_peer else {
        return;
    };
    let guest_bot_peer = peer_to_chat_id(peer);
    let label = match guest_bot_peer {
        ChatId::User(uid) => c
            .users
            .get(&uid)
            .and_then(|u| u.username.as_deref().map(|s| format!("@{s}")))
            .or_else(|| {
                c.users
                    .get(&uid)
                    .map(crate::updates::UserRecord::display_name)
            })
            .unwrap_or_else(|| format!("Guest Bot #{uid}")),
        _ => "Guest Bot".to_owned(),
    };
    let item = GuestBotReplyAttribution {
        chat,
        message_id,
        guest_bot_peer,
        label,
    };
    if let Some(existing) = c
        .bot_management
        .guest_replies
        .iter_mut()
        .find(|r| r.chat == chat && r.message_id == message_id)
    {
        *existing = item;
    } else {
        if c.bot_management.guest_replies.len() >= MAX_GUEST_REPLY_ATTRIBUTIONS {
            c.bot_management.guest_replies.remove(0);
        }
        c.bot_management.guest_replies.push(item);
    }
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn handle_open_bot_management(c: &mut TelegramClient) {
    c.bot_management.open = true;
    c.bot_management.error = None;
    c.bot_management.status_message = None;
    handle_load_managed_bots(c);
}

pub(crate) fn handle_close_bot_management(c: &mut TelegramClient) {
    if c.bot_management.open {
        c.bot_management.open = false;
        for bot in &mut c.bot_management.bots {
            bot.token_revealed = false;
        }
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
    }
}

pub(crate) fn handle_load_managed_bots(c: &mut TelegramClient) {
    c.bot_management.loading = true;
    c.bot_management.error = None;
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
    let req = functions::bots::GetAdminedBots;
    c.send_rpc_tracked(&req, PendingRpc::GetAdminedBots);
}

pub(crate) fn handle_create_delegated_bot(
    c: &mut TelegramClient,
    request: CreateDelegatedBotRequest,
) {
    c.bot_management.error = None;
    let name = request.name.trim().to_owned();
    if name.is_empty() {
        c.bot_management.error = Some("Enter a display name for the delegated bot.".into());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        return;
    }
    let username = match validate_bot_username(&request.username) {
        Ok(valid) => valid,
        Err(reason) => {
            c.bot_management.error = Some(reason);
            c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
            return;
        }
    };
    let manager_id = request
        .manager_user_id
        .and_then(|uid| resolve_input_user(c, uid))
        .unwrap_or(enums::InputUser::Self_(types::InputUserSelf));
    c.bot_management.busy = true;
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
    let req = functions::bots::CreateBot {
        via_deeplink: false,
        name,
        username,
        manager_id,
    };
    c.send_rpc_tracked(&req, PendingRpc::CreateDelegatedBot);
}

pub(crate) fn handle_update_bot_profile(c: &mut TelegramClient, request: UpdateBotProfileRequest) {
    c.bot_management.error = None;
    let Some(bot) = resolve_input_user(c, request.bot_id) else {
        c.bot_management.error = Some("Unable to resolve managed bot user.".into());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        return;
    };
    let name = request.name.trim().to_owned();
    let about = request.about.trim().to_owned();
    let description = request.description.trim().to_owned();
    if name.is_empty() {
        c.bot_management.error = Some("Bot name cannot be empty.".into());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        return;
    }
    c.bot_management.busy = true;
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
    let req = functions::bots::SetBotInfo {
        bot: Some(bot),
        lang_code: String::new(),
        name: Some(name.clone()),
        about: Some(about.clone()),
        description: Some(description.clone()),
    };
    c.send_rpc_tracked(
        &req,
        PendingRpc::SetBotInfo {
            bot_id: request.bot_id,
            name,
            about,
            description,
        },
    );
}

pub(crate) fn handle_update_bot_permissions(
    c: &mut TelegramClient,
    request: UpdateBotPermissionsRequest,
) {
    c.bot_management.error = None;
    let Some(bot) = resolve_input_user(c, request.bot_id) else {
        c.bot_management.error = Some("Unable to resolve managed bot user.".into());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        return;
    };
    c.bot_management.busy = true;
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
    let req = functions::bots::SetBotSettings {
        bot: Some(bot),
        inline_mode: None,
        inline_placeholder: None,
        inline_geo: None,
        inline_feedback: None,
        nochats: None,
        chat_history: None,
        business: None,
        can_manage_bots: request.can_manage_bots.map(BotSettingToggle::as_bool),
        guestchat: request.guest_chat.map(BotSettingToggle::as_bool),
        guard: request.guard.map(BotSettingToggle::as_bool),
        forum_view: None,
        forum_can_manage_topics: None,
        forum_sidebar: None,
        bot_to_bot_communication_mode: request.bot_to_bot.map(BotSettingToggle::as_bool),
        callback_mode: None,
    };
    c.send_rpc_tracked(
        &req,
        PendingRpc::SetBotSettings {
            bot_id: request.bot_id,
            bot_to_bot: request.bot_to_bot,
        },
    );
}

pub(crate) fn handle_manage_bot_token(c: &mut TelegramClient, bot_id: i64, action: BotTokenAction) {
    c.bot_management.error = None;
    let Some(bot) = resolve_input_user(c, bot_id) else {
        c.bot_management.error = Some("Unable to resolve managed bot user.".into());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        return;
    };
    c.bot_management.busy = true;
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
    let req = functions::bots::ExportBotToken {
        bot,
        revoke: matches!(action, BotTokenAction::RevokeAndRotate),
    };
    c.send_rpc_tracked(&req, PendingRpc::ExportBotToken { bot_id, action });
}

pub(crate) fn handle_hide_bot_token(c: &mut TelegramClient, bot_id: i64) {
    if let Some(bot) = c
        .bot_management
        .bots
        .iter_mut()
        .find(|b| b.bot_id == bot_id)
    {
        bot.token_revealed = false;
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
    }
}

pub(crate) fn handle_assign_guard_bot(c: &mut TelegramClient, request: AssignGuardBotRequest) {
    let ChatId::Channel(cid) = request.chat else {
        c.group_moderation.error =
            Some("Automated guard bots are supported in supergroups and channels.".into());
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
        return;
    };
    let Some(channel) = c.input_channel_for(cid) else {
        c.group_moderation.error = Some(crate::updates::CHANNEL_UNAVAILABLE.into());
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
        return;
    };
    let guard_bot = match request.guard_bot_id {
        Some(bot_id) => match resolve_input_user(c, bot_id) {
            Some(u) => Some(u),
            None => {
                c.group_moderation.error =
                    Some("Unable to resolve automated moderator bot account.".into());
                c.mark_dirty_slices(DirtySlices::CHAT_INFO);
                return;
            }
        },
        None => None,
    };
    let enabled = !matches!(request.policy, GuardJoinPolicy::Disabled);
    let apply_to_invites = matches!(request.policy, GuardJoinPolicy::RequireApprovalOnInvites);
    c.group_moderation.busy = true;
    c.group_moderation.error = None;
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
    let req = functions::channels::ToggleJoinRequest {
        apply_to_invites,
        channel,
        enabled,
        guard_bot,
    };
    c.send_rpc_tracked(
        &req,
        PendingRpc::AssignGuardBot {
            chat: request.chat,
            policy: request.policy,
            guard_bot_id: if enabled { request.guard_bot_id } else { None },
        },
    );
}

pub(crate) fn on_admined_bots_result(c: &mut TelegramClient, body: &[u8]) {
    c.bot_management.loading = false;
    let mut r = TlReader::new(body);
    match Vec::<enums::User>::deserialize_boxed(&mut r) {
        Ok(users) => {
            sync::ingest_users_chats(c, &users, &[]);
            let existing_b2b: Vec<(i64, bool, String, String, Option<String>)> = c
                .bot_management
                .bots
                .iter()
                .map(|b| {
                    (
                        b.bot_id,
                        b.bot_to_bot_enabled,
                        b.about.clone(),
                        b.description.clone(),
                        b.exported_token.clone(),
                    )
                })
                .collect();
            let mut items = Vec::with_capacity(users.len());
            for u in &users {
                if let Some(mut item) = managed_bot_from_tl(u) {
                    if let Some((_, b2b, about, desc, tok)) =
                        existing_b2b.iter().find(|(id, ..)| *id == item.bot_id)
                    {
                        item.bot_to_bot_enabled = *b2b;
                        item.about.clone_from(about);
                        item.description.clone_from(desc);
                        item.exported_token.clone_from(tok);
                    }
                    items.push(item);
                }
            }
            c.bot_management.bots = items;
            c.bot_management.status_message = Some(format!(
                "Loaded {} managed bot(s)",
                c.bot_management.bots.len()
            ));
        }
        Err(err) => {
            c.bot_management.error = Some(format!("Failed to decode managed bots: {err}"));
        }
    }
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn on_create_bot_result(c: &mut TelegramClient, body: &[u8]) {
    c.bot_management.busy = false;
    let mut r = TlReader::new(body);
    match enums::User::deserialize_boxed(&mut r) {
        Ok(user) => {
            sync::ingest_users_chats(c, std::slice::from_ref(&user), &[]);
            if let Some(item) = managed_bot_from_tl(&user) {
                let title = item.name.clone();
                c.bot_management.bots.retain(|b| b.bot_id != item.bot_id);
                c.bot_management.bots.insert(0, item);
                c.bot_management.status_message = Some(format!("Created delegated bot: {title}"));
            }
        }
        Err(err) => {
            c.bot_management.error = Some(format!("Failed to decode created bot: {err}"));
        }
    }
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn on_set_bot_info_result(
    c: &mut TelegramClient,
    bot_id: i64,
    name: String,
    about: String,
    description: String,
) {
    c.bot_management.busy = false;
    if let Some(bot) = c
        .bot_management
        .bots
        .iter_mut()
        .find(|b| b.bot_id == bot_id)
    {
        bot.name = name;
        bot.about = about;
        bot.description = description;
    }
    c.bot_management.status_message = Some("Saved bot profile details".into());
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn on_set_bot_settings_result(
    c: &mut TelegramClient,
    bot_id: i64,
    bot_to_bot: Option<BotSettingToggle>,
    body: &[u8],
) {
    c.bot_management.busy = false;
    let mut r = TlReader::new(body);
    if let Ok(user) = enums::User::deserialize_boxed(&mut r) {
        sync::ingest_users_chats(c, std::slice::from_ref(&user), &[]);
        if let Some(updated) = managed_bot_from_tl(&user) {
            if let Some(existing) = c
                .bot_management
                .bots
                .iter_mut()
                .find(|b| b.bot_id == bot_id)
            {
                existing.name = updated.name;
                existing.username = updated.username;
                existing.guest_chat_enabled = updated.guest_chat_enabled;
                existing.can_manage_bots = updated.can_manage_bots;
                existing.guard_enabled = updated.guard_enabled;
                if let Some(toggle) = bot_to_bot {
                    existing.bot_to_bot_enabled = toggle.as_bool();
                }
            } else {
                let mut item = updated;
                if let Some(toggle) = bot_to_bot {
                    item.bot_to_bot_enabled = toggle.as_bool();
                }
                c.bot_management.bots.push(item);
            }
        }
    } else if let Some(toggle) = bot_to_bot
        && let Some(existing) = c
            .bot_management
            .bots
            .iter_mut()
            .find(|b| b.bot_id == bot_id)
    {
        existing.bot_to_bot_enabled = toggle.as_bool();
    }
    c.bot_management.status_message = Some(match bot_to_bot {
        Some(BotSettingToggle::Allow) => {
            "Bot-to-bot communication enabled (exchanges remain visible in shared chats)".into()
        }
        Some(BotSettingToggle::Deny) => "Bot-to-bot communication disabled".into(),
        None => "Updated bot permissions".into(),
    });
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn on_export_bot_token_result(
    c: &mut TelegramClient,
    bot_id: i64,
    action: BotTokenAction,
    body: &[u8],
) {
    c.bot_management.busy = false;
    let mut r = TlReader::new(body);
    match types::bots::ExportedBotToken::deserialize_boxed(&mut r) {
        Ok(exported) => {
            if let Some(bot) = c
                .bot_management
                .bots
                .iter_mut()
                .find(|b| b.bot_id == bot_id)
            {
                bot.exported_token = Some(exported.token);
                bot.token_revealed = matches!(action, BotTokenAction::Reveal);
            }
            c.bot_management.status_message = Some(match action {
                BotTokenAction::Reveal => "Revealed active bot token".into(),
                BotTokenAction::RevokeAndRotate => {
                    "Revoked previous token and issued a new masked token".into()
                }
            });
        }
        Err(err) => {
            c.bot_management.error = Some(format!("Failed to decode bot token: {err}"));
        }
    }
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn on_assign_guard_bot_result(
    c: &mut TelegramClient,
    chat: ChatId,
    policy: GuardJoinPolicy,
    guard_bot_id: Option<i64>,
    body: &[u8],
    now_ms: u64,
) {
    sync::handle_updates_bytes(c, body, now_ms);
    if c.group_moderation.chat == Some(chat) {
        c.group_moderation.busy = false;
        c.group_moderation.guard_policy = policy;
        c.group_moderation.guard_bot_id = guard_bot_id;
        c.group_moderation.guard_bot_name = guard_bot_id.map(|id| resolve_bot_label(c, id));
        c.group_moderation.status_message = Some(match guard_bot_id {
            Some(id) => format!("Assigned automated moderator {}", resolve_bot_label(c, id)),
            None => "Cleared automated group moderator".into(),
        });
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
    }
}

pub(crate) fn on_rpc_error(c: &mut TelegramClient, message: &str) {
    c.bot_management.loading = false;
    c.bot_management.busy = false;
    c.bot_management.error = Some(message.to_owned());
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn on_guard_bot_error(c: &mut TelegramClient, chat: ChatId, message: &str) {
    if c.group_moderation.chat == Some(chat) {
        c.group_moderation.busy = false;
        c.group_moderation.error = Some(message.to_owned());
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
    }
}

pub(crate) fn clear_on_disconnect(c: &mut TelegramClient) {
    if c.bot_management.loading || c.bot_management.busy {
        c.bot_management.loading = false;
        c.bot_management.busy = false;
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
    }
}

pub(crate) fn clear_on_auth_reset(c: &mut TelegramClient) {
    c.bot_management = crate::BotManagementState::default();
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn resolve_bot_label(c: &TelegramClient, bot_id: i64) -> String {
    if let Some(u) = c.users.get(&bot_id) {
        return match u.username.as_deref() {
            Some(handle) => format!("{} (@{handle})", u.display_name()),
            None => u.display_name(),
        };
    }
    if let Some(b) = c.bot_management.bots.iter().find(|b| b.bot_id == bot_id) {
        return match b.username.as_deref() {
            Some(handle) => format!("{} (@{handle})", b.name),
            None => b.name.clone(),
        };
    }
    format!("Bot #{bot_id}")
}

fn managed_bot_from_tl(user: &enums::User) -> Option<ManagedBotItem> {
    let enums::User::User(u) = user else {
        return None;
    };
    let mut name = u.first_name.clone().unwrap_or_default();
    if let Some(last) = u.last_name.as_deref().filter(|s| !s.is_empty()) {
        if !name.is_empty() {
            name.push(' ');
        }
        name.push_str(last);
    }
    if name.trim().is_empty() {
        name = u
            .username
            .clone()
            .unwrap_or_else(|| format!("Bot #{}", u.id));
    }
    Some(ManagedBotItem {
        bot_id: u.id,
        access_hash: u.access_hash.unwrap_or(0),
        name,
        username: u.username.clone(),
        ownership_label: if u.bot_can_manage_bots {
            "Delegated Manager Bot".to_owned()
        } else {
            "Owned / Admined Bot".to_owned()
        },
        guest_chat_enabled: u.bot_guestchat,
        bot_to_bot_enabled: false,
        can_manage_bots: u.bot_can_manage_bots,
        guard_enabled: u.bot_guard,
        about: String::new(),
        description: String::new(),
        exported_token: None,
        token_revealed: false,
    })
}

fn resolve_input_user(c: &TelegramClient, user_id: i64) -> Option<enums::InputUser> {
    if let Some(u) = c.users.get(&user_id) {
        return Some(enums::InputUser::InputUser(types::InputUser {
            user_id,
            access_hash: u.access_hash,
        }));
    }
    if let Some(b) = c.bot_management.bots.iter().find(|b| b.bot_id == user_id) {
        return Some(enums::InputUser::InputUser(types::InputUser {
            user_id,
            access_hash: b.access_hash,
        }));
    }
    None
}
