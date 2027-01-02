//! Client orchestration for account usernames (`account.checkUsername`, `account.updateUsername`,
//! `account.toggleUsername`, `account.reorderUsernames`) and profile photo/video management
//! (`photos.getUserPhotos`, `photos.uploadProfilePhoto`, `photos.updateProfilePhoto`,
//! `photos.deletePhotos`, `D06`).

use crangram_mtproto::RpcErrorInfo;
use crangram_tl::{
    TlDeserialize,
    api::{enums, functions, types},
};
use cranpose_services::unix_time_secs;

use super::{PendingRpc, TelegramClient, format_rpc_error, sync, tracked_rpc};
use crate::{
    DirtySlices, MAX_PROFILE_MEDIA_BYTES, ProfileMediaKind, ProfileMediaState, ProfilePhotoEntry,
    ProfilePhotoVisibility, ProfileUsernameCheckState, PublicProfilePhoto, PublicUsername,
    SharedBytes,
    media::{NewUpload, UploadPayload},
    normalize_username_for_check, normalize_username_for_update,
    updates::{expand_stripped_jpeg, extract_user_record},
};

const PROFILE_PHOTOS_PAGE_LIMIT: i32 = 30;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ProfilePhotosLoadMode {
    Initial,
    More,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum UsernameActiveState {
    Active,
    Inactive,
}

pub(crate) fn sync_self_usernames(c: &mut TelegramClient) {
    let Some(uid) = c.session.user_id else {
        return;
    };
    let Some(user) = c.users.get(&uid) else {
        return;
    };
    if !user.usernames.is_empty() {
        c.profile_media.usernames.clone_from(&user.usernames);
    } else if let Some(primary) = user.username.as_ref().filter(|u| !u.is_empty()) {
        c.profile_media.usernames = vec![PublicUsername {
            username: primary.clone(),
            editable: true,
            active: true,
        }];
    } else {
        c.profile_media.usernames.clear();
    }
    sync_active_photo_flag(c);
}

pub(crate) fn handle_check_username(c: &mut TelegramClient, candidate: String) {
    c.username_check_seq = c.username_check_seq.wrapping_add(1);
    let seq = c.username_check_seq;
    let normalized = match normalize_username_for_check(&candidate) {
        Ok(u) => u,
        Err(reason) => {
            c.profile_media.username_check = ProfileUsernameCheckState::Unavailable {
                username: candidate.trim().trim_start_matches('@').to_owned(),
                reason: reason.to_owned(),
            };
            c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
            return;
        }
    };
    if !c.link.is_ready() {
        c.profile_media.username_check = ProfileUsernameCheckState::Unavailable {
            username: normalized,
            reason: "Reconnect to check username availability".into(),
        };
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        return;
    }
    c.profile_media.username_check = ProfileUsernameCheckState::Checking {
        username: normalized.clone(),
    };
    c.profile_media.error = None;
    let req = functions::account::CheckUsername {
        username: normalized.clone(),
    };
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::CheckAccountUsername {
            seq,
            username: normalized.clone(),
        },
    ) {
        c.profile_media.username_check = ProfileUsernameCheckState::Unavailable {
            username: normalized,
            reason,
        };
    }
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn on_check_username_result(
    c: &mut TelegramClient,
    seq: u64,
    username: String,
    body: &[u8],
) {
    if seq != c.username_check_seq {
        return;
    }
    match bool::from_bytes(body) {
        Ok(true) => {
            c.profile_media.username_check = ProfileUsernameCheckState::Available { username };
        }
        Ok(false) => {
            c.profile_media.username_check = ProfileUsernameCheckState::Unavailable {
                username,
                reason: "Username is already taken".into(),
            };
        }
        Err(_) => {
            c.profile_media.username_check = ProfileUsernameCheckState::Unavailable {
                username,
                reason: "Unexpected username check reply from Telegram".into(),
            };
        }
    }
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn on_check_username_error(
    c: &mut TelegramClient,
    seq: u64,
    username: String,
    err: &RpcErrorInfo,
) {
    if seq != c.username_check_seq {
        return;
    }
    c.profile_media.username_check = ProfileUsernameCheckState::Unavailable {
        username,
        reason: format_rpc_error(err),
    };
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn handle_update_username(c: &mut TelegramClient, candidate: String) {
    if c.profile_media.username_busy {
        return;
    }
    let normalized = match normalize_username_for_update(&candidate) {
        Ok(u) => u,
        Err(reason) => {
            set_error(c, reason);
            return;
        }
    };
    if !c.link.is_ready() {
        set_error(c, "Reconnect to update username");
        return;
    }
    c.profile_media.username_busy = true;
    c.profile_media.error = None;
    c.profile_media.status_message = None;
    let req = functions::account::UpdateUsername {
        username: normalized.clone(),
    };
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::UpdateAccountUsername {
            username: normalized,
        },
    ) {
        c.profile_media.username_busy = false;
        c.profile_media.error = Some(reason);
    }
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn on_update_username_result(c: &mut TelegramClient, username: String, body: &[u8]) {
    c.profile_media.username_busy = false;
    let Ok(user) = enums::User::from_bytes(body) else {
        c.profile_media.error = Some("Unexpected username update reply from Telegram".into());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        return;
    };
    if let Some(rec) = extract_user_record(&user, unix_time_secs() as i32) {
        c.users.insert(rec.id, rec);
    }
    sync_self_usernames(c);
    c.profile_media.username_check = ProfileUsernameCheckState::Idle;
    c.profile_media.error = None;
    c.profile_media.status_message = Some(if username.is_empty() {
        "Username cleared".into()
    } else {
        format!("Username updated to @{username}")
    });
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS.union(DirtySlices::PROFILE));
}

pub(crate) fn on_update_username_error(c: &mut TelegramClient, err: &RpcErrorInfo) {
    c.profile_media.username_busy = false;
    c.profile_media.error = Some(format_rpc_error(err));
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn handle_toggle_username(
    c: &mut TelegramClient,
    username: String,
    state: UsernameActiveState,
) {
    if c.profile_media.username_busy {
        return;
    }
    let trimmed = username.trim().trim_start_matches('@').to_owned();
    if !c
        .profile_media
        .usernames
        .iter()
        .any(|u| u.username.eq_ignore_ascii_case(&trimmed))
    {
        set_error(c, "Username is not on this account");
        return;
    }
    if !c.link.is_ready() {
        set_error(c, "Reconnect to toggle public username");
        return;
    }
    let active = state == UsernameActiveState::Active;
    c.profile_media.username_busy = true;
    c.profile_media.error = None;
    c.profile_media.status_message = None;
    let req = functions::account::ToggleUsername {
        username: trimmed.clone(),
        active,
    };
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::ToggleAccountUsername {
            username: trimmed,
            state,
        },
    ) {
        c.profile_media.username_busy = false;
        c.profile_media.error = Some(reason);
    }
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn on_toggle_username_result(
    c: &mut TelegramClient,
    username: String,
    state: UsernameActiveState,
    body: &[u8],
) {
    c.profile_media.username_busy = false;
    if !matches!(bool::from_bytes(body), Ok(true)) {
        c.profile_media.error =
            Some("Telegram declined updating public username visibility".into());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        return;
    }
    let active = state == UsernameActiveState::Active;
    for entry in &mut c.profile_media.usernames {
        if entry.username.eq_ignore_ascii_case(&username) {
            entry.active = active;
        }
    }
    sync_usernames_back_to_user(c);
    c.profile_media.error = None;
    c.profile_media.status_message = Some(if active {
        format!("Enabled @{username}")
    } else {
        format!("Disabled @{username}")
    });
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS.union(DirtySlices::PROFILE));
}

pub(crate) fn on_toggle_username_error(c: &mut TelegramClient, err: &RpcErrorInfo) {
    c.profile_media.username_busy = false;
    c.profile_media.error = Some(format_rpc_error(err));
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn handle_reorder_usernames(c: &mut TelegramClient, order: Vec<String>) {
    if c.profile_media.username_busy {
        return;
    }
    let cleaned: Vec<String> = order
        .into_iter()
        .map(|u| u.trim().trim_start_matches('@').to_owned())
        .filter(|u| !u.is_empty())
        .collect();
    if cleaned.is_empty() {
        set_error(c, "Username order cannot be empty");
        return;
    }
    if !cleaned.iter().all(|name| {
        c.profile_media
            .usernames
            .iter()
            .any(|u| u.username.eq_ignore_ascii_case(name))
    }) {
        set_error(c, "Username order contains an unknown handle");
        return;
    }
    if !c.link.is_ready() {
        set_error(c, "Reconnect to reorder usernames");
        return;
    }
    c.profile_media.username_busy = true;
    c.profile_media.error = None;
    c.profile_media.status_message = None;
    let req = functions::account::ReorderUsernames {
        order: cleaned.clone(),
    };
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::ReorderAccountUsernames { order: cleaned },
    ) {
        c.profile_media.username_busy = false;
        c.profile_media.error = Some(reason);
    }
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn on_reorder_usernames_result(c: &mut TelegramClient, order: Vec<String>, body: &[u8]) {
    c.profile_media.username_busy = false;
    if !matches!(bool::from_bytes(body), Ok(true)) {
        c.profile_media.error = Some("Telegram declined reordering usernames".into());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        return;
    }
    let existing = std::mem::take(&mut c.profile_media.usernames);
    let mut reordered = Vec::with_capacity(existing.len());
    for target in &order {
        if let Some(found) = existing
            .iter()
            .find(|u| u.username.eq_ignore_ascii_case(target))
        {
            reordered.push(found.clone());
        }
    }
    for leftover in existing {
        if !reordered
            .iter()
            .any(|u| u.username.eq_ignore_ascii_case(&leftover.username))
        {
            reordered.push(leftover);
        }
    }
    c.profile_media.usernames = reordered;
    sync_usernames_back_to_user(c);
    c.profile_media.error = None;
    c.profile_media.status_message = Some("Public username order saved".into());
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS.union(DirtySlices::PROFILE));
}

pub(crate) fn on_reorder_usernames_error(c: &mut TelegramClient, err: &RpcErrorInfo) {
    c.profile_media.username_busy = false;
    c.profile_media.error = Some(format_rpc_error(err));
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn handle_load_photos(c: &mut TelegramClient, mode: ProfilePhotosLoadMode) {
    if c.profile_media.photos_loading || c.profile_media.photo_busy {
        return;
    }
    if mode == ProfilePhotosLoadMode::More && !c.profile_media.photos_has_more {
        return;
    }
    if !c.link.is_ready() {
        set_error(c, "Reconnect to load profile photo history");
        return;
    }
    sync_self_usernames(c);
    if mode == ProfilePhotosLoadMode::Initial {
        c.profile_photos_seq = c.profile_photos_seq.wrapping_add(1);
        request_public_photo(c);
    }
    let seq = c.profile_photos_seq;
    let offset = if mode == ProfilePhotosLoadMode::More {
        i32::try_from(c.profile_media.photos.len()).unwrap_or(0)
    } else {
        0
    };
    c.profile_media.photos_loading = true;
    c.profile_media.error = None;
    let req = functions::photos::GetUserPhotos {
        user_id: enums::InputUser::Self_(types::InputUserSelf),
        offset,
        max_id: 0,
        limit: PROFILE_PHOTOS_PAGE_LIMIT,
    };
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::GetProfilePhotos { seq, mode },
    ) {
        c.profile_media.photos_loading = false;
        c.profile_media.error = Some(reason);
    }
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

// Only the full profile identifies which image serves the public audience.
fn request_public_photo(c: &mut TelegramClient) {
    c.profile_media.public_photo = PublicProfilePhoto::Loading;
    let req = functions::users::GetFullUser {
        id: enums::InputUser::Self_(types::InputUserSelf),
    };
    if tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::GetPublicProfilePhoto {
            seq: c.profile_photos_seq,
        },
    )
    .is_err()
    {
        c.profile_media.public_photo = PublicProfilePhoto::Unavailable;
    }
}

pub(crate) fn on_public_photo(c: &mut TelegramClient, seq: u64, body: Option<&[u8]>) {
    // A completed upload or deletion supersedes a late profile read.
    if seq != c.profile_photos_seq || c.profile_media.public_photo != PublicProfilePhoto::Loading {
        return;
    }
    let profile = body
        .and_then(|bytes| types::users::UserFull::from_bytes(bytes).ok())
        .filter(|response| Some(response.full_user.id) == c.session.user_id);
    c.profile_media.public_photo = match profile {
        None => PublicProfilePhoto::Unavailable,
        Some(response) => match response.full_user.fallback_photo.as_ref() {
            None | Some(enums::Photo::Empty(_)) => PublicProfilePhoto::Empty,
            Some(photo) => decode_photo_entry(photo, None)
                .map_or(PublicProfilePhoto::Unavailable, PublicProfilePhoto::Current),
        },
    };
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn on_load_photos_result(
    c: &mut TelegramClient,
    seq: u64,
    mode: ProfilePhotosLoadMode,
    body: &[u8],
) {
    if seq != c.profile_photos_seq {
        return;
    }
    c.profile_media.photos_loading = false;
    let Ok(resp) = enums::photos::Photos::from_bytes(body) else {
        c.profile_media.error = Some("Unexpected profile photos reply from Telegram".into());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        return;
    };
    let (raw_photos, users, total) = match resp {
        enums::photos::Photos::Photos(p) => (p.photos, p.users, None),
        enums::photos::Photos::Slice(s) => (s.photos, s.users, u32::try_from(s.count.max(0)).ok()),
    };
    sync::ingest_users_chats(c, &users, &[]);
    let active_photo_id = self_photo_id(c);
    let mut entries = Vec::with_capacity(raw_photos.len());
    for raw in raw_photos {
        if let Some(entry) = decode_photo_entry(&raw, active_photo_id) {
            entries.push(entry);
        }
    }
    let page_count = entries.len();
    if mode == ProfilePhotosLoadMode::Initial {
        c.profile_media.photos = entries;
    } else {
        for entry in entries {
            if !c.profile_media.photos.iter().any(|p| p.id == entry.id) {
                c.profile_media.photos.push(entry);
            }
        }
    }
    c.profile_media.photos_loaded = true;
    c.profile_media.photos_total =
        total.or_else(|| u32::try_from(c.profile_media.photos.len()).ok());
    c.profile_media.photos_has_more = match total {
        Some(t) => c.profile_media.photos.len() < t as usize && page_count > 0,
        None => false,
    };
    sync_active_photo_flag(c);
    c.profile_media.error = None;
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn on_load_photos_error(c: &mut TelegramClient, seq: u64, err: &RpcErrorInfo) {
    if seq != c.profile_photos_seq {
        return;
    }
    c.profile_media.photos_loading = false;
    c.profile_media.error = Some(format_rpc_error(err));
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn handle_upload_media(
    c: &mut TelegramClient,
    file_name: String,
    mime_type: String,
    bytes: Vec<u8>,
    visibility: ProfilePhotoVisibility,
    video_start_ts: Option<f64>,
) {
    if c.profile_media.photo_busy {
        return;
    }
    if bytes.is_empty() {
        set_error(c, "Selected profile media file is empty");
        return;
    }
    if bytes.len() > MAX_PROFILE_MEDIA_BYTES {
        set_error(c, "Profile media must be 20 MB or smaller");
        return;
    }
    if !c.link.is_ready() {
        set_error(c, "Reconnect to upload profile media");
        return;
    }
    let is_video = mime_type.starts_with("video/")
        || (!mime_type.starts_with("image/")
            && file_name.rsplit_once('.').is_some_and(|(_, ext)| {
                ext.eq_ignore_ascii_case("mp4") || ext.eq_ignore_ascii_case("mov")
            }));
    if let Some(timestamp) = video_start_ts {
        if !is_video || !timestamp.is_finite() || timestamp < 0.0 {
            set_error(c, "Choose a valid frame from the profile video.");
            return;
        }
        let Some(probe) = crate::probe_video_mp4(&bytes) else {
            set_error(c, "Could not read frames from this profile video.");
            return;
        };
        if timestamp >= f64::from(probe.duration_ms) / 1000.0 {
            set_error(c, "The cover frame must be inside the profile video.");
            return;
        }
    }
    let clean_name = if file_name.trim().is_empty() {
        if is_video {
            "profile_video.mp4".to_owned()
        } else {
            "profile_photo.jpg".to_owned()
        }
    } else {
        file_name
    };
    c.profile_media.photo_busy = true;
    c.profile_media.upload_progress = Some(0.0);
    c.profile_media.error = None;
    c.profile_media.status_message = None;
    let kind = if is_video {
        ProfileMediaKind::Video {
            start_ts: video_start_ts,
        }
    } else {
        ProfileMediaKind::Photo
    };
    if let Err(err) = c.media.enqueue_upload(NewUpload {
        file_name: clean_name,
        bytes,
        payload: UploadPayload::ProfileMedia { visibility, kind },
    }) {
        c.profile_media.photo_busy = false;
        c.profile_media.upload_progress = None;
        c.profile_media.error = Some(err.to_string());
    }
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn send_uploaded_profile_media(
    c: &mut TelegramClient,
    input_file: enums::InputFile,
    visibility: ProfilePhotoVisibility,
    kind: ProfileMediaKind,
) {
    let (file, video, video_start_ts) = match kind {
        ProfileMediaKind::Photo => (Some(input_file), None, None),
        ProfileMediaKind::Video { start_ts } => (None, Some(input_file), start_ts),
    };
    let req = functions::photos::UploadProfilePhoto {
        fallback: visibility.is_fallback(),
        bot: None,
        file,
        video,
        video_start_ts,
        video_emoji_markup: None,
    };
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::UploadProfilePhoto { visibility },
    ) {
        c.profile_media.photo_busy = false;
        c.profile_media.upload_progress = None;
        c.profile_media.error = Some(reason);
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
    }
}

pub(crate) fn on_upload_media_failed(c: &mut TelegramClient) {
    c.profile_media.photo_busy = false;
    c.profile_media.upload_progress = None;
    c.profile_media.error = Some("Failed to upload profile media".into());
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn handle_set_active_photo(
    c: &mut TelegramClient,
    photo_id: i64,
    visibility: ProfilePhotoVisibility,
) {
    if c.profile_media.photo_busy {
        return;
    }
    let Some(entry) = c.profile_media.photos.iter().find(|p| p.id == photo_id) else {
        set_error(c, "Profile photo is not loaded");
        return;
    };
    if !c.link.is_ready() {
        set_error(c, "Reconnect to update profile photo");
        return;
    }
    let input_photo = enums::InputPhoto::InputPhoto(types::InputPhoto {
        id: entry.id,
        access_hash: entry.access_hash,
        file_reference: entry.file_reference.clone(),
    });
    c.profile_media.photo_busy = true;
    c.profile_media.error = None;
    c.profile_media.status_message = None;
    let req = functions::photos::UpdateProfilePhoto {
        fallback: visibility.is_fallback(),
        bot: None,
        id: input_photo,
    };
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::UpdateProfilePhoto { visibility },
    ) {
        c.profile_media.photo_busy = false;
        c.profile_media.error = Some(reason);
    }
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn on_photo_updated_result(
    c: &mut TelegramClient,
    visibility: ProfilePhotoVisibility,
    body: &[u8],
) {
    c.profile_media.photo_busy = false;
    c.profile_media.upload_progress = None;
    let Ok(resp) = types::photos::Photo::from_bytes(body) else {
        c.profile_media.error = Some("Unexpected profile photo reply from Telegram".into());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        return;
    };
    let Some(entry) = decode_photo_entry(&resp.photo, None) else {
        set_error(c, "Telegram did not return a profile photo");
        return;
    };
    sync::ingest_users_chats(c, &resp.users, &[]);
    if visibility.is_fallback() {
        c.profile_media.public_photo = PublicProfilePhoto::Current(entry);
    } else {
        c.profile_media.photos.retain(|p| p.id != entry.id);
        c.profile_media.photos.insert(0, entry);
        c.profile_media.photos_loaded = true;
        if let Some(total) = c.profile_media.photos_total.as_mut() {
            *total = (*total).max(u32::try_from(c.profile_media.photos.len()).unwrap_or(u32::MAX));
        }
    }
    sync_active_photo_flag(c);
    c.profile_media.error = None;
    c.profile_media.status_message = Some(match visibility {
        ProfilePhotoVisibility::Main => "Main profile photo updated".into(),
        ProfilePhotoVisibility::PublicFallback => "Public fallback photo updated".into(),
    });
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS.union(DirtySlices::PROFILE));
}

pub(crate) fn on_photo_updated_error(c: &mut TelegramClient, err: &RpcErrorInfo) {
    c.profile_media.photo_busy = false;
    c.profile_media.upload_progress = None;
    c.profile_media.error = Some(format_rpc_error(err));
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn handle_delete_photos(c: &mut TelegramClient, photo_ids: Vec<i64>) {
    if c.profile_media.photo_busy {
        return;
    }
    if photo_ids.is_empty() {
        return;
    }
    let inputs: Vec<enums::InputPhoto> = photo_ids
        .iter()
        .filter_map(|&id| {
            c.profile_media
                .public_photo
                .entry()
                .into_iter()
                .chain(&c.profile_media.photos)
                .find(|p| p.id == id)
        })
        .map(|entry| {
            enums::InputPhoto::InputPhoto(types::InputPhoto {
                id: entry.id,
                access_hash: entry.access_hash,
                file_reference: entry.file_reference.clone(),
            })
        })
        .collect();
    if inputs.len() != photo_ids.len() {
        set_error(c, "Selected profile photos are unavailable");
        return;
    }
    if !c.link.is_ready() {
        set_error(c, "Reconnect to delete profile photos");
        return;
    }
    c.profile_media.photo_busy = true;
    c.profile_media.error = None;
    c.profile_media.status_message = None;
    let req = functions::photos::DeletePhotos { id: inputs };
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::DeleteProfilePhotos {
            requested: photo_ids,
        },
    ) {
        c.profile_media.photo_busy = false;
        c.profile_media.error = Some(reason);
    }
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn on_delete_photos_result(c: &mut TelegramClient, requested: &[i64], body: &[u8]) {
    c.profile_media.photo_busy = false;
    let Ok(deleted_ids) = Vec::<i64>::from_bytes(body) else {
        c.profile_media.error = Some("Unexpected delete photos reply from Telegram".into());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        return;
    };
    if deleted_ids.is_empty() || deleted_ids.iter().any(|id| !requested.contains(id)) {
        c.profile_media.error = Some("Telegram did not delete the selected profile photo".into());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        return;
    }
    let public_removed = c
        .profile_media
        .public_photo
        .entry()
        .is_some_and(|photo| deleted_ids.contains(&photo.id));
    if public_removed {
        c.profile_media.public_photo = PublicProfilePhoto::Empty;
    } else if c.profile_media.public_photo == PublicProfilePhoto::Loading {
        c.profile_media.public_photo = PublicProfilePhoto::Unavailable;
    }
    let before = c.profile_media.photos.len();
    c.profile_media
        .photos
        .retain(|p| !deleted_ids.contains(&p.id));
    let removed = before.saturating_sub(c.profile_media.photos.len());
    if let Some(total) = c.profile_media.photos_total.as_mut() {
        *total = total.saturating_sub(u32::try_from(removed).unwrap_or(0));
    }
    if let Some(uid) = c.session.user_id
        && let Some(user) = c.users.get_mut(&uid)
        && user.photo_id.is_some_and(|pid| deleted_ids.contains(&pid))
    {
        user.photo_id = c.profile_media.photos.first().map(|p| p.id);
        c.avatar_cache
            .remove(&crate::ChatId::User(uid).stable_key());
    }
    sync_active_photo_flag(c);
    c.profile_media.error = None;
    c.profile_media.status_message = Some(if public_removed && removed == 0 {
        "Public profile photo removed".to_owned()
    } else {
        format!(
            "Deleted {removed} profile {}",
            if removed == 1 { "photo" } else { "photos" }
        )
    });
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS.union(DirtySlices::PROFILE));
}

pub(crate) fn on_delete_photos_error(c: &mut TelegramClient, err: &RpcErrorInfo) {
    c.profile_media.photo_busy = false;
    c.profile_media.error = Some(format_rpc_error(err));
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn on_disconnect(c: &mut TelegramClient) {
    let mut changed = false;
    if c.profile_media.username_busy {
        c.profile_media.username_busy = false;
        changed = true;
    }
    if matches!(
        c.profile_media.username_check,
        ProfileUsernameCheckState::Checking { .. }
    ) {
        c.profile_media.username_check = ProfileUsernameCheckState::Idle;
        changed = true;
    }
    c.profile_photos_seq = c.profile_photos_seq.wrapping_add(1);
    if c.profile_media.public_photo == PublicProfilePhoto::Loading {
        c.profile_media.public_photo = PublicProfilePhoto::Unavailable;
        changed = true;
    }
    if c.profile_media.photos_loading || c.profile_media.photo_busy {
        c.profile_media.photos_loading = false;
        c.profile_media.photo_busy = false;
        c.profile_media.upload_progress = None;
        changed = true;
    }
    if changed {
        c.profile_media.error = Some("Disconnected from Telegram".into());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
    }
}

pub(crate) fn clear_state(c: &mut TelegramClient) {
    c.username_check_seq = c.username_check_seq.wrapping_add(1);
    c.profile_photos_seq = c.profile_photos_seq.wrapping_add(1);
    c.profile_media = ProfileMediaState::default();
}

fn self_photo_id(c: &TelegramClient) -> Option<i64> {
    c.session
        .user_id
        .and_then(|uid| c.users.get(&uid))
        .and_then(|u| u.photo_id)
}

fn sync_active_photo_flag(c: &mut TelegramClient) {
    let active_id = self_photo_id(c);
    for (idx, photo) in c.profile_media.photos.iter_mut().enumerate() {
        photo.is_active = match active_id {
            Some(pid) => photo.id == pid,
            None => idx == 0,
        };
    }
}

fn sync_usernames_back_to_user(c: &mut TelegramClient) {
    let Some(uid) = c.session.user_id else {
        return;
    };
    let Some(user) = c.users.get_mut(&uid) else {
        return;
    };
    user.usernames.clone_from(&c.profile_media.usernames);
    user.username = c
        .profile_media
        .usernames
        .iter()
        .find(|u| u.active)
        .map(|u| u.username.clone());
}

fn decode_photo_entry(
    raw: &enums::Photo,
    active_photo_id: Option<i64>,
) -> Option<ProfilePhotoEntry> {
    let enums::Photo::Photo(photo) = raw else {
        return None;
    };
    let is_video = photo
        .video_sizes
        .as_ref()
        .is_some_and(|list| !list.is_empty());
    let thumb_bytes = photo.sizes.iter().find_map(|size| match size {
        enums::PhotoSize::PhotoStrippedSize(stripped) => expand_stripped_jpeg(&stripped.bytes),
        enums::PhotoSize::PhotoCachedSize(cached) if !cached.bytes.is_empty() => {
            Some(SharedBytes::from(cached.bytes.clone()))
        }
        _ => None,
    });
    Some(ProfilePhotoEntry {
        id: photo.id,
        access_hash: photo.access_hash,
        file_reference: photo.file_reference.clone(),
        date: photo.date,
        dc_id: i16::try_from(photo.dc_id).unwrap_or(2),
        is_video,
        is_active: active_photo_id == Some(photo.id),
        thumb_bytes,
    })
}

fn set_error(c: &mut TelegramClient, msg: &str) {
    c.profile_media.error = Some(msg.to_owned());
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}
