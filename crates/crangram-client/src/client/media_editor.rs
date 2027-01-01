//! Client dispatch for pre-send edited media uploads (`M02`, `README.md:560`, `README.md:562`).

use std::collections::HashMap;

use crangram_mtproto::RpcErrorInfo;
use crangram_tl::{
    TlDeserialize,
    api::{enums, functions, types},
};

use super::{
    DispatchFeedback, PendingRpc, TelegramClient, random_i64,
    transfers::{UploadChoice, UploadVisibility, mark_upload_failed, push_optimistic_media},
};
use crate::{
    AttachmentKind, CaptionPlacement,
    media::{NewUpload, UploadPayload},
    media_editor::{
        EditedMediaRequest, MediaDeliveryFormat, MediaSpoilerMode, process_media_bytes,
    },
    model::{ChatId, DirtySlices, MessageAttachment, SharedBytes},
    updates::format_rpc_error,
};

#[derive(Default)]
pub(crate) struct EditedVideoCoverStore {
    next_id: u64,
    pending: HashMap<u64, PendingVideoWithCover>,
    pending_live_photos: HashMap<u64, PendingLivePhoto>,
}

struct PendingLivePhoto {
    motion: crate::VideoProbe,
    chat: ChatId,
    file_name: String,
    mime_type: String,
    photo_bytes: Vec<u8>,
    caption: String,
    reply_to: Option<enums::InputReplyTo>,
    random_id: i64,
    effect_id: Option<i64>,
    delivery: MediaDeliveryFormat,
    spoiler: MediaSpoilerMode,
    caption_placement: CaptionPlacement,
    live_photo: crate::LivePhotoMode,
}

struct PendingVideoWithCover {
    chat: ChatId,
    file_name: String,
    mime_type: String,
    video_bytes: Vec<u8>,
    caption: String,
    reply_to: Option<enums::InputReplyTo>,
    random_id: i64,
    effect_id: Option<i64>,
    video_attr: Option<types::DocumentAttributeVideo>,
    muted_gif: bool,
    video_timestamp: Option<i32>,
    delivery: MediaDeliveryFormat,
    spoiler: MediaSpoilerMode,
    caption_placement: CaptionPlacement,
}

pub(crate) struct EditedCloudMediaSpec {
    pub(crate) file_name: String,
    pub(crate) mime_type: String,
    pub(crate) delivery: MediaDeliveryFormat,
    pub(crate) spoiler: MediaSpoilerMode,
    pub(crate) video_attr: Option<types::DocumentAttributeVideo>,
    pub(crate) muted_gif: bool,
    pub(crate) video_thumb: Option<enums::InputFile>,
    pub(crate) video_cover: Option<enums::InputPhoto>,
    pub(crate) video_timestamp: Option<i32>,
    pub(crate) live_photo: crate::LivePhotoMode,
    pub(crate) live_video_doc: Option<enums::InputDocument>,
}

pub(crate) fn clear_state(c: &mut TelegramClient) {
    c.edited_video_covers.pending.clear();
    c.edited_video_covers.pending_live_photos.clear();
}

pub(crate) fn handle_send_edited_media(
    c: &mut TelegramClient,
    target: super::DraftTarget,
    request: EditedMediaRequest,
) -> DispatchFeedback {
    let chat = target.chat;
    if target != super::DraftTarget::active(c, chat) {
        c.status_banner = Some("The selected topic changed. Choose the attachment again.".into());
        c.mark_dirty_slices(DirtySlices::BANNER);
        return DispatchFeedback::KeepDraft;
    }
    if let Err(reason) =
        super::effects_dice_emoji::validate_media_effect(c, chat, request.effect_id)
    {
        c.status_banner = Some(reason.to_owned());
        c.mark_dirty_slices(DirtySlices::BANNER);
        return DispatchFeedback::KeepDraft;
    }
    let as_file = request.spec.delivery == MediaDeliveryFormat::OriginalFile;
    let kind = if as_file {
        AttachmentKind::File
    } else {
        AttachmentKind::Media
    };
    let choice = UploadChoice::from_draft(request.reply, kind, request.delivery);
    let reply = match choice.prepare(c, target) {
        Ok(reply) => reply,
        Err(reason) => return DispatchFeedback::rejected(c, reason.into()),
    };
    let motion = if request.spec.live_photo.is_live() {
        let clip = request
            .spec
            .live_video_bytes
            .as_ref()
            .filter(|bytes| bytes.len() <= crate::media::MAX_FILE_BYTES)
            .and_then(|bytes| crate::probe_video_mp4(bytes.as_slice()).map(|probe| (bytes, probe)));
        if chat.is_secret()
            || request.spec.delivery != MediaDeliveryFormat::CompressedPhoto
            || !matches!(
                request.mime_type.as_str(),
                "image/jpeg" | "image/png" | "image/webp"
            )
            || clip.is_none()
        {
            c.status_banner =
                Some("Choose a photo and a valid MP4 motion clip for a cloud chat.".into());
            c.mark_dirty_slices(DirtySlices::BANNER);
            return DispatchFeedback::KeepDraft;
        }
        clip
    } else {
        None
    };
    let processed = match process_media_bytes(
        &request.bytes,
        &request.file_name,
        &request.mime_type,
        request.decoded_rgba.as_ref(),
        &request.spec,
    ) {
        Ok(processed) => processed,
        Err(err) => {
            c.status_banner = Some(err.to_string());
            c.mark_dirty_slices(DirtySlices::BANNER);
            return DispatchFeedback::KeepDraft;
        }
    };
    let (video_attr, muted_gif, cover_timestamp_secs, cover_image_bytes) = match processed.video {
        Some(v) => (
            Some(types::DocumentAttributeVideo {
                round_message: false,
                supports_streaming: !v.muted_gif,
                nosound: v.muted_gif,
                duration: v.duration.as_secs_f64(),
                w: processed.width as i32,
                h: processed.height as i32,
                preload_prefix_size: None,
                video_start_ts: None,
                video_codec: None,
            }),
            v.muted_gif,
            v.cover_timestamp_secs,
            v.cover_image_bytes,
        ),
        None => (None, false, None, None),
    };
    let random_id = random_i64();
    let is_image = !as_file
        && matches!(
            processed.mime_type.as_str(),
            "image/jpeg" | "image/png" | "image/webp"
        );
    let Some(visibility) = reply.stage(c, chat, random_id) else {
        return DispatchFeedback::KeepDraft;
    };
    let preview = if visibility == UploadVisibility::Scheduled {
        None
    } else if let Some((_, probe)) = &motion {
        MessageAttachment::LivePhoto {
            still: crate::model::LivePhotoStill::Original,
            bytes: Some(SharedBytes::from(processed.bytes.clone())),
            width: processed.width as i32,
            height: processed.height as i32,
            video_bytes: request.spec.live_video_bytes.clone(),
            video_mime_type: "video/mp4".to_owned(),
            duration_secs: probe.duration_ms.div_ceil(1000) as i32,
            mode: request.spec.live_photo,
            caption: request.caption.clone(),
            downloading: false,
            spoiler: request.spec.spoiler.is_spoiler(),
        }
        .into()
    } else if is_image {
        MessageAttachment::Photo {
            bytes: Some(SharedBytes::from(processed.bytes.clone())),
            width: processed.width as i32,
            height: processed.height as i32,
            caption: request.caption.clone(),
            still: crate::PhotoStill::Original,
            spoiler: request.spec.spoiler.is_spoiler(),
        }
        .into()
    } else if let Some(video) = &video_attr {
        MessageAttachment::Video {
            file_name: processed.file_name.clone(),
            mime_type: processed.mime_type.clone(),
            duration_secs: video.duration.ceil() as i32,
            width: processed.width as i32,
            height: processed.height as i32,
            is_gif: muted_gif,
            is_round: false,
            size_bytes: processed.bytes.len() as i64,
            thumb_bytes: cover_image_bytes.clone().map(SharedBytes::from),
            downloaded: true,
            downloading: false,
            spoiler: request.spec.spoiler.is_spoiler(),
        }
        .into()
    } else {
        MessageAttachment::Document {
            file_name: processed.file_name.clone(),
            mime_type: processed.mime_type.clone(),
            size_bytes: processed.bytes.len() as i64,
            downloaded: true,
            downloading: false,
        }
        .into()
    };
    if let Some(local_attachment) = preview {
        push_optimistic_media(
            c,
            chat,
            random_id,
            local_attachment,
            request.caption.clone(),
            &processed.bytes,
            &reply,
        );
    }

    if let Some((video_bytes, motion)) = motion {
        c.edited_video_covers.next_id = c.edited_video_covers.next_id.wrapping_add(1).max(1);
        let upload_id = c.edited_video_covers.next_id;
        c.edited_video_covers.pending_live_photos.insert(
            upload_id,
            PendingLivePhoto {
                motion,
                chat,
                file_name: processed.file_name,
                mime_type: processed.mime_type,
                photo_bytes: processed.bytes,
                caption: request.caption,
                reply_to: reply.header,
                random_id,
                effect_id: request.effect_id,
                delivery: request.spec.delivery,
                spoiler: request.spec.spoiler,
                caption_placement: request.spec.caption_placement,
                live_photo: request.spec.live_photo,
            },
        );
        if let Err(err) = c.media.enqueue_upload(NewUpload {
            file_name: "live_photo_motion.mp4".to_owned(),
            bytes: video_bytes.as_slice().to_vec(),
            payload: UploadPayload::EditedLivePhotoVideo {
                upload_id,
                chat,
                random_id,
            },
        }) {
            c.edited_video_covers.pending_live_photos.remove(&upload_id);
            mark_upload_failed(c, chat, random_id);
            c.status_banner = Some(err.to_string());
            c.mark_dirty();
            return DispatchFeedback::KeepDraft;
        }
        return DispatchFeedback::Handled;
    }

    if let (Some(cover_bytes), false) = (cover_image_bytes, matches!(chat, ChatId::Secret(_))) {
        c.edited_video_covers.next_id = c.edited_video_covers.next_id.wrapping_add(1).max(1);
        let upload_id = c.edited_video_covers.next_id;
        c.edited_video_covers.pending.insert(
            upload_id,
            PendingVideoWithCover {
                chat,
                file_name: processed.file_name,
                mime_type: processed.mime_type,
                video_bytes: processed.bytes,
                caption: request.caption,
                reply_to: reply.header,
                random_id,
                effect_id: request.effect_id,
                video_attr,
                muted_gif,
                video_timestamp: cover_timestamp_secs,
                delivery: request.spec.delivery,
                spoiler: request.spec.spoiler,
                caption_placement: request.spec.caption_placement,
            },
        );
        if let Err(err) = c.media.enqueue_upload(NewUpload {
            file_name: "video_cover.png".to_owned(),
            bytes: cover_bytes,
            payload: UploadPayload::EditedVideoCover {
                upload_id,
                chat,
                random_id,
            },
        }) {
            c.edited_video_covers.pending.remove(&upload_id);
            mark_upload_failed(c, chat, random_id);
            c.status_banner = Some(err.to_string());
            c.mark_dirty();
            return DispatchFeedback::KeepDraft;
        }
        return DispatchFeedback::Handled;
    }

    let payload = match chat {
        ChatId::Secret(chat_id) => {
            if request.spec.spoiler.is_spoiler() || request.spec.caption_placement.is_inverted() {
                c.status_banner = Some(
                    "Secret chats do not support spoiler covers or inverted captions; sent edited image."
                        .into(),
                );
                c.mark_dirty_slices(DirtySlices::BANNER);
            }
            if is_image {
                UploadPayload::SecretPhoto {
                    chat_id,
                    meta: crangram_secret::EncryptedMediaMeta {
                        key: [0u8; 32],
                        iv: [0u8; 32],
                        key_fingerprint: 0,
                        original_size: 0,
                    },
                    dims: (processed.width as i32, processed.height as i32),
                    caption: request.caption,
                    random_id,
                }
            } else {
                UploadPayload::SecretDocument {
                    chat_id,
                    meta: crangram_secret::EncryptedMediaMeta {
                        key: [0u8; 32],
                        iv: [0u8; 32],
                        key_fingerprint: 0,
                        original_size: 0,
                    },
                    file_name: processed.file_name.clone(),
                    mime_type: processed.mime_type,
                    caption: request.caption,
                    random_id,
                }
            }
        }
        other => UploadPayload::EditedMedia {
            chat: other,
            file_name: processed.file_name.clone(),
            mime_type: processed.mime_type,
            caption: request.caption,
            reply_to: reply.header,
            random_id,
            effect_id: request.effect_id,
            video_attr,
            muted_gif,
            video_thumb: None,
            video_cover: None,
            video_timestamp: cover_timestamp_secs,
            delivery: request.spec.delivery,
            spoiler: request.spec.spoiler,
            caption_placement: request.spec.caption_placement,
            live_photo: request.spec.live_photo,
            live_video_doc: None,
        },
    };
    if let Err(err) = c.media.enqueue_upload(NewUpload {
        file_name: processed.file_name,
        bytes: processed.bytes,
        payload,
    }) {
        mark_upload_failed(c, chat, random_id);
        c.status_banner = Some(err.to_string());
        c.mark_dirty();
        return DispatchFeedback::KeepDraft;
    }
    DispatchFeedback::Handled
}

pub(crate) fn on_cover_file_uploaded(
    c: &mut TelegramClient,
    input_file: enums::InputFile,
    upload_id: u64,
) {
    let Some(chat) = c
        .edited_video_covers
        .pending
        .get(&upload_id)
        .map(|p| p.chat)
    else {
        return;
    };
    let Some(peer) = c.input_peer_for(chat) else {
        if let Some(p) = c.edited_video_covers.pending.remove(&upload_id) {
            mark_upload_failed(c, p.chat, p.random_id);
        }
        return;
    };
    let req = functions::messages::UploadMedia {
        business_connection_id: None,
        peer,
        media: enums::InputMedia::UploadedPhoto(Box::new(types::InputMediaUploadedPhoto {
            spoiler: false,
            live_photo: false,
            file: input_file.clone(),
            stickers: None,
            ttl_seconds: None,
            video: None,
        })),
    };
    c.send_rpc_tracked(
        &req,
        PendingRpc::UploadEditedVideoCover {
            upload_id,
            thumb_file: Box::new(input_file),
        },
    );
}

pub(crate) fn on_cover_media_uploaded(
    c: &mut TelegramClient,
    upload_id: u64,
    thumb_file: enums::InputFile,
    body: &[u8],
) {
    let Some(pending) = c.edited_video_covers.pending.remove(&upload_id) else {
        return;
    };
    let video_cover = match enums::MessageMedia::from_bytes(body) {
        Ok(enums::MessageMedia::Photo(photo_media)) => match photo_media.photo {
            Some(enums::Photo::Photo(photo)) => {
                Some(enums::InputPhoto::InputPhoto(types::InputPhoto {
                    id: photo.id,
                    access_hash: photo.access_hash,
                    file_reference: photo.file_reference,
                }))
            }
            _ => None,
        },
        _ => None,
    };
    let payload = UploadPayload::EditedMedia {
        chat: pending.chat,
        file_name: pending.file_name.clone(),
        mime_type: pending.mime_type,
        caption: pending.caption,
        reply_to: pending.reply_to,
        random_id: pending.random_id,
        effect_id: pending.effect_id,
        video_attr: pending.video_attr,
        muted_gif: pending.muted_gif,
        video_thumb: Some(thumb_file),
        video_cover,
        video_timestamp: pending.video_timestamp,
        delivery: pending.delivery,
        spoiler: pending.spoiler,
        caption_placement: pending.caption_placement,
        live_photo: crate::LivePhotoMode::Still,
        live_video_doc: None,
    };
    if let Err(err) = c.media.enqueue_upload(NewUpload {
        file_name: pending.file_name,
        bytes: pending.video_bytes,
        payload,
    }) {
        mark_upload_failed(c, pending.chat, pending.random_id);
        c.status_banner = Some(err.to_string());
        c.mark_dirty();
    }
}

pub(crate) fn on_cover_upload_failed(
    c: &mut TelegramClient,
    upload_id: u64,
    error: Option<&RpcErrorInfo>,
) {
    if let Some(pending) = c.edited_video_covers.pending.remove(&upload_id) {
        mark_upload_failed(c, pending.chat, pending.random_id);
    }
    if let Some(pending) = c.edited_video_covers.pending_live_photos.remove(&upload_id) {
        mark_upload_failed(c, pending.chat, pending.random_id);
    }
    if let Some(err) = error {
        c.status_banner = Some(format_rpc_error(err));
        c.mark_dirty_slices(DirtySlices::BANNER);
    }
}

pub(crate) fn on_live_photo_video_file_uploaded(
    c: &mut TelegramClient,
    input_file: enums::InputFile,
    upload_id: u64,
) {
    let Some(pending) = c.edited_video_covers.pending_live_photos.get(&upload_id) else {
        return;
    };
    let chat = pending.chat;
    let motion = &pending.motion;
    let Some(peer) = c.input_peer_for(chat) else {
        if let Some(p) = c.edited_video_covers.pending_live_photos.remove(&upload_id) {
            mark_upload_failed(c, p.chat, p.random_id);
        }
        return;
    };
    let req = functions::messages::UploadMedia {
        business_connection_id: None,
        peer,
        media: enums::InputMedia::UploadedDocument(Box::new(types::InputMediaUploadedDocument {
            nosound_video: false,
            force_file: false,
            spoiler: false,
            file: input_file,
            thumb: None,
            mime_type: "video/mp4".to_owned(),
            attributes: vec![
                enums::DocumentAttribute::Video(Box::new(types::DocumentAttributeVideo {
                    round_message: false,
                    supports_streaming: false,
                    nosound: !motion.has_audio,
                    duration: f64::from(motion.duration_ms) / 1000.0,
                    w: motion.width as i32,
                    h: motion.height as i32,
                    preload_prefix_size: None,
                    video_start_ts: None,
                    video_codec: None,
                })),
                enums::DocumentAttribute::Filename(types::DocumentAttributeFilename {
                    file_name: "live_photo_motion.mp4".to_owned(),
                }),
            ],
            stickers: None,
            video_cover: None,
            video_timestamp: None,
            ttl_seconds: None,
        })),
    };
    c.send_rpc_tracked(&req, PendingRpc::UploadEditedLivePhotoVideo { upload_id });
}

pub(crate) fn on_live_photo_video_media_uploaded(
    c: &mut TelegramClient,
    upload_id: u64,
    body: &[u8],
) {
    let Some(pending) = c.edited_video_covers.pending_live_photos.remove(&upload_id) else {
        return;
    };
    let document = match enums::MessageMedia::from_bytes(body) {
        Ok(enums::MessageMedia::Document(media)) => media.document,
        _ => None,
    };
    let Some(enums::Document::Document(doc)) = document.filter(|doc| {
        matches!(doc,
        enums::Document::Document(d) if d.id > 0 && d.mime_type.starts_with("video/"))
    }) else {
        mark_upload_failed(c, pending.chat, pending.random_id);
        c.status_banner =
            Some("Telegram did not accept the motion clip. The photo was not sent.".into());
        c.mark_dirty_slices(DirtySlices::BANNER);
        return;
    };
    let live_video_doc = Some(enums::InputDocument::InputDocument(types::InputDocument {
        id: doc.id,
        access_hash: doc.access_hash,
        file_reference: doc.file_reference,
    }));
    let payload = UploadPayload::EditedMedia {
        chat: pending.chat,
        file_name: pending.file_name.clone(),
        mime_type: pending.mime_type,
        caption: pending.caption,
        reply_to: pending.reply_to,
        random_id: pending.random_id,
        effect_id: pending.effect_id,
        video_attr: None,
        muted_gif: false,
        video_thumb: None,
        video_cover: None,
        video_timestamp: None,
        delivery: pending.delivery,
        spoiler: pending.spoiler,
        caption_placement: pending.caption_placement,
        live_photo: pending.live_photo,
        live_video_doc,
    };
    if let Err(err) = c.media.enqueue_upload(NewUpload {
        file_name: pending.file_name,
        bytes: pending.photo_bytes,
        payload,
    }) {
        mark_upload_failed(c, pending.chat, pending.random_id);
        c.status_banner = Some(err.to_string());
        c.mark_dirty();
    }
}

pub(crate) fn build_edited_cloud_media(
    input_file: enums::InputFile,
    spec: EditedCloudMediaSpec,
) -> enums::InputMedia {
    let as_file = spec.delivery == MediaDeliveryFormat::OriginalFile;
    let is_image = !as_file
        && matches!(
            spec.mime_type.as_str(),
            "image/jpeg" | "image/png" | "image/webp"
        );
    if is_image {
        enums::InputMedia::UploadedPhoto(Box::new(types::InputMediaUploadedPhoto {
            spoiler: spec.spoiler.is_spoiler(),
            live_photo: spec.live_photo.is_live(),
            file: input_file,
            stickers: None,
            ttl_seconds: None,
            video: spec.live_video_doc,
        }))
    } else if let Some(video) = spec.video_attr {
        let mut attributes = Vec::with_capacity(3);
        if spec.muted_gif {
            attributes.push(enums::DocumentAttribute::Animated(
                types::DocumentAttributeAnimated,
            ));
        }
        attributes.push(enums::DocumentAttribute::Video(Box::new(video)));
        attributes.push(enums::DocumentAttribute::Filename(
            types::DocumentAttributeFilename {
                file_name: spec.file_name,
            },
        ));
        enums::InputMedia::UploadedDocument(Box::new(types::InputMediaUploadedDocument {
            nosound_video: spec.muted_gif,
            force_file: as_file,
            spoiler: spec.spoiler.is_spoiler(),
            file: input_file,
            thumb: spec.video_thumb,
            mime_type: spec.mime_type,
            attributes,
            stickers: None,
            video_cover: spec.video_cover,
            video_timestamp: spec.video_timestamp,
            ttl_seconds: None,
        }))
    } else {
        enums::InputMedia::UploadedDocument(Box::new(types::InputMediaUploadedDocument {
            nosound_video: false,
            force_file: as_file,
            spoiler: spec.spoiler.is_spoiler(),
            file: input_file,
            thumb: None,
            mime_type: spec.mime_type,
            attributes: vec![enums::DocumentAttribute::Filename(
                types::DocumentAttributeFilename {
                    file_name: spec.file_name,
                },
            )],
            stickers: None,
            video_cover: None,
            video_timestamp: None,
            ttl_seconds: None,
        }))
    }
}
