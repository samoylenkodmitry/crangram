//! Client dispatch for pre-send edited media uploads (`M02`).

use crangram_tl::api::{enums, types};

use super::{
    TelegramClient, random_i64,
    transfers::{UploadReplyOptions, UploadVisibility, mark_upload_failed, push_optimistic_media},
};
use crate::{
    AttachmentKind, AttachmentOptions,
    media::{NewUpload, UploadPayload},
    media_editor::{
        EditedMediaRequest, MediaDeliveryFormat, MediaSpoilerMode, process_media_bytes,
    },
    model::{ChatId, DirtySlices, MessageAttachment, SharedBytes},
};

pub(crate) fn handle_send_edited_media(
    c: &mut TelegramClient,
    target: super::DraftTarget,
    request: EditedMediaRequest,
) {
    let chat = target.chat;
    if target != super::DraftTarget::active(c, chat) {
        c.status_banner = Some("The selected topic changed. Choose the attachment again.".into());
        c.mark_dirty_slices(DirtySlices::BANNER);
        return;
    }
    if let Err(reason) =
        super::effects_dice_emoji::validate_media_effect(c, chat, request.effect_id)
    {
        c.status_banner = Some(reason.to_owned());
        c.mark_dirty_slices(DirtySlices::BANNER);
        return;
    }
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
            return;
        }
    };
    let as_file = request.spec.delivery == MediaDeliveryFormat::OriginalFile;
    let animation = processed
        .animation_duration
        .map(|duration| types::DocumentAttributeVideo {
            round_message: false,
            supports_streaming: false,
            nosound: true,
            duration: duration.as_secs_f64(),
            w: processed.width as i32,
            h: processed.height as i32,
            preload_prefix_size: None,
            video_start_ts: None,
            video_codec: None,
        });
    let kind = if as_file {
        AttachmentKind::File
    } else {
        AttachmentKind::Media
    };
    let options = AttachmentOptions {
        delivery: request.delivery,
        kind,
        reply: request.reply,
    };
    let reply = UploadReplyOptions::new(c, options, |id| target.upload_reply_ids(id));
    let random_id = random_i64();
    let is_image = !as_file
        && matches!(
            processed.mime_type.as_str(),
            "image/jpeg" | "image/png" | "image/webp"
        );
    let Some(visibility) = reply.stage(c, chat, random_id) else {
        return;
    };
    let preview = if visibility == UploadVisibility::Scheduled {
        None
    } else if is_image {
        MessageAttachment::Photo {
            bytes: Some(SharedBytes::from(processed.bytes.clone())),
            width: processed.width as i32,
            height: processed.height as i32,
            caption: request.caption.clone(),
            downloading: false,
            spoiler: request.spec.spoiler.is_spoiler(),
        }
        .into()
    } else if let Some(video) = &animation {
        MessageAttachment::Video {
            file_name: processed.file_name.clone(),
            mime_type: processed.mime_type.clone(),
            duration_secs: video.duration.ceil() as i32,
            width: processed.width as i32,
            height: processed.height as i32,
            is_gif: true,
            is_round: false,
            size_bytes: processed.bytes.len() as i64,
            thumb_bytes: None,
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
            animation,
            effect_id: request.effect_id,
            delivery: request.spec.delivery,
            spoiler: request.spec.spoiler,
            caption_placement: request.spec.caption_placement,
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
    }
}

pub(crate) fn build_edited_cloud_media(
    input_file: enums::InputFile,
    file_name: String,
    mime_type: String,
    delivery: MediaDeliveryFormat,
    spoiler: MediaSpoilerMode,
    animation: Option<types::DocumentAttributeVideo>,
) -> enums::InputMedia {
    let as_file = delivery == MediaDeliveryFormat::OriginalFile;
    let is_image = !as_file
        && matches!(
            mime_type.as_str(),
            "image/jpeg" | "image/png" | "image/webp"
        );
    if is_image {
        enums::InputMedia::UploadedPhoto(Box::new(types::InputMediaUploadedPhoto {
            spoiler: spoiler.is_spoiler(),
            live_photo: false,
            file: input_file,
            stickers: None,
            ttl_seconds: None,
            video: None,
        }))
    } else if let Some(video) = animation {
        enums::InputMedia::UploadedDocument(Box::new(types::InputMediaUploadedDocument {
            nosound_video: true,
            force_file: false,
            spoiler: spoiler.is_spoiler(),
            file: input_file,
            thumb: None,
            mime_type,
            attributes: vec![
                enums::DocumentAttribute::Animated(types::DocumentAttributeAnimated),
                enums::DocumentAttribute::Video(Box::new(video)),
                enums::DocumentAttribute::Filename(types::DocumentAttributeFilename { file_name }),
            ],
            stickers: None,
            video_cover: None,
            video_timestamp: None,
            ttl_seconds: None,
        }))
    } else {
        enums::InputMedia::UploadedDocument(Box::new(types::InputMediaUploadedDocument {
            nosound_video: false,
            force_file: as_file,
            spoiler: spoiler.is_spoiler(),
            file: input_file,
            thumb: None,
            mime_type,
            attributes: vec![enums::DocumentAttribute::Filename(
                types::DocumentAttributeFilename { file_name },
            )],
            stickers: None,
            video_cover: None,
            video_timestamp: None,
            ttl_seconds: None,
        }))
    }
}
