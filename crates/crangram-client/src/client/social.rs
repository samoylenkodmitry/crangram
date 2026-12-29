//! Group/channel creation, `@username`/`t.me/` link resolution, and active session management.

use crangram_tl::{
    TlDeserialize,
    api::{enums, functions, types},
};

use super::{PendingRpc, TelegramClient, chat_tools, sync};
use crate::{
    model::{
        ActiveSessionSummary, ChatId, CreateChatKind, DialogSummary, DirtySlices, TelegramDeepLink,
        parse_telegram_link,
    },
    updates::{extract_chat_record, extract_user_record, peer_to_chat_id},
};

pub(crate) fn handle_create_group(
    c: &mut TelegramClient,
    title: String,
    member_user_ids: Vec<i64>,
) {
    let title = title.trim().to_owned();
    if title.is_empty() || !c.link.is_ready() {
        return;
    }
    let users: Vec<enums::InputUser> = member_user_ids
        .into_iter()
        .filter_map(|uid| {
            c.users.get(&uid).map(|rec| {
                enums::InputUser::InputUser(types::InputUser {
                    user_id: uid,
                    access_hash: rec.access_hash,
                })
            })
        })
        .collect();
    if users.is_empty() {
        // Basic groups require at least one invited user; create a supergroup when starting solo.
        handle_create_channel(c, title, String::new(), CreateChatKind::Supergroup);
        return;
    }
    let req = functions::messages::CreateChat {
        users,
        title,
        ttl_period: None,
    };
    c.send_rpc_tracked(&req, PendingRpc::CreateChat);
}

pub(crate) fn handle_create_channel(
    c: &mut TelegramClient,
    title: String,
    about: String,
    kind: CreateChatKind,
) {
    let title = title.trim().to_owned();
    if title.is_empty() || !c.link.is_ready() {
        return;
    }
    let req = functions::channels::CreateChannel {
        broadcast: kind == CreateChatKind::Channel,
        megagroup: kind == CreateChatKind::Supergroup,
        for_import: false,
        forum: false,
        title,
        about: about.trim().to_owned(),
        geo_point: None,
        address: None,
        ttl_period: None,
    };
    c.send_rpc_tracked(&req, PendingRpc::CreateChat);
}

pub(crate) fn on_chat_created(c: &mut TelegramClient, body: &[u8], now_ms: u64) {
    let Ok(updates) = enums::Updates::from_bytes(body) else {
        c.status_banner = Some("Created chat — refreshing list".into());
        c.mark_dirty_slices(DirtySlices::BANNER);
        sync::request_initial_sync(c);
        return;
    };
    let created_chat = first_chat_in_updates(&updates);
    sync::process_updates(c, updates, now_ms);
    if let Some(chat_id) = created_chat {
        ensure_dialog_exists(c, chat_id);
        c.status_banner = Some("Chat created".into());
        c.mark_dirty_slices(DirtySlices::DIALOGS.union(DirtySlices::BANNER));
        sync::handle_open_chat(c, Some(chat_id));
    } else {
        sync::request_initial_sync(c);
    }
}

pub(crate) enum Destination {
    Chat,
    Post(i64),
    Topic { topic_id: i32, message_id: i32 },
}

pub(crate) fn handle_open_telegram_link(c: &mut TelegramClient, raw: String) {
    let Some(link) = parse_telegram_link(&raw) else {
        c.status_banner = Some("Unrecognized Telegram link or @username".into());
        c.mark_dirty_slices(DirtySlices::BANNER);
        return;
    };
    c.pending_rpcs
        .retain(|_, rpc| !matches!(rpc, PendingRpc::ResolveUsername { .. }));
    if !c.link.is_ready() {
        c.status_banner = Some("Reconnect before opening Telegram links".into());
        c.mark_dirty_slices(DirtySlices::BANNER);
        return;
    }
    match link {
        TelegramDeepLink::Username {
            username,
            message_id,
        } => {
            resolve(
                c,
                username,
                message_id.map_or(Destination::Chat, Destination::Post),
            );
        }
        TelegramDeepLink::Topic {
            username,
            topic_id,
            message_id,
        } => {
            resolve(
                c,
                username,
                Destination::Topic {
                    topic_id,
                    message_id,
                },
            );
        }
        TelegramDeepLink::ChannelPost {
            channel_id,
            topic_id,
            message_id,
        } => {
            let chat = ChatId::Channel(channel_id);
            if c.access_hash_for(chat) == 0 {
                c.status_banner =
                    Some("Open the group or channel before using this private link".into());
                c.mark_dirty_slices(DirtySlices::BANNER);
                return;
            }
            let target = match topic_id {
                Some(topic_id) => Destination::Topic {
                    topic_id,
                    message_id,
                },
                None => Destination::Post(i64::from(message_id)),
            };
            open_destination(c, chat, target);
        }
        TelegramDeepLink::Invite { hash } => {
            let req = functions::messages::ImportChatInvite { hash };
            c.send_rpc_tracked(&req, PendingRpc::ImportChatInvite);
        }
    }
}

fn resolve(c: &mut TelegramClient, username: String, destination: Destination) {
    if let Some(chat) = find_local_chat_by_username(c, &username)
        && (!matches!(chat, ChatId::Channel(_)) || c.access_hash_for(chat) != 0)
    {
        open_destination(c, chat, destination);
        return;
    }
    let req = functions::contacts::ResolveUsername {
        username,
        referer: None,
    };
    c.send_rpc_tracked(&req, PendingRpc::ResolveUsername { destination });
}

pub(super) fn on_resolved_username(c: &mut TelegramClient, destination: Destination, body: &[u8]) {
    let Ok(resolved) = types::contacts::ResolvedPeer::from_bytes(body) else {
        c.status_banner = Some("Could not resolve Telegram username".into());
        c.mark_dirty_slices(DirtySlices::BANNER);
        return;
    };
    sync::ingest_users_chats(c, &resolved.users, &resolved.chats);
    open_destination(c, peer_to_chat_id(&resolved.peer), destination);
}

pub(super) fn open_destination(c: &mut TelegramClient, chat: ChatId, destination: Destination) {
    c.pending_notification = None;
    ensure_dialog_exists(c, chat);
    c.mark_dirty_slices(DirtySlices::DIALOGS);
    super::discussion::close(c);
    match destination {
        Destination::Topic {
            topic_id,
            message_id,
        } => {
            let anchor = (topic_id != message_id).then_some(message_id);
            let topic = crate::TopicHistory::new(chat, topic_id, anchor);
            sync::open_chat(c, Some(chat), Some(topic));
        }
        Destination::Post(post) => {
            if let Some(topic) = c
                .forum_topics
                .get(&chat.stable_key())
                .and_then(|topics| topics.rows().iter().find(|t| i64::from(t.id) == post))
            {
                let topic = crate::TopicHistory::new(chat, topic.id, None);
                sync::open_chat(c, Some(chat), Some(topic));
                return;
            }
            if c.active_chat == Some(chat)
                && c.active_topic.as_ref().is_some_and(|t| !t.contains(post))
            {
                super::expressions::show_topic(c, chat, None);
            } else {
                sync::handle_open_chat(c, Some(chat));
            }
            chat_tools::handle_jump_to_message(c, chat, post);
        }
        Destination::Chat => sync::handle_open_chat(c, Some(chat)),
    }
}

pub(crate) fn on_invite_imported(c: &mut TelegramClient, body: &[u8], now_ms: u64) {
    let Ok(updates) = enums::Updates::from_bytes(body) else {
        c.status_banner = Some("Joined invite — refreshing chats".into());
        c.mark_dirty_slices(DirtySlices::BANNER);
        sync::request_initial_sync(c);
        return;
    };
    let joined = first_chat_in_updates(&updates);
    sync::process_updates(c, updates, now_ms);
    if let Some(chat_id) = joined {
        ensure_dialog_exists(c, chat_id);
        c.status_banner = Some("Joined chat".into());
        c.mark_dirty_slices(DirtySlices::DIALOGS.union(DirtySlices::BANNER));
        sync::handle_open_chat(c, Some(chat_id));
    } else {
        sync::request_initial_sync(c);
    }
}

pub(crate) fn handle_load_active_sessions(c: &mut TelegramClient) {
    if !c.link.is_ready() {
        return;
    }
    c.sessions_loading = true;
    c.mark_dirty_slices(DirtySlices::SESSIONS);
    c.send_rpc_tracked(
        &functions::account::GetAuthorizations,
        PendingRpc::GetAuthorizations,
    );
}

pub(crate) fn on_active_sessions(c: &mut TelegramClient, body: &[u8]) {
    c.sessions_loading = false;
    let Ok(resp) = types::account::Authorizations::from_bytes(body) else {
        c.mark_dirty_slices(DirtySlices::SESSIONS);
        return;
    };
    let mut sessions: Vec<ActiveSessionSummary> = resp
        .authorizations
        .into_iter()
        .map(|auth| ActiveSessionSummary {
            hash: auth.hash,
            current: auth.current,
            device_model: auth.device_model,
            platform: auth.platform,
            app_name: auth.app_name,
            app_version: auth.app_version,
            country: auth.country,
            ip: auth.ip,
            date_active: auth.date_active,
        })
        .collect();
    sessions.sort_by(|a, b| {
        b.current
            .cmp(&a.current)
            .then_with(|| b.date_active.cmp(&a.date_active))
    });
    c.active_sessions = sessions;
    c.mark_dirty_slices(DirtySlices::SESSIONS);
}

pub(crate) fn finish_sessions_loading(c: &mut TelegramClient) {
    c.sessions_loading = false;
    c.mark_dirty_slices(DirtySlices::SESSIONS);
}

pub(crate) fn handle_terminate_session(c: &mut TelegramClient, hash: i64) {
    if !c.link.is_ready() || hash == 0 {
        return;
    }
    c.active_sessions.retain(|s| s.hash != hash);
    c.status_banner = Some("Session terminated".into());
    c.mark_dirty_slices(DirtySlices::SESSIONS.union(DirtySlices::BANNER));
    c.send_rpc_tracked(
        &functions::account::ResetAuthorization { hash },
        PendingRpc::ResetAuthorization,
    );
}

pub(crate) fn handle_terminate_other_sessions(c: &mut TelegramClient) {
    if !c.link.is_ready() {
        return;
    }
    c.active_sessions.retain(|s| s.current);
    c.status_banner = Some("All other sessions terminated".into());
    c.mark_dirty_slices(DirtySlices::SESSIONS.union(DirtySlices::BANNER));
    c.send_rpc_tracked(
        &functions::auth::ResetAuthorizations,
        PendingRpc::ResetAuthorizations,
    );
}

fn find_local_chat_by_username(c: &TelegramClient, username: &str) -> Option<ChatId> {
    if let Some((&cid, _)) = c.chats.iter().find(|(_, rec)| {
        rec.username
            .as_deref()
            .is_some_and(|u| u.eq_ignore_ascii_case(username))
    }) {
        return Some(if c.chats.get(&cid).is_some_and(|r| r.is_channel) {
            ChatId::Channel(cid)
        } else {
            ChatId::Group(cid)
        });
    }
    if let Some((&uid, _)) = c.users.iter().find(|(_, rec)| {
        rec.username
            .as_deref()
            .is_some_and(|u| u.eq_ignore_ascii_case(username))
    }) {
        return Some(ChatId::User(uid));
    }
    None
}

fn first_chat_in_updates(updates: &enums::Updates) -> Option<ChatId> {
    let chats = match updates {
        enums::Updates::Updates(u) => &u.chats,
        enums::Updates::Combined(u) => &u.chats,
        _ => return None,
    };
    chats.iter().find_map(|chat| {
        let rec = extract_chat_record(chat)?;
        Some(if rec.is_channel {
            ChatId::Channel(rec.id)
        } else {
            ChatId::Group(rec.id)
        })
    })
}

fn ensure_dialog_exists(c: &mut TelegramClient, chat_id: ChatId) {
    if c.dialogs.contains_key(&chat_id.stable_key()) {
        return;
    }
    let summary = match chat_id {
        ChatId::User(uid) => c.users.get(&uid).map(|u| DialogSummary {
            id: chat_id,
            title: u.display_name(),
            username: u.username.clone(),
            preview: String::new(),
            time_label: String::new(),
            last_date: 0,
            unread_count: 0,
            unread_mark: false,
            pinned: false,
            muted: false,
            online: u.online,
            activity_label: None,
            is_secret: false,
            secret_status: None,
            pending_secret_request: false,
            draft: None,
            avatar_color: (uid.unsigned_abs() % 8) as u8,
            avatar_bytes: None,
            folder_id: 0,
            supports_calls: !u.is_bot,
            access_hash: u.access_hash,
            is_channel: false,
            can_post: true,
            verified: u.verified,
            status_subtitle: String::new(),
        }),
        ChatId::Group(id) | ChatId::Channel(id) => c.chats.get(&id).map(|ch| DialogSummary {
            id: chat_id,
            title: ch.title.clone(),
            username: ch.username.clone(),
            preview: String::new(),
            time_label: String::new(),
            last_date: 0,
            unread_count: 0,
            unread_mark: false,
            pinned: false,
            muted: false,
            online: false,
            activity_label: None,
            is_secret: false,
            secret_status: None,
            pending_secret_request: false,
            draft: None,
            avatar_color: (id.unsigned_abs() % 8) as u8,
            avatar_bytes: None,
            folder_id: 0,
            supports_calls: false,
            access_hash: ch.access_hash,
            is_channel: ch.is_channel,
            can_post: ch.can_post,
            verified: ch.verified,
            status_subtitle: String::new(),
        }),
        ChatId::Secret(_) => None,
    };
    if let Some(dialog) = summary {
        c.dialogs.insert(chat_id.stable_key(), dialog);
    }
    let _ = extract_user_record;
}
