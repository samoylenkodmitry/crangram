//! Client RPC orchestration for shared folder invitations, invite previews,
//! post-join updates, and selective leaving (`D02`).

use crangram_mtproto::RpcErrorInfo;
use crangram_tl::{
    TlDeserialize,
    api::{enums, functions, types},
};

use super::{PendingRpc, TelegramClient, format_rpc_error, sync, tracked_rpc};
use crate::{
    ChatId, DirtySlices, ExportedFolderInvite, FolderInvitePreview, FolderUpdatePeers,
    LeaveFolderSuggestions, SharedFolderPeerSummary, SharedFoldersState,
    shared_folders::{extract_chatlist_slug, slug_from_invite_url, validate_invite_title},
    updates::{DialogFilterRule, peer_to_chat_id},
};

fn chatlist_input(filter_id: i32) -> types::InputChatlistDialogFilter {
    types::InputChatlistDialogFilter { filter_id }
}

fn collect_input_peers(c: &TelegramClient, peers: &[ChatId]) -> Vec<enums::InputPeer> {
    peers
        .iter()
        .filter(|chat| !chat.is_secret())
        .filter_map(|&chat| c.input_peer_for(chat))
        .collect()
}

fn peer_summary(c: &TelegramClient, chat: ChatId, already_joined: bool) -> SharedFolderPeerSummary {
    match chat {
        ChatId::User(uid) => {
            let (title, username) = c.users.get(&uid).map_or_else(
                || (format!("User {uid}"), None),
                |u| (u.display_name(), u.username.clone()),
            );
            SharedFolderPeerSummary {
                chat,
                title,
                username,
                is_channel: false,
                already_joined,
            }
        }
        ChatId::Group(cid) | ChatId::Channel(cid) => {
            let (title, username, is_channel) = c.chats.get(&cid).map_or_else(
                || {
                    (
                        format!("Chat {cid}"),
                        None,
                        matches!(chat, ChatId::Channel(_)),
                    )
                },
                |ch| (ch.title.clone(), ch.username.clone(), ch.is_channel),
            );
            SharedFolderPeerSummary {
                chat,
                title,
                username,
                is_channel,
                already_joined,
            }
        }
        ChatId::Secret(sid) => SharedFolderPeerSummary {
            chat,
            title: format!("Secret Chat {sid}"),
            username: None,
            is_channel: false,
            already_joined,
        },
    }
}

fn decode_exported_invite(
    c: &TelegramClient,
    inv: types::ExportedChatlistInvite,
) -> ExportedFolderInvite {
    let slug = slug_from_invite_url(&inv.url);
    let peer_ids = inv
        .peers
        .iter()
        .map(peer_to_chat_id)
        .filter(|chat| !chat.is_secret())
        .collect();
    let _ = c;
    ExportedFolderInvite {
        slug,
        title: inv.title,
        url: inv.url,
        peer_ids,
    }
}

pub(crate) fn refresh_chatlist_filter_ids(c: &mut TelegramClient) {
    c.shared_folders.chatlist_filter_ids = c
        .dialog_filters
        .iter()
        .filter_map(|rule| match rule {
            DialogFilterRule::Chatlist { id, .. } => Some(*id),
            DialogFilterRule::Filter { .. } => None,
        })
        .collect();
}

pub(crate) fn handle_load_folder_invites(c: &mut TelegramClient, filter_id: i32) {
    if filter_id <= 0 {
        set_error(c, "Built-in folders cannot be shared.".into());
        return;
    }
    if !c.link.is_ready() {
        set_error(c, "Connect to Telegram to view folder invites.".into());
        return;
    }
    c.shared_folder_seq = c.shared_folder_seq.wrapping_add(1);
    let seq = c.shared_folder_seq;
    c.shared_folders.active_filter_id = Some(filter_id);
    c.shared_folders.loading_invites = true;
    c.shared_folders.error = None;
    let req = functions::chatlists::GetExportedInvites {
        chatlist: chatlist_input(filter_id),
    };
    if let Err(err) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::GetFolderInvites { filter_id, seq },
    ) {
        c.shared_folders.loading_invites = false;
        set_error(c, err);
        return;
    }
    c.mark_dirty_slices(DirtySlices::DIALOGS);
}

pub(crate) fn on_folder_invites(c: &mut TelegramClient, filter_id: i32, seq: u64, body: &[u8]) {
    if seq != c.shared_folder_seq || c.shared_folders.active_filter_id != Some(filter_id) {
        return;
    }
    c.shared_folders.loading_invites = false;
    let Ok(resp) = types::chatlists::ExportedInvites::from_bytes(body) else {
        set_error(c, "Unexpected folder invites reply from Telegram.".into());
        return;
    };
    sync::ingest_users_chats(c, &resp.users, &resp.chats);
    c.shared_folders.exported_invites = resp
        .invites
        .into_iter()
        .map(|inv| decode_exported_invite(c, inv))
        .collect();
    c.shared_folders.error = None;
    c.mark_dirty_slices(DirtySlices::DIALOGS);
}

pub(crate) fn handle_export_folder_invite(
    c: &mut TelegramClient,
    filter_id: i32,
    title: String,
    peers: Vec<ChatId>,
) {
    if c.shared_folders.busy {
        return;
    }
    if filter_id <= 0 {
        set_error(c, "Built-in folders cannot be shared.".into());
        return;
    }
    let clean_title = match validate_invite_title(&title) {
        Ok(t) => t,
        Err(msg) => {
            set_error(c, msg.to_owned());
            return;
        }
    };
    let input_peers = collect_input_peers(c, &peers);
    if input_peers.is_empty() {
        set_error(
            c,
            "Select at least one shareable group or channel for the invite link.".into(),
        );
        return;
    }
    if !c.link.is_ready() {
        set_error(
            c,
            "Connect to Telegram before creating a folder link.".into(),
        );
        return;
    }
    c.shared_folders.active_filter_id = Some(filter_id);
    c.shared_folders.busy = true;
    c.shared_folders.error = None;
    c.shared_folders.status_message = None;
    let req = functions::chatlists::ExportChatlistInvite {
        chatlist: chatlist_input(filter_id),
        title: clean_title,
        peers: input_peers,
    };
    if let Err(err) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::ExportFolderInvite { filter_id },
    ) {
        c.shared_folders.busy = false;
        set_error(c, err);
        return;
    }
    c.mark_dirty_slices(DirtySlices::DIALOGS);
}

pub(crate) fn on_folder_invite_exported(c: &mut TelegramClient, filter_id: i32, body: &[u8]) {
    c.shared_folders.busy = false;
    let Ok(resp) = types::chatlists::ExportedChatlistInvite::from_bytes(body) else {
        set_error(
            c,
            "Unexpected folder invite export reply from Telegram.".into(),
        );
        return;
    };
    let invite = decode_exported_invite(c, resp.invite);
    if c.shared_folders.active_filter_id == Some(filter_id) {
        c.shared_folders
            .exported_invites
            .retain(|existing| existing.slug != invite.slug);
        c.shared_folders.exported_invites.insert(0, invite);
    }
    if !c.shared_folders.chatlist_filter_ids.contains(&filter_id) {
        c.shared_folders.chatlist_filter_ids.push(filter_id);
    }
    c.shared_folders.error = None;
    c.shared_folders.status_message = Some("Folder invite link created.".into());
    c.send_rpc_tracked(
        &functions::messages::GetDialogFilters,
        PendingRpc::GetDialogFilters,
    );
    c.mark_dirty_slices(DirtySlices::DIALOGS);
}

pub(crate) fn handle_edit_folder_invite(
    c: &mut TelegramClient,
    filter_id: i32,
    slug: String,
    title: Option<String>,
    peers: Option<Vec<ChatId>>,
) {
    if c.shared_folders.busy || slug.trim().is_empty() {
        return;
    }
    let clean_title = match title.as_deref() {
        Some(raw) => match validate_invite_title(raw) {
            Ok(t) => Some(t),
            Err(msg) => {
                set_error(c, msg.to_owned());
                return;
            }
        },
        None => None,
    };
    let input_peers = match peers {
        Some(list) => {
            let resolved = collect_input_peers(c, &list);
            if resolved.is_empty() {
                set_error(
                    c,
                    "Select at least one shareable group or channel for the invite link.".into(),
                );
                return;
            }
            Some(resolved)
        }
        None => None,
    };
    if clean_title.is_none() && input_peers.is_none() {
        return;
    }
    if !c.link.is_ready() {
        return;
    }
    c.shared_folders.busy = true;
    c.shared_folders.error = None;
    c.shared_folders.status_message = None;
    let req = functions::chatlists::EditExportedInvite {
        chatlist: chatlist_input(filter_id),
        slug: slug.trim().to_owned(),
        title: clean_title,
        peers: input_peers,
    };
    if let Err(err) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::EditFolderInvite { filter_id },
    ) {
        c.shared_folders.busy = false;
        set_error(c, err);
        return;
    }
    c.mark_dirty_slices(DirtySlices::DIALOGS);
}

pub(crate) fn on_folder_invite_edited(c: &mut TelegramClient, filter_id: i32, body: &[u8]) {
    c.shared_folders.busy = false;
    let Ok(raw) = types::ExportedChatlistInvite::from_bytes(body) else {
        set_error(
            c,
            "Unexpected folder invite edit reply from Telegram.".into(),
        );
        return;
    };
    let updated = decode_exported_invite(c, raw);
    if c.shared_folders.active_filter_id == Some(filter_id) {
        if let Some(slot) = c
            .shared_folders
            .exported_invites
            .iter_mut()
            .find(|inv| inv.slug == updated.slug)
        {
            *slot = updated;
        } else {
            c.shared_folders.exported_invites.insert(0, updated);
        }
    }
    c.shared_folders.error = None;
    c.shared_folders.status_message = Some("Folder invite link updated.".into());
    c.mark_dirty_slices(DirtySlices::DIALOGS);
}

pub(crate) fn handle_delete_folder_invite(c: &mut TelegramClient, filter_id: i32, slug: String) {
    let trimmed = slug.trim().to_owned();
    if c.shared_folders.busy || trimmed.is_empty() || !c.link.is_ready() {
        return;
    }
    c.shared_folders.busy = true;
    c.shared_folders.error = None;
    c.shared_folders.status_message = None;
    let req = functions::chatlists::DeleteExportedInvite {
        chatlist: chatlist_input(filter_id),
        slug: trimmed.clone(),
    };
    if let Err(err) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::DeleteFolderInvite {
            filter_id,
            slug: trimmed,
        },
    ) {
        c.shared_folders.busy = false;
        set_error(c, err);
        return;
    }
    c.mark_dirty_slices(DirtySlices::DIALOGS);
}

pub(crate) fn on_folder_invite_deleted(
    c: &mut TelegramClient,
    filter_id: i32,
    slug: &str,
    body: &[u8],
) {
    c.shared_folders.busy = false;
    if !matches!(bool::from_bytes(body), Ok(true)) {
        set_error(c, "Could not revoke folder invite link.".into());
        return;
    }
    if c.shared_folders.active_filter_id == Some(filter_id) {
        c.shared_folders
            .exported_invites
            .retain(|inv| inv.slug != slug);
    }
    c.shared_folders.error = None;
    c.shared_folders.status_message = Some("Folder invite link revoked.".into());
    c.mark_dirty_slices(DirtySlices::DIALOGS);
}

pub(crate) fn handle_preview_folder_invite(c: &mut TelegramClient, raw_link_or_slug: String) {
    let Some(slug) = extract_chatlist_slug(&raw_link_or_slug) else {
        set_error(
            c,
            "Enter a valid Telegram folder link (t.me/addlist/...) or slug.".into(),
        );
        return;
    };
    if !c.link.is_ready() {
        set_error(c, "Connect to Telegram to preview folder invites.".into());
        return;
    }
    c.shared_folder_preview_seq = c.shared_folder_preview_seq.wrapping_add(1);
    let seq = c.shared_folder_preview_seq;
    c.shared_folders.loading_preview = true;
    c.shared_folders.invite_preview = None;
    c.shared_folders.error = None;
    c.shared_folders.status_message = None;
    let req = functions::chatlists::CheckChatlistInvite { slug: slug.clone() };
    if let Err(err) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::CheckFolderInvite { slug, seq },
    ) {
        c.shared_folders.loading_preview = false;
        set_error(c, err);
        return;
    }
    c.mark_dirty_slices(DirtySlices::DIALOGS);
}

pub(crate) fn on_folder_invite_preview(
    c: &mut TelegramClient,
    slug: String,
    seq: u64,
    body: &[u8],
) {
    if seq != c.shared_folder_preview_seq {
        return;
    }
    c.shared_folders.loading_preview = false;
    let Ok(resp) = enums::chatlists::ChatlistInvite::from_bytes(body) else {
        set_error(
            c,
            "Unexpected folder invite preview reply from Telegram.".into(),
        );
        return;
    };
    let preview = match resp {
        enums::chatlists::ChatlistInvite::ChatlistInvite(inv) => {
            sync::ingest_users_chats(c, &inv.users, &inv.chats);
            let missing_peers = inv
                .peers
                .iter()
                .map(|p| peer_summary(c, peer_to_chat_id(p), false))
                .collect();
            FolderInvitePreview {
                slug,
                title: inv.title.text,
                emoticon: inv.emoticon,
                existing_filter_id: None,
                already_peers: Vec::new(),
                missing_peers,
            }
        }
        enums::chatlists::ChatlistInvite::Already(already) => {
            sync::ingest_users_chats(c, &already.users, &already.chats);
            let title = c
                .folders
                .iter()
                .find(|f| f.id == already.filter_id)
                .map_or_else(|| "Shared Folder".to_owned(), |f| f.title.clone());
            let already_peers = already
                .already_peers
                .iter()
                .map(|p| peer_summary(c, peer_to_chat_id(p), true))
                .collect();
            let missing_peers = already
                .missing_peers
                .iter()
                .map(|p| peer_summary(c, peer_to_chat_id(p), false))
                .collect();
            FolderInvitePreview {
                slug,
                title,
                emoticon: None,
                existing_filter_id: Some(already.filter_id),
                already_peers,
                missing_peers,
            }
        }
    };
    c.shared_folders.invite_preview = Some(preview);
    c.shared_folders.error = None;
    c.mark_dirty_slices(DirtySlices::DIALOGS);
}

pub(crate) fn handle_join_folder_invite(c: &mut TelegramClient, slug: String, peers: Vec<ChatId>) {
    let trimmed = slug.trim().to_owned();
    if c.shared_folders.busy || trimmed.is_empty() || !c.link.is_ready() {
        return;
    }
    let input_peers = collect_input_peers(c, &peers);
    if input_peers.is_empty() {
        set_error(
            c,
            "Select at least one chat to add with this folder.".into(),
        );
        return;
    }
    c.shared_folders.busy = true;
    c.shared_folders.error = None;
    c.shared_folders.status_message = None;
    let req = functions::chatlists::JoinChatlistInvite {
        slug: trimmed,
        peers: input_peers,
    };
    if let Err(err) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::JoinFolderInvite,
    ) {
        c.shared_folders.busy = false;
        set_error(c, err);
        return;
    }
    c.mark_dirty_slices(DirtySlices::DIALOGS);
}

pub(crate) fn on_folder_invite_joined(c: &mut TelegramClient, body: &[u8], now_ms: u64) {
    c.shared_folders.busy = false;
    if let Ok(updates) = enums::Updates::from_bytes(body) {
        sync::process_updates(c, updates, now_ms);
    }
    c.shared_folders.invite_preview = None;
    c.shared_folders.error = None;
    c.shared_folders.status_message = Some("Added shared folder.".into());
    c.send_rpc_tracked(
        &functions::messages::GetDialogFilters,
        PendingRpc::GetDialogFilters,
    );
    c.mark_dirty_slices(DirtySlices::DIALOGS);
}

pub(crate) fn handle_dismiss_folder_invite_preview(c: &mut TelegramClient) {
    c.shared_folder_preview_seq = c.shared_folder_preview_seq.wrapping_add(1);
    c.shared_folders.invite_preview = None;
    c.shared_folders.loading_preview = false;
    c.mark_dirty_slices(DirtySlices::DIALOGS);
}

pub(crate) fn handle_check_folder_updates(c: &mut TelegramClient, filter_id: i32) {
    if filter_id <= 0 || !c.link.is_ready() {
        return;
    }
    c.shared_folder_updates_seq = c.shared_folder_updates_seq.wrapping_add(1);
    let seq = c.shared_folder_updates_seq;
    c.shared_folders.loading_updates = true;
    c.shared_folders.error = None;
    let req = functions::chatlists::GetChatlistUpdates {
        chatlist: chatlist_input(filter_id),
    };
    if let Err(err) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::GetFolderUpdates { filter_id, seq },
    ) {
        c.shared_folders.loading_updates = false;
        set_error(c, err);
        return;
    }
    c.mark_dirty_slices(DirtySlices::DIALOGS);
}

pub(crate) fn on_folder_updates(c: &mut TelegramClient, filter_id: i32, seq: u64, body: &[u8]) {
    if seq != c.shared_folder_updates_seq {
        return;
    }
    c.shared_folders.loading_updates = false;
    let Ok(resp) = types::chatlists::ChatlistUpdates::from_bytes(body) else {
        set_error(c, "Unexpected folder updates reply from Telegram.".into());
        return;
    };
    sync::ingest_users_chats(c, &resp.users, &resp.chats);
    let missing_peers: Vec<SharedFolderPeerSummary> = resp
        .missing_peers
        .iter()
        .map(|p| peer_summary(c, peer_to_chat_id(p), false))
        .collect();
    if missing_peers.is_empty() {
        c.shared_folders.updates = None;
        c.shared_folders.status_message = Some("Folder is already up to date.".into());
    } else {
        c.shared_folders.updates = Some(FolderUpdatePeers {
            filter_id,
            missing_peers,
        });
    }
    c.shared_folders.error = None;
    c.mark_dirty_slices(DirtySlices::DIALOGS);
}

pub(crate) fn handle_join_folder_updates(
    c: &mut TelegramClient,
    filter_id: i32,
    peers: Vec<ChatId>,
) {
    if c.shared_folders.busy || !c.link.is_ready() {
        return;
    }
    let input_peers = collect_input_peers(c, &peers);
    if input_peers.is_empty() {
        set_error(c, "Select at least one new chat to join.".into());
        return;
    }
    c.shared_folders.busy = true;
    c.shared_folders.error = None;
    c.shared_folders.status_message = None;
    let req = functions::chatlists::JoinChatlistUpdates {
        chatlist: chatlist_input(filter_id),
        peers: input_peers,
    };
    if let Err(err) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::JoinFolderUpdates { filter_id },
    ) {
        c.shared_folders.busy = false;
        set_error(c, err);
        return;
    }
    c.mark_dirty_slices(DirtySlices::DIALOGS);
}

pub(crate) fn on_folder_updates_joined(
    c: &mut TelegramClient,
    filter_id: i32,
    body: &[u8],
    now_ms: u64,
) {
    c.shared_folders.busy = false;
    if let Ok(updates) = enums::Updates::from_bytes(body) {
        sync::process_updates(c, updates, now_ms);
    }
    if c.shared_folders
        .updates
        .as_ref()
        .is_some_and(|u| u.filter_id == filter_id)
    {
        c.shared_folders.updates = None;
    }
    c.shared_folders.error = None;
    c.shared_folders.status_message = Some("Folder updates applied.".into());
    c.send_rpc_tracked(
        &functions::messages::GetDialogFilters,
        PendingRpc::GetDialogFilters,
    );
    c.mark_dirty_slices(DirtySlices::DIALOGS);
}

pub(crate) fn handle_hide_folder_updates(c: &mut TelegramClient, filter_id: i32) {
    if c.shared_folders.busy || !c.link.is_ready() {
        return;
    }
    c.shared_folders.busy = true;
    c.shared_folders.error = None;
    let req = functions::chatlists::HideChatlistUpdates {
        chatlist: chatlist_input(filter_id),
    };
    if let Err(err) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::HideFolderUpdates { filter_id },
    ) {
        c.shared_folders.busy = false;
        set_error(c, err);
        return;
    }
    c.mark_dirty_slices(DirtySlices::DIALOGS);
}

pub(crate) fn on_folder_updates_hidden(c: &mut TelegramClient, filter_id: i32, body: &[u8]) {
    c.shared_folders.busy = false;
    if !matches!(bool::from_bytes(body), Ok(true)) {
        set_error(c, "Could not dismiss folder updates.".into());
        return;
    }
    if c.shared_folders
        .updates
        .as_ref()
        .is_some_and(|u| u.filter_id == filter_id)
    {
        c.shared_folders.updates = None;
    }
    c.shared_folders.error = None;
    c.shared_folders.status_message = Some("Folder updates dismissed.".into());
    c.mark_dirty_slices(DirtySlices::DIALOGS);
}

pub(crate) fn handle_load_leave_folder_suggestions(c: &mut TelegramClient, filter_id: i32) {
    if filter_id <= 0 || !c.link.is_ready() {
        return;
    }
    c.shared_folder_leave_seq = c.shared_folder_leave_seq.wrapping_add(1);
    let seq = c.shared_folder_leave_seq;
    c.shared_folders.loading_leave = true;
    c.shared_folders.error = None;
    let req = functions::chatlists::GetLeaveChatlistSuggestions {
        chatlist: chatlist_input(filter_id),
    };
    if let Err(err) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::GetLeaveFolderSuggestions { filter_id, seq },
    ) {
        c.shared_folders.loading_leave = false;
        set_error(c, err);
        return;
    }
    c.mark_dirty_slices(DirtySlices::DIALOGS);
}

pub(crate) fn on_leave_folder_suggestions(
    c: &mut TelegramClient,
    filter_id: i32,
    seq: u64,
    body: &[u8],
) {
    if seq != c.shared_folder_leave_seq {
        return;
    }
    c.shared_folders.loading_leave = false;
    let Ok(peers) = Vec::<enums::Peer>::from_bytes(body) else {
        set_error(
            c,
            "Unexpected leave suggestions reply from Telegram.".into(),
        );
        return;
    };
    let suggested_peers = peers
        .iter()
        .map(|p| peer_summary(c, peer_to_chat_id(p), true))
        .collect();
    c.shared_folders.leave_suggestions = Some(LeaveFolderSuggestions {
        filter_id,
        suggested_peers,
    });
    c.shared_folders.error = None;
    c.mark_dirty_slices(DirtySlices::DIALOGS);
}

pub(crate) fn handle_leave_shared_folder(
    c: &mut TelegramClient,
    filter_id: i32,
    peers: Vec<ChatId>,
) {
    if c.shared_folders.busy || filter_id <= 0 || !c.link.is_ready() {
        return;
    }
    let input_peers = collect_input_peers(c, &peers);
    c.shared_folders.busy = true;
    c.shared_folders.error = None;
    c.shared_folders.status_message = None;
    let req = functions::chatlists::LeaveChatlist {
        chatlist: chatlist_input(filter_id),
        peers: input_peers,
    };
    if let Err(err) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::LeaveSharedFolder { filter_id },
    ) {
        c.shared_folders.busy = false;
        set_error(c, err);
        return;
    }
    c.mark_dirty_slices(DirtySlices::DIALOGS);
}

pub(crate) fn on_shared_folder_left(
    c: &mut TelegramClient,
    filter_id: i32,
    body: &[u8],
    now_ms: u64,
) {
    c.shared_folders.busy = false;
    if let Ok(updates) = enums::Updates::from_bytes(body) {
        sync::process_updates(c, updates, now_ms);
    }
    c.shared_folders
        .chatlist_filter_ids
        .retain(|&id| id != filter_id);
    if c.shared_folders
        .leave_suggestions
        .as_ref()
        .is_some_and(|s| s.filter_id == filter_id)
    {
        c.shared_folders.leave_suggestions = None;
    }
    if c.shared_folders
        .updates
        .as_ref()
        .is_some_and(|u| u.filter_id == filter_id)
    {
        c.shared_folders.updates = None;
    }
    if c.shared_folders.active_filter_id == Some(filter_id) {
        c.shared_folders.active_filter_id = None;
        c.shared_folders.exported_invites.clear();
    }
    c.shared_folders.error = None;
    c.shared_folders.status_message = Some("Left shared folder.".into());
    c.send_rpc_tracked(
        &functions::messages::GetDialogFilters,
        PendingRpc::GetDialogFilters,
    );
    c.mark_dirty_slices(DirtySlices::DIALOGS);
}

pub(crate) fn on_rpc_error(c: &mut TelegramClient, err: &RpcErrorInfo) {
    c.shared_folders.loading_invites = false;
    c.shared_folders.loading_preview = false;
    c.shared_folders.loading_updates = false;
    c.shared_folders.loading_leave = false;
    c.shared_folders.busy = false;
    set_error(c, format_rpc_error(err));
}

pub(crate) fn on_disconnect(c: &mut TelegramClient) {
    let had_work = c.shared_folders.loading_invites
        || c.shared_folders.loading_preview
        || c.shared_folders.loading_updates
        || c.shared_folders.loading_leave
        || c.shared_folders.busy;
    c.shared_folders.loading_invites = false;
    c.shared_folders.loading_preview = false;
    c.shared_folders.loading_updates = false;
    c.shared_folders.loading_leave = false;
    c.shared_folders.busy = false;
    if had_work {
        c.mark_dirty_slices(DirtySlices::DIALOGS);
    }
}

pub(crate) fn clear_state(c: &mut TelegramClient) {
    c.shared_folders = SharedFoldersState::default();
    c.shared_folder_seq = 0;
    c.shared_folder_preview_seq = 0;
    c.shared_folder_updates_seq = 0;
    c.shared_folder_leave_seq = 0;
}

fn set_error(c: &mut TelegramClient, message: String) {
    c.shared_folders.error = Some(message);
    c.mark_dirty_slices(DirtySlices::DIALOGS);
}
