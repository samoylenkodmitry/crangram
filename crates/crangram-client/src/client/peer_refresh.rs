//! Refresh visible Telegram profiles in place. A profile refresh keeps the selected media tab.
use crangram_tl::api::{enums, functions, types};

use super::{PendingRpc, TelegramClient};
use crate::model::{ChatId, DirtySlices};

pub(super) fn resume(c: &mut TelegramClient) {
    let profile = c.chat_info.as_ref().map(|info| info.chat);
    let active = c.active_chat;
    let moderation = c.group_moderation.chat;
    let invites = c.chat_invites.as_ref().map(|view| view.chat);
    let log = c.admin_log.chat;
    let targets = [profile, active, moderation, invites, log];
    for (i, target) in targets.iter().enumerate() {
        if let Some(chat) = *target
            && !targets[..i].contains(target)
        {
            refresh(c, chat);
        }
    }
    if let Some(chat) = invites
        && c.chat_invites
            .as_ref()
            .is_some_and(|s| !s.loading && !s.loading_more && !s.busy)
    {
        super::invite_links::handle_load_chat_invites(c, chat);
    }
}

pub(super) fn refresh(c: &mut TelegramClient, chat: ChatId) {
    if !c.link.is_ready() || chat.is_secret() {
        return;
    }
    let profile = c.chat_info.as_ref().is_some_and(|info| info.chat == chat);
    let mod_view = &c.group_moderation;
    let moderation = mod_view.chat == Some(chat);
    let invites = c
        .chat_invites
        .as_ref()
        .is_some_and(|view| view.chat == chat);
    let log = c.admin_log.chat == Some(chat);
    if !profile && !moderation && !invites && !log && c.active_chat != Some(chat) {
        return;
    }
    if moderation && !mod_view.loading && !mod_view.busy && !mod_view.loading_more {
        super::group_moderation::handle_open_moderation(c, chat);
    }
    if log && !c.admin_log.loading && !c.admin_log.loading_more && !c.admin_log.busy {
        let query = c.admin_log.query.clone();
        let filter = c.admin_log.filter;
        let ids = c.admin_log.selected_admin_ids.clone();
        super::admin_log::handle_open_or_filter(c, chat, query, filter, ids);
    }
    if matches!(chat, ChatId::User(_)) {
        super::contact_policy::request(c, chat);
        return;
    }
    if !profile && !moderation {
        super::slow_mode::refresh(c, chat);
    }
    if profile {
        if c.pending_rpcs.values().any(|rpc|matches!(rpc,PendingRpc::GetFullChat{chat:pending}|PendingRpc::GetFullChannelInfo{chat:pending} if *pending==chat)){return;}
        match chat {
            ChatId::Channel(id) => {
                if let Some(channel) = c.input_channel_for(id) {
                    c.send_rpc_tracked(
                        &functions::channels::GetFullChannel { channel },
                        PendingRpc::GetFullChannelInfo { chat },
                    );
                }
            }
            ChatId::Group(chat_id) => {
                c.send_rpc_tracked(
                    &functions::messages::GetFullChat { chat_id },
                    PendingRpc::GetFullChat { chat },
                );
            }
            _ => {}
        }
    } else if !moderation
        && !log
        && let Some(peer) = c.input_peer_for(chat)
    {
        c.send_rpc_tracked(
            &functions::messages::GetPeerDialogs {
                peers: vec![enums::InputDialogPeer::InputDialogPeer(
                    types::InputDialogPeer { peer },
                )],
            },
            PendingRpc::GetPeerDialogs,
        );
    }
}

pub(super) fn names(c: &mut TelegramClient, u: &types::UpdateUserName) {
    let Some(user) = c.users.get_mut(&u.user_id) else {
        return;
    };
    // A local contact's address-book name takes precedence over its public name.
    if !user.is_contact {
        user.first_name.clone_from(&u.first_name);
        user.last_name.clone_from(&u.last_name);
    }
    user.usernames = u
        .usernames
        .iter()
        .map(|entry| crate::PublicUsername {
            username: entry.username.clone(),
            editable: entry.editable,
            active: entry.active,
        })
        .collect();
    user.username = user
        .usernames
        .iter()
        .find(|entry| entry.active)
        .map(|entry| entry.username.clone());
    let chat = ChatId::User(u.user_id);
    let title = user.display_name();
    let key = chat.stable_key();
    if let Some(dialog) = c.dialogs.get_mut(&key) {
        dialog.title.clone_from(&title);
    }
    if let Some(peer) = c
        .top_peers
        .peers
        .iter_mut()
        .find(|peer| peer.chat_id == chat)
    {
        peer.title.clone_from(&title);
    }
    if let Some(info) = c.chat_info.as_mut().filter(|info| info.chat == chat) {
        info.title = title;
        info.username.clone_from(&user.username);
    }
    if c.session.user_id == Some(u.user_id) {
        super::profile_media::sync_self_usernames(c);
    }
    c.mark_dirty();
}

pub(super) fn photo_id(c: &TelegramClient, chat: ChatId) -> Option<i64> {
    match chat {
        ChatId::User(id) => c.users.get(&id)?.photo_id,
        ChatId::Group(id) | ChatId::Channel(id) => c.chats.get(&id)?.photo_id,
        ChatId::Secret(_) => None,
    }
}

pub(super) fn invalidate_photo(c: &mut TelegramClient, chat: ChatId) {
    let key = chat.stable_key();
    if let Some((cache_key, _)) =
        crate::updates::extract_peer_avatar_target(chat, &c.users, &c.chats)
    {
        c.queued_avatars.remove(&cache_key);
    }
    c.avatar_cache.remove(&key);
    if let Some(dialog) = c.dialogs.get_mut(&key) {
        dialog.avatar_bytes = None;
    }
    if let Some(peer) = c
        .top_peers
        .peers
        .iter_mut()
        .find(|peer| peer.chat_id == chat)
    {
        peer.avatar_bytes = None;
    }
    if let Some(info) = c.chat_info.as_mut().filter(|info| info.chat == chat) {
        info.avatar_bytes = None;
    }
    if let Some(thread) = c
        .discussion
        .as_mut()
        .filter(|thread| thread.view.group_chat == Some(chat))
    {
        std::sync::Arc::make_mut(&mut thread.view).avatar_bytes = None;
    }
    c.mark_dirty_slices(
        DirtySlices::CHAT_INFO
            .union(DirtySlices::DIALOGS)
            .union(DirtySlices::DISCUSSION)
            .union(DirtySlices::PROFILE),
    );
}
