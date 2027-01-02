//! Chat, user, group, and channel info drawer: full profile metadata, shared media tabs, membership, blocking, and clear history.

use core::cmp::Reverse;

use crangram_tl::{
    TlDeserialize,
    api::{enums, functions, types},
};
use cranpose_services::unix_time_secs;

use super::{PendingRpc, TelegramClient, sync};
use crate::{
    model::{
        ChannelMembershipAction, ChatId, ChatInfoView, ChatMemberSummary, ChatMessage, DirtySlices,
        MessageAttachment, SharedMediaItem, SharedMediaTab,
    },
    updates::{expand_stripped_jpeg, message_preview},
};

const SHARED_MEDIA_LIMIT: i32 = 36;

pub(crate) fn handle_open_chat_info(c: &mut TelegramClient, chat: ChatId) {
    if super::age_check::profile(c, chat) {
        return;
    }
    show_profile(c, chat);
}

pub(super) fn show_profile(c: &mut TelegramClient, chat: ChatId) {
    c.channel_boost = None;
    super::calendar::close_profile(c);
    super::community_discovery::sync_linked_community_for_chat(c, Some(chat));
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
                        && rec.is_none_or(|r| r.is_broadcast && !r.is_megagroup),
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
    let local_preview = matches!(chat, ChatId::Channel(id) if c.channel_access_hash(id).is_none());
    let loading = !is_secret && !local_preview;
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
        loading,
        active_tab: SharedMediaTab::Media,
        shared_loading: loading,
        shared_older: None,
        shared_through: None,
        shared_items: initial_shared,
        history_cleanup: super::history_cleanup::capabilities_for(c, chat),
        avatar_bytes,
        avatar_color,
        extended: crate::ExtendedProfileView {
            local_preview,
            contact_photo_busy: matches!(
                chat,
                ChatId::User(uid) if super::extended_profile::is_contact_photo_busy(c, uid)
            ),
            ..crate::ExtendedProfileView::default()
        },
    });
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);

    match chat {
        ChatId::User(_) => {
            super::contact_policy::request(c, chat);
            fetch_shared_media(c, chat, SharedMediaTab::Media, None);
        }
        ChatId::Group(cid) => {
            let req = functions::messages::GetFullChat { chat_id: cid };
            c.send_rpc_tracked(&req, PendingRpc::GetFullChat { chat });
            fetch_shared_media(c, chat, SharedMediaTab::Media, None);
        }
        ChatId::Channel(cid) => {
            if let Some(channel) = c.input_channel_for(cid) {
                request_channel(c, cid, channel, SharedMediaTab::Media);
            }
        }
        ChatId::Secret(_) => {}
    }
}

fn request_channel(
    c: &mut TelegramClient,
    id: i64,
    channel: enums::InputChannel,
    tab: SharedMediaTab,
) {
    load_channel_metadata(c, id, channel);
    fetch_shared_media(c, ChatId::Channel(id), tab, None);
}

pub(super) fn load_channel_metadata(c: &mut TelegramClient, id: i64, channel: enums::InputChannel) {
    let chat = ChatId::Channel(id);
    if !c.link.is_ready() || c.pending_rpcs.values().any(|pending|
        matches!(pending, PendingRpc::GetFullChannelInfo {chat: active} if *active == chat))
    {
        return;
    }
    c.send_rpc_tracked(
        &functions::channels::GetFullChannel { channel },
        PendingRpc::GetFullChannelInfo { chat },
    );
}

// A dialog or live update can complete a channel preview. Keep the user's
// current tab and only request the details for the profile still on screen.
pub(super) fn resume_preview(c: &mut TelegramClient) {
    let Some(info) = c
        .chat_info
        .as_ref()
        .filter(|info| info.extended.local_preview)
    else {
        return;
    };
    let ChatId::Channel(id) = info.chat else {
        return;
    };
    let Some(channel) = c.input_channel_for(id) else {
        return;
    };
    let Some(info) = c.chat_info.as_mut() else {
        return;
    };
    info.extended.local_preview = false;
    info.loading = true;
    info.shared_loading = true;
    if let Some(rec) = c.chats.get(&id) {
        info.title.clone_from(&rec.title);
        info.username.clone_from(&rec.username);
        info.is_channel = rec.is_broadcast && !rec.is_megagroup;
        info.verified = rec.verified;
        info.member_count = rec.participants_count;
    }
    let tab = info.active_tab;
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
    request_channel(c, id, channel, tab);
}

pub(crate) fn handle_close_chat_info(c: &mut TelegramClient) {
    c.channel_boost = None;
    super::calendar::close_profile(c);
    super::community_discovery::sync_linked_community_for_chat(c, None);
    if c.chat_info.take().is_some() {
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
    }
}

pub(crate) fn on_full_user(c: &mut TelegramClient, chat: ChatId, body: &[u8]) {
    let Ok(resp) = types::users::UserFull::from_bytes(body) else {
        super::contact_policy::failed(c, chat);
        return finish_info_loading(c, chat);
    };
    if ChatId::User(resp.full_user.id) != chat {
        super::contact_policy::failed(c, chat);
        return finish_info_loading(c, chat);
    }
    sync::ingest_full_profile(c, &resp);
    super::history_cleanup::record_peer_ttl(c, chat, resp.full_user.ttl_period);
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
    let private_no_forwards = crate::PrivateNoForwardsState {
        my_enabled: resp.full_user.noforwards_my_enabled,
        peer_enabled: resp.full_user.noforwards_peer_enabled,
        pending_request_msg_id: c
            .private_no_forwards_by_chat
            .get(&chat.stable_key())
            .and_then(|existing| existing.pending_request_msg_id),
    };
    c.private_no_forwards_by_chat
        .insert(chat.stable_key(), private_no_forwards);
    if c.active_chat == Some(chat) {
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
    let extended = match chat {
        ChatId::User(uid) => {
            let mut ext = super::extended_profile::populate_user_extended(c, uid, &resp.full_user);
            ext.bot_chat = super::bot_chat::read(c, chat, &resp.full_user.settings);
            ext.private_no_forwards = Some(private_no_forwards);
            Some(ext)
        }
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
    let refresh_zone = info.extended.business.hours.as_ref().is_some_and(|hours| {
        matches!(
            hours.zone,
            crate::BusinessZone::Loading | crate::BusinessZone::Offset(_)
        )
    });
    if let Some(mut ext) = extended {
        if ext.gifts.is_some() && info.extended.gifts.is_some() {
            ext.gifts = info.extended.gifts.take();
        }
        info.extended = ext;
    }
    if let ChatId::User(uid) = chat
        && let Some(rec) = c.users.get(&uid)
    {
        info.title = rec.display_name();
        info.username.clone_from(&rec.username);
        info.phone.clone_from(&rec.phone);
        info.verified = rec.verified;
    }
    if refresh_zone {
        super::business_zone::load(c, chat);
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
            super::group_calls::record_chat_call(c, chat, full.call.as_ref());
            super::history_cleanup::record_peer_ttl(c, chat, full.ttl_period);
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
    if let enums::ChatFull::ChannelFull(full) = resp.full_chat
        && chat == ChatId::Channel(full.id)
    {
        if let Some(info) = c.chat_info.as_mut().filter(|i| i.chat == chat)
            && let Some(joined) = resp.chats.iter().find_map(|item| match item {
                enums::Chat::Channel(ch) if ch.id == full.id && !ch.min => Some(!ch.left),
                _ => None,
            })
        {
            info.is_member = joined;
        }
        apply_channel_full(c, chat, *full);
    } else {
        finish_info_loading(c, chat);
    }
}

fn apply_channel_full(c: &mut TelegramClient, chat: ChatId, full: types::ChannelFull) {
    super::slow_mode::observe(c, chat, &full);
    if let ChatId::Channel(channel) = chat
        && let Some(limit) = full.available_min_id
    {
        super::revocation::hide_history(c, channel, limit);
    }
    super::group_calls::record_chat_call(c, chat, full.call.as_ref());
    super::history_cleanup::record_peer_ttl(c, chat, full.ttl_period);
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
    super::star_reaction::record(c, chat, &full);
    let linked_id = full.linked_chat_id.filter(|&id| id > 0);
    let linked_title = linked_id.and_then(|id| c.chats.get(&id).map(|r| r.title.clone()));
    let can_view_participants = full.can_view_participants;
    let is_megagroup = matches!(chat, ChatId::Channel(cid) if c.chats.get(&cid).is_some_and(|r| r.is_megagroup || !r.is_broadcast));
    if let ChatId::Channel(cid) = chat
        && let Some(rec) = c.chats.get_mut(&cid)
    {
        if full.participants_count.is_some() {
            rec.participants_count = full.participants_count;
        }
        rec.has_discussion = linked_id.is_some();
        if c.active_chat == Some(chat) {
            c.mark_dirty_slices(DirtySlices::MESSAGES);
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
        info.is_channel = !is_megagroup;
        info.bio = full.about;
        info.member_count = full.participants_count.or(info.member_count);
        info.online_count = full.online_count.filter(|&n| n > 0);
        info.invite_link = full.exported_invite.and_then(extract_invite_link);
        info.linked_chat_id = linked_id.map(ChatId::Channel);
        info.linked_chat_title = linked_title;
        if let Some(mut ext) = channel_extended {
            if full.stargifts_available && !is_megagroup {
                ext.accepts_collectibles = true;
                ext.gift_access = Some(crate::GiftAccess::All);
            }
            if full.stargifts_count.is_some_and(|n| n > 0) {
                ext.gifts = info
                    .extended
                    .gifts
                    .take()
                    .or_else(|| crate::ProfileGifts::advertised(full.stargifts_count));
            }
            info.extended = ext;
        }
    }
    if (can_view_participants || is_megagroup)
        && let ChatId::Channel(cid) = chat
        && let Some(channel) = c.input_channel_for(cid)
    {
        let req = functions::channels::GetParticipants {
            channel,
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
        if let Some(extracted) = crate::client::sync::visible_message(c, raw, now_secs) {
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
    let Some(channel) = c.input_channel_for(cid) else {
        return;
    };
    if c.pending_rpcs.values().any(|rpc| {
        matches!(rpc, PendingRpc::UpdateChannelMembership {chat: target,..} if *target == chat)
    }) {
        return;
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
    if enums::Updates::from_bytes(body).is_err() {
        c.status_banner = Some("Telegram did not confirm the membership change.".into());
        c.mark_dirty();
        return;
    }
    sync::handle_updates_bytes(c, body, now_ms);
    if action == ChannelMembershipAction::Leave {
        super::search_history::forget(c, chat);
        c.dialogs.remove(&chat.stable_key());
        c.messages.remove(&chat.stable_key());
        super::interrupted_edits::forget(c, |owner, _, _| owner == chat);
        super::scheduled_edits::forget(c, |owner, _| owner == chat);
        super::outgoing::forget(c, |_, pending| pending.chat == chat);
        if let Err(err) = crate::storage::outbox::album::forget(&c.session, chat) {
            log::warn!("failed to remove local albums: {err}");
        }
        if c.active_chat == Some(chat) {
            c.active_chat = None;
        }
        if c.chat_info.as_ref().is_some_and(|info| info.chat == chat) {
            handle_close_chat_info(c);
        }
        c.mark_dirty();
    } else {
        if let Some(info) = c.chat_info.as_mut().filter(|i| i.chat == chat) {
            info.is_member = true;
            c.mark_dirty_slices(DirtySlices::CHAT_INFO);
        }
        sync::request_initial_sync(c);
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
        Some(MessageAttachment::Poll {
            question,
            total_voters,
            quiz,
            closed,
            ..
        }) => {
            let kind = if *quiz { "Quiz" } else { "Poll" };
            let status = if *closed { " · Closed" } else { "" };
            (
                question.clone(),
                format!("{kind} · {total_voters} votes{status}"),
                None,
            )
        }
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
        date: msg.date,
        sender_name: msg.sender_name.clone(),
        title,
        subtitle,
        time_label: msg.time_label.clone(),
        thumb_bytes,
    }
}
