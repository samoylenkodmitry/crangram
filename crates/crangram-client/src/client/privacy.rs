//! Client orchestration for account privacy rules and per-peer exceptions (`A06`).

use std::collections::HashSet;

use crangram_mtproto::RpcErrorInfo;
use crangram_tl::{
    TlDeserialize,
    api::{enums, functions, types},
};

use super::{PendingRpc, TelegramClient, format_rpc_error, sync, tracked_rpc};
use crate::{
    DirtySlices, PrivacyAudience, PrivacyPeerEntry, PrivacyRuleUpdate, PrivacyRuleView,
    PrivacySettingKind, PrivacySettingsState,
};

pub(crate) fn handle_load_all(c: &mut TelegramClient) {
    load(c, PrivacySettingKind::ALL);
}

/// Reconcile only rules the current account has already opened.
pub(super) fn resume(c: &mut TelegramClient) {
    let viewed: Vec<_> = c
        .privacy_settings
        .entries
        .iter()
        .filter_map(|(kind, rule)| rule.loaded.then_some(*kind))
        .collect();
    if !viewed.is_empty() && !c.privacy_settings.saving {
        load(c, viewed);
    }
}

pub(crate) fn handle_load_one(c: &mut TelegramClient, kind: PrivacySettingKind) {
    load(c, [kind]);
}

fn load(c: &mut TelegramClient, kinds: impl IntoIterator<Item = PrivacySettingKind>) {
    let mut first_error = None;
    for kind in kinds {
        if c.pending_rpcs.values().any(|rpc| {
            matches!(
                rpc,
                PendingRpc::GetPrivacy { kind: active } | PendingRpc::SetPrivacy { kind: active }
                    if *active == kind
            )
        }) {
            continue;
        }
        if let Some(rule) = c.privacy_settings.rule_mut(kind) {
            rule.loaded = false;
        }
        if !c.link.is_ready() {
            first_error = Some("Reconnect to load privacy settings".into());
            continue;
        }
        let req = functions::account::GetPrivacy {
            key: kind.to_tl_input(),
        };
        if let Err(reason) = tracked_rpc(
            &mut c.link,
            &mut c.pending_rpcs,
            &req,
            PendingRpc::GetPrivacy { kind },
        ) {
            first_error.get_or_insert(reason);
        }
    }
    c.privacy_settings.loading = has_pending_loads(c);
    c.privacy_settings.error = first_error;
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn on_get_privacy_result(c: &mut TelegramClient, kind: PrivacySettingKind, body: &[u8]) {
    let Ok(data) = types::account::PrivacyRules::from_bytes(body) else {
        c.privacy_settings.loading = has_pending_loads(c);
        c.privacy_settings.error = Some("Unexpected privacy rules reply from Telegram".into());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        return;
    };
    cache_privacy_users(c, &data.users);
    sync::ingest_users_chats(c, &data.users, &data.chats);
    let view = decode_privacy_rules(c, &data.rules);
    if let Some(slot) = c.privacy_settings.rule_mut(kind) {
        *slot = view;
    }
    // A successful sibling request must not hide another category's error.
    c.privacy_settings.loading = has_pending_loads(c);
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn on_get_privacy_error(c: &mut TelegramClient, err: &RpcErrorInfo) {
    c.privacy_settings.loading = has_pending_loads(c);
    c.privacy_settings.error = Some(format_rpc_error(err));
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn handle_set_privacy(c: &mut TelegramClient, update: PrivacyRuleUpdate) {
    if !c.link.is_ready() {
        c.privacy_settings.error = Some("Reconnect to save privacy changes".into());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        return;
    }
    if c.privacy_settings.saving {
        return;
    }
    let Some(previous) = c
        .privacy_settings
        .rule(update.kind)
        .filter(|current| current.loaded && **current == *update.original)
    else {
        c.privacy_settings.error =
            Some("Refresh this privacy setting and review its exceptions before saving.".into());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        return;
    };

    if update.kind == PrivacySettingKind::PhoneDiscovery
        && (!c.privacy_settings.offers(update.kind)
            || update.audience == PrivacyAudience::Nobody
            || !update.always_allow_users.is_empty()
            || !update.never_allow_users.is_empty()
            || !update.always_allow_chats.is_empty()
            || !update.never_allow_chats.is_empty()
            || *previous
                != (PrivacyRuleView {
                    loaded: true,
                    audience: previous.audience,
                    ..PrivacyRuleView::default()
                }))
    {
        c.privacy_settings.error = Some(
            "Check number visibility and choose Everybody or My Contacts for phone lookup.".into(),
        );
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        return;
    }

    // Paid messages use a contacts allowlist. Other audiences would change who pays.
    let free_messages = update.kind == PrivacySettingKind::FreeMessages;
    if free_messages
        && (update.audience != PrivacyAudience::MyContacts
            || !update.never_allow_users.is_empty()
            || !update.never_allow_chats.is_empty()
            || !previous.never_allow_users.is_empty()
            || !previous.never_allow_chats.is_empty()
            || previous.audience == PrivacyAudience::Everybody
            || previous.disallow_bots
            || previous.allow_bots
            || previous.allow_close_friends
            || previous.allow_premium)
    {
        c.privacy_settings.error = Some(
            "Refresh free message exceptions. Only contacts and additional allowed senders are supported.".into(),
        );
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        return;
    }

    let allow_users = match resolve_users(c, &update.always_allow_users) {
        Ok(users) => users,
        Err(missing_id) => {
            c.privacy_settings.error = Some(format!(
                "Cannot save privacy rule: user {missing_id} is not loaded yet. Reload privacy settings and retry."
            ));
            c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
            return;
        }
    };
    let disallow_users = match resolve_users(c, &update.never_allow_users) {
        Ok(users) => users,
        Err(missing_id) => {
            c.privacy_settings.error = Some(format!(
                "Cannot save privacy rule: user {missing_id} is not loaded yet. Reload privacy settings and retry."
            ));
            c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
            return;
        }
    };

    let allow_chats = dedup_ids(&update.always_allow_chats);
    let disallow_chats = dedup_ids(&update.never_allow_chats);

    let mut tl_rules = Vec::new();
    if !allow_users.is_empty() {
        tl_rules.push(enums::InputPrivacyRule::InputPrivacyValueAllowUsers(
            types::InputPrivacyValueAllowUsers { users: allow_users },
        ));
    }
    if !allow_chats.is_empty() {
        tl_rules.push(
            enums::InputPrivacyRule::InputPrivacyValueAllowChatParticipants(
                types::InputPrivacyValueAllowChatParticipants { chats: allow_chats },
            ),
        );
    }
    if !disallow_users.is_empty() {
        tl_rules.push(enums::InputPrivacyRule::InputPrivacyValueDisallowUsers(
            types::InputPrivacyValueDisallowUsers {
                users: disallow_users,
            },
        ));
    }
    if !disallow_chats.is_empty() {
        tl_rules.push(
            enums::InputPrivacyRule::InputPrivacyValueDisallowChatParticipants(
                types::InputPrivacyValueDisallowChatParticipants {
                    chats: disallow_chats,
                },
            ),
        );
    }
    if previous.allow_close_friends {
        tl_rules.push(enums::InputPrivacyRule::InputPrivacyValueAllowCloseFriends(
            types::InputPrivacyValueAllowCloseFriends,
        ));
    }
    if previous.allow_premium {
        tl_rules.push(enums::InputPrivacyRule::InputPrivacyValueAllowPremium(
            types::InputPrivacyValueAllowPremium,
        ));
    }
    if previous.allow_bots {
        tl_rules.push(enums::InputPrivacyRule::InputPrivacyValueAllowBots(
            types::InputPrivacyValueAllowBots,
        ));
    }
    if previous.disallow_bots {
        tl_rules.push(enums::InputPrivacyRule::InputPrivacyValueDisallowBots(
            types::InputPrivacyValueDisallowBots,
        ));
    }
    let base = match update.audience {
        PrivacyAudience::Everybody => {
            enums::InputPrivacyRule::InputPrivacyValueAllowAll(types::InputPrivacyValueAllowAll)
        }
        PrivacyAudience::MyContacts => enums::InputPrivacyRule::InputPrivacyValueAllowContacts(
            types::InputPrivacyValueAllowContacts,
        ),
        PrivacyAudience::Nobody => enums::InputPrivacyRule::InputPrivacyValueDisallowAll(
            types::InputPrivacyValueDisallowAll,
        ),
    };
    if free_messages {
        tl_rules.insert(0, base);
    } else {
        tl_rules.push(base);
    }

    c.privacy_settings.saving = true;
    c.privacy_settings.error = None;
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);

    let req = functions::account::SetPrivacy {
        key: update.kind.to_tl_input(),
        rules: tl_rules,
    };
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::SetPrivacy { kind: update.kind },
    ) {
        c.privacy_settings.saving = has_pending_saves(c);
        c.privacy_settings.error = Some(reason);
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
    }
}

pub(crate) fn on_set_privacy_result(c: &mut TelegramClient, kind: PrivacySettingKind, body: &[u8]) {
    let Ok(data) = types::account::PrivacyRules::from_bytes(body) else {
        c.privacy_settings.saving = has_pending_saves(c);
        c.privacy_settings.error = Some("Unexpected privacy save reply from Telegram".into());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        return;
    };
    cache_privacy_users(c, &data.users);
    sync::ingest_users_chats(c, &data.users, &data.chats);
    let view = decode_privacy_rules(c, &data.rules);
    if let Some(slot) = c.privacy_settings.rule_mut(kind) {
        *slot = view;
    }
    c.privacy_settings.saving = has_pending_saves(c);
    c.privacy_settings.error = None;
    c.status_banner = Some(format!("{} privacy updated", kind.label()));
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS.union(DirtySlices::BANNER));
}

pub(crate) fn on_set_privacy_error(c: &mut TelegramClient, err: &RpcErrorInfo) {
    c.privacy_settings.saving = has_pending_saves(c);
    c.privacy_settings.error = Some(format_rpc_error(err));
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn on_update_privacy(c: &mut TelegramClient, update: &types::UpdatePrivacy) {
    let Some(kind) = PrivacySettingKind::from_tl(&update.key) else {
        return;
    };
    // A push from another device supersedes a snapshot requested earlier.
    c.pending_rpcs.retain(
        |_, rpc| !matches!(rpc, PendingRpc::GetPrivacy { kind: active } if *active == kind),
    );
    c.privacy_settings.loading = has_pending_loads(c);
    let view = decode_privacy_rules(c, &update.rules);
    if let Some(slot) = c.privacy_settings.rule_mut(kind) {
        *slot = view;
    }
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn on_disconnect(c: &mut TelegramClient) {
    let mut dirty = false;
    if c.privacy_settings.loading {
        c.privacy_settings.loading = false;
        dirty = true;
    }
    if c.privacy_settings.saving {
        c.privacy_settings.saving = false;
        c.privacy_settings.error = Some("Disconnected from Telegram".into());
        dirty = true;
    }
    if dirty {
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
    }
}

pub(crate) fn clear_state(c: &mut TelegramClient) {
    c.privacy_settings = PrivacySettingsState::default();
    c.privacy_peer_cache.clear();
}

fn has_pending_loads(c: &TelegramClient) -> bool {
    c.pending_rpcs
        .values()
        .any(|p| matches!(p, PendingRpc::GetPrivacy { .. }))
}

fn has_pending_saves(c: &TelegramClient) -> bool {
    c.pending_rpcs
        .values()
        .any(|p| matches!(p, PendingRpc::SetPrivacy { .. }))
}

fn cache_privacy_users(c: &mut TelegramClient, users: &[enums::User]) {
    for user in users {
        if let enums::User::User(u) = user
            && let Some(hash) = u.access_hash
            && hash != 0
        {
            c.privacy_peer_cache.insert(
                u.id,
                enums::InputUser::InputUser(types::InputUser {
                    user_id: u.id,
                    access_hash: hash,
                }),
            );
        }
    }
}

fn resolve_users(c: &TelegramClient, ids: &[i64]) -> Result<Vec<enums::InputUser>, i64> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for &id in ids {
        if !seen.insert(id) {
            continue;
        }
        if c.session.user_id == Some(id) {
            out.push(enums::InputUser::Self_(types::InputUserSelf));
            continue;
        }
        if let Some(cached) = c.privacy_peer_cache.get(&id) {
            out.push(cached.clone());
            continue;
        }
        let hash = c
            .users
            .get(&id)
            .map(|u| u.access_hash)
            .filter(|&h| h != 0)
            .or_else(|| {
                c.contacts
                    .iter()
                    .find(|ct| ct.user_id == id)
                    .map(|ct| ct.access_hash)
                    .filter(|&h| h != 0)
            })
            .ok_or(id)?;
        out.push(enums::InputUser::InputUser(types::InputUser {
            user_id: id,
            access_hash: hash,
        }));
    }
    Ok(out)
}

fn dedup_ids(ids: &[i64]) -> Vec<i64> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for &id in ids {
        if seen.insert(id) {
            out.push(id);
        }
    }
    out
}

fn decode_privacy_rules(c: &TelegramClient, rules: &[enums::PrivacyRule]) -> PrivacyRuleView {
    let mut view = PrivacyRuleView {
        audience: PrivacyAudience::Nobody,
        loaded: true,
        ..PrivacyRuleView::default()
    };
    let mut allow_user_ids = Vec::new();
    let mut disallow_user_ids = Vec::new();
    let mut allow_chat_ids = Vec::new();
    let mut disallow_chat_ids = Vec::new();
    let mut saw_base_audience = false;

    for rule in rules {
        match rule {
            enums::PrivacyRule::PrivacyValueAllowAll(_) if !saw_base_audience => {
                view.audience = PrivacyAudience::Everybody;
                saw_base_audience = true;
            }
            enums::PrivacyRule::PrivacyValueAllowContacts(_) if !saw_base_audience => {
                view.audience = PrivacyAudience::MyContacts;
                saw_base_audience = true;
            }
            enums::PrivacyRule::PrivacyValueDisallowAll(_) if !saw_base_audience => {
                view.audience = PrivacyAudience::Nobody;
                saw_base_audience = true;
            }
            enums::PrivacyRule::PrivacyValueAllowUsers(list) => {
                allow_user_ids.extend(list.users.iter().copied());
            }
            enums::PrivacyRule::PrivacyValueDisallowUsers(list) => {
                disallow_user_ids.extend(list.users.iter().copied());
            }
            enums::PrivacyRule::PrivacyValueAllowChatParticipants(list) => {
                allow_chat_ids.extend(list.chats.iter().copied());
            }
            enums::PrivacyRule::PrivacyValueDisallowChatParticipants(list) => {
                disallow_chat_ids.extend(list.chats.iter().copied());
            }
            enums::PrivacyRule::PrivacyValueAllowCloseFriends(_) => {
                view.allow_close_friends = true;
            }
            enums::PrivacyRule::PrivacyValueAllowPremium(_) => {
                view.allow_premium = true;
            }
            enums::PrivacyRule::PrivacyValueAllowBots(_) => {
                view.allow_bots = true;
            }
            enums::PrivacyRule::PrivacyValueDisallowBots(_) => {
                view.disallow_bots = true;
            }
            _ => {}
        }
    }

    view.always_allow_users = dedup_ids(&allow_user_ids)
        .into_iter()
        .map(|id| PrivacyPeerEntry {
            id,
            name: user_name(c, id),
            is_chat: false,
        })
        .collect();
    view.never_allow_users = dedup_ids(&disallow_user_ids)
        .into_iter()
        .map(|id| PrivacyPeerEntry {
            id,
            name: user_name(c, id),
            is_chat: false,
        })
        .collect();
    view.always_allow_chats = dedup_ids(&allow_chat_ids)
        .into_iter()
        .map(|id| PrivacyPeerEntry {
            id,
            name: chat_name(c, id),
            is_chat: true,
        })
        .collect();
    view.never_allow_chats = dedup_ids(&disallow_chat_ids)
        .into_iter()
        .map(|id| PrivacyPeerEntry {
            id,
            name: chat_name(c, id),
            is_chat: true,
        })
        .collect();
    view
}

fn user_name(c: &TelegramClient, user_id: i64) -> String {
    c.users.get(&user_id).map_or_else(
        || {
            c.contacts
                .iter()
                .find(|ct| ct.user_id == user_id)
                .map_or_else(|| format!("User {user_id}"), |ct| ct.name.clone())
        },
        |u| {
            let full = format!("{} {}", u.first_name, u.last_name)
                .trim()
                .to_owned();
            if full.is_empty() {
                u.username
                    .as_deref()
                    .map_or_else(|| format!("User {user_id}"), |n| format!("@{n}"))
            } else {
                full
            }
        },
    )
}

fn chat_name(c: &TelegramClient, chat_id: i64) -> String {
    c.chats
        .get(&chat_id)
        .map_or_else(|| format!("Chat {chat_id}"), |ch| ch.title.clone())
}
