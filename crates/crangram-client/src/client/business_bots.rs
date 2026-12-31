//! The account owner reviews current access before revoking a business connection.
use std::{collections::HashSet, sync::Arc};

use crangram_tl::{
    TlDeserialize, TlFunction,
    api::{enums, functions::account, types},
};

use super::{PendingRpc, TelegramClient, sync, tracked_rpc};
use crate::{AuthStage, BusinessBot, BusinessBotsStatus as Status, DirtySlices};

fn publish(c: &mut TelegramClient, status: Status) {
    c.self_extended_profile.business_bots.status = status;
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

fn busy(c: &TelegramClient) -> bool {
    matches!(
        c.self_extended_profile.business_bots.status,
        Status::Loading | Status::Disconnecting
    )
}

fn begin(c: &mut TelegramClient, request: &impl TlFunction, status: Status) {
    if !matches!(c.auth_stage, AuthStage::Authorized) || !c.app_lock.admits_content() {
        return;
    }
    c.business_bots_seq = c.business_bots_seq.wrapping_add(1);
    let reply = PendingRpc::BusinessBots(c.business_bots_seq);
    if c.link.is_ready() && tracked_rpc(&mut c.link, &mut c.pending_rpcs, request, reply).is_ok() {
        publish(c, status);
    } else {
        publish(c, Status::RefreshRequired);
    }
}

pub(super) fn load(c: &mut TelegramClient) {
    if !busy(c) {
        begin(c, &account::GetConnectedBots, Status::Loading);
    }
}

pub(super) fn revoke(c: &mut TelegramClient, bot: i64, revision: u64) {
    let current = &c.self_extended_profile.business_bots;
    if current.status != Status::Ready
        || current.revision != revision
        || !current
            .entries
            .iter()
            .any(|b| b.id == bot && b.can_disconnect)
    {
        return;
    }
    let Some(user) = c.input_user_for(bot) else {
        return publish(c, Status::RefreshRequired);
    };
    begin(
        c,
        &account::UpdateConnectedBot {
            deleted: true,
            rights: None,
            bot: user,
            recipients: types::InputBusinessBotRecipients {
                existing_chats: false,
                new_chats: false,
                contacts: false,
                non_contacts: false,
                exclude_selected: false,
                users: None,
                exclude_users: None,
            },
        },
        Status::Disconnecting,
    );
}

pub(super) fn label(c: &TelegramClient, id: i64) -> String {
    let Some(user) = c.users.get(&id) else {
        return "Unknown account".into();
    };
    let name = user.display_name();
    match user.username.as_deref() {
        Some(handle) if !handle.is_empty() && handle != name => format!("{name} (@{handle})"),
        _ => name,
    }
}

fn audience(c: &TelegramClient, r: types::BusinessBotRecipients) -> String {
    let mut selected: Vec<String> = [
        (r.existing_chats, "existing chats"),
        (r.new_chats, "new chats"),
        (r.contacts, "contacts"),
        (r.non_contacts, "non-contacts"),
    ]
    .into_iter()
    .filter(|(yes, _)| *yes)
    .map(|(_, s)| s.to_owned())
    .collect();
    let names = |list: Option<Vec<i64>>| list.into_iter().flatten().map(|id| label(c, id));
    selected.extend(names(r.users));
    let exceptions = names(r.exclude_users);
    if r.exclude_selected {
        selected.extend(exceptions);
        if selected.is_empty() {
            "All private chats".into()
        } else {
            format!("All private chats except {}", selected.join(", "))
        }
    } else if selected.is_empty() {
        "No private chats".into()
    } else {
        let mut parts = vec![selected.join(", ")];
        let except = exceptions.collect::<Vec<_>>();
        if !except.is_empty() {
            parts.push(except.join(", "));
        }
        parts.join(" except ")
    }
}

fn permissions(r: types::BusinessBotRights) -> Vec<&'static str> {
    [
        (
            r.reply,
            "Send and edit replies within 24 hours of an incoming message",
        ),
        (r.read_messages, "Mark messages as read"),
        (r.delete_sent_messages, "Delete the bot’s messages"),
        (r.delete_received_messages, "Delete incoming messages"),
        (r.edit_name, "Change your name"),
        (r.edit_bio, "Change your bio"),
        (r.edit_profile_photo, "Change your profile photo"),
        (r.edit_username, "Change your username"),
        (r.view_gifts, "View gifts and Stars balance"),
        (r.sell_gifts, "Convert gifts to Stars"),
        (r.change_gift_settings, "Change gift privacy"),
        (r.transfer_and_upgrade_gifts, "Transfer and upgrade gifts"),
        (r.transfer_stars, "Transfer or spend your Stars"),
        (r.manage_stories, "Post, edit or delete stories"),
    ]
    .into_iter()
    .filter_map(|(allowed, label)| allowed.then_some(label))
    .collect()
}

pub(super) fn failed(c: &mut TelegramClient, seq: u64) {
    if seq == c.business_bots_seq && busy(c) {
        publish(c, Status::RefreshRequired);
    }
}

pub(super) fn receive(c: &mut TelegramClient, seq: u64, body: &[u8], now_ms: u64) {
    if seq != c.business_bots_seq || !busy(c) {
        return;
    }
    if c.self_extended_profile.business_bots.status == Status::Disconnecting {
        let Ok(updates) = enums::Updates::from_bytes(body) else {
            return failed(c, seq);
        };
        sync::process_updates(c, updates, now_ms);
        // Only a new account list can verify which bots retain access.
        return begin(c, &account::GetConnectedBots, Status::Loading);
    }
    let Ok(list) = types::account::ConnectedBots::from_bytes(body) else {
        return failed(c, seq);
    };
    let mut seen = HashSet::new();
    if list
        .connected_bots
        .iter()
        .any(|b| b.bot_id <= 0 || !seen.insert(b.bot_id))
    {
        return failed(c, seq);
    }
    sync::ingest_users_chats(c, &list.users, &[]);
    let entries = list
        .connected_bots
        .into_iter()
        .map(|b| {
            let id = b.bot_id;
            BusinessBot {
                id,
                name: label(c, id),
                audience: audience(c, b.recipients),
                permissions: permissions(b.rights),
                can_disconnect: c.users.get(&id).is_some_and(|u| u.is_bot && !u.is_self)
                    && c.input_user_for(id).is_some(),
            }
        })
        .collect();
    let bots = &mut c.self_extended_profile.business_bots;
    bots.entries = Arc::new(entries);
    bots.revision = seq;
    publish(c, Status::Ready);
}
