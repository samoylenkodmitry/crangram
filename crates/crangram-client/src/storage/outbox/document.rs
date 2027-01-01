//! A small account-scoped record pins the already cached file across restarts.
//! Startup and cache maintenance never have to read the file itself.

use std::collections::HashSet;

use super::{
    AccountKey, ChatId, ClientError, Content, DraftTarget, MAX_STORED_BYTES, RichText,
    SessionRecord, SliceReader, header, prefix, remove_and_flush, write_and_flush, write_string,
};
use crate::{
    AttachmentKind, ChatMessage, MessageAttachment, ScheduleDate, ScheduleRepeat, SendDeliveryMode,
    storage::{media_blob_key, message_media_cache_key},
};

pub(super) const MARKER: &str = "document_";

#[derive(Clone, Copy)]
pub(crate) enum Stage {
    Uploading { acknowledged: i32 },
    Submitted,
    // No automatic or manual replay until Telegram explicitly rejects the schedule.
    Scheduling,
}

/// Keep the original upload name when the optimistic bubble has only a photo or track.
pub(crate) struct Original {
    pub(crate) name: String,
    pub(crate) mime: String,
    pub(crate) size: i64,
}

pub(crate) fn metadata<'a>(
    row: &'a ChatMessage,
    original: Option<&'a Original>,
) -> Option<(&'a str, &'a str, i64)> {
    if let Some(source) = original {
        return Some((&source.name, &source.mime, source.size));
    }
    row.attachment.as_ref()?.local_upload()
}

pub(crate) use crate::media::UploadKind as Kind;

#[derive(Clone, Copy)]
pub(crate) struct Document {
    pub(crate) quote: Option<super::QuoteAnchor>,
    pub(crate) stage: Stage,
    pub(crate) file_id: i64,
    pub(crate) kind: Kind,
    pub(crate) delivery: SendDeliveryMode,
    pub(crate) digest: [u8; 32],
}

pub(super) fn key(account: AccountKey, chat: ChatId, id: i64) -> String {
    let blob = media_blob_key(&message_media_cache_key(chat, id));
    format!("{}{MARKER}{blob}", prefix(account))
}

// The download cache is shared. Include owners other than the active account.
pub(in crate::storage) fn pinned<'a>(
    keys: impl IntoIterator<Item = &'a String>,
) -> HashSet<String> {
    keys.into_iter()
        .filter_map(|name| name.strip_prefix(super::PREFIX)?.split_once(MARKER))
        .filter(|(_, blob)| blob.starts_with(crate::storage::MEDIA_KEY_PREFIX))
        .map(|(_, blob)| blob.to_owned())
        .collect()
}

pub(crate) fn save(
    session: &SessionRecord,
    target: DraftTarget,
    row: &ChatMessage,
    file: &Document,
    original: Option<&Original>,
) -> Result<bool, ClientError> {
    let (Some(account), Some(attachment)) = (session.account_key(), row.attachment.as_ref()) else {
        return Ok(false);
    };
    let Some((file_name, mime_type, size_bytes)) = metadata(row, original) else {
        return Ok(false);
    };
    let format = match file.kind {
        Kind::Voice(_) if mime_type == crate::storage::OGG_MIME && row.text.is_empty() => VOICE,
        Kind::Round { .. } if mime_type.starts_with("video/") && row.text.is_empty() => ROUND,
        Kind::Round { .. } | Kind::Voice(_) => return Ok(false),
        Kind::Photo if AttachmentKind::Media.sends_photo(mime_type) => PHOTO,
        Kind::Photo => return Ok(false),
        Kind::Document(kind) if matches!(attachment, MessageAttachment::Video { .. }) => {
            if kind != AttachmentKind::Media || !is_video(mime_type) {
                return Ok(false);
            }
            VIDEO
        }
        Kind::Document(kind) => u8::from(kind == AttachmentKind::File),
    };
    let mut bytes = header(target, row)?;
    // Values 0 and 1 are the original submitted records. A truncated
    // partial upload must never be mistaken for a ready file.
    let schedule = file.delivery.schedule_date();
    let mut flags = u8::from(file.delivery == SendDeliveryMode::Silent);
    if schedule.is_some() {
        if matches!(file.stage, Stage::Submitted) {
            return Err(ClientError::InvalidState("invalid schedule checkpoint"));
        }
        flags |= HAS_SCHEDULE;
    }
    if file.quote.is_some() {
        flags |= HAS_QUOTE;
    }
    match file.stage {
        Stage::Submitted => bytes.push(flags),
        Stage::Scheduling if schedule.is_some() => bytes.push(flags | SCHEDULING),
        Stage::Scheduling => return Err(ClientError::InvalidState("missing upload schedule")),
        Stage::Uploading { acknowledged } => {
            bytes.push(2 | flags);
            bytes.extend_from_slice(&acknowledged.to_le_bytes());
        }
    }
    if let Some(date) = schedule {
        bytes.extend_from_slice(&date.wire_date().to_le_bytes());
        super::write_opt_i64(
            &mut bytes,
            file.delivery
                .repeat()
                .map(|period| i64::from(period.seconds())),
        );
    }
    if let Some(quote) = file.quote {
        quote.write(&mut bytes, row.reply_to_id)?;
    }
    bytes.extend_from_slice(&file.file_id.to_le_bytes());
    // Preserve both original document encodings. Older clients reject the new kind.
    bytes.push(format);
    match file.kind {
        Kind::Voice(note) => note.write(&mut bytes),
        Kind::Round {
            duration_secs,
            width,
            height,
        } => {
            for field in [duration_secs, width, height] {
                bytes.extend_from_slice(&field.to_le_bytes());
            }
        }
        _ => {}
    }
    bytes.extend_from_slice(&file.digest);
    bytes.extend_from_slice(&size_bytes.to_le_bytes());
    for field in [file_name, mime_type, &row.text] {
        if bytes.len().saturating_add(field.len()).saturating_add(4) > MAX_STORED_BYTES {
            return Err(ClientError::InvalidState("pending document exceeds limit"));
        }
        write_string(&mut bytes, field);
    }
    let name = key(account, target.chat, row.id);
    if matches!(file.stage, Stage::Uploading { acknowledged } if acknowledged > 0) {
        // Losing an intermediate update only retransmits an already saved part.
        super::blob_store().write_cached(super::STORE_NAMESPACE, &name, &bytes)?;
    } else {
        write_and_flush(&name, &bytes)?;
    }
    Ok(true)
}

// Old readers reject these flags instead of sending a plain reply.
const HAS_QUOTE: u8 = 4;
const HAS_SCHEDULE: u8 = 8;
const SCHEDULING: u8 = 16;

fn read_schedule(input: &mut SliceReader<'_>) -> Result<SendDeliveryMode, ClientError> {
    let invalid = || ClientError::InvalidState("invalid upload schedule");
    let at = input.i32()?;
    let repeat = input
        .opt_i64()?
        .map(|secs| {
            i32::try_from(secs)
                .ok()
                .and_then(ScheduleRepeat::from_seconds)
                .ok_or_else(invalid)
        })
        .transpose()?;
    if at == ScheduleDate::WhenOnline.wire_date() && repeat.is_none() {
        return Ok(SendDeliveryMode::WhenOnline);
    }
    if !(1..ScheduleDate::WhenOnline.wire_date()).contains(&at) {
        return Err(invalid());
    }
    Ok(SendDeliveryMode::scheduled(at, repeat))
}

const VIDEO: u8 = 2;
const PHOTO: u8 = 3;
const VOICE: u8 = 4;
const ROUND: u8 = 5;

fn is_video(mime: &str) -> bool {
    mime == "image/gif" || mime.starts_with("video/")
}

pub(super) fn decode(
    input: &mut SliceReader<'_>,
    chat: ChatId,
    parent: Option<i64>,
) -> Result<(RichText, Content), ClientError> {
    let flags = input.u8()?;
    let silent = flags & 1 != 0;
    let stage = match flags & !(HAS_QUOTE | HAS_SCHEDULE) {
        0 | 1 => Stage::Submitted,
        SCHEDULING if flags & HAS_SCHEDULE != 0 => Stage::Scheduling,
        2 | 3 => Stage::Uploading {
            acknowledged: input.i32()?,
        },
        _ => return Err(ClientError::InvalidState("invalid document upload flags")),
    };
    let delivery = if flags & HAS_SCHEDULE != 0 {
        if silent || matches!(stage, Stage::Submitted) {
            return Err(ClientError::InvalidState("invalid scheduled upload"));
        }
        read_schedule(input)?
    } else if silent {
        SendDeliveryMode::Silent
    } else {
        SendDeliveryMode::Normal
    };
    let quote = if flags & HAS_QUOTE != 0 {
        let tag = input.u8()?;
        Some(super::QuoteAnchor::read(input, tag, chat, parent)?)
    } else {
        None
    };
    let file_id = input.i64()?;
    let format = input.u8()?;
    let kind = match format {
        0 | VIDEO => Kind::Document(AttachmentKind::Media),
        1 => Kind::Document(AttachmentKind::File),
        PHOTO => Kind::Photo,
        VOICE => {
            let duration = input.i32()?;
            let len = usize::from(input.u8()?);
            Kind::Voice(
                crate::media::VoiceEnvelope::new(duration, input.slice(len)?)
                    .ok_or(ClientError::InvalidState("invalid voice note envelope"))?,
            )
        }
        ROUND => {
            let (duration_secs, width, height) = (input.i32()?, input.i32()?, input.i32()?);
            if !(0..=crate::MAX_ROUND_VIDEO_SECS).contains(&duration_secs)
                || width <= 0
                || height <= 0
            {
                return Err(ClientError::InvalidState(
                    "invalid round video dimensions or duration",
                ));
            }
            Kind::Round {
                duration_secs,
                width,
                height,
            }
        }
        _ => return Err(ClientError::InvalidState("invalid upload kind")),
    };
    let digest = input.fixed()?;
    let size_bytes = input.i64()?;
    let file_name = input.string()?;
    let mime_type = input.string()?;
    let text = input.string()?;
    if size_bytes <= 0 || input.remaining() != 0 {
        return Err(ClientError::InvalidState("invalid pending document"));
    }
    if let Stage::Uploading { acknowledged } = stage {
        let size = usize::try_from(size_bytes)
            .map_err(|_| ClientError::InvalidState("invalid upload size"))?;
        if size > crate::media::MAX_FILE_BYTES
            || usize::try_from(acknowledged).map_or(true, |part| {
                part >= size.div_ceil(crate::media::UPLOAD_PART_BYTES)
            })
        {
            return Err(ClientError::InvalidState("invalid upload progress"));
        }
    }
    if format == PHOTO && !AttachmentKind::Media.sends_photo(&mime_type) {
        return Err(ClientError::InvalidState("invalid photo upload type"));
    }
    if (format == VOICE
        && (file_name != crate::media::VoiceEnvelope::NAME
            || mime_type != crate::storage::OGG_MIME))
        || (format == ROUND && !mime_type.starts_with("video/"))
        || (matches!(format, VOICE | ROUND) && !text.is_empty())
    {
        return Err(ClientError::InvalidState("invalid pending recording"));
    }
    let attachment = if format == VIDEO {
        if !is_video(&mime_type) {
            return Err(ClientError::InvalidState("invalid video upload type"));
        }
        MessageAttachment::local_video(file_name, mime_type, size_bytes)
    } else {
        MessageAttachment::Document {
            file_name,
            mime_type,
            size_bytes,
            downloaded: true,
            downloading: false,
        }
    };
    Ok((
        RichText {
            text,
            entities: Vec::new(),
        },
        Content::Document(
            Document {
                quote,
                stage,
                file_id,
                kind,
                delivery,
                digest,
            },
            attachment,
        ),
    ))
}

pub(crate) fn remove(session: &SessionRecord, chat: ChatId, id: i64) -> Result<(), ClientError> {
    if let Some(account) = session.account_key() {
        remove_and_flush(&key(account, chat, id))?;
    }
    Ok(())
}
