//! Account-owned business connections and explicit permission grants.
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
        Status::Loading | Status::Disconnecting | Status::Finding | Status::Connecting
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

fn audience(c: &TelegramClient, r: &types::BusinessBotRecipients) -> String {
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
    selected.extend(r.users.iter().flatten().map(|&id| label(c, id)));
    let exceptions = r.exclude_users.iter().flatten().map(|&id| label(c, id));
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

pub(super) fn failed(c: &mut TelegramClient, seq: u64) {
    if seq == c.business_bots_seq && busy(c) {
        publish(c, Status::RefreshRequired);
    }
}

pub(super) fn receive(c: &mut TelegramClient, seq: u64, body: &[u8], now_ms: u64) {
    if seq != c.business_bots_seq || !busy(c) {
        return;
    }
    let status = c.self_extended_profile.business_bots.status;
    if status == Status::Finding {
        return resolved(c, seq, body);
    }
    if matches!(status, Status::Disconnecting | Status::Connecting) {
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
            let r = b.recipients;
            let audience = audience(c, &r);
            let permissions = crate::BusinessBotPermission::selected(&b.rights);
            BusinessBot {
                id,
                name: label(c, id),
                audience,
                permissions: permissions.iter().map(|right| right.label()).collect(),
                grant: crate::BusinessBotGrant {
                    bot: id,
                    revision: seq,
                    audience: crate::BusinessAudience {
                        existing_chats: r.existing_chats,
                        new_chats: r.new_chats,
                        contacts: r.contacts,
                        non_contacts: r.non_contacts,
                        exclude_selected: r.exclude_selected,
                        users: r.users.unwrap_or_default(),
                    },
                    permissions,
                },
                exceptions: r
                    .exclude_users
                    .into_iter()
                    .flatten()
                    .map(|user| (user, label(c, user)))
                    .collect(),
                can_disconnect: c.users.get(&id).is_some_and(|u| u.is_bot && !u.is_self)
                    && c.input_user_for(id).is_some(),
            }
        })
        .collect();
    let bots = &mut c.self_extended_profile.business_bots;
    bots.candidate = None;
    bots.entries = Arc::new(entries);
    bots.revision = seq;
    publish(c, Status::Ready);
}

pub(super) fn find(c: &mut TelegramClient, username: &str, revision: u64) {
    let list = &c.self_extended_profile.business_bots;
    if !matches!(list.status, Status::Ready | Status::Unavailable)
        || list.revision != revision
        || !list.entries.is_empty()
    {
        return;
    }
    let name = username.trim();
    let username = name.strip_prefix('@').unwrap_or(name);
    if username.is_empty()
        || !username
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_')
    {
        return publish(c, Status::Unavailable);
    }
    begin(
        c,
        &crangram_tl::api::functions::contacts::ResolveUsername {
            username: username.to_owned(),
            referer: None,
        },
        Status::Finding,
    );
}

fn resolved(c: &mut TelegramClient, seq: u64, body: &[u8]) {
    let Ok(peer) = types::contacts::ResolvedPeer::from_bytes(body) else {
        return publish(c, Status::Unavailable);
    };
    let enums::Peer::User(user) = peer.peer else {
        return publish(c, Status::Unavailable);
    };
    let id = user.user_id;
    let eligible=peer.users.iter().any(|candidate|matches!(candidate,
        enums::User::User(u) if u.id==id && u.bot && u.bot_business && !u.deleted && !u.min && !u.self_ && u.access_hash.is_some_and(|h|h!=0)
    ));
    if !eligible {
        return publish(c, Status::Unavailable);
    }
    sync::ingest_users_chats(c, &peer.users, &[]);
    let candidate = crate::BusinessBotCandidate {
        id,
        name: label(c, id),
    };
    let list = &mut c.self_extended_profile.business_bots;
    list.revision = seq;
    list.candidate = Some(candidate);
    publish(c, Status::Ready);
}

pub(super) fn connect(c: &mut TelegramClient, grant: crate::BusinessBotGrant) {
    let list = &c.self_extended_profile.business_bots;
    if list.status != Status::Ready
        || list.revision != grant.revision
        || !list.entries.is_empty()
        || list
            .candidate
            .as_ref()
            .is_none_or(|bot| bot.id != grant.bot)
        || grant.audience.is_empty()
    {
        return;
    }
    save(c, grant, None);
}

pub(super) fn update(c: &mut TelegramClient, grant: crate::BusinessBotGrant) {
    let page = &c.self_extended_profile.business_bots;
    if page.status != Status::Ready || page.revision != grant.revision || grant.audience.is_empty()
    {
        return;
    }
    let Some(row) = page
        .entries
        .iter()
        .find(|bot| bot.id == grant.bot && bot.can_disconnect)
    else {
        return;
    };
    if row.grant == grant {
        return;
    }
    // A missing peer must never widen an edited grant.
    let mut exceptions = Vec::with_capacity(row.exceptions.len());
    for &(id, _) in &row.exceptions {
        let Some(user @ enums::InputUser::InputUser(_)) = c.input_user_for(id) else {
            return publish(c, Status::RefreshRequired);
        };
        exceptions.push(user);
    }
    save(c, grant, (!exceptions.is_empty()).then_some(exceptions));
}

fn save(
    c: &mut TelegramClient,
    grant: crate::BusinessBotGrant,
    exclude_users: Option<Vec<enums::InputUser>>,
) {
    let Some(bot @ enums::InputUser::InputUser(_)) = c.input_user_for(grant.bot) else {
        return publish(c, Status::RefreshRequired);
    };
    let Ok(filter) = super::business_reply::recipients(c, &grant.audience) else {
        return publish(c, Status::RefreshRequired);
    };
    let recipients = types::InputBusinessBotRecipients {
        existing_chats: filter.existing_chats,
        new_chats: filter.new_chats,
        contacts: filter.contacts,
        non_contacts: filter.non_contacts,
        exclude_selected: filter.exclude_selected,
        users: filter.users,
        exclude_users,
    };
    let rights = crate::BusinessBotPermission::rights(&grant.permissions);
    begin(
        c,
        &account::UpdateConnectedBot {
            deleted: false,
            rights: Some(rights),
            bot,
            recipients,
        },
        Status::Connecting,
    );
}
