//! Client orchestration for extended profiles (birthday, personal channel, saved music, colors,
//! emoji status, paginated groups in common) and contact-specific profile photos (`D07`).

use crangram_mtproto::RpcErrorInfo;
use crangram_tl::{
    TlDeserialize,
    api::{enums, functions, types},
};

use super::{PendingRpc, TelegramClient, format_rpc_error, sync, tracked_rpc};
use crate::{
    ChatId, CommonChatSummary, CommonChatsPage, ContactPhotoAction, DirtySlices,
    EmojiStatusSummary, ExtendedProfileView, PeerColorSummary, PeerColorTarget,
    PersonalChannelSummary, ProfileBirthday, ProfileMusicAction, SelfExtendedProfileState,
    extended_profile::{
        extract_emoji_status, extract_music_track, extract_peer_color, extract_photo_preview,
    },
    media::UploadPayload,
    updates::expand_stripped_jpeg,
};

const COMMON_CHATS_LIMIT: i32 = 30;
const SAVED_MUSIC_LIMIT: i32 = 30;

pub(crate) fn populate_user_extended(
    c: &TelegramClient,
    uid: i64,
    full: &types::UserFull,
) -> ExtendedProfileView {
    let user = c.users.get(&uid);
    let personal_channel = full.personal_channel_id.and_then(|cid| {
        c.chats.get(&cid).map(|ch| PersonalChannelSummary {
            chat: ChatId::Channel(cid),
            title: ch.title.clone(),
            username: ch.username.clone(),
            member_count: ch.participants_count,
        })
    });
    let pinned_music = full.saved_music.as_ref().and_then(extract_music_track);
    ExtendedProfileView {
        gift_access: user
            .filter(|u| !u.is_bot && !full.blocked)
            .and_then(|_| super::gift_shop::user_access(full.disallowed_gifts.as_ref())),
        accepts_collectibles: user.is_some_and(|u| !u.is_bot)
            && !full.blocked
            && c.session.user_id.is_some_and(|id| id != uid)
            && !full
                .disallowed_gifts
                .as_ref()
                .is_some_and(|s| s.disallow_unique_stargifts),
        gift_shop: None,
        bot_chat: None,
        gifts: crate::ProfileGifts::advertised(full.stargifts_count),
        business: crate::BusinessProfile::read(full),
        local_preview: false,
        birthday: full.birthday.as_ref().and_then(ProfileBirthday::from_tl),
        personal_channel,
        pinned_music,
        saved_music: Vec::new(),
        saved_music_count: None,
        saved_music_loading: false,
        name_color: user.and_then(|u| u.name_color.clone()),
        profile_color: user.and_then(|u| u.profile_color.clone()),
        emoji_status: user.and_then(|u| u.emoji_status.clone()),
        has_personal_photo: full.personal_photo.is_some(),
        personal_photo_bytes: extract_photo_preview(full.personal_photo.as_ref()),
        has_fallback_photo: full.fallback_photo.is_some(),
        contact_photo_busy: is_contact_photo_busy(c, uid),
        contact_photo_status: None,
        common_chats: Vec::new(),
        common_chats_loaded: false,
        common_chats_loading: false,
        common_chats_has_more: full.common_chats_count > 0,
        private_no_forwards: None,
    }
}

pub(crate) fn populate_channel_extended(c: &TelegramClient, cid: i64) -> ExtendedProfileView {
    let ch = c.chats.get(&cid);
    ExtendedProfileView {
        name_color: ch.and_then(|r| r.name_color.clone()),
        profile_color: ch.and_then(|r| r.profile_color.clone()),
        emoji_status: ch.and_then(|r| r.emoji_status.clone()),
        ..ExtendedProfileView::default()
    }
}

pub(crate) fn handle_load_common_chats(
    c: &mut TelegramClient,
    chat: ChatId,
    page: CommonChatsPage,
) {
    let ChatId::User(uid) = chat else {
        return;
    };
    let Some(access_hash) = c.users.get(&uid).map(|u| u.access_hash) else {
        return;
    };
    let max_id = {
        let Some(info) = c.chat_info.as_mut().filter(|i| i.chat == chat) else {
            return;
        };
        if info.extended.common_chats_loading {
            return;
        }
        let cursor = match page {
            CommonChatsPage::First => 0,
            CommonChatsPage::More => info
                .extended
                .common_chats
                .last()
                .map_or(0, |entry| bare_chat_id(entry.chat)),
        };
        info.extended.common_chats_loading = true;
        cursor
    };
    c.common_chats_seq = c.common_chats_seq.wrapping_add(1);
    let seq = c.common_chats_seq;
    let req = functions::messages::GetCommonChats {
        user_id: enums::InputUser::InputUser(types::InputUser {
            user_id: uid,
            access_hash,
        }),
        max_id,
        limit: COMMON_CHATS_LIMIT,
    };
    if let Err(err) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::GetCommonChats { chat, seq, page },
    ) {
        if let Some(info) = c.chat_info.as_mut().filter(|i| i.chat == chat) {
            info.extended.common_chats_loading = false;
        }
        c.status_banner = Some(err);
        c.mark_dirty();
        return;
    }
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

pub(crate) fn on_common_chats_result(
    c: &mut TelegramClient,
    chat: ChatId,
    seq: u64,
    page: CommonChatsPage,
    body: &[u8],
) {
    if seq != c.common_chats_seq {
        return;
    }
    let Ok(resp) = enums::messages::Chats::from_bytes(body) else {
        on_common_chats_failed(c, chat, seq, "Unexpected groups-in-common reply".into());
        return;
    };
    let (chats, total_opt) = match resp {
        enums::messages::Chats::Chats(ch) => (ch.chats, None),
        enums::messages::Chats::Slice(sl) => (sl.chats, Some(sl.count)),
    };
    sync::ingest_users_chats(c, &[], &chats);
    let received_len = chats.len();
    let entries: Vec<CommonChatSummary> = chats
        .iter()
        .filter_map(|raw| common_chat_entry(c, raw))
        .collect();
    let Some(info) = c.chat_info.as_mut().filter(|i| i.chat == chat) else {
        return;
    };
    info.extended.common_chats_loading = false;
    info.extended.common_chats_loaded = true;
    if page == CommonChatsPage::First {
        info.extended.common_chats = entries;
    } else {
        for entry in entries {
            if !info
                .extended
                .common_chats
                .iter()
                .any(|existing| existing.chat == entry.chat)
            {
                info.extended.common_chats.push(entry);
            }
        }
    }
    info.extended.common_chats_has_more = match total_opt {
        Some(total) => (info.extended.common_chats.len() as i32) < total && received_len > 0,
        None => (received_len as i32) >= COMMON_CHATS_LIMIT,
    };
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

pub(crate) fn on_common_chats_failed(c: &mut TelegramClient, chat: ChatId, seq: u64, err: String) {
    if seq != c.common_chats_seq {
        return;
    }
    if let Some(info) = c.chat_info.as_mut().filter(|i| i.chat == chat) {
        info.extended.common_chats_loading = false;
    }
    c.status_banner = Some(err);
    c.mark_dirty();
}

pub(crate) fn handle_load_saved_music(c: &mut TelegramClient, chat: ChatId) {
    let ChatId::User(uid) = chat else {
        return;
    };
    let input_user = if c.session.user_id == Some(uid) {
        enums::InputUser::Self_(types::InputUserSelf)
    } else if let Some(u) = c.users.get(&uid) {
        enums::InputUser::InputUser(types::InputUser {
            user_id: uid,
            access_hash: u.access_hash,
        })
    } else {
        return;
    };
    if let Some(info) = c.chat_info.as_mut().filter(|i| i.chat == chat) {
        if info.extended.saved_music_loading {
            return;
        }
        info.extended.saved_music_loading = true;
    }
    c.saved_music_seq = c.saved_music_seq.wrapping_add(1);
    let seq = c.saved_music_seq;
    let req = functions::users::GetSavedMusic {
        id: input_user,
        offset: 0,
        limit: SAVED_MUSIC_LIMIT,
        hash: 0,
    };
    if let Err(err) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::GetSavedMusic { chat, seq },
    ) {
        if let Some(info) = c.chat_info.as_mut().filter(|i| i.chat == chat) {
            info.extended.saved_music_loading = false;
        }
        c.status_banner = Some(err);
        c.mark_dirty();
        return;
    }
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

pub(crate) fn on_saved_music_result(c: &mut TelegramClient, chat: ChatId, seq: u64, body: &[u8]) {
    if seq != c.saved_music_seq {
        return;
    }
    let Ok(resp) = enums::users::SavedMusic::from_bytes(body) else {
        if let Some(info) = c.chat_info.as_mut().filter(|i| i.chat == chat) {
            info.extended.saved_music_loading = false;
        }
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
        return;
    };
    match resp {
        enums::users::SavedMusic::NotModified(nm) => {
            if let Some(info) = c.chat_info.as_mut().filter(|i| i.chat == chat) {
                info.extended.saved_music_loading = false;
                info.extended.saved_music_count = Some(nm.count);
            }
        }
        enums::users::SavedMusic::SavedMusic(sm) => {
            let tracks: Vec<_> = sm
                .documents
                .iter()
                .filter_map(extract_music_track)
                .collect();
            if let Some(info) = c.chat_info.as_mut().filter(|i| i.chat == chat) {
                info.extended.saved_music_loading = false;
                info.extended.saved_music_count = Some(sm.count);
                info.extended.saved_music.clone_from(&tracks);
            }
            if c.session.user_id.map(ChatId::User) == Some(chat) {
                c.self_extended_profile.saved_music = tracks;
                c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
            }
        }
    }
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

pub(crate) fn on_saved_music_error(c: &mut TelegramClient, chat: ChatId, seq: u64) {
    if seq != c.saved_music_seq {
        return;
    }
    if let Some(info) = c.chat_info.as_mut().filter(|i| i.chat == chat) {
        info.extended.saved_music_loading = false;
    }
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

pub(crate) fn handle_update_saved_music(
    c: &mut TelegramClient,
    doc_id: i64,
    access_hash: i64,
    file_reference: Vec<u8>,
    action: ProfileMusicAction,
) {
    if c.self_extended_profile.busy {
        return;
    }
    c.self_extended_profile.busy = true;
    c.self_extended_profile.error = None;
    c.self_extended_profile.status_message = None;
    let req = functions::account::SaveMusic {
        unsave: action == ProfileMusicAction::Unsave,
        id: enums::InputDocument::InputDocument(types::InputDocument {
            id: doc_id,
            access_hash,
            file_reference,
        }),
        after_id: None,
    };
    if let Err(err) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::SaveProfileMusic { doc_id, action },
    ) {
        c.self_extended_profile.busy = false;
        c.self_extended_profile.error = Some(err);
    }
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn on_save_music_result(
    c: &mut TelegramClient,
    doc_id: i64,
    action: ProfileMusicAction,
    body: &[u8],
) {
    c.self_extended_profile.busy = false;
    if !matches!(bool::from_bytes(body), Ok(true)) {
        c.self_extended_profile.error = Some("Telegram declined updating profile music".into());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        return;
    }
    match action {
        ProfileMusicAction::Unsave => {
            c.self_extended_profile
                .saved_music
                .retain(|t| t.doc_id != doc_id);
            if let Some(info) = c.chat_info.as_mut()
                && c.session.user_id.map(ChatId::User) == Some(info.chat)
            {
                info.extended.saved_music.retain(|t| t.doc_id != doc_id);
                if info.extended.pinned_music.as_ref().map(|t| t.doc_id) == Some(doc_id) {
                    info.extended.pinned_music = info.extended.saved_music.first().cloned();
                }
                c.mark_dirty_slices(DirtySlices::CHAT_INFO);
            }
            c.self_extended_profile.status_message = Some("Removed track from profile".into());
        }
        ProfileMusicAction::Save => {
            c.self_extended_profile.status_message = Some("Saved track to your profile".into());
            if let Some(uid) = c.session.user_id {
                handle_load_saved_music(c, ChatId::User(uid));
            }
        }
    }
    c.self_extended_profile.error = None;
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn is_contact_photo_busy(c: &TelegramClient, user_id: i64) -> bool {
    c.active_contact_photo_users.contains(&user_id)
        || c.media.has_pending_contact_photo_upload(user_id)
}

pub(crate) fn handle_set_contact_photo(
    c: &mut TelegramClient,
    user_id: i64,
    action: ContactPhotoAction,
    file_name: Option<String>,
    bytes: Option<Vec<u8>>,
) {
    if c.session.user_id == Some(user_id) {
        set_contact_photo_status(
            c,
            user_id,
            "Contact-specific photos apply only to other users.",
        );
        return;
    }
    let Some(access_hash) = c.users.get(&user_id).map(|u| u.access_hash) else {
        set_contact_photo_status(c, user_id, "Contact details are not loaded yet.");
        return;
    };
    if is_contact_photo_busy(c, user_id) {
        return;
    }
    match action {
        ContactPhotoAction::ResetPersonal => {
            set_contact_photo_busy(c, user_id, true);
            let req = functions::photos::UploadContactProfilePhoto {
                suggest: false,
                save: true,
                user_id: enums::InputUser::InputUser(types::InputUser {
                    user_id,
                    access_hash,
                }),
                file: None,
                video: None,
                video_start_ts: None,
                video_emoji_markup: None,
            };
            if let Err(err) = tracked_rpc(
                &mut c.link,
                &mut c.pending_rpcs,
                &req,
                PendingRpc::UploadContactProfilePhoto { user_id, action },
            ) {
                set_contact_photo_busy(c, user_id, false);
                set_contact_photo_status(c, user_id, &err);
            }
        }
        ContactPhotoAction::SavePersonal | ContactPhotoAction::Suggest => {
            let Some(raw) = bytes.filter(|b| !b.is_empty()) else {
                set_contact_photo_status(c, user_id, "Choose an image file first.");
                return;
            };
            let name = file_name
                .filter(|n| !n.trim().is_empty())
                .unwrap_or_else(|| "contact_photo.jpg".to_owned());
            set_contact_photo_busy(c, user_id, true);
            if let Err(err) = c.media.enqueue_upload(crate::media::NewUpload {
                file_name: name,
                bytes: raw,
                payload: UploadPayload::ContactProfilePhoto {
                    user_id,
                    access_hash,
                    action,
                },
            }) {
                set_contact_photo_busy(c, user_id, false);
                set_contact_photo_status(c, user_id, &err.to_string());
            }
        }
    }
}

pub(crate) fn on_contact_photo_uploaded(
    c: &mut TelegramClient,
    user_id: i64,
    access_hash: i64,
    action: ContactPhotoAction,
    input_file: enums::InputFile,
) {
    let req = functions::photos::UploadContactProfilePhoto {
        suggest: action == ContactPhotoAction::Suggest,
        save: action == ContactPhotoAction::SavePersonal,
        user_id: enums::InputUser::InputUser(types::InputUser {
            user_id,
            access_hash,
        }),
        file: Some(input_file),
        video: None,
        video_start_ts: None,
        video_emoji_markup: None,
    };
    if let Err(err) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::UploadContactProfilePhoto { user_id, action },
    ) {
        set_contact_photo_busy(c, user_id, false);
        set_contact_photo_status(c, user_id, &err);
    }
}

pub(crate) fn on_contact_photo_result(
    c: &mut TelegramClient,
    user_id: i64,
    action: ContactPhotoAction,
    body: &[u8],
) {
    set_contact_photo_busy(c, user_id, false);
    let Ok(resp) = types::photos::Photo::from_bytes(body) else {
        set_contact_photo_status(c, user_id, "Unexpected contact photo reply from Telegram.");
        return;
    };
    sync::ingest_users_chats(c, &resp.users, &[]);
    let preview = extract_photo_preview(Some(&resp.photo));
    if let Some(info) = c
        .chat_info
        .as_mut()
        .filter(|i| i.chat == ChatId::User(user_id))
    {
        match action {
            ContactPhotoAction::SavePersonal => {
                info.extended.has_personal_photo = true;
                if preview.is_some() {
                    info.extended.personal_photo_bytes.clone_from(&preview);
                    info.avatar_bytes = preview;
                }
                info.extended.contact_photo_status =
                    Some("Personal photo saved for this contact.".into());
            }
            ContactPhotoAction::Suggest => {
                info.extended.contact_photo_status =
                    Some("Photo suggestion sent to this contact.".into());
            }
            ContactPhotoAction::ResetPersonal => {
                info.extended.has_personal_photo = false;
                info.extended.personal_photo_bytes = None;
                info.extended.contact_photo_status =
                    Some("Personal photo reset to their default avatar.".into());
            }
        }
    }
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

pub(crate) fn on_contact_photo_error(c: &mut TelegramClient, user_id: i64, err: &RpcErrorInfo) {
    set_contact_photo_busy(c, user_id, false);
    set_contact_photo_status(c, user_id, &format_rpc_error(err));
}

pub(crate) fn on_contact_photo_upload_failed(c: &mut TelegramClient, user_id: i64) {
    set_contact_photo_busy(c, user_id, false);
    set_contact_photo_status(c, user_id, "Failed to upload contact profile photo.");
}

pub(crate) fn handle_accept_suggested_profile_photo(
    c: &mut TelegramClient,
    chat: ChatId,
    message_id: i64,
    photo_id: i64,
    access_hash: i64,
    file_reference: Vec<u8>,
) {
    if !c.link.is_ready() {
        c.status_banner = Some("Reconnect to apply suggested profile photo".into());
        c.mark_dirty();
        return;
    }
    let req = functions::photos::UpdateProfilePhoto {
        fallback: false,
        bot: None,
        id: enums::InputPhoto::InputPhoto(types::InputPhoto {
            id: photo_id,
            access_hash,
            file_reference,
        }),
    };
    if let Err(err) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::AcceptSuggestedProfilePhoto { chat, message_id },
    ) {
        c.status_banner = Some(err);
        c.mark_dirty();
    }
}

pub(crate) fn on_accept_suggested_profile_photo_result(
    c: &mut TelegramClient,
    chat: ChatId,
    message_id: i64,
    body: &[u8],
) {
    let Ok(resp) = types::photos::Photo::from_bytes(body) else {
        c.status_banner = Some("Unexpected profile photo reply from Telegram".into());
        c.mark_dirty();
        return;
    };
    sync::ingest_users_chats(c, &resp.users, &[]);
    let key = chat.stable_key();
    if let Some(list) = c.messages.get_mut(&key)
        && let Some(msg) = list.iter_mut().find(|m| m.id == message_id)
        && let Some(crate::model::MessageAttachment::SuggestedProfilePhoto { accepted, .. }) =
            &mut msg.attachment
    {
        *accepted = true;
    }
    c.status_banner = Some("Profile photo updated from suggestion".into());
    c.mark_dirty();
}

pub(crate) fn on_accept_suggested_profile_photo_error(c: &mut TelegramClient, err: &RpcErrorInfo) {
    c.status_banner = Some(format_rpc_error(err));
    c.mark_dirty();
}

pub(crate) fn handle_load_self_extended(c: &mut TelegramClient) {
    if c.self_extended_profile.loading
        || c.pending_rpcs.values().any(|request| {
            matches!(
                request,
                PendingRpc::UpdateBusinessReply(_)
                    | PendingRpc::UpdateBusinessAddress(_)
                    | PendingRpc::UpdateBusinessHours(_)
            )
        })
    {
        return;
    }
    refresh_eligible_channels(c);
    c.self_extended_seq = c.self_extended_seq.wrapping_add(1);
    let seq = c.self_extended_seq;
    // Keep cached values visible, but require a successful refresh before new edits.
    c.self_extended_profile.loaded = false;
    c.self_extended_profile.loading = true;
    c.self_extended_profile.error = None;
    let req = functions::users::GetFullUser {
        id: enums::InputUser::Self_(types::InputUserSelf),
    };
    if let Err(err) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::GetSelfExtendedProfile { seq },
    ) {
        c.self_extended_profile.loading = false;
        c.self_extended_profile.error = Some(err);
    } else if let Some(uid) = c.session.user_id {
        handle_load_saved_music(c, ChatId::User(uid));
    }
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn on_self_extended_result(c: &mut TelegramClient, seq: u64, body: &[u8]) {
    if seq != c.self_extended_seq {
        return;
    }
    c.self_extended_profile.loading = false;
    let Ok(resp) = types::users::UserFull::from_bytes(body) else {
        c.self_extended_profile.error =
            Some("Unexpected extended profile reply from Telegram.".into());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        return;
    };
    sync::ingest_users_chats(c, &resp.users, &resp.chats);
    refresh_eligible_channels(c);
    let full = &resp.full_user;
    let self_user = c.session.user_id.and_then(|uid| c.users.get(&uid));
    c.self_extended_profile.loaded = true;
    super::business_reply::read(&mut c.self_extended_profile, full);
    c.self_extended_profile.business_schedule = full
        .business_work_hours
        .as_ref()
        .and_then(crate::BusinessSchedule::read);
    let (address, pin) = crate::BusinessProfile::place(full);
    c.self_extended_profile.business_address =
        address.and_then(|value| crate::BusinessAddress::new(&value, pin).ok());
    c.self_extended_profile.birthday = full.birthday.as_ref().and_then(ProfileBirthday::from_tl);
    c.self_extended_profile.personal_channel = full.personal_channel_id.and_then(|cid| {
        c.chats.get(&cid).map(|ch| PersonalChannelSummary {
            chat: ChatId::Channel(cid),
            title: ch.title.clone(),
            username: ch.username.clone(),
            member_count: ch.participants_count,
        })
    });
    if let Some(track) = full.saved_music.as_ref().and_then(extract_music_track)
        && !c
            .self_extended_profile
            .saved_music
            .iter()
            .any(|t| t.doc_id == track.doc_id)
    {
        c.self_extended_profile.saved_music.insert(0, track);
    }
    c.self_extended_profile.name_color = self_user.and_then(|u| u.name_color.clone());
    c.self_extended_profile.profile_color = self_user.and_then(|u| u.profile_color.clone());
    c.self_extended_profile.emoji_status = self_user.and_then(|u| u.emoji_status.clone());
    c.self_extended_profile.error = None;
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn on_self_extended_error(c: &mut TelegramClient, seq: u64, err: &RpcErrorInfo) {
    if seq != c.self_extended_seq {
        return;
    }
    c.self_extended_profile.loading = false;
    c.self_extended_profile.error = Some(format_rpc_error(err));
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn handle_update_birthday(c: &mut TelegramClient, birthday: Option<ProfileBirthday>) {
    if !guard_self_ready(c) {
        return;
    }
    if let Some(b) = birthday
        && let Err(reason) = b.validate()
    {
        c.self_extended_profile.error = Some(reason.into());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        return;
    }
    c.self_extended_profile.busy = true;
    c.self_extended_profile.error = None;
    c.self_extended_profile.status_message = None;
    let req = functions::account::UpdateBirthday {
        birthday: birthday.map(ProfileBirthday::to_tl),
    };
    if let Err(err) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::UpdateBirthday { birthday },
    ) {
        c.self_extended_profile.busy = false;
        c.self_extended_profile.error = Some(err);
    }
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn on_update_birthday_result(
    c: &mut TelegramClient,
    birthday: Option<ProfileBirthday>,
    body: &[u8],
) {
    c.self_extended_profile.busy = false;
    if !matches!(bool::from_bytes(body), Ok(true)) {
        c.self_extended_profile.error = Some("Telegram declined updating your birthday.".into());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        return;
    }
    c.self_extended_profile.birthday = birthday;
    c.self_extended_profile.error = None;
    c.self_extended_profile.status_message = Some(match birthday {
        Some(b) => format!("Birthday set to {}", b.format_label()),
        None => "Birthday removed from profile".into(),
    });
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn handle_update_personal_channel(c: &mut TelegramClient, channel_id: Option<i64>) {
    if !guard_self_ready(c) {
        return;
    }
    let (input_channel, summary) = match channel_id {
        None => (enums::InputChannel::Empty(types::InputChannelEmpty), None),
        Some(cid) => {
            let Some(ch) = c.chats.get(&cid) else {
                c.self_extended_profile.error = Some("Selected channel is not available.".into());
                c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
                return;
            };
            (
                enums::InputChannel::InputChannel(types::InputChannel {
                    channel_id: cid,
                    access_hash: ch.access_hash,
                }),
                Some(PersonalChannelSummary {
                    chat: ChatId::Channel(cid),
                    title: ch.title.clone(),
                    username: ch.username.clone(),
                    member_count: ch.participants_count,
                }),
            )
        }
    };
    c.self_extended_profile.busy = true;
    c.self_extended_profile.error = None;
    c.self_extended_profile.status_message = None;
    let req = functions::account::UpdatePersonalChannel {
        channel: input_channel,
    };
    if let Err(err) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::UpdatePersonalChannel {
            summary: Box::new(summary),
        },
    ) {
        c.self_extended_profile.busy = false;
        c.self_extended_profile.error = Some(err);
    }
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn on_update_personal_channel_result(
    c: &mut TelegramClient,
    summary: Option<PersonalChannelSummary>,
    body: &[u8],
) {
    c.self_extended_profile.busy = false;
    if !matches!(bool::from_bytes(body), Ok(true)) {
        c.self_extended_profile.error =
            Some("Telegram declined updating your personal channel.".into());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        return;
    }
    c.self_extended_profile
        .personal_channel
        .clone_from(&summary);
    c.self_extended_profile.error = None;
    c.self_extended_profile.status_message = Some(match summary {
        Some(ch) => format!("Personal channel linked: {}", ch.title),
        None => "Personal channel removed".into(),
    });
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn handle_update_color(
    c: &mut TelegramClient,
    target: PeerColorTarget,
    color_id: Option<i32>,
    background_emoji_id: Option<i64>,
) {
    if !guard_self_ready(c) {
        return;
    }
    let tl_color = if color_id.is_none() && background_emoji_id.is_none() {
        None
    } else {
        Some(enums::PeerColor::PeerColor(types::PeerColor {
            color: color_id,
            background_emoji_id,
        }))
    };
    let next = extract_peer_color(tl_color.as_ref());
    c.self_extended_profile.busy = true;
    c.self_extended_profile.error = None;
    c.self_extended_profile.status_message = None;
    let req = functions::account::UpdateColor {
        for_profile: target == PeerColorTarget::Profile,
        color: tl_color,
    };
    if let Err(err) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::UpdateAccountColor { target, next },
    ) {
        c.self_extended_profile.busy = false;
        c.self_extended_profile.error = Some(err);
    }
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn on_update_color_result(
    c: &mut TelegramClient,
    target: PeerColorTarget,
    next: Option<PeerColorSummary>,
    body: &[u8],
) {
    c.self_extended_profile.busy = false;
    if !matches!(bool::from_bytes(body), Ok(true)) {
        c.self_extended_profile.error = Some("Telegram declined updating profile color.".into());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        return;
    }
    match target {
        PeerColorTarget::Name => {
            c.self_extended_profile.name_color.clone_from(&next);
            if let Some(uid) = c.session.user_id
                && let Some(u) = c.users.get_mut(&uid)
            {
                u.name_color = next;
            }
            c.self_extended_profile.status_message = Some("Name accent color updated".into());
        }
        PeerColorTarget::Profile => {
            c.self_extended_profile.profile_color.clone_from(&next);
            if let Some(uid) = c.session.user_id
                && let Some(u) = c.users.get_mut(&uid)
            {
                u.profile_color = next;
            }
            c.self_extended_profile.status_message = Some("Profile header color updated".into());
        }
    }
    c.self_extended_profile.error = None;
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn handle_update_emoji_status(
    c: &mut TelegramClient,
    document_id: Option<i64>,
    until: Option<i32>,
) {
    if !guard_self_ready(c) {
        return;
    }
    if document_id == Some(0)
        || until.is_some_and(|end| document_id.is_none() || i64::from(end) <= crate::schedule_now())
    {
        c.self_extended_profile.error = Some("Choose an emoji and a future expiry.".into());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        return;
    }
    let tl_status = match document_id {
        Some(doc_id) => enums::EmojiStatus::EmojiStatus(types::EmojiStatus {
            document_id: doc_id,
            until,
        }),
        None => enums::EmojiStatus::Empty(types::EmojiStatusEmpty),
    };
    let next = extract_emoji_status(Some(&tl_status));
    send_status(c, tl_status, next);
}

pub(super) fn set_collectible(c: &mut TelegramClient, id: i64, revision: u64, until: Option<i32>) {
    if !guard_self_ready(c) {
        return;
    }
    let crate::StatusChoices::Collectibles(choices) = &c.self_extended_profile.status_choices
    else {
        return;
    };
    let Some(choice) = choices
        .iter()
        .find(|item| item.id == id && item.revision == revision)
    else {
        return;
    };
    if until.is_some_and(|end| i64::from(end) <= crate::schedule_now()) {
        c.self_extended_profile.error = Some("Choose a future expiry.".into());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        return;
    }
    let next = EmojiStatusSummary {
        document_id: choice.document_id,
        collectible_title: Some(choice.title.clone()),
        until,
    };
    let status =
        enums::EmojiStatus::InputEmojiStatusCollectible(types::InputEmojiStatusCollectible {
            collectible_id: id,
            until,
        });
    send_status(c, status, Some(next));
}

fn send_status(
    c: &mut TelegramClient,
    tl_status: enums::EmojiStatus,
    next: Option<EmojiStatusSummary>,
) {
    c.self_extended_profile.busy = true;
    c.self_extended_profile.error = None;
    c.self_extended_profile.status_message = None;
    let req = functions::account::UpdateEmojiStatus {
        emoji_status: tl_status,
    };
    if let Err(err) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::UpdateAccountEmojiStatus { next },
    ) {
        c.self_extended_profile.busy = false;
        c.self_extended_profile.error = Some(err);
    }
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn on_update_emoji_status_result(
    c: &mut TelegramClient,
    next: Option<EmojiStatusSummary>,
    body: &[u8],
) {
    c.self_extended_profile.busy = false;
    if !matches!(bool::from_bytes(body), Ok(true)) {
        c.self_extended_profile.error = Some("Telegram declined updating emoji status.".into());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        return;
    }
    c.self_extended_profile.emoji_status.clone_from(&next);
    if let Some(uid) = c.session.user_id
        && let Some(u) = c.users.get_mut(&uid)
    {
        u.emoji_status.clone_from(&next);
    }
    c.self_extended_profile.error = None;
    c.self_extended_profile.status_message = Some(match next {
        Some(_) => "Emoji status updated".into(),
        None => "Emoji status cleared".into(),
    });
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn on_self_mutation_error(c: &mut TelegramClient, err: &RpcErrorInfo) {
    c.self_extended_profile.busy = false;
    c.self_extended_profile.error = Some(if err.message == "PREMIUM_ACCOUNT_REQUIRED" {
        "This setting requires Telegram Premium.".into()
    } else {
        format_rpc_error(err)
    });
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn on_disconnect(c: &mut TelegramClient) {
    super::gift_shop::disconnect(c);
    super::profile_gifts::failed(c, c.profile_gifts_seq);
    super::profile_gifts::collections_failed(c, c.gift_collections_seq);
    super::quick_replies::disconnected(c);
    super::bot_chat::failed(c, c.bot_chat_seq);
    super::business_bots::failed(c, c.business_bots_seq);
    super::business_links::disconnected(c);
    super::stars_balance::failed(c, c.stars_balance_seq);
    super::account_limits::finish(c, c.limits_seq, None);
    super::business_zone::finish(c, c.business_zone_seq, None);
    super::business_hours::zones(c, None);
    super::emoji_status::finish(c, c.status_choices_seq, None);
    super::stars_history::failed(c, c.stars_history_seq);
    super::stars_history::subscriptions_failed(c, c.stars_subscriptions_seq);
    super::subscription_change::disconnected(c);
    c.common_chats_seq = c.common_chats_seq.wrapping_add(1);
    c.saved_music_seq = c.saved_music_seq.wrapping_add(1);
    c.self_extended_seq = c.self_extended_seq.wrapping_add(1);
    // Keep the busy guard for any contact-photo upload that remains queued in MediaQueue
    // across reconnect; only drop guards for RPCs cleared with pending_rpcs.
    c.active_contact_photo_users
        .retain(|&uid| c.media.has_pending_contact_photo_upload(uid));
    if let Some(info) = c.chat_info.as_mut() {
        info.extended.common_chats_loading = false;
        info.extended.saved_music_loading = false;
        info.extended.contact_photo_busy = matches!(
            info.chat,
            ChatId::User(uid) if c.active_contact_photo_users.contains(&uid)
        );
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
    }
    if c.self_extended_profile.loading || c.self_extended_profile.busy {
        c.self_extended_profile.loading = false;
        c.self_extended_profile.busy = false;
        c.self_extended_profile.error = Some("Disconnected from Telegram.".into());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
    }
}

pub(crate) fn clear_state(c: &mut TelegramClient) {
    c.common_chats_seq = c.common_chats_seq.wrapping_add(1);
    c.saved_music_seq = c.saved_music_seq.wrapping_add(1);
    c.self_extended_seq = c.self_extended_seq.wrapping_add(1);
    c.active_contact_photo_users.clear();
    c.status_choices_seq = c.status_choices_seq.wrapping_add(1);
    c.self_extended_profile = SelfExtendedProfileState::default();
}

fn guard_self_ready(c: &mut TelegramClient) -> bool {
    if !c.self_extended_profile.loaded {
        c.self_extended_profile.error = Some("Load extended profile settings first.".into());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        return false;
    }
    !c.self_extended_profile.busy
}

fn refresh_eligible_channels(c: &mut TelegramClient) {
    let mut channels: Vec<PersonalChannelSummary> = c
        .chats
        .values()
        .filter(|ch| ch.is_broadcast && ch.can_post)
        .map(|ch| PersonalChannelSummary {
            chat: ChatId::Channel(ch.id),
            title: ch.title.clone(),
            username: ch.username.clone(),
            member_count: ch.participants_count,
        })
        .collect();
    channels.sort_by(|a, b| a.title.cmp(&b.title));
    c.self_extended_profile.eligible_channels = channels;
}

fn set_contact_photo_busy(c: &mut TelegramClient, user_id: i64, busy: bool) {
    if busy {
        c.active_contact_photo_users.insert(user_id);
    } else {
        c.active_contact_photo_users.remove(&user_id);
    }
    if let Some(info) = c
        .chat_info
        .as_mut()
        .filter(|i| i.chat == ChatId::User(user_id))
    {
        info.extended.contact_photo_busy = busy;
        if busy {
            info.extended.contact_photo_status = None;
        }
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
    }
}

fn set_contact_photo_status(c: &mut TelegramClient, user_id: i64, msg: &str) {
    if let Some(info) = c
        .chat_info
        .as_mut()
        .filter(|i| i.chat == ChatId::User(user_id))
    {
        info.extended.contact_photo_status = Some(msg.to_owned());
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
    } else {
        c.status_banner = Some(msg.to_owned());
        c.mark_dirty_slices(DirtySlices::BANNER);
    }
}

fn bare_chat_id(chat: ChatId) -> i64 {
    match chat {
        ChatId::User(id) | ChatId::Group(id) | ChatId::Channel(id) => id,
        ChatId::Secret(id) => i64::from(id),
    }
}

fn common_chat_entry(c: &TelegramClient, raw: &enums::Chat) -> Option<CommonChatSummary> {
    match raw {
        enums::Chat::Chat(ch) => {
            let chat = ChatId::Group(ch.id);
            let avatar_bytes = c.avatar_cache.get(&chat.stable_key()).cloned().or_else(|| {
                c.chats
                    .get(&ch.id)
                    .and_then(|r| r.stripped_thumb.as_deref())
                    .and_then(expand_stripped_jpeg)
            });
            Some(CommonChatSummary {
                chat,
                title: ch.title.clone(),
                username: None,
                member_count: Some(ch.participants_count),
                avatar_bytes,
            })
        }
        enums::Chat::Channel(ch) => {
            let chat = ChatId::Channel(ch.id);
            let avatar_bytes = c.avatar_cache.get(&chat.stable_key()).cloned().or_else(|| {
                c.chats
                    .get(&ch.id)
                    .and_then(|r| r.stripped_thumb.as_deref())
                    .and_then(expand_stripped_jpeg)
            });
            Some(CommonChatSummary {
                chat,
                title: ch.title.clone(),
                username: ch.username.clone().filter(|u| !u.trim().is_empty()),
                member_count: ch.participants_count,
                avatar_bytes,
            })
        }
        _ => None,
    }
}

pub(super) fn submit_business_change(
    c: &mut TelegramClient,
    send: impl FnOnce(&mut TelegramClient) -> Result<(), String>,
) {
    if !matches!(c.auth_stage, crate::AuthStage::Authorized)
        || c.self_extended_profile.busy
        || c.self_extended_profile.loading
    {
        return;
    }
    let result = send(c);
    let state = &mut c.self_extended_profile;
    state.status_message = None;
    state.busy = result.is_ok();
    state.error = result.err();
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}
