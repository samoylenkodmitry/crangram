//! Chat, user, group, and channel info drawer: full profile metadata, shared media tabs, membership, blocking, and clear history.

use core::cmp::Reverse;

use crangram_tl::{
    TlDeserialize,
    api::{enums, functions, types},
};
use cranpose_services::unix_time_secs;

use super::{PendingRpc, TelegramClient, secret, sync};
use crate::{
    model::{
        ChannelMembershipAction, ChatId, ChatInfoView, ChatMemberSummary, ChatMessage, DirtySlices,
        MessageAttachment, SharedMediaItem, SharedMediaTab,
    },
    updates::{expand_stripped_jpeg, extract_chat_message, message_preview},
};

const SHARED_MEDIA_LIMIT: i32 = 36;

pub(crate) fn handle_open_chat_info(c: &mut TelegramClient, chat: ChatId) {
    super::calendar::close_profile(c);
    let key = chat.stable_key();
    let dialog = c.dialogs.get(&key);
    let (title, username, phone, member_count, is_channel, verified, avatar_bytes, avatar_color) =
        match chat {
            ChatId::User(uid) => {
                let rec = c.users.get(&uid);
                (
                    rec.map_or_else(
                        || dialog.map_or_else(|| format!("User {uid}"), |d| d.title.clone()),
                        crate::updates::UserRecord::display_name,
                    ),
                    rec.and_then(|u| u.username.clone()),
                    rec.and_then(|u| u.phone.clone()),
                    None,
                    false,
                    rec.is_some_and(|u| u.verified),
                    c.avatar_cache.get(&key).cloned().or_else(|| {
                        rec.and_then(|u| u.stripped_thumb.as_deref())
                            .and_then(expand_stripped_jpeg)
                    }),
                    (key.unsigned_abs() % 8) as u8,
                )
            }
            ChatId::Group(cid) | ChatId::Channel(cid) => {
                let rec = c.chats.get(&cid);
                (
                    rec.map_or_else(
                        || dialog.map_or_else(|| format!("Chat {cid}"), |d| d.title.clone()),
                        |r| r.title.clone(),
                    ),
                    rec.and_then(|r| r.username.clone()),
                    None,
                    rec.and_then(|r| r.participants_count),
                    matches!(chat, ChatId::Channel(_))
                        && rec.is_none_or(|r| r.is_broadcast || r.is_channel),
                    rec.is_some_and(|r| r.verified),
                    c.avatar_cache.get(&key).cloned().or_else(|| {
                        rec.and_then(|r| r.stripped_thumb.as_deref())
                            .and_then(expand_stripped_jpeg)
                    }),
                    (key.unsigned_abs() % 8) as u8,
                )
            }
            ChatId::Secret(sid) => {
                let title =
                    dialog.map_or_else(|| format!("Secret Chat #{sid}"), |d| d.title.clone());
                let avatar = c.avatar_cache.get(&key).cloned();
                (
                    title,
                    None,
                    None,
                    None,
                    false,
                    false,
                    avatar,
                    (key.unsigned_abs() % 8) as u8,
                )
            }
        };

    let is_secret = chat.is_secret();
    let initial_shared = if let ChatId::Secret(sid) = chat {
        c.secret_messages.get(&sid).map_or_default(|list| {
            collect_local_shared_media(list, chat, SharedMediaTab::Media, None)
        })
    } else {
        c.messages.get(&key).map_or_default(|list| {
            collect_local_shared_media(list, chat, SharedMediaTab::Media, None)
        })
    };

    c.chat_info = Some(ChatInfoView {
        chat,
        title,
        username,
        phone,
        bio: if is_secret {
            "End-to-end encrypted Telegram Secret Chat".to_owned()
        } else {
            String::new()
        },
        member_count,
        online_count: None,
        common_chats_count: None,
        invite_link: None,
        linked_chat_id: None,
        linked_chat_title: None,
        members: Vec::new(),
        blocked: false,
        is_channel,
        is_member: dialog.is_some(),
        verified,
        loading: !is_secret,
        active_tab: SharedMediaTab::Media,
        shared_loading: !is_secret,
        shared_older: None,
        shared_through: None,
        shared_items: initial_shared,
        avatar_bytes,
        avatar_color,
        extended: crate::ExtendedProfileView {
            contact_photo_busy: matches!(
                chat,
                ChatId::User(uid) if super::extended_profile::is_contact_photo_busy(c, uid)
            ),
            ..crate::ExtendedProfileView::default()
        },
    });
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);

    match chat {
        ChatId::User(uid) => {
            if let Some(rec) = c.users.get(&uid) {
                let req = functions::users::GetFullUser {
                    id: enums::InputUser::InputUser(types::InputUser {
                        user_id: uid,
                        access_hash: rec.access_hash,
                    }),
                };
                c.send_rpc_tracked(&req, PendingRpc::GetFullUser { chat });
            }
            fetch_shared_media(c, chat, SharedMediaTab::Media, None);
        }
        ChatId::Group(cid) => {
            let req = functions::messages::GetFullChat { chat_id: cid };
            c.send_rpc_tracked(&req, PendingRpc::GetFullChat { chat });
            fetch_shared_media(c, chat, SharedMediaTab::Media, None);
        }
        ChatId::Channel(cid) => {
            if let Some(rec) = c.chats.get(&cid) {
                let req = functions::channels::GetFullChannel {
                    channel: enums::InputChannel::InputChannel(types::InputChannel {
                        channel_id: cid,
                        access_hash: rec.access_hash,
                    }),
                };
                c.send_rpc_tracked(&req, PendingRpc::GetFullChannelInfo { chat });
            }
            fetch_shared_media(c, chat, SharedMediaTab::Media, None);
        }
        ChatId::Secret(_) => {}
    }
}

pub(crate) fn handle_close_chat_info(c: &mut TelegramClient) {
    super::calendar::close_profile(c);
    if c.chat_info.take().is_some() {
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
    }
}

pub(crate) fn on_full_user(c: &mut TelegramClient, chat: ChatId, body: &[u8]) {
    let Ok(resp) = types::users::UserFull::from_bytes(body) else {
        finish_info_loading(c, chat);
        return;
    };
    sync::ingest_users_chats(c, &resp.users, &resp.chats);
    c.transcribe_translate.set_peer_translations_state(
        chat,
        if resp.full_user.translations_disabled {
            crate::PeerTranslationAction::Disable
        } else {
            crate::PeerTranslationAction::Enable
        },
    );
    c.mark_dirty_slices(DirtySlices::TRANSCRIBE_TRANSLATE);
    if let ChatId::User(uid) = chat {
        super::bot_interactions::ingest_user_bot_info(c, uid, resp.full_user.bot_info.as_ref());
    }
    if let ChatId::User(uid) = chat
        && let Some(rec) = c.users.get_mut(&uid)
    {
        rec.can_pin = resp.full_user.can_pin_message;
        if c.active_chat == Some(chat) {
            c.mark_dirty_slices(DirtySlices::MESSAGES);
        }
    }
    let extended = match chat {
        ChatId::User(uid) => Some(super::extended_profile::populate_user_extended(
            c,
            uid,
            &resp.full_user,
        )),
        _ => None,
    };
    let Some(info) = c.chat_info.as_mut().filter(|i| i.chat == chat) else {
        return;
    };
    info.loading = false;
    info.bio = resp.full_user.about.unwrap_or_default();
    info.blocked = resp.full_user.blocked;
    info.common_chats_count =
        (resp.full_user.common_chats_count > 0).then_some(resp.full_user.common_chats_count);
    if let Some(ext) = extended {
        info.extended = ext;
    }
    if let ChatId::User(uid) = chat
        && let Some(rec) = c.users.get(&uid)
    {
        info.username.clone_from(&rec.username);
        info.phone.clone_from(&rec.phone);
        info.verified = rec.verified;
    }
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

pub(crate) fn on_full_chat(c: &mut TelegramClient, chat: ChatId, body: &[u8]) {
    let Ok(resp) = types::messages::ChatFull::from_bytes(body) else {
        finish_info_loading(c, chat);
        return;
    };
    sync::ingest_users_chats(c, &resp.users, &resp.chats);
    match resp.full_chat {
        enums::ChatFull::ChatFull(full) => {
            c.transcribe_translate.set_peer_translations_state(
                chat,
                if full.translations_disabled {
                    crate::PeerTranslationAction::Disable
                } else {
                    crate::PeerTranslationAction::Enable
                },
            );
            c.mark_dirty_slices(DirtySlices::TRANSCRIBE_TRANSLATE);
            super::reactions::record_chat_reactions(c, chat, full.available_reactions.as_ref());
            if let Some(bots) = full.bot_info.as_deref() {
                super::bot_interactions::ingest_group_bot_infos(c, chat, bots);
            }
            let invite_link = full.exported_invite.and_then(extract_invite_link);
            let (member_count, members) =
                if let enums::ChatParticipants::ChatParticipants(p) = full.participants {
                    let count = Some(p.participants.len() as i32);
                    let list: Vec<ChatMemberSummary> = p
                        .participants
                        .iter()
                        .take(60)
                        .map(|part| {
                            let (uid, role) = group_participant(part);
                            build_member_summary(c, uid, role)
                        })
                        .collect();
                    let ids: Vec<i64> = list.iter().map(|m| m.user_id).collect();
                    super::mentions::record_participants(c, chat, &ids);
                    (count, list)
                } else {
                    (None, Vec::new())
                };
            if let Some(info) = c.chat_info.as_mut().filter(|i| i.chat == chat) {
                info.loading = false;
                info.bio = full.about;
                info.invite_link = invite_link;
                if member_count.is_some() {
                    info.member_count = member_count;
                }
                info.members = members;
            }
        }
        enums::ChatFull::ChannelFull(full) => {
            apply_channel_full(c, chat, *full);
            return;
        }
        enums::ChatFull::CommunityFull(_) => {
            finish_info_loading(c, chat);
            return;
        }
    }
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

pub(crate) fn on_full_channel(c: &mut TelegramClient, chat: ChatId, body: &[u8]) {
    let Ok(resp) = types::messages::ChatFull::from_bytes(body) else {
        finish_info_loading(c, chat);
        return;
    };
    sync::ingest_users_chats(c, &resp.users, &resp.chats);
    if let enums::ChatFull::ChannelFull(full) = resp.full_chat {
        apply_channel_full(c, chat, *full);
    } else {
        finish_info_loading(c, chat);
    }
}

fn apply_channel_full(c: &mut TelegramClient, chat: ChatId, full: types::ChannelFull) {
    c.transcribe_translate.set_peer_translations_state(
        chat,
        if full.translations_disabled {
            crate::PeerTranslationAction::Disable
        } else {
            crate::PeerTranslationAction::Enable
        },
    );
    c.mark_dirty_slices(DirtySlices::TRANSCRIBE_TRANSLATE);
    super::reactions::record_chat_reactions(c, chat, full.available_reactions.as_ref());
    super::bot_interactions::ingest_group_bot_infos(c, chat, &full.bot_info);
    let linked_id = full.linked_chat_id.filter(|&id| id > 0);
    let linked_title = linked_id.and_then(|id| c.chats.get(&id).map(|r| r.title.clone()));
    let can_view_participants = full.can_view_participants;
    let is_megagroup = matches!(chat, ChatId::Channel(cid) if c.chats.get(&cid).is_some_and(|r| r.is_megagroup || !r.is_broadcast));
    if let ChatId::Channel(cid) = chat
        && let Some(rec) = c.chats.get_mut(&cid)
    {
        if linked_id.is_some() {
            rec.has_discussion = true;
        }
        if full.participants_count.is_some() {
            rec.participants_count = full.participants_count;
        }
    }
    let channel_extended = match chat {
        ChatId::Channel(cid) => Some(super::extended_profile::populate_channel_extended(c, cid)),
        _ => None,
    };
    if let Some(default_peer) = full.default_send_as.as_ref() {
        super::send_as::apply_default_send_as(c, chat, default_peer);
    }
    if let Some(info) = c.chat_info.as_mut().filter(|i| i.chat == chat) {
        info.loading = false;
        info.bio = full.about;
        info.member_count = full.participants_count.or(info.member_count);
        info.online_count = full.online_count.filter(|&n| n > 0);
        info.invite_link = full.exported_invite.and_then(extract_invite_link);
        info.linked_chat_id = linked_id.map(ChatId::Channel);
        info.linked_chat_title = linked_title;
        if let Some(ext) = channel_extended {
            info.extended = ext;
        }
    }
    if (can_view_participants || is_megagroup)
        && let ChatId::Channel(cid) = chat
        && let Some(rec) = c.chats.get(&cid)
        && rec.access_hash != 0
    {
        let req = functions::channels::GetParticipants {
            channel: enums::InputChannel::InputChannel(types::InputChannel {
                channel_id: cid,
                access_hash: rec.access_hash,
            }),
            filter: enums::ChannelParticipantsFilter::ChannelParticipantsRecent(
                types::ChannelParticipantsRecent,
            ),
            offset: 0,
            limit: 60,
            hash: 0,
        };
        c.send_rpc_tracked(&req, PendingRpc::GetChannelParticipants { chat });
    }
    c.mark_dirty_slices(DirtySlices::CHAT_INFO.union(DirtySlices::MESSAGES));
}

pub(crate) fn on_channel_participants(c: &mut TelegramClient, chat: ChatId, body: &[u8]) {
    let Ok(enums::channels::ChannelParticipants::ChannelParticipants(resp)) =
        enums::channels::ChannelParticipants::from_bytes(body)
    else {
        return;
    };
    sync::ingest_users_chats(c, &resp.users, &resp.chats);
    let members: Vec<ChatMemberSummary> = resp
        .participants
        .iter()
        .filter_map(channel_participant)
        .map(|(uid, role)| build_member_summary(c, uid, role))
        .collect();
    let ids: Vec<i64> = members.iter().map(|m| m.user_id).collect();
    super::mentions::record_participants(c, chat, &ids);
    if let Some(info) = c.chat_info.as_mut().filter(|i| i.chat == chat) {
        info.members = members;
        if resp.count > 0 {
            info.member_count = Some(resp.count);
        }
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
    }
}

pub(super) fn group_participant(part: &enums::ChatParticipant) -> (i64, Option<String>) {
    match part {
        enums::ChatParticipant::ChatParticipant(m) => (m.user_id, m.rank.clone()),
        enums::ChatParticipant::Creator(m) => {
            (m.user_id, m.rank.clone().or_else(|| Some("Owner".into())))
        }
        enums::ChatParticipant::Admin(m) => {
            (m.user_id, m.rank.clone().or_else(|| Some("Admin".into())))
        }
    }
}

pub(super) fn channel_participant(
    part: &enums::ChannelParticipant,
) -> Option<(i64, Option<String>)> {
    match part {
        enums::ChannelParticipant::ChannelParticipant(m) => Some((m.user_id, m.rank.clone())),
        enums::ChannelParticipant::Self_(m) => Some((m.user_id, m.rank.clone())),
        enums::ChannelParticipant::Creator(m) => {
            Some((m.user_id, m.rank.clone().or_else(|| Some("Owner".into()))))
        }
        enums::ChannelParticipant::Admin(m) => {
            Some((m.user_id, m.rank.clone().or_else(|| Some("Admin".into()))))
        }
        enums::ChannelParticipant::Banned(_) | enums::ChannelParticipant::Left(_) => None,
    }
}

fn build_member_summary(
    c: &TelegramClient,
    user_id: i64,
    role: Option<String>,
) -> ChatMemberSummary {
    let key = ChatId::User(user_id).stable_key();
    let rec = c.users.get(&user_id);
    let name = rec.map_or_else(
        || format!("User {user_id}"),
        crate::updates::UserRecord::display_name,
    );
    let avatar_bytes = c.avatar_cache.get(&key).cloned().or_else(|| {
        rec.and_then(|u| u.stripped_thumb.as_deref())
            .and_then(expand_stripped_jpeg)
    });
    ChatMemberSummary {
        user_id,
        name,
        username: rec.and_then(|u| u.username.clone()),
        role: role.filter(|r| !r.is_empty()),
        online: rec.is_some_and(|u| u.online),
        avatar_bytes,
    }
}

pub(crate) fn finish_info_loading(c: &mut TelegramClient, chat: ChatId) {
    if let Some(info) = c.chat_info.as_mut().filter(|i| i.chat == chat) {
        info.loading = false;
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
    }
}

pub(crate) fn handle_load_shared_media(c: &mut TelegramClient, chat: ChatId, tab: SharedMediaTab) {
    let Some(info) = c.chat_info.as_mut().filter(|i| i.chat == chat) else {
        return;
    };
    if info.active_tab == tab && info.shared_loading {
        return;
    }
    reload(c, chat, tab, None);
}

pub(crate) fn through(
    c: &mut TelegramClient,
    chat: ChatId,
    tab: SharedMediaTab,
    day: Option<crate::HistoryDay>,
) {
    if c.chat_info
        .as_ref()
        .is_some_and(|i| i.chat == chat && i.active_tab == tab)
    {
        reload(c, chat, tab, day);
    }
}

fn reload(
    c: &mut TelegramClient,
    chat: ChatId,
    tab: SharedMediaTab,
    day: Option<crate::HistoryDay>,
) {
    super::calendar::close_profile(c);
    let Some(info) = c.chat_info.as_mut() else {
        return;
    };
    info.shared_through = day;
    let local_items = match chat {
        ChatId::Secret(sid) => c
            .secret_messages
            .get(&sid)
            .map_or_default(|list| collect_local_shared_media(list, chat, tab, day)),
        other => c
            .messages
            .get(&other.stable_key())
            .map_or_default(|list| collect_local_shared_media(list, chat, tab, day)),
    };
    info.active_tab = tab;
    info.shared_older = None;
    info.shared_items = local_items;
    info.shared_loading = !chat.is_secret();
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
    if !chat.is_secret() {
        fetch_shared_media(c, chat, tab, None);
    }
}

pub(crate) fn load_older(c: &mut TelegramClient, chat: ChatId, tab: SharedMediaTab) {
    let Some(info) = c
        .chat_info
        .as_mut()
        .filter(|i| i.chat == chat && i.active_tab == tab && !i.shared_loading)
    else {
        return;
    };
    let Some(before) = info.shared_older else {
        return;
    };
    info.shared_loading = true;
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
    fetch_shared_media(c, chat, tab, Some(before));
}

fn fetch_shared_media(
    c: &mut TelegramClient,
    chat: ChatId,
    tab: SharedMediaTab,
    before: Option<i32>,
) {
    // Only one profile and tab can own a search. Ignore late replies even
    // when the user returns to the same tab before its old response arrives.
    c.pending_rpcs
        .retain(|_, rpc| !matches!(rpc, PendingRpc::LoadSharedMedia { .. }));
    let Some(peer) = c.input_peer_for(chat) else {
        finish_shared_loading(c, chat, tab, before);
        return;
    };
    let filter = crate::SearchKind::from(tab).telegram();
    let through = c.chat_info.as_ref().and_then(|info| info.shared_through);
    let req = functions::messages::Search {
        peer,
        q: String::new(),
        from_id: None,
        saved_peer_id: None,
        saved_reaction: None,
        top_msg_id: None,
        filter,
        min_date: 0,
        max_date: through.map_or(0, crate::HistoryDay::before),
        offset_id: before.unwrap_or_default(),
        add_offset: 0,
        limit: SHARED_MEDIA_LIMIT,
        max_id: 0,
        min_id: 0,
        hash: 0,
    };
    c.send_rpc_tracked(&req, PendingRpc::LoadSharedMedia { chat, tab, before });
}

pub(crate) fn on_shared_media(
    c: &mut TelegramClient,
    chat: ChatId,
    tab: SharedMediaTab,
    before: Option<i32>,
    body: &[u8],
) {
    let Ok(resp) = enums::messages::Messages::from_bytes(body) else {
        finish_shared_loading(c, chat, tab, before);
        return;
    };
    let (messages, chats, users, total) = match resp {
        enums::messages::Messages::Messages(m) => (m.messages, m.chats, m.users, None),
        enums::messages::Messages::Slice(m) => {
            (m.messages, m.chats, m.users, usize::try_from(m.count).ok())
        }
        enums::messages::Messages::ChannelMessages(m) => {
            (m.messages, m.chats, m.users, usize::try_from(m.count).ok())
        }
        enums::messages::Messages::NotModified(_) => {
            finish_shared_loading(c, chat, tab, before);
            return;
        }
    };
    sync::ingest_users_chats(c, &users, &chats);
    let now_secs = unix_time_secs() as i32;
    let next = messages
        .iter()
        .filter_map(crate::updates::message_date)
        .map(|(_, id, _)| id)
        .filter(|id| *id > 0 && before.is_none_or(|b| *id < b))
        .min();
    let mut items = Vec::with_capacity(messages.len());
    for raw in &messages {
        if let Some(extracted) = extract_chat_message(raw, &c.users, &c.chats, now_secs) {
            items.push(shared_item_from_message(&extracted.message, chat, tab));
        }
    }

    if let Some(info) = c
        .chat_info
        .as_mut()
        .filter(|i| i.chat == chat && i.active_tab == tab && i.shared_older == before)
    {
        info.shared_loading = false;
        if before.is_some() {
            items.append(&mut info.shared_items);
        }
        items.sort_by_key(|item| Reverse(item.message_id));
        items.dedup_by_key(|item| item.message_id);
        info.shared_older = next.filter(|_| total.is_some_and(|count| items.len() < count));
        info.shared_items = items;
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
    }
}

pub(crate) fn finish_shared_loading(
    c: &mut TelegramClient,
    chat: ChatId,
    tab: SharedMediaTab,
    before: Option<i32>,
) {
    if let Some(info) = c
        .chat_info
        .as_mut()
        .filter(|i| i.chat == chat && i.active_tab == tab && i.shared_older == before)
    {
        info.shared_loading = false;
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
    }
}

pub(crate) fn handle_update_channel_membership(
    c: &mut TelegramClient,
    chat: ChatId,
    action: ChannelMembershipAction,
) {
    let ChatId::Channel(cid) = chat else {
        return;
    };
    let Some(rec) = c.chats.get(&cid) else {
        return;
    };
    let channel = enums::InputChannel::InputChannel(types::InputChannel {
        channel_id: cid,
        access_hash: rec.access_hash,
    });
    if let Some(info) = c.chat_info.as_mut().filter(|i| i.chat == chat) {
        info.is_member = action == ChannelMembershipAction::Join;
    }
    match action {
        ChannelMembershipAction::Join => {
            let req = functions::channels::JoinChannel {
                for_news: false,
                channel,
            };
            c.send_rpc_tracked(&req, PendingRpc::UpdateChannelMembership { chat, action });
        }
        ChannelMembershipAction::Leave => {
            let req = functions::channels::LeaveChannel { channel };
            c.send_rpc_tracked(&req, PendingRpc::UpdateChannelMembership { chat, action });
        }
    }
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

pub(crate) fn on_channel_membership_updated(
    c: &mut TelegramClient,
    chat: ChatId,
    action: ChannelMembershipAction,
    body: &[u8],
    now_ms: u64,
) {
    sync::handle_updates_bytes(c, body, now_ms);
    if action == ChannelMembershipAction::Leave {
        super::search_history::forget(c, chat);
        c.dialogs.remove(&chat.stable_key());
        c.messages.remove(&chat.stable_key());
        if c.active_chat == Some(chat) {
            c.active_chat = None;
        }
        c.chat_info = None;
        c.mark_dirty();
    } else {
        sync::request_initial_sync(c);
    }
}

pub(crate) fn handle_clear_chat_history(c: &mut TelegramClient, chat: ChatId) {
    let key = chat.stable_key();
    match chat {
        ChatId::Secret(sid) => {
            c.secret_messages.insert(sid, Vec::new());
            secret::persist_secret_messages(c, sid);
            if let Some(d) = c.dialogs.get_mut(&key) {
                d.preview.clear();
                d.unread_count = 0;
            }
            c.chat_info = None;
            c.mark_dirty();
        }
        ChatId::Channel(cid) => {
            let Some(access_hash) = c.chats.get(&cid).map(|rec| rec.access_hash) else {
                return;
            };
            let max_id = c
                .messages
                .get(&key)
                .and_then(|list| list.last())
                .map_or(0, |m| m.id as i32);
            c.messages.insert(key, Vec::new());
            super::pinned::clear_chat(c, key);
            super::unread_alerts::clear_chat(c, key);
            if let Some(d) = c.dialogs.get_mut(&key) {
                d.preview.clear();
                d.unread_count = 0;
            }
            let req = functions::channels::DeleteHistory {
                for_everyone: false,
                channel: enums::InputChannel::InputChannel(types::InputChannel {
                    channel_id: cid,
                    access_hash,
                }),
                max_id,
            };
            c.send_rpc_tracked(&req, PendingRpc::ClearChatHistory);
            c.chat_info = None;
            c.mark_dirty();
        }
        ChatId::User(_) | ChatId::Group(_) => {
            let Some(peer) = c.input_peer_for(chat) else {
                return;
            };
            c.messages.insert(key, Vec::new());
            super::pinned::clear_chat(c, key);
            super::unread_alerts::clear_chat(c, key);
            if let Some(d) = c.dialogs.get_mut(&key) {
                d.preview.clear();
                d.unread_count = 0;
            }
            let req = functions::messages::DeleteHistory {
                just_clear: true,
                revoke: false,
                peer,
                max_id: 0,
                min_date: None,
                max_date: None,
            };
            c.send_rpc_tracked(&req, PendingRpc::ClearChatHistory);
            c.chat_info = None;
            c.mark_dirty();
        }
    }
}

fn extract_invite_link(invite: enums::ExportedChatInvite) -> Option<String> {
    match invite {
        enums::ExportedChatInvite::ChatInviteExported(inv) => Some(inv.link),
        enums::ExportedChatInvite::ChatInvitePublicJoinRequests(_) => None,
    }
}

fn collect_local_shared_media(
    list: &[ChatMessage],
    chat: ChatId,
    tab: SharedMediaTab,
    day: Option<crate::HistoryDay>,
) -> Vec<SharedMediaItem> {
    let mut items: Vec<SharedMediaItem> = list
        .iter()
        .rev()
        .filter(|msg| {
            day.is_none_or(|d| msg.date < d.before()) && crate::SearchKind::from(tab).matches(msg)
        })
        .map(|msg| shared_item_from_message(msg, chat, tab))
        .collect();
    items.sort_by_key(|item| Reverse(item.message_id));
    items
}

fn shared_item_from_message(
    msg: &ChatMessage,
    chat: ChatId,
    tab: SharedMediaTab,
) -> SharedMediaItem {
    let (title, subtitle, thumb_bytes) = match &msg.attachment {
        Some(MessageAttachment::Photo { bytes, caption, .. }) => (
            if caption.is_empty() {
                "Photo".to_owned()
            } else {
                caption.clone()
            },
            msg.sender_name.clone(),
            bytes.clone(),
        ),
        Some(MessageAttachment::VoiceNote { duration_secs, .. }) => (
            "Voice message".to_owned(),
            format!("{} · {duration_secs}s", msg.sender_name),
            None,
        ),
        Some(MessageAttachment::Video {
            file_name,
            duration_secs,
            thumb_bytes,
            is_gif,
            is_round,
            ..
        }) => (
            if *is_round {
                "Video message".into()
            } else if *is_gif {
                "GIF".into()
            } else if file_name.is_empty() {
                "Video".into()
            } else {
                file_name.clone()
            },
            format!("{} · {duration_secs}s", msg.sender_name),
            thumb_bytes.clone(),
        ),
        Some(MessageAttachment::Document {
            file_name,
            mime_type,
            ..
        }) => (file_name.clone(), mime_type.clone(), None),
        Some(MessageAttachment::Audio {
            title, performer, ..
        }) => (
            title.clone(),
            performer.clone().unwrap_or_else(|| msg.sender_name.clone()),
            None,
        ),
        Some(MessageAttachment::WebPage {
            url,
            title,
            photo_bytes,
            ..
        }) => (
            title.clone().unwrap_or_else(|| url.clone()),
            url.clone(),
            photo_bytes.clone(),
        ),
        _ => {
            let link = if tab == SharedMediaTab::Links {
                msg.entities.iter().find_map(|e| match &e.kind {
                    crate::model::TextStyleKind::Link(url) => Some(url.clone()),
                    _ => None,
                })
            } else {
                None
            };
            (
                link.unwrap_or_else(|| message_preview(msg)),
                msg.sender_name.clone(),
                None,
            )
        }
    };
    SharedMediaItem {
        forward_id: msg.forward_id(chat),
        message_id: msg.id,
        sender_name: msg.sender_name.clone(),
        title,
        subtitle,
        time_label: msg.time_label.clone(),
        thumb_bytes,
    }
}
