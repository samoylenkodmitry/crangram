//! Group and channel identity, public username, history visibility, signatures,
//! content protection, and basic-group migration RPC orchestration (`G03`).

pub(super) mod links;

use crangram_mtproto::RpcErrorInfo;
use crangram_tl::{
    TlDeserialize,
    api::{enums, functions, types},
};

use super::{PendingRpc, TelegramClient, format_rpc_error, sync, tracked_rpc};
use crate::{
    ChatId, ChatSettingsState, DirtySlices, EditableChatKind, MAX_CHAT_ABOUT_LEN,
    MAX_CHAT_TITLE_LEN, UsernameCheckState, validate_public_username,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PreHistoryVisibility {
    Visible,
    Hidden,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ContentProtection {
    Allowed,
    Protected,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SignatureOptions {
    pub(crate) signatures_enabled: bool,
    pub(crate) profiles_enabled: bool,
}

pub(crate) fn handle_open_settings(c: &mut TelegramClient, chat: ChatId) {
    let kind = match chat {
        ChatId::Group(_) => EditableChatKind::BasicGroup,
        ChatId::Channel(cid) => {
            if c.chats.get(&cid).is_some_and(|r| r.is_broadcast) {
                EditableChatKind::Channel
            } else {
                EditableChatKind::Supergroup
            }
        }
        ChatId::User(_) | ChatId::Secret(_) => return,
    };

    let rec = match chat {
        ChatId::Group(cid) | ChatId::Channel(cid) => c.chats.get(&cid),
        _ => None,
    };
    let title = rec.map_or_else(
        || {
            c.dialogs
                .get(&chat.stable_key())
                .map_or_default(|d| d.title.clone())
        },
        |r| r.title.clone(),
    );
    let username = rec.and_then(|r| r.username.clone());
    let no_forwards = rec.is_some_and(|r| r.protected);
    let signatures_enabled = rec.is_some_and(|r| r.signatures);
    let signature_profiles_enabled = rec.is_some_and(|r| r.signature_profiles);
    let can_change_info = rec.is_some_and(|r| r.can_change_info);

    links::cancel_reads(c);
    c.chat_settings = ChatSettingsState {
        chat: Some(chat),
        kind,
        loaded: false,
        loading: true,
        busy: false,
        error: None,
        status_message: None,
        title,
        about: String::new(),
        username,
        can_set_username: false,
        pre_history_hidden: false,
        signatures_enabled,
        signature_profiles_enabled,
        no_forwards,
        can_change_info,
        can_migrate: kind == EditableChatKind::BasicGroup && can_change_info,
        migrated_to: None,
        username_check: UsernameCheckState::Idle,
        discussion: None,
    };

    if !c.link.is_ready() {
        c.chat_settings.loading = false;
        c.chat_settings.error = Some("Reconnect to load group settings".into());
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
        return;
    }

    let send_res = match chat {
        ChatId::Group(cid) => tracked_rpc(
            &mut c.link,
            &mut c.pending_rpcs,
            &functions::messages::GetFullChat { chat_id: cid },
            PendingRpc::GetChatSettings { chat },
        ),
        ChatId::Channel(cid) => match c.input_channel_for(cid) {
            Some(channel) => tracked_rpc(
                &mut c.link,
                &mut c.pending_rpcs,
                &functions::channels::GetFullChannel { channel },
                PendingRpc::GetChatSettings { chat },
            ),
            None => Err(crate::updates::CHANNEL_UNAVAILABLE.into()),
        },
        _ => return,
    };
    if let Err(reason) = send_res {
        c.chat_settings.loading = false;
        c.chat_settings.error = Some(reason);
    }
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

pub(crate) fn handle_close_settings(c: &mut TelegramClient) {
    links::cancel_reads(c);
    if c.chat_settings.chat.is_some() {
        c.chat_settings = ChatSettingsState::default();
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
    }
}

pub(crate) fn on_full_settings_result(c: &mut TelegramClient, chat: ChatId, body: &[u8]) {
    if c.chat_settings.chat != Some(chat) {
        return;
    }
    let Ok(resp) = types::messages::ChatFull::from_bytes(body) else {
        c.chat_settings.loading = false;
        c.chat_settings.error = Some("Unexpected group settings reply from Telegram".into());
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
        return;
    };
    sync::ingest_users_chats(c, &resp.users, &resp.chats);

    let rec = match chat {
        ChatId::Group(cid) | ChatId::Channel(cid) => c.chats.get(&cid).cloned(),
        _ => None,
    };
    match resp.full_chat {
        enums::ChatFull::ChatFull(full) => {
            c.chat_settings.kind = EditableChatKind::BasicGroup;
            c.chat_settings.about = full.about;
            c.chat_settings.can_set_username = full.can_set_username;
            c.chat_settings.pre_history_hidden = false;
        }
        enums::ChatFull::ChannelFull(full) => {
            if chat != ChatId::Channel(full.id) {
                c.chat_settings.loading = false;
                c.chat_settings.error = Some("Telegram returned a different chat".into());
                c.mark_dirty_slices(DirtySlices::CHAT_INFO);
                return;
            }
            c.chat_settings.discussion = links::settings(c, &resp.chats, &full);
            c.chat_settings.kind = if rec.as_ref().is_some_and(|r| r.is_broadcast) {
                EditableChatKind::Channel
            } else {
                EditableChatKind::Supergroup
            };
            c.chat_settings.about = full.about;
            c.chat_settings.can_set_username = full.can_set_username;
            c.chat_settings.pre_history_hidden = full.hidden_prehistory;
        }
        enums::ChatFull::CommunityFull(_) => {
            c.chat_settings.loading = false;
            c.chat_settings.error = Some("Unsupported community settings format".into());
            c.mark_dirty_slices(DirtySlices::CHAT_INFO);
            return;
        }
    }

    if let Some(r) = rec {
        c.chat_settings.title = r.title;
        c.chat_settings.username = r.username;
        c.chat_settings.no_forwards = r.protected;
        c.chat_settings.signatures_enabled = r.signatures;
        c.chat_settings.signature_profiles_enabled = r.signature_profiles;
        c.chat_settings.can_change_info = r.can_change_info;
    } else {
        c.chat_settings.can_change_info = false;
    }
    c.chat_settings.can_migrate =
        c.chat_settings.kind == EditableChatKind::BasicGroup && c.chat_settings.can_change_info;
    c.chat_settings.loaded = true;
    c.chat_settings.loading = false;
    c.chat_settings.error = None;
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

pub(crate) fn on_full_settings_error(c: &mut TelegramClient, chat: ChatId, err: &RpcErrorInfo) {
    if c.chat_settings.chat != Some(chat) {
        return;
    }
    c.chat_settings.loading = false;
    c.chat_settings.error = Some(format_rpc_error(err));
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

pub(crate) fn handle_update_identity(
    c: &mut TelegramClient,
    chat: ChatId,
    title: String,
    about: String,
) {
    if !require_info_permission(c, chat) {
        return;
    }
    let clean_title = title.trim().to_owned();
    let clean_about = about.trim().to_owned();
    if clean_title.is_empty() {
        set_error(c, "Title cannot be empty");
        return;
    }
    if clean_title.chars().count() > MAX_CHAT_TITLE_LEN {
        set_error(
            c,
            &format!("Title must be at most {MAX_CHAT_TITLE_LEN} characters"),
        );
        return;
    }
    if clean_about.chars().count() > MAX_CHAT_ABOUT_LEN {
        set_error(
            c,
            &format!("Description must be at most {MAX_CHAT_ABOUT_LEN} characters"),
        );
        return;
    }
    if !c.link.is_ready() {
        set_error(c, "Reconnect to save group settings");
        return;
    }

    let title_changed = clean_title != c.chat_settings.title;
    let about_changed = clean_about != c.chat_settings.about;
    if !title_changed && !about_changed {
        c.chat_settings.error = None;
        c.chat_settings.status_message = Some("No changes to save".into());
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
        return;
    }

    c.chat_settings.error = None;
    c.chat_settings.status_message = None;
    let mut sent = 0usize;
    let mut first_error: Option<String> = None;

    if title_changed {
        let res = match chat {
            ChatId::Group(cid) => tracked_rpc(
                &mut c.link,
                &mut c.pending_rpcs,
                &functions::messages::EditChatTitle {
                    chat_id: cid,
                    title: clean_title.clone(),
                },
                PendingRpc::EditChatTitle {
                    chat,
                    title: clean_title,
                },
            ),
            ChatId::Channel(cid) => match c.input_channel_for(cid) {
                Some(channel) => tracked_rpc(
                    &mut c.link,
                    &mut c.pending_rpcs,
                    &functions::channels::EditTitle {
                        channel,
                        title: clean_title.clone(),
                    },
                    PendingRpc::EditChatTitle {
                        chat,
                        title: clean_title,
                    },
                ),
                None => Err(crate::updates::CHANNEL_UNAVAILABLE.into()),
            },
            _ => Err("Unsupported chat type".into()),
        };
        match res {
            Ok(_) => sent += 1,
            Err(err) => {
                first_error.get_or_insert(err);
            }
        }
    }

    if about_changed {
        let res = match c.input_peer_for(chat) {
            Some(peer) => tracked_rpc(
                &mut c.link,
                &mut c.pending_rpcs,
                &functions::messages::EditChatAbout {
                    peer,
                    about: clean_about.clone(),
                },
                PendingRpc::EditChatAbout {
                    chat,
                    about: clean_about,
                },
            ),
            None => Err("Chat peer is unavailable".into()),
        };
        match res {
            Ok(_) => sent += 1,
            Err(err) => {
                first_error.get_or_insert(err);
            }
        }
    }

    c.chat_settings.busy = sent > 0 || has_pending_mutations(&c.pending_rpcs, chat);
    c.chat_settings.error = first_error;
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

pub(crate) fn on_edit_title_result(
    c: &mut TelegramClient,
    chat: ChatId,
    title: String,
    body: &[u8],
    now_ms: u64,
) {
    if enums::Updates::from_bytes(body).is_err() {
        c.chat_settings.busy = has_pending_mutations(&c.pending_rpcs, chat);
        c.chat_settings.error = Some("Unexpected title update reply from Telegram".into());
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
        return;
    }
    sync::handle_updates_bytes(c, body, now_ms);
    if let ChatId::Group(cid) | ChatId::Channel(cid) = chat
        && let Some(rec) = c.chats.get_mut(&cid)
    {
        rec.title.clone_from(&title);
    }
    if let Some(dialog) = c.dialogs.get_mut(&chat.stable_key()) {
        dialog.title.clone_from(&title);
    }
    if let Some(info) = c.chat_info.as_mut()
        && info.chat == chat
    {
        info.title.clone_from(&title);
    }
    if c.chat_settings.chat == Some(chat) {
        c.chat_settings.title = title;
        if c.chat_settings.error.is_none() {
            c.chat_settings.status_message = Some("Group identity updated".into());
        }
    }
    c.chat_settings.busy = has_pending_mutations(&c.pending_rpcs, chat);
    c.mark_dirty_slices(DirtySlices::CHAT_INFO.union(DirtySlices::DIALOGS));
}

pub(crate) fn on_edit_about_result(
    c: &mut TelegramClient,
    chat: ChatId,
    about: String,
    body: &[u8],
) {
    c.chat_settings.busy = has_pending_mutations(&c.pending_rpcs, chat);
    if !matches!(bool::from_bytes(body), Ok(true)) {
        if c.chat_settings.chat == Some(chat) {
            c.chat_settings.error = Some("Telegram declined updating the description".into());
        }
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
        return;
    }
    if let Some(info) = c.chat_info.as_mut()
        && info.chat == chat
    {
        info.bio.clone_from(&about);
    }
    if c.chat_settings.chat == Some(chat) {
        c.chat_settings.about = about;
        if c.chat_settings.error.is_none() {
            c.chat_settings.status_message = Some("Group identity updated".into());
        }
    }
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

pub(crate) fn handle_check_username(c: &mut TelegramClient, chat: ChatId, raw_username: String) {
    if !require_username_permission(c, chat) {
        return;
    }
    let ChatId::Channel(cid) = chat else {
        set_error(
            c,
            "Migrate to a supergroup before setting a public username",
        );
        return;
    };
    let candidate = match validate_public_username(&raw_username) {
        Ok(u) if !u.is_empty() => u,
        Ok(_) => {
            c.chat_settings.username_check = UsernameCheckState::Idle;
            c.mark_dirty_slices(DirtySlices::CHAT_INFO);
            return;
        }
        Err(reason) => {
            c.chat_settings.username_check = UsernameCheckState::Unavailable {
                username: raw_username.trim().trim_start_matches('@').to_owned(),
                reason,
            };
            c.mark_dirty_slices(DirtySlices::CHAT_INFO);
            return;
        }
    };
    if !c.link.is_ready() {
        set_error(c, "Reconnect to check username availability");
        return;
    }
    let Some(channel) = c.input_channel_for(cid) else {
        set_error(c, crate::updates::CHANNEL_UNAVAILABLE);
        return;
    };

    c.chat_settings.username_check = UsernameCheckState::Checking(candidate.clone());
    c.chat_settings.error = None;
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &functions::channels::CheckUsername {
            channel,
            username: candidate.clone(),
        },
        PendingRpc::CheckChatUsername {
            chat,
            username: candidate,
        },
    ) {
        c.chat_settings.username_check = UsernameCheckState::Idle;
        c.chat_settings.error = Some(reason);
    }
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

pub(crate) fn on_check_username_result(
    c: &mut TelegramClient,
    chat: ChatId,
    username: String,
    body: &[u8],
) {
    if c.chat_settings.chat != Some(chat) {
        return;
    }
    match bool::from_bytes(body) {
        Ok(true) => {
            c.chat_settings.username_check = UsernameCheckState::Available(username);
        }
        Ok(false) => {
            c.chat_settings.username_check = UsernameCheckState::Unavailable {
                username,
                reason: "Username is already taken".into(),
            };
        }
        Err(_) => {
            c.chat_settings.username_check = UsernameCheckState::Unavailable {
                username,
                reason: "Unexpected username check reply".into(),
            };
        }
    }
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

pub(crate) fn on_check_username_error(
    c: &mut TelegramClient,
    chat: ChatId,
    username: String,
    err: &RpcErrorInfo,
) {
    if c.chat_settings.chat != Some(chat) {
        return;
    }
    c.chat_settings.username_check = UsernameCheckState::Unavailable {
        username,
        reason: format_rpc_error(err),
    };
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

pub(crate) fn handle_update_username(c: &mut TelegramClient, chat: ChatId, raw_username: String) {
    if !require_username_permission(c, chat) {
        return;
    }
    let ChatId::Channel(cid) = chat else {
        set_error(
            c,
            "Migrate to a supergroup before setting a public username",
        );
        return;
    };
    let clean = match validate_public_username(&raw_username) {
        Ok(u) => u,
        Err(reason) => {
            set_error(c, &reason);
            return;
        }
    };
    if !c.link.is_ready() {
        set_error(c, "Reconnect to update the public username");
        return;
    }
    let Some(channel) = c.input_channel_for(cid) else {
        set_error(c, crate::updates::CHANNEL_UNAVAILABLE);
        return;
    };

    c.chat_settings.busy = true;
    c.chat_settings.error = None;
    c.chat_settings.status_message = None;
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &functions::channels::UpdateUsername {
            channel,
            username: clean.clone(),
        },
        PendingRpc::UpdateChatUsername {
            chat,
            username: clean,
        },
    ) {
        c.chat_settings.busy = has_pending_mutations(&c.pending_rpcs, chat);
        c.chat_settings.error = Some(reason);
    }
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

pub(crate) fn on_update_username_result(
    c: &mut TelegramClient,
    chat: ChatId,
    username: String,
    body: &[u8],
) {
    c.chat_settings.busy = has_pending_mutations(&c.pending_rpcs, chat);
    if !matches!(bool::from_bytes(body), Ok(true)) {
        if c.chat_settings.chat == Some(chat) {
            c.chat_settings.error = Some("Telegram declined updating the public username".into());
        }
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
        return;
    }
    let stored = (!username.is_empty()).then_some(username);
    if let ChatId::Channel(cid) = chat
        && let Some(rec) = c.chats.get_mut(&cid)
    {
        rec.username.clone_from(&stored);
    }
    if let Some(info) = c.chat_info.as_mut()
        && info.chat == chat
    {
        info.username.clone_from(&stored);
    }
    if c.chat_settings.chat == Some(chat) {
        c.chat_settings.username.clone_from(&stored);
        c.chat_settings.username_check = UsernameCheckState::Idle;
        c.chat_settings.error = None;
        c.chat_settings.status_message = Some(if stored.is_some() {
            "Public username updated".into()
        } else {
            "Public username cleared (private)".into()
        });
    }
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

pub(crate) fn handle_set_pre_history_hidden(
    c: &mut TelegramClient,
    chat: ChatId,
    visibility: PreHistoryVisibility,
) {
    if !require_info_permission(c, chat) {
        return;
    }
    if c.chat_settings.kind != EditableChatKind::Supergroup {
        set_error(c, "Pre-join history visibility applies only to supergroups");
        return;
    }
    let ChatId::Channel(cid) = chat else {
        return;
    };
    if !c.link.is_ready() {
        set_error(c, "Reconnect to change history visibility");
        return;
    }
    let Some(channel) = c.input_channel_for(cid) else {
        set_error(c, crate::updates::CHANNEL_UNAVAILABLE);
        return;
    };
    let hidden = visibility == PreHistoryVisibility::Hidden;
    c.chat_settings.busy = true;
    c.chat_settings.error = None;
    c.chat_settings.status_message = None;
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &functions::channels::TogglePreHistoryHidden {
            channel,
            enabled: hidden,
        },
        PendingRpc::TogglePreHistoryHidden { chat, visibility },
    ) {
        c.chat_settings.busy = has_pending_mutations(&c.pending_rpcs, chat);
        c.chat_settings.error = Some(reason);
    }
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

pub(crate) fn on_toggle_pre_history_result(
    c: &mut TelegramClient,
    chat: ChatId,
    visibility: PreHistoryVisibility,
    body: &[u8],
    now_ms: u64,
) {
    if enums::Updates::from_bytes(body).is_err() {
        c.chat_settings.busy = has_pending_mutations(&c.pending_rpcs, chat);
        c.chat_settings.error = Some("Unexpected history visibility reply from Telegram".into());
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
        return;
    }
    sync::handle_updates_bytes(c, body, now_ms);
    if c.chat_settings.chat == Some(chat) {
        let hidden = visibility == PreHistoryVisibility::Hidden;
        c.chat_settings.pre_history_hidden = hidden;
        c.chat_settings.error = None;
        c.chat_settings.status_message = Some(if hidden {
            "Chat history hidden for new members".into()
        } else {
            "Chat history visible for new members".into()
        });
    }
    c.chat_settings.busy = has_pending_mutations(&c.pending_rpcs, chat);
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

pub(crate) fn handle_set_signatures(
    c: &mut TelegramClient,
    chat: ChatId,
    options: SignatureOptions,
) {
    if !require_info_permission(c, chat) {
        return;
    }
    if c.chat_settings.kind != EditableChatKind::Channel {
        set_error(c, "Post signatures apply only to broadcast channels");
        return;
    }
    let ChatId::Channel(cid) = chat else {
        return;
    };
    if !c.link.is_ready() {
        set_error(c, "Reconnect to change channel signatures");
        return;
    }
    let Some(channel) = c.input_channel_for(cid) else {
        set_error(c, crate::updates::CHANNEL_UNAVAILABLE);
        return;
    };
    let normalized = SignatureOptions {
        signatures_enabled: options.signatures_enabled,
        profiles_enabled: options.signatures_enabled && options.profiles_enabled,
    };
    c.chat_settings.busy = true;
    c.chat_settings.error = None;
    c.chat_settings.status_message = None;
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &functions::channels::ToggleSignatures {
            signatures_enabled: normalized.signatures_enabled,
            profiles_enabled: normalized.profiles_enabled,
            channel,
        },
        PendingRpc::ToggleSignatures {
            chat,
            options: normalized,
        },
    ) {
        c.chat_settings.busy = has_pending_mutations(&c.pending_rpcs, chat);
        c.chat_settings.error = Some(reason);
    }
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

pub(crate) fn on_toggle_signatures_result(
    c: &mut TelegramClient,
    chat: ChatId,
    options: SignatureOptions,
    body: &[u8],
    now_ms: u64,
) {
    if enums::Updates::from_bytes(body).is_err() {
        c.chat_settings.busy = has_pending_mutations(&c.pending_rpcs, chat);
        c.chat_settings.error = Some("Unexpected signatures reply from Telegram".into());
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
        return;
    }
    sync::handle_updates_bytes(c, body, now_ms);
    if let ChatId::Channel(cid) = chat
        && let Some(rec) = c.chats.get_mut(&cid)
    {
        rec.signatures = options.signatures_enabled;
        rec.signature_profiles = options.profiles_enabled;
    }
    if c.chat_settings.chat == Some(chat) {
        c.chat_settings.signatures_enabled = options.signatures_enabled;
        c.chat_settings.signature_profiles_enabled = options.profiles_enabled;
        c.chat_settings.error = None;
        c.chat_settings.status_message = Some(if options.signatures_enabled {
            "Author signatures enabled".into()
        } else {
            "Author signatures disabled".into()
        });
    }
    c.chat_settings.busy = has_pending_mutations(&c.pending_rpcs, chat);
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

pub(crate) fn handle_set_content_protection(
    c: &mut TelegramClient,
    chat: ChatId,
    protection: ContentProtection,
) {
    if !require_info_permission(c, chat) {
        return;
    }
    if !c.link.is_ready() {
        set_error(c, "Reconnect to change content protection");
        return;
    }
    let Some(peer) = c.input_peer_for(chat) else {
        set_error(c, "Chat peer is unavailable");
        return;
    };
    let protected = protection == ContentProtection::Protected;
    c.chat_settings.busy = true;
    c.chat_settings.error = None;
    c.chat_settings.status_message = None;
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &functions::messages::ToggleNoForwards {
            peer,
            enabled: protected,
            request_msg_id: None,
        },
        PendingRpc::ToggleNoForwards { chat, protection },
    ) {
        c.chat_settings.busy = has_pending_mutations(&c.pending_rpcs, chat);
        c.chat_settings.error = Some(reason);
    }
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

pub(crate) fn handle_toggle_private_no_forwards(
    c: &mut TelegramClient,
    chat: ChatId,
    protection: ContentProtection,
    request_msg_id: Option<i32>,
) {
    if !matches!(chat, ChatId::User(_)) {
        return;
    }
    if !c.link.is_ready() {
        c.status_banner = Some("Reconnect to update private chat sharing restrictions".into());
        c.mark_dirty_slices(DirtySlices::BANNER);
        return;
    }
    let Some(peer) = c.input_peer_for(chat) else {
        c.status_banner = Some("Private chat peer is unavailable".into());
        c.mark_dirty_slices(DirtySlices::BANNER);
        return;
    };
    let protected = protection == ContentProtection::Protected;
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &functions::messages::ToggleNoForwards {
            peer,
            enabled: protected,
            request_msg_id,
        },
        PendingRpc::ToggleNoForwards { chat, protection },
    ) {
        c.status_banner = Some(reason);
        c.mark_dirty_slices(DirtySlices::BANNER);
    }
}

pub(crate) fn on_toggle_no_forwards_result(
    c: &mut TelegramClient,
    chat: ChatId,
    protection: ContentProtection,
    body: &[u8],
    now_ms: u64,
) {
    if enums::Updates::from_bytes(body).is_err() {
        c.chat_settings.busy = has_pending_mutations(&c.pending_rpcs, chat);
        c.chat_settings.error = Some("Unexpected content protection reply from Telegram".into());
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
        return;
    }
    sync::handle_updates_bytes(c, body, now_ms);
    let protected = protection == ContentProtection::Protected;
    if let ChatId::Group(cid) | ChatId::Channel(cid) = chat
        && let Some(rec) = c.chats.get_mut(&cid)
    {
        rec.protected = protected;
    }
    if matches!(chat, ChatId::User(_)) {
        let entry = c
            .private_no_forwards_by_chat
            .entry(chat.stable_key())
            .or_default();
        entry.my_enabled = protected;
        entry.pending_request_msg_id = None;
        let updated = *entry;
        if let Some(info) = c.chat_info.as_mut().filter(|i| i.chat == chat) {
            info.extended.private_no_forwards = Some(updated);
        }
        c.status_banner = Some(if protected {
            "Forwarding and saving restricted in this private chat".into()
        } else {
            "Forwarding and saving allowed in this private chat".into()
        });
        c.mark_dirty_slices(DirtySlices::BANNER);
    }
    sync_chat_message_protection(c, chat, protection);
    if c.chat_settings.chat == Some(chat) {
        c.chat_settings.no_forwards = protected;
        c.chat_settings.error = None;
        c.chat_settings.status_message = Some(if protected {
            "Content protection enabled (forwarding restricted)".into()
        } else {
            "Content protection disabled".into()
        });
        c.chat_settings.busy = has_pending_mutations(&c.pending_rpcs, chat);
    }
    c.mark_dirty_slices(DirtySlices::CHAT_INFO.union(DirtySlices::MESSAGES));
}

pub(crate) fn record_own_protection(
    c: &mut TelegramClient,
    extracted: &crate::updates::ExtractedMessage,
) {
    let msg_key = (extracted.chat.stable_key(), extracted.message.id);
    if extracted.own_protected {
        c.individually_protected_messages.insert(msg_key);
    } else {
        c.individually_protected_messages.remove(&msg_key);
    }
}

pub(crate) fn sync_chat_message_protection(
    c: &mut TelegramClient,
    chat: ChatId,
    protection: ContentProtection,
) {
    let chat_protected = protection == ContentProtection::Protected;
    let key = chat.stable_key();
    if chat_protected {
        super::draft_reply::forget_matching(c, |owner, reply| {
            owner == key && reply.quote().is_some()
        });
    }
    let mut changed = false;
    if let Some(rows) = c.messages.get_mut(&key) {
        for msg in rows {
            let effective = chat_protected
                || msg.is_service
                || c.individually_protected_messages.contains(&(key, msg.id));
            if msg.protected != effective {
                msg.protected = effective;
                changed = true;
            }
        }
    }
    super::discussion::sync_chat_protection(c, chat, protection);
    if changed && c.active_chat == Some(chat) {
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
}

pub(crate) fn handle_migrate_chat(c: &mut TelegramClient, chat: ChatId) {
    if !require_migrate_permission(c, chat) {
        return;
    }
    let ChatId::Group(cid) = chat else {
        set_error(
            c,
            "Only legacy basic groups can be migrated to a supergroup",
        );
        return;
    };
    if c.chat_settings.kind != EditableChatKind::BasicGroup {
        set_error(c, "Group is already a supergroup");
        return;
    }
    if !c.link.is_ready() {
        set_error(c, "Reconnect to migrate this group");
        return;
    }

    c.chat_settings.busy = true;
    c.chat_settings.error = None;
    c.chat_settings.status_message = None;
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &functions::messages::MigrateChat { chat_id: cid },
        PendingRpc::MigrateChat { chat },
    ) {
        c.chat_settings.busy = has_pending_mutations(&c.pending_rpcs, chat);
        c.chat_settings.error = Some(reason);
    }
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

pub(crate) fn on_migrate_chat_result(
    c: &mut TelegramClient,
    old_chat: ChatId,
    body: &[u8],
    now_ms: u64,
) {
    let Ok(updates) = enums::Updates::from_bytes(body) else {
        c.chat_settings.busy = has_pending_mutations(&c.pending_rpcs, old_chat);
        c.chat_settings.error = Some("Unexpected group migration reply from Telegram".into());
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
        return;
    };
    let migrated_channel_id = extract_migrated_channel_id(&updates);
    sync::handle_updates_bytes(c, body, now_ms);

    let new_chat = migrated_channel_id.map(ChatId::Channel);
    if let Some(target) = new_chat {
        if c.active_chat == Some(old_chat) {
            c.active_chat = Some(target);
        }
        if let Some(info) = c.chat_info.as_mut()
            && info.chat == old_chat
        {
            info.chat = target;
        }
    }
    if c.chat_settings.chat == Some(old_chat) {
        if let Some(target) = new_chat {
            c.chat_settings.chat = Some(target);
            c.chat_settings.migrated_to = Some(target);
            if let ChatId::Channel(cid) = target {
                c.chat_settings.can_change_info =
                    c.chats.get(&cid).is_some_and(|r| r.can_change_info);
            }
        }
        c.chat_settings.kind = EditableChatKind::Supergroup;
        c.chat_settings.can_migrate = false;
        c.chat_settings.can_set_username = c.chat_settings.can_change_info;
        c.chat_settings.error = None;
        c.chat_settings.status_message = Some("Migrated group to supergroup".into());
        c.status_banner = Some("Migrated group to supergroup".into());
    }
    c.chat_settings.busy = has_pending_mutations(&c.pending_rpcs, old_chat);
    c.mark_dirty();
}

pub(crate) fn on_mutation_error(c: &mut TelegramClient, chat: ChatId, err: &RpcErrorInfo) {
    c.chat_settings.busy = has_pending_mutations(&c.pending_rpcs, chat);
    if c.chat_settings.chat == Some(chat) {
        c.chat_settings.error = Some(format_rpc_error(err));
    }
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

pub(crate) fn on_disconnect(c: &mut TelegramClient) {
    let mut dirty = false;
    if c.chat_settings.loading {
        c.chat_settings.loading = false;
        c.chat_settings.error = Some("Disconnected from Telegram".into());
        dirty = true;
    }
    if let Some(link) = c.chat_settings.discussion.as_mut()
        && !matches!(link.panel, crate::discussion_link::DiscussionPanel::Closed)
    {
        link.panel = crate::discussion_link::DiscussionPanel::Closed;
        dirty = true;
    }
    if c.chat_settings.busy {
        c.chat_settings.busy = false;
        c.chat_settings.error = Some("Disconnected from Telegram".into());
        dirty = true;
    }
    if matches!(
        c.chat_settings.username_check,
        UsernameCheckState::Checking(_)
    ) {
        c.chat_settings.username_check = UsernameCheckState::Idle;
        dirty = true;
    }
    if dirty {
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
    }
}

pub(crate) fn clear_state(c: &mut TelegramClient) {
    c.chat_settings = ChatSettingsState::default();
}

fn require_mutation_target(c: &mut TelegramClient, chat: ChatId) -> bool {
    if c.chat_settings.chat != Some(chat) || !c.chat_settings.loaded {
        c.chat_settings.error = Some("Wait for group settings to finish loading".into());
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
        return false;
    }
    if c.chat_settings.busy || has_pending_mutations(&c.pending_rpcs, chat) {
        c.chat_settings.error = Some("Wait for the previous settings change to finish".into());
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
        return false;
    }
    true
}

fn require_info_permission(c: &mut TelegramClient, chat: ChatId) -> bool {
    if !require_mutation_target(c, chat) {
        return false;
    }
    if !c.chat_settings.can_change_info {
        set_error(c, "You do not have permission to edit group settings");
        return false;
    }
    true
}

fn require_username_permission(c: &mut TelegramClient, chat: ChatId) -> bool {
    if !require_mutation_target(c, chat) {
        return false;
    }
    if !c.chat_settings.can_set_username {
        set_error(
            c,
            "You do not have permission to change the public username",
        );
        return false;
    }
    true
}

fn require_migrate_permission(c: &mut TelegramClient, chat: ChatId) -> bool {
    if !require_info_permission(c, chat) {
        return false;
    }
    if !c.chat_settings.can_migrate {
        set_error(c, "You do not have permission to migrate this group");
        return false;
    }
    true
}

fn set_error(c: &mut TelegramClient, message: &str) {
    c.chat_settings.error = Some(message.to_owned());
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

fn has_pending_mutations(
    pending: &std::collections::HashMap<i64, PendingRpc>,
    chat: ChatId,
) -> bool {
    pending.values().any(|p| {
        matches!(
            p,
            PendingRpc::EditChatTitle { chat: target, .. }
                | PendingRpc::EditChatAbout { chat: target, .. }
                | PendingRpc::UpdateChatUsername { chat: target, .. }
                | PendingRpc::TogglePreHistoryHidden { chat: target, .. }
                | PendingRpc::ToggleSignatures { chat: target, .. }
                | PendingRpc::ToggleNoForwards { chat: target, .. }
                | PendingRpc::MigrateChat { chat: target }
                | PendingRpc::DiscussionLink {chat: target, ..}
                if *target == chat
        )
    })
}

fn extract_migrated_channel_id(updates: &enums::Updates) -> Option<i64> {
    let chats = match updates {
        enums::Updates::Updates(u) => &u.chats,
        enums::Updates::Combined(u) => &u.chats,
        _ => return None,
    };
    chats.iter().find_map(|chat| match chat {
        enums::Chat::Channel(ch) if ch.megagroup => Some(ch.id),
        _ => None,
    })
}
