//! Custom Telegram notification sounds / ringtones (`account.getSavedRingtones`,
//! `account.uploadRingtone`, `account.saveRingtone`, and live `Update::SavedRingtones`, `C10`).

use crangram_mtproto::RpcErrorInfo;
use crangram_tl::{
    TlDeserialize,
    api::{enums, functions, types},
};

use super::{PendingRpc, TelegramClient, format_rpc_error, ringtone_files, tracked_rpc, transfers};
use crate::{
    DirtySlices, RingtoneSaveAction, SavedRingtone,
    media::{NewUpload, UploadPayload},
};

pub(super) fn limits(c: &mut TelegramClient) {
    if !c.link.is_ready()
        || c.notify_settings.ringtone_limits.is_some()
        || c.pending_rpcs
            .values()
            .any(|rpc| matches!(rpc, PendingRpc::RingtoneLimits))
    {
        return;
    }
    // The host can still offer playback and let Telegram validate an upload
    // when a server omits the optional client configuration.
    let _ = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &functions::help::GetAppConfig { hash: 0 },
        PendingRpc::RingtoneLimits,
    );
}

pub(super) fn on_limits(c: &mut TelegramClient, body: &[u8]) {
    use crate::account_limits::quota;
    let Ok(types::help::AppConfig {
        config: enums::JsonValue::JsonObject(object),
        ..
    }) = types::help::AppConfig::from_bytes(body)
    else {
        return;
    };
    c.notify_settings.ringtone_limits = Some(crate::notify_settings::RingtoneLimits {
        bytes: quota(&object.value, "ringtone_size_max"),
        seconds: quota(&object.value, "ringtone_duration_max"),
        count: quota(&object.value, "ringtone_saved_count_max"),
    });
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(super) fn invalidate(c: &mut TelegramClient) {
    // A response from an older catalog could restore a deleted sound.
    c.pending_rpcs
        .retain(|_, rpc| !matches!(rpc, PendingRpc::GetSavedRingtones));
    c.ringtones_hash = 0;
    c.notify_settings.ringtones_loading = false;
}

pub(crate) fn handle_load_ringtones(c: &mut TelegramClient) {
    if c.notify_settings.ringtones_loading {
        return;
    }
    if !c.link.is_ready() {
        c.notify_settings.error = Some("Reconnect to load custom notification sounds".into());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        return;
    }
    c.notify_settings.ringtones_loading = true;
    c.notify_settings.error = None;
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &functions::account::GetSavedRingtones {
            hash: c.ringtones_hash,
        },
        PendingRpc::GetSavedRingtones,
    ) {
        c.notify_settings.ringtones_loading = false;
        c.notify_settings.error = Some(reason);
    }
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn on_load_ringtones_result(c: &mut TelegramClient, body: &[u8]) {
    c.notify_settings.ringtones_loading = false;
    let Ok(reply) = enums::account::SavedRingtones::from_bytes(body) else {
        c.notify_settings.error = Some("Unexpected saved sounds reply from Telegram".into());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        return;
    };
    match reply {
        enums::account::SavedRingtones::NotModified(_) => {
            c.notify_settings.ringtones_loaded = true;
            c.notify_settings.error = None;
        }
        enums::account::SavedRingtones::SavedRingtones(list) => {
            c.ringtones_hash = list.hash;
            let mut decoded = Vec::with_capacity(list.ringtones.len());
            for doc in &list.ringtones {
                if let Some(tone) = decode_ringtone_document(doc) {
                    ringtone_files::observe(c, doc);
                    decoded.push(tone);
                }
            }
            c.notify_settings.ringtones = decoded;
            ringtone_files::reconcile(c);
            c.notify_settings.ringtones_loaded = true;
            c.notify_settings.error = None;
        }
    }
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn on_load_ringtones_error(c: &mut TelegramClient, err: &RpcErrorInfo) {
    c.notify_settings.ringtones_loading = false;
    c.notify_settings.error = Some(format_rpc_error(err));
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn handle_upload_ringtone(
    c: &mut TelegramClient,
    file_name: String,
    mime_type: String,
    bytes: Vec<u8>,
) {
    if c.notify_settings.ringtones_uploading || c.notify_settings.ringtone_busy_id.is_some() {
        set_error(c, "Wait for the current sound change to finish");
        return;
    }
    if bytes.is_empty() {
        set_error(c, "Notification sound file is empty");
        return;
    }
    let clean_name = sanitize_file_name(&file_name);
    let Some(resolved_mime) = resolve_audio_mime(&clean_name, &mime_type) else {
        set_error(
            c,
            "Choose an audio file (.mp3, .ogg, .m4a, .wav, .opus) for a custom sound",
        );
        return;
    };
    if !c.link.is_ready() {
        set_error(c, "Reconnect to upload a custom notification sound");
        return;
    }
    let upload = NewUpload {
        file_name: clean_name.clone(),
        bytes,
        payload: UploadPayload::Ringtone {
            file_name: clean_name,
            mime_type: resolved_mime,
        },
    };
    if let Err(err) = c.media.enqueue_upload(upload) {
        set_error(c, &err.to_string());
        return;
    }
    c.notify_settings.ringtones_uploading = true;
    c.notify_settings.error = None;
    c.notify_settings.status_message = Some("Uploading custom notification sound…".into());
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
    transfers::pump_media_transfers(c);
}

pub(crate) fn on_ringtone_file_uploaded(
    c: &mut TelegramClient,
    input_file: enums::InputFile,
    file_name: String,
    mime_type: String,
) {
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &functions::account::UploadRingtone {
            file: input_file,
            file_name,
            mime_type,
        },
        PendingRpc::UploadRingtone,
    ) {
        c.notify_settings.ringtones_uploading = false;
        c.notify_settings.error = Some(reason);
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
    }
}

pub(crate) fn on_ringtone_upload_failed(c: &mut TelegramClient) {
    c.notify_settings.ringtones_uploading = false;
    c.notify_settings.error = Some("Failed to upload custom notification sound".into());
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn on_upload_ringtone_result(c: &mut TelegramClient, body: &[u8]) {
    c.notify_settings.ringtones_uploading = false;
    let Ok(doc) = enums::Document::from_bytes(body) else {
        c.notify_settings.error = Some("Unexpected uploaded sound reply from Telegram".into());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        return;
    };
    let Some(tone) = decode_ringtone_document(&doc) else {
        c.notify_settings.error = Some("Telegram returned an empty sound document".into());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        return;
    };
    // account.uploadRingtone returns a document. Only account.saveRingtone
    // confirms it belongs to the account's saved notification sounds.
    handle_save_ringtone(
        c,
        tone.id,
        tone.access_hash,
        tone.file_reference,
        RingtoneSaveAction::Save,
    );
}

pub(crate) fn on_upload_ringtone_error(c: &mut TelegramClient, err: &RpcErrorInfo) {
    c.notify_settings.ringtones_uploading = false;
    c.notify_settings.error = Some(format_rpc_error(err));
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn handle_save_ringtone(
    c: &mut TelegramClient,
    id: i64,
    access_hash: i64,
    file_reference: Vec<u8>,
    action: RingtoneSaveAction,
) {
    if c.notify_settings.ringtone_busy_id.is_some() || c.notify_settings.ringtones_uploading {
        set_error(c, "Wait for the current sound change to finish");
        return;
    }
    if !c.link.is_ready() {
        set_error(c, "Reconnect to manage custom notification sounds");
        return;
    }
    c.notify_settings.ringtone_busy_id = Some(id);
    c.notify_settings.error = None;
    c.notify_settings.status_message = None;
    let req = functions::account::SaveRingtone {
        id: enums::InputDocument::InputDocument(types::InputDocument {
            id,
            access_hash,
            file_reference,
        }),
        unsave: action == RingtoneSaveAction::Remove,
    };
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::SaveRingtone { id, action },
    ) {
        c.notify_settings.ringtone_busy_id = None;
        c.notify_settings.error = Some(reason);
    }
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn on_save_ringtone_result(
    c: &mut TelegramClient,
    id: i64,
    action: RingtoneSaveAction,
    body: &[u8],
) {
    c.notify_settings.ringtone_busy_id = None;
    let Ok(reply) = enums::account::SavedRingtone::from_bytes(body) else {
        c.notify_settings.error = Some("Unexpected save-sound reply from Telegram".into());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        return;
    };
    invalidate(c);
    c.notify_settings.error = None;
    match action {
        RingtoneSaveAction::Remove => {
            c.notify_settings.ringtones.retain(|tone| tone.id != id);
            ringtone_files::reconcile(c);
            c.notify_settings.status_message = Some("Custom notification sound removed".into());
        }
        RingtoneSaveAction::Save => {
            if let enums::account::SavedRingtone::Converted(conv) = reply
                && let Some(tone) = decode_ringtone_document(&conv.document)
            {
                ringtone_files::observe(c, &conv.document);
                upsert_ringtone(&mut c.notify_settings.ringtones, tone);
            }
            c.notify_settings.ringtones_loaded = true;
            c.notify_settings.status_message = Some("Custom notification sound saved".into());
            handle_load_ringtones(c);
        }
    }
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn on_save_ringtone_error(c: &mut TelegramClient, err: &RpcErrorInfo) {
    c.notify_settings.ringtone_busy_id = None;
    c.notify_settings.error = Some(format_rpc_error(err));
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn on_live_saved_ringtones(c: &mut TelegramClient) {
    invalidate(c);
    handle_load_ringtones(c);
}

pub(crate) fn on_disconnect(c: &mut TelegramClient) -> bool {
    let changed = c.notify_settings.ringtones_loading
        || c.notify_settings.ringtones_uploading
        || c.notify_settings.ringtone_busy_id.is_some();
    c.notify_settings.ringtones_loading = false;
    c.notify_settings.ringtones_uploading = false;
    c.notify_settings.ringtone_busy_id = None;
    changed
}

pub(crate) fn clear_state(c: &mut TelegramClient) {
    c.ringtones_hash = 0;
}

fn upsert_ringtone(list: &mut Vec<SavedRingtone>, tone: SavedRingtone) {
    list.retain(|existing| existing.id != tone.id);
    list.insert(0, tone);
}

fn decode_ringtone_document(doc: &enums::Document) -> Option<SavedRingtone> {
    let enums::Document::Document(doc) = doc else {
        return None;
    };
    let mut audio_title: Option<String> = None;
    let mut file_name: Option<String> = None;
    let mut duration_ms: Option<u32> = None;
    for attr in &doc.attributes {
        match attr {
            enums::DocumentAttribute::Audio(audio) => {
                if audio.duration > 0 {
                    duration_ms = u32::try_from(audio.duration)
                        .ok()
                        .and_then(|secs| secs.checked_mul(1_000));
                }
                let title = audio.title.as_deref().map_or("", str::trim);
                let performer = audio.performer.as_deref().map_or("", str::trim);
                if !title.is_empty() && !performer.is_empty() {
                    audio_title = Some(format!("{performer} – {title}"));
                } else if !title.is_empty() {
                    audio_title = Some(title.to_owned());
                }
            }
            enums::DocumentAttribute::Filename(name) if !name.file_name.trim().is_empty() => {
                file_name = Some(name.file_name.trim().to_owned());
            }
            _ => {}
        }
    }
    let title = audio_title
        .or_else(|| file_name.map(|name| strip_extension(&name)))
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| format!("Tone #{}", doc.id));
    Some(SavedRingtone {
        id: doc.id,
        access_hash: doc.access_hash,
        file_reference: doc.file_reference.clone(),
        title,
        mime_type: doc.mime_type.clone(),
        size: doc.size,
        duration_ms,
    })
}

fn strip_extension(name: &str) -> String {
    match name.rsplit_once('.') {
        Some((stem, _)) if !stem.trim().is_empty() => stem.trim().to_owned(),
        _ => name.trim().to_owned(),
    }
}

fn sanitize_file_name(raw: &str) -> String {
    let trimmed = raw.trim().rsplit(['/', '\\']).next().unwrap_or("").trim();
    if trimmed.is_empty() {
        "ringtone.mp3".to_owned()
    } else {
        trimmed.to_owned()
    }
}

fn resolve_audio_mime(file_name: &str, provided_mime: &str) -> Option<String> {
    let lower_mime = provided_mime.trim().to_ascii_lowercase();
    if matches!(
        lower_mime.as_str(),
        "audio/mpeg"
            | "audio/mp3"
            | "audio/ogg"
            | "audio/opus"
            | "audio/mp4"
            | "audio/m4a"
            | "audio/x-m4a"
            | "audio/wav"
            | "audio/x-wav"
            | "audio/aac"
            | "audio/flac"
    ) {
        return Some(if lower_mime == "audio/mp3" {
            "audio/mpeg".to_owned()
        } else {
            lower_mime
        });
    }
    let ext = file_name
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())?;
    let inferred = match ext.as_str() {
        "mp3" => "audio/mpeg",
        "ogg" | "oga" => "audio/ogg",
        "opus" => "audio/opus",
        "m4a" | "mp4" => "audio/mp4",
        "wav" => "audio/wav",
        "aac" => "audio/aac",
        "flac" => "audio/flac",
        _ => return None,
    };
    Some(inferred.to_owned())
}

fn set_error(c: &mut TelegramClient, msg: &str) {
    c.notify_settings.error = Some(msg.to_owned());
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}
