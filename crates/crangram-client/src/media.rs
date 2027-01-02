//! Chunked cloud/secret media transfers and `.ogg` Opus voice-note encoding/playback.

mod voice_envelope;
use std::collections::VecDeque;

use crangram_crypto::{constant_time_eq, md5, sha256};
use crangram_mtproto::RpcErrorInfo;
use crangram_secret::{EncryptedMediaMeta, decrypt_secret_file, encrypt_secret_file};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{enums, functions, types},
};
use crangram_voip::audio::{
    OPUS_SAMPLE_RATE, VoiceNoteEncoded, decode_voice_note, encode_voice_note,
};
use cranpose_services::{AudioFocus, ProgressiveMedia, fill_random, unix_time_ms};
pub(crate) use voice_envelope::VoiceEnvelope;
use zeroize::Zeroize;

pub use crate::stream_queue::PartsFor;
use crate::{
    audio_bridge::CallAudioBridge,
    cdn::CdnRoute,
    error::ClientError,
    model::ChatId,
    storage::{load_media, save_media},
    stream_queue::{Ids, PartSource, StreamQueue},
};

/// Download chunk size requested from `upload.getFile` (128 KiB).
pub const DOWNLOAD_PART_BYTES: i32 = 128 * 1024;

/// Upload chunk size passed to `upload.saveFilePart` / `upload.saveBigFilePart` (128 KiB).
pub const UPLOAD_PART_BYTES: usize = 128 * 1024;

/// Files strictly larger than 10 MiB use Telegram's `saveBigFilePart` path.
pub const BIG_FILE_THRESHOLD: usize = 10 * 1024 * 1024;

/// Hard upper bound for in-memory file transfers (64 MiB).
pub const MAX_FILE_BYTES: usize = 64 * 1024 * 1024;

const VOICE_PLAYBACK_CHUNK: usize = OPUS_SAMPLE_RATE as usize / 2;
const MAX_CDN_REUPLOAD_RETRIES: u8 = 3;
pub(crate) const MAX_DOWNLOADS_PER_DC: usize = 4;

use crate::video_quality::{Rendition, VideoAlternatives, VideoQuality};

/// Behavioral kind of a queued cloud document download.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloudDocKind {
    /// Generic document attachment.
    File,
    /// `.ogg` Opus voice note.
    Voice,
    /// Static image sticker (`.webp`).
    Sticker,
    /// Video clip or looping GIF animation.
    Video,
    /// MP4 companion of a live photo, independent of the still image.
    Motion {
        /// Expected size of the selected document in bytes.
        size: usize,
    },
    /// Audio/music track.
    Audio,
}

/// Telegram uses different resources for the picker and for full-screen playback.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EffectFile {
    /// The picker sticker.
    Preview,
    /// A separate animation document.
    Animation,
    /// The sticker's associated premium animation (video size type f).
    Premium,
}

/// Target descriptor for a queued cloud or secret-chat file download.
#[derive(Clone, Debug)]
pub enum DownloadTarget {
    /// Cloud message photo (`InputPhotoFileLocation`).
    CloudPhoto {
        /// Owning chat.
        chat: ChatId,
        /// Owning message ID.
        message_id: i64,
        /// Telegram photo ID.
        photo_id: i64,
        /// Photo access hash.
        access_hash: i64,
        /// Current file reference bytes.
        file_reference: Vec<u8>,
        /// Expected byte size of this rendition when the server supplies it.
        size: Option<u64>,
        /// Photo size type code (e.g. `"m"`, `"x"`, `"y"`).
        thumb_size: String,
        /// Storage DC ID.
        dc_id: i16,
    },
    /// Cloud document, voice note, sticker, video, or audio (`InputDocumentFileLocation`).
    CloudDocument {
        /// Owning chat.
        chat: ChatId,
        /// Owning message ID.
        message_id: i64,
        /// Telegram document ID.
        doc_id: i64,
        /// Document access hash.
        access_hash: i64,
        /// Current file reference bytes.
        file_reference: Vec<u8>,
        /// Storage DC ID.
        dc_id: i16,
        /// Other video files available for playback of the same message.
        alternatives: VideoAlternatives,
        /// Classification of the document payload.
        kind: CloudDocKind,
        /// Original filename.
        file_name: String,
        /// MIME type string.
        mime_type: String,
    },
    /// Cloud document thumbnail (`InputDocumentFileLocation` with non-empty `thumb_size`).
    CloudDocumentThumb {
        /// Owning chat.
        chat: ChatId,
        /// Owning message ID.
        message_id: i64,
        /// Telegram document ID.
        doc_id: i64,
        /// Document access hash.
        access_hash: i64,
        /// Current file reference bytes.
        file_reference: Vec<u8>,
        /// Thumbnail size type code (e.g. `"m"`, `"s"`).
        thumb_size: String,
        /// Storage DC ID.
        dc_id: i16,
    },
    /// Encrypted file handle for Secret Chat files.
    SecretFile {
        /// Secret chat ID.
        chat_id: i32,
        /// Owning message `random_id`.
        message_id: i64,
        /// Encrypted file ID.
        file_id: i64,
        /// Encrypted file access hash.
        access_hash: i64,
        /// Storage DC ID.
        dc_id: i16,
        /// AES-256-IGE key, IV, fingerprint, and plaintext size.
        meta: EncryptedMediaMeta,
        /// Whether the decrypted blob is an inline photo.
        is_photo: bool,
        /// Whether the decrypted blob is a voice note.
        is_voice: bool,
    },
    /// A Telegram sound sent to the device notification service.
    Ringtone {
        /// Account and document specific destination.
        clip: cranpose_services::NotificationClip,
        /// Saved or converted document.
        doc_id: i64,
        /// Telegram document access hash.
        access_hash: i64,
        /// Current file reference.
        file_reference: Vec<u8>,
        /// Source data center.
        dc_id: i16,
        /// Expected length of the encoded recording.
        size: usize,
    },
    /// Animated sticker for a message effect in the catalog.
    EffectSticker {
        /// Which resource of this document to download.
        file: EffectFile,
        /// Telegram sticker document ID.
        doc_id: i64,
        /// Telegram document access hash.
        access_hash: i64,
        /// Current Telegram document reference.
        file_reference: Vec<u8>,
        /// Storage data center.
        dc_id: i16,
        /// Compressed size declared by the catalog.
        size: usize,
    },
    /// Animated (`.tgs` Lottie or `.webm` VP9+alpha) or static inline custom emoji document (`README.md:525`).
    CustomEmojiAsset {
        /// Telegram custom emoji document ID.
        doc_id: i64,
        /// Telegram document access hash.
        access_hash: i64,
        /// Current Telegram document reference.
        file_reference: Vec<u8>,
        /// Storage data center.
        dc_id: i16,
        /// Declared document byte size.
        size: usize,
    },
    /// Small dialog/profile avatar (`InputPeerPhotoFileLocation`).
    PeerAvatar {
        /// Owning chat.
        chat: ChatId,
        /// Telegram profile/chat photo ID.
        photo_id: i64,
        /// Storage DC ID.
        dc_id: i16,
        /// Peer descriptor owning this avatar.
        peer: enums::InputPeer,
    },
}

impl DownloadTarget {
    pub(crate) fn alternatives(&self) -> Option<&VideoAlternatives> {
        match self {
            Self::CloudDocument {
                alternatives,
                kind: CloudDocKind::Video,
                ..
            } if alternatives.primary().is_some() => Some(alternatives),
            _ => None,
        }
    }

    fn rendition(&self, file: &Rendition) -> Option<Self> {
        let Self::CloudDocument {
            chat,
            message_id,
            file_name,
            alternatives,
            ..
        } = self
        else {
            return None;
        };
        Some(Self::CloudDocument {
            chat: *chat,
            message_id: *message_id,
            doc_id: file.id,
            access_hash: file.access_hash,
            file_reference: file.file_reference.clone(),
            dc_id: file.dc_id,
            kind: CloudDocKind::Video,
            file_name: file_name.clone(),
            mime_type: "video/mp4".to_owned(),
            alternatives: alternatives.clone(),
        })
    }

    pub(crate) fn selected_file(&self, source: i64, quality: VideoQuality) -> Option<Self> {
        let alternatives = self.alternatives()?;
        if alternatives.primary()? != source {
            return None;
        }
        self.rendition(
            alternatives
                .files()
                .iter()
                .find(|file| file.quality == quality)?,
        )
    }

    // A refreshed message carries the primary again. Renew the exact file that
    // the player opened, even if the server returned the variants in another order.
    pub(crate) fn renewed_file(&self, fresh: Self) -> Option<Self> {
        if self.is_same_document(&fresh) {
            return Some(fresh);
        }
        let Self::CloudDocument { doc_id, .. } = self else {
            return None;
        };
        let variants = fresh.alternatives()?;
        if self.alternatives()?.primary() != variants.primary() {
            return None;
        }
        let old = self
            .alternatives()?
            .files()
            .iter()
            .find(|file| file.id == *doc_id)?;
        fresh.rendition(
            variants
                .files()
                .iter()
                .find(|file| file.id == *doc_id && file.quality == old.quality)?,
        )
    }

    /// Identifies the owning message for message-scoped download targets.
    pub(crate) const fn message_key(&self) -> Option<(ChatId, i64)> {
        match *self {
            Self::CloudPhoto {
                chat, message_id, ..
            }
            | Self::CloudDocument {
                chat, message_id, ..
            }
            | Self::CloudDocumentThumb {
                chat, message_id, ..
            } => Some((chat, message_id)),
            Self::SecretFile {
                chat_id,
                message_id,
                ..
            } => Some((ChatId::Secret(chat_id), message_id)),
            Self::Ringtone { .. }
            | Self::EffectSticker { .. }
            | Self::CustomEmojiAsset { .. }
            | Self::PeerAvatar { .. } => None,
        }
    }

    /// Identifies the actual Telegram photo variant, including replacements on edits.
    #[must_use]
    pub fn photo_cache_key(&self) -> Option<String> {
        let Self::CloudPhoto {
            chat,
            message_id,
            photo_id,
            thumb_size,
            ..
        } = self
        else {
            return None;
        };
        Some(format!(
            "photo_{}_{message_id}_{photo_id}_{thumb_size}",
            chat.stable_key()
        ))
    }

    /// Returns the storage DC ID advertised by the server.
    #[must_use]
    pub const fn dc_id(&self) -> i16 {
        match self {
            Self::CloudPhoto { dc_id, .. }
            | Self::CloudDocument { dc_id, .. }
            | Self::Ringtone { dc_id, .. }
            | Self::EffectSticker { dc_id, .. }
            | Self::CustomEmojiAsset { dc_id, .. }
            | Self::CloudDocumentThumb { dc_id, .. }
            | Self::SecretFile { dc_id, .. }
            | Self::PeerAvatar { dc_id, .. } => *dc_id,
        }
    }

    /// Whether both targets name one document, perhaps with different file references.
    pub(crate) fn is_same_document(&self, other: &Self) -> bool {
        matches!(
            (self, other),
            (Self::CloudDocument { doc_id: one, .. }, Self::CloudDocument { doc_id: two, .. })
                if one == two
        )
    }

    pub(crate) fn motion_cache_key(&self) -> Option<String> {
        let Self::CloudDocument {
            chat,
            message_id,
            doc_id,
            kind: CloudDocKind::Motion { .. },
            ..
        } = self
        else {
            return None;
        };
        Some(format!(
            "motion_{}_{message_id}_{doc_id}",
            chat.stable_key()
        ))
    }

    fn byte_limit(&self) -> usize {
        match self {
            Self::CloudDocument {
                kind: CloudDocKind::Motion { size },
                ..
            }
            | Self::Ringtone { size, .. }
            | Self::EffectSticker { size, .. }
            | Self::CustomEmojiAsset { size, .. } => (*size).min(MAX_FILE_BYTES),
            _ => MAX_FILE_BYTES,
        }
    }

    fn complete_size(&self, len: usize) -> bool {
        if let Self::CloudPhoto { size, .. } = self {
            return len > 0 && size.is_none_or(|length| u64::try_from(len) == Ok(length));
        }
        !matches!(self, Self::Ringtone { size, .. } | Self::EffectSticker { size, .. } | Self::CloudDocument { kind: CloudDocKind::Motion { size }, .. } if len != *size)
    }

    pub(crate) fn to_location(&self) -> enums::InputFileLocation {
        match self {
            Self::CloudPhoto {
                photo_id,
                access_hash,
                file_reference,
                thumb_size,
                ..
            } => enums::InputFileLocation::InputPhotoFileLocation(Box::new(
                types::InputPhotoFileLocation {
                    id: *photo_id,
                    access_hash: *access_hash,
                    file_reference: file_reference.clone(),
                    thumb_size: thumb_size.clone(),
                },
            )),
            Self::Ringtone {
                doc_id,
                access_hash,
                file_reference,
                ..
            }
            | Self::EffectSticker {
                doc_id,
                access_hash,
                file_reference,
                ..
            }
            | Self::CustomEmojiAsset {
                doc_id,
                access_hash,
                file_reference,
                ..
            }
            | Self::CloudDocument {
                doc_id,
                access_hash,
                file_reference,
                ..
            } => enums::InputFileLocation::InputDocumentFileLocation(Box::new(
                types::InputDocumentFileLocation {
                    id: *doc_id,
                    access_hash: *access_hash,
                    file_reference: file_reference.clone(),
                    thumb_size: if matches!(
                        self,
                        Self::EffectSticker {
                            file: EffectFile::Premium,
                            ..
                        }
                    ) {
                        "f".to_owned()
                    } else {
                        String::new()
                    },
                },
            )),
            Self::CloudDocumentThumb {
                doc_id,
                access_hash,
                file_reference,
                thumb_size,
                ..
            } => enums::InputFileLocation::InputDocumentFileLocation(Box::new(
                types::InputDocumentFileLocation {
                    id: *doc_id,
                    access_hash: *access_hash,
                    file_reference: file_reference.clone(),
                    thumb_size: thumb_size.clone(),
                },
            )),
            Self::SecretFile {
                file_id,
                access_hash,
                ..
            } => enums::InputFileLocation::InputEncryptedFileLocation(
                types::InputEncryptedFileLocation {
                    id: *file_id,
                    access_hash: *access_hash,
                },
            ),
            Self::PeerAvatar { photo_id, peer, .. } => {
                enums::InputFileLocation::InputPeerPhotoFileLocation(
                    types::InputPeerPhotoFileLocation {
                        big: false,
                        peer: peer.clone(),
                        photo_id: *photo_id,
                    },
                )
            }
        }
    }
}

/// Completed download emitted after caching (and decrypting for Secret Chats).
#[derive(Clone, Debug)]
pub struct CompletedDownload {
    /// Original download target.
    pub target: DownloadTarget,
    /// Cache key stored in `blob_store` (or RAM-only identifier when `persisted` is `false`).
    pub cache_key: String,
    /// Ready-to-render plaintext bytes.
    pub bytes: Vec<u8>,
    /// Whether `bytes` were persisted to `blob_store` (`false` for ephemeral RAM-only downloads).
    pub persisted: bool,
}

/// Upload metadata carried until a replacement attachment finishes uploading (`messages.editMessage`).
#[derive(Clone, Debug)]
pub struct ReplaceMediaUpload {
    /// Target cloud chat.
    pub chat: ChatId,
    /// Server message ID being edited.
    pub message_id: i64,
    /// Optional replacement caption (`None` preserves the existing caption).
    pub caption: Option<String>,
    /// Whether to send an image as a photo or preserve as an uncompressed file.
    pub kind: crate::AttachmentKind,
    /// Replacement filename.
    pub file_name: String,
    /// Replacement MIME type.
    pub mime_type: String,
    /// Whether the original attachment carried a spoiler veil that must be preserved.
    pub spoiler: bool,
}

/// Semantic send operation queued once an upload finishes all parts.
#[derive(Clone, Debug)]
pub enum UploadPayload {
    /// Cloud photo message.
    CloudPhoto {
        /// Target chat.
        chat: ChatId,
        /// Optional caption.
        caption: String,
        /// Complete reply header captured before the first part left the client.
        reply_to: Option<enums::InputReplyTo>,
        /// Client random correlation ID.
        random_id: i64,
        /// Optional self-destruct or view-once TTL in seconds (`i32::MAX` for view-once).
        ttl_seconds: Option<i32>,
    },
    /// Cloud generic document message.
    CloudDocument {
        /// Whether the sender chose to keep the original file.
        kind: crate::AttachmentKind,
        /// Target chat.
        chat: ChatId,
        /// Original filename.
        file_name: String,
        /// MIME type.
        mime_type: String,
        /// Optional caption.
        caption: String,
        /// Complete reply header captured before the first part left the client.
        reply_to: Option<enums::InputReplyTo>,
        /// Client random correlation ID.
        random_id: i64,
        /// Optional self-destruct or view-once TTL in seconds (`i32::MAX` for view-once).
        ttl_seconds: Option<i32>,
        /// Whether a video upload should be flagged as a circular Telegram round video note.
        is_round_video: bool,
    },
    /// Cloud `.ogg` Opus voice note.
    CloudVoice {
        /// Target chat.
        chat: ChatId,
        /// Rounded duration in seconds.
        duration_secs: i32,
        /// Packed 5-bit Telegram waveform.
        waveform: Vec<u8>,
        /// Complete reply header captured before the first part left the client.
        reply_to: Option<enums::InputReplyTo>,
        /// Client random correlation ID.
        random_id: i64,
        /// Optional one-time TTL in seconds (`i32::MAX` for one-time voice notes).
        ttl_seconds: Option<i32>,
    },
    /// Contact-specific profile photo upload (`photos.uploadContactProfilePhoto`, `D07`).
    ContactProfilePhoto {
        /// Target contact Telegram user ID.
        user_id: i64,
        /// Target contact access hash.
        access_hash: i64,
        /// Whether to save as personal photo or suggest to the contact.
        action: crate::ContactPhotoAction,
    },
    /// Original document for a Telegram Business quick reply.
    QuickReplyDocument {
        /// Operation that started the upload.
        seq: u64,
        /// Shortcut under review.
        name: String,
        /// Original name shown to the owner.
        file_name: String,
        /// Document media type.
        mime_type: String,
        /// Optional formatted caption.
        caption: String,
    },
    /// Account profile photo or profile video (`photos.uploadProfilePhoto`, `D06`).
    ProfileMedia {
        /// Whether this media is the primary photo or public fallback photo.
        visibility: crate::ProfilePhotoVisibility,
        /// Still photo vs profile video payload details.
        kind: crate::ProfileMediaKind,
    },
    /// Personal story photo or video upload (`stories.sendStory`, `B05`).
    StoryMedia(Box<crate::StoryPublishUpload>),
    /// One photo or video item inside an outgoing multi-media album (`M01`).
    AlbumItem(Box<crate::AlbumUploadSpec>),
    /// Media attached to a poll question, answer option, or quiz explanation.
    PollMedia(Box<crate::PollMediaUploadSpec>),
    /// Replacement media for an existing sent cloud message (`messages.editMessage`).
    ReplaceMessageMedia(Box<ReplaceMediaUpload>),
    /// Secret Chat encrypted photo.
    SecretPhoto {
        /// Target secret chat ID.
        chat_id: i32,
        /// Encryption metadata.
        meta: EncryptedMediaMeta,
        /// Image width and height in pixels.
        dims: (i32, i32),
        /// Caption text.
        caption: String,
        /// Client random correlation ID.
        random_id: i64,
    },
    /// Secret Chat encrypted document.
    SecretDocument {
        /// Target secret chat ID.
        chat_id: i32,
        /// Encryption metadata.
        meta: EncryptedMediaMeta,
        /// Original filename.
        file_name: String,
        /// MIME type.
        mime_type: String,
        /// Caption text.
        caption: String,
        /// Client random correlation ID.
        random_id: i64,
    },
    /// Secret Chat encrypted voice note.
    SecretVoice {
        /// Target secret chat ID.
        chat_id: i32,
        /// Encryption metadata.
        meta: EncryptedMediaMeta,
        /// Rounded duration in seconds.
        duration_secs: i32,
        /// Packed 5-bit Telegram waveform.
        waveform: Vec<u8>,
        /// Client random correlation ID.
        random_id: i64,
    },
    /// Sticker image upload for `stickers.createStickerSet`.
    CreateStickerPack {
        /// Pack title.
        title: String,
        /// Pack short name.
        short_name: String,
        /// Representative emoji.
        emoji: String,
        /// Source filename.
        file_name: String,
    },
    /// Chat transcript upload for `messages.initHistoryImport` (`E10`).
    HistoryImport {
        /// Generation counter for cancellation safety.
        seq: u64,
        /// Destination chat receiving the imported history.
        target_chat: ChatId,
        /// Number of referenced media items (0 for text-only).
        media_count: i32,
    },
    /// Custom notification sound upload for `account.uploadRingtone` (`C10`).
    Ringtone {
        /// Audio file name (e.g. `chime.mp3`).
        file_name: String,
        /// Audio MIME type (e.g. `audio/mpeg`).
        mime_type: String,
    },
    /// Pre-send edited photo/video/file with spoiler, caption, trim, and cover options (`M02`).
    EditedMedia {
        /// Target chat.
        chat: ChatId,
        /// Final filename.
        file_name: String,
        /// Final MIME type.
        mime_type: String,
        /// Optional Markdown caption.
        caption: String,
        /// Optional reply/quote header.
        reply_to: Option<enums::InputReplyTo>,
        /// Client random correlation ID.
        random_id: i64,
        /// Message effect captured at the start of this upload.
        effect_id: Option<i64>,
        /// Video attribute derived from an edited video or muted GIF MP4.
        video_attr: Option<types::DocumentAttributeVideo>,
        /// Whether the video is a muted looping GIF (`nosound_video` + `DocumentAttributeAnimated`).
        muted_gif: bool,
        /// Uploaded custom video thumbnail (`InputFile`) paired with `video_cover`.
        video_thumb: Option<enums::InputFile>,
        /// Uploaded custom cover photo (`InputPhoto`) obtained via `messages.uploadMedia`.
        video_cover: Option<enums::InputPhoto>,
        /// Cover frame timestamp in seconds (`InputMediaUploadedDocument.video_timestamp`).
        video_timestamp: Option<i32>,
        /// Compressed media or an original file.
        delivery: crate::MediaDeliveryFormat,
        /// Spoiler veil setting.
        spoiler: crate::MediaSpoilerMode,
        /// Caption below vs above media (`invert_media`).
        caption_placement: crate::CaptionPlacement,
        /// Still vs Motion vs Loop flag for outgoing Live / Motion Photos (`L565`).
        live_photo: crate::LivePhotoMode,
        /// Uploaded companion motion clip (`InputDocument`) for `InputMediaUploadedPhoto.video`.
        live_video_doc: Option<enums::InputDocument>,
    },
    /// First-stage custom cover image upload for an edited video (`README.md:562`).
    EditedVideoCover {
        /// Correlation ID into `TelegramClient::edited_video_covers`.
        upload_id: u64,
        /// Target chat (for failure attribution).
        chat: ChatId,
        /// Client random correlation ID (for optimistic message failure attribution).
        random_id: i64,
    },
    /// First-stage companion motion clip upload for a Live / Motion Photo (`L565`).
    EditedLivePhotoVideo {
        /// Correlation ID into `TelegramClient::edited_video_covers`.
        upload_id: u64,
        /// Target chat (for failure attribution).
        chat: ChatId,
        /// Client random correlation ID (for optimistic message failure attribution).
        random_id: i64,
    },
    /// Circular Telegram round video note upload (`M14`).
    RoundVideo {
        /// Target chat.
        chat: ChatId,
        /// Filename.
        file_name: String,
        /// MIME type (`video/mp4`).
        mime_type: String,
        /// Duration in seconds.
        duration_secs: i32,
        /// Square video width in pixels.
        width: i32,
        /// Square video height in pixels.
        height: i32,
        /// Complete reply header captured before upload began.
        reply_to: Option<enums::InputReplyTo>,
        /// Client random correlation ID.
        random_id: i64,
    },
}

/// Completed upload descriptor ready to be sent via `messages.sendMedia` or `messages.sendEncryptedFile`.
#[derive(Clone, Debug)]
pub enum ReadyUpload {
    /// Cloud file handle.
    Cloud {
        /// Uploaded `InputFile` descriptor.
        input_file: enums::InputFile,
        /// Pending send payload.
        payload: UploadPayload,
    },
    /// Secret Chat encrypted file handle.
    Secret {
        /// Uploaded `InputEncryptedFile` descriptor.
        input_file: enums::InputEncryptedFile,
        /// Pending send payload.
        payload: UploadPayload,
    },
}

/// Pending upload specification accepted by [`MediaQueue::enqueue_upload`].
pub struct NewUpload {
    /// Filename passed to Telegram.
    pub file_name: String,
    /// Raw plaintext bytes to upload (encrypted automatically for Secret Chats).
    pub bytes: Vec<u8>,
    /// Follow-up send action once all parts are acknowledged.
    pub payload: UploadPayload,
}

/// Server acknowledgment status for an `upload.saveFilePart` / `saveBigFilePart` request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UploadAck {
    /// Server stored the uploaded chunk.
    Accepted,
    /// Server rejected the uploaded chunk.
    Rejected,
}

impl UploadAck {
    pub(crate) fn decode(body: &[u8]) -> Self {
        match bool::from_bytes(body) {
            Ok(true) => Self::Accepted,
            _ => Self::Rejected,
        }
    }
}

/// Chunked upload request awaiting dispatch on the home DC.
pub struct OutboundUploadPart {
    /// Queue job identifier.
    pub job_id: u64,
    /// Pre-serialized `upload.saveFilePart` or `upload.saveBigFilePart` query bytes.
    pub query: Vec<u8>,
}

fn upload_part_count(data: &[u8]) -> i32 {
    data.len().div_ceil(UPLOAD_PART_BYTES).max(1) as i32
}

// A restored send must use the original file ID and the same part boundaries.
pub(crate) fn cloud_file(id: i64, name: String, bytes: &[u8]) -> enums::InputFile {
    let parts = upload_part_count(bytes);
    if bytes.len() > BIG_FILE_THRESHOLD {
        enums::InputFile::Big(types::InputFileBig { id, parts, name })
    } else {
        enums::InputFile::InputFile(Box::new(types::InputFile {
            id,
            parts,
            name,
            md5_checksum: hex_encode(&md5(bytes)),
        }))
    }
}

// Initial transfers and server-requested repairs must use identical boundaries.
pub(crate) fn upload_part_query(file_id: i64, part: i32, data: &[u8]) -> Option<Vec<u8>> {
    let count = upload_part_count(data);
    if !(0..count).contains(&part) {
        return None;
    }
    let start = usize::try_from(part).ok()?.checked_mul(UPLOAD_PART_BYTES)?;
    let bytes = data
        .get(start..start.saturating_add(UPLOAD_PART_BYTES).min(data.len()))?
        .to_vec();
    Some(if data.len() > BIG_FILE_THRESHOLD {
        functions::upload::SaveBigFilePart {
            file_id,
            file_part: part,
            file_total_parts: count,
            bytes,
        }
        .to_bytes()
    } else {
        functions::upload::SaveFilePart {
            file_id,
            file_part: part,
            bytes,
        }
        .to_bytes()
    })
}

/// Chunked download request targeting a specific DC.
pub struct OutboundDownloadPart {
    /// Queue job identifier.
    pub job_id: u64,
    /// DC to send `upload.getFile` to.
    pub dc_id: i16,
    /// Typed `upload.getFile` request.
    pub request: functions::upload::GetFile,
}

/// Chunked CDN download request targeting a CDN DC link.
pub struct OutboundCdnDownloadPart {
    /// Queue job identifier.
    pub job_id: u64,
    /// CDN DC to send `upload.getCdnFile` to.
    pub dc_id: i16,
    /// Typed `upload.getCdnFile` request.
    pub request: functions::upload::GetCdnFile,
}

/// Control RPC for an active CDN download that must be dispatched on the home DC link.
pub enum CdnHomeRequest {
    /// Requests SHA-256 verification hashes covering `offset`.
    GetHashes {
        /// Queue job identifier.
        job_id: u64,
        /// Typed `upload.getCdnFileHashes` request.
        request: functions::upload::GetCdnFileHashes,
    },
    /// Asks the home DC to re-upload an evicted chunk to the CDN server.
    Reupload {
        /// Queue job identifier.
        job_id: u64,
        /// Typed `upload.reuploadCdnFile` request.
        request: functions::upload::ReuploadCdnFile,
    },
}

struct CdnDownloadState {
    route: CdnRoute,
    unverified_buf: Vec<u8>,
    fetch_offset: i64,
    eof_reached: bool,
    reupload_token: Option<Vec<u8>>,
    reupload_in_flight: bool,
    reupload_attempts: u8,
    hashes_requested_at: Option<i64>,
    hashes_in_flight: bool,
}

impl CdnDownloadState {
    fn from_redirect(
        redirect: types::upload::FileCdnRedirect,
        initial_offset: i64,
    ) -> Result<Self, &'static str> {
        Ok(Self {
            route: CdnRoute::from_redirect(redirect)?,
            unverified_buf: Vec::new(),
            fetch_offset: initial_offset,
            eof_reached: false,
            reupload_token: None,
            reupload_in_flight: false,
            reupload_attempts: 0,
            hashes_requested_at: None,
            hashes_in_flight: false,
        })
    }

    fn is_awaiting_home(&self) -> bool {
        self.reupload_token.is_some() || self.hashes_requested_at.is_some()
    }
}

enum VerifyOutcome {
    Ok,
    NeedHashes(i64),
    Failed(&'static str),
}

struct DownloadJob {
    id: u64,
    cache_key: String,
    target: DownloadTarget,
    dc_id: i16,
    offset: i64,
    data: Vec<u8>,
    cdn: Option<CdnDownloadState>,
    in_flight: bool,
    failed: bool,
    wait_until_ms: Option<u64>,
    persist_to_disk: bool,
}

impl DownloadJob {
    fn can_ask(&self) -> bool {
        !self.in_flight && !self.failed && self.wait_until_ms.is_none_or(|at| unix_time_ms() >= at)
    }
}

#[derive(Clone, Copy)]
pub(crate) enum UploadKind {
    Document(crate::AttachmentKind),
    Photo,
    Voice(VoiceEnvelope),
    Round {
        duration_secs: i32,
        width: i32,
        height: i32,
    },
}

pub(crate) struct ResumableUpload<'a> {
    pub(crate) chat: &'a ChatId,
    pub(crate) random_id: &'a i64,
    pub(crate) reply_to: &'a Option<enums::InputReplyTo>,
    pub(crate) kind: UploadKind,
}

impl UploadPayload {
    // A checkpoint and its resumed queue entry must accept the same cloud media.
    pub(crate) fn resumable(&self) -> Option<ResumableUpload<'_>> {
        let (chat, random_id, reply_to, kind) = match self {
            Self::CloudDocument {
                chat,
                random_id,
                reply_to,
                kind,
                ttl_seconds: None,
                is_round_video: false,
                ..
            } => (chat, random_id, reply_to, UploadKind::Document(*kind)),
            Self::CloudPhoto {
                chat,
                random_id,
                reply_to,
                ttl_seconds: None,
                ..
            } => (chat, random_id, reply_to, UploadKind::Photo),
            Self::CloudVoice {
                chat,
                random_id,
                reply_to,
                duration_secs,
                waveform,
                ttl_seconds: None,
            } => (
                chat,
                random_id,
                reply_to,
                UploadKind::Voice(VoiceEnvelope::new(*duration_secs, waveform)?),
            ),
            Self::RoundVideo {
                chat,
                random_id,
                reply_to,
                duration_secs,
                width,
                height,
                ..
            } => (
                chat,
                random_id,
                reply_to,
                UploadKind::Round {
                    duration_secs: *duration_secs,
                    width: *width,
                    height: *height,
                },
            ),
            _ => return None,
        };
        (!chat.is_secret()).then_some(ResumableUpload {
            chat,
            random_id,
            reply_to,
            kind,
        })
    }
}

/// The server has acknowledged exactly the parts before this position.
#[derive(Clone, Copy)]
pub(crate) struct UploadPosition {
    pub(crate) file_id: i64,
    pub(crate) acknowledged: i32,
}

struct UploadJob {
    id: u64,
    file_id: i64,
    file_name: String,
    total_parts: i32,
    next_part: i32,
    acked_parts: i32,
    data: Vec<u8>,
    in_flight: bool,
    payload: UploadPayload,
}

/// Controls whether [`MediaQueue::enqueue_download_with_cache`] probes or writes `blob_store`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CacheLookup {
    /// Read from `blob_store` first when the caller expects a disk hit.
    CheckDisk,
    /// Skip probing disk when the caller already verified the key is absent, then persist on completion.
    SkipDisk,
    /// Ephemeral/restricted content: never probe disk and never persist bytes to `blob_store`.
    MemoryOnly,
}

/// Cooperative multi-DC chunked download and upload queue backed by `blob_store()`.
#[derive(Default)]
pub struct MediaQueue {
    ids: Ids,
    streams: StreamQueue,
    downloads: Vec<DownloadJob>,
    uploads: Vec<UploadJob>,
    completed_downloads: VecDeque<CompletedDownload>,
    failed_downloads: VecDeque<DownloadTarget>,
    ready_uploads: VecDeque<ReadyUpload>,
}

impl MediaQueue {
    pub(crate) fn set_wake(&mut self, signal: coroflow::Sender<()>) {
        self.streams.wake = Some(signal);
    }

    pub(crate) fn retry_ms(&self) -> Option<u64> {
        self.downloads
            .iter()
            .filter_map(|job| job.wait_until_ms)
            .chain(self.streams.retry_ms())
            .min()
    }

    /// Creates an empty transfer queue.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Enqueues a file download, serving immediately from `blob_store` if already cached.
    pub fn enqueue_download(&mut self, cache_key: String, target: DownloadTarget) {
        self.enqueue_download_with_cache(cache_key, target, CacheLookup::CheckDisk);
    }

    pub(crate) fn queued_keys(&self) -> impl Iterator<Item = &str> {
        self.downloads
            .iter()
            .filter(|job| !job.failed)
            .map(|job| job.cache_key.as_str())
    }

    /// Returns whether a transfer for this variant is already in progress.
    pub(crate) fn downloading(&self, key: &str) -> bool {
        self.downloads
            .iter()
            .any(|job| !job.failed && job.cache_key == key)
    }

    /// Enqueues a file download with explicit disk-cache probing behavior.
    pub fn enqueue_download_with_cache(
        &mut self,
        cache_key: String,
        target: DownloadTarget,
        cache_lookup: CacheLookup,
    ) {
        if let Some(pos) = self
            .downloads
            .iter()
            .position(|job| job.cache_key == cache_key)
        {
            if self.downloads[pos].failed {
                self.downloads.remove(pos);
            } else {
                return;
            }
        }
        if cache_lookup == CacheLookup::CheckDisk
            && let Ok(Some(bytes)) = load_media(&cache_key)
            && target.complete_size(bytes.len())
        {
            self.completed_downloads.push_back(CompletedDownload {
                target,
                cache_key,
                bytes,
                persisted: true,
            });
            return;
        }
        let id = self.ids.next();
        let dc_id = target.dc_id().max(1);
        self.downloads.push(DownloadJob {
            id,
            cache_key,
            target,
            dc_id,
            offset: 0,
            data: Vec::new(),
            cdn: None,
            in_flight: false,
            failed: false,
            wait_until_ms: None,
            persist_to_disk: cache_lookup != CacheLookup::MemoryOnly,
        });
    }

    /// Cancels an active or queued download by cache key and zeroizes any buffered bytes.
    pub fn cancel_download(&mut self, cache_key: &str) {
        let mut idx = 0;
        while idx < self.downloads.len() {
            if self.downloads[idx].cache_key == cache_key {
                let mut job = self.downloads.remove(idx);
                job.data.zeroize();
            } else {
                idx += 1;
            }
        }
        self.completed_downloads.retain_mut(|done| {
            if done.cache_key == cache_key {
                done.bytes.zeroize();
                false
            } else {
                true
            }
        });
    }

    /// Cancels every queued, in-flight, completed, or failed download belonging to `(chat, message_id)`.
    pub fn cancel_message_downloads(&mut self, chat: ChatId, message_id: i64) {
        let target_key = Some((chat, message_id));
        let mut idx = 0;
        while idx < self.downloads.len() {
            if self.downloads[idx].target.message_key() == target_key {
                let mut job = self.downloads.remove(idx);
                job.data.zeroize();
            } else {
                idx += 1;
            }
        }
        self.completed_downloads.retain_mut(|done| {
            if done.target.message_key() == target_key {
                done.bytes.zeroize();
                false
            } else {
                true
            }
        });
        self.failed_downloads
            .retain(|target| target.message_key() != target_key);
    }

    /// Brings the parts of `media` from the document `target`. These parts have their own share of
    /// the requests, so the pictures of a chat still arrive beside a video.
    /// The file fails at once when `target` is no cloud document.
    pub fn bring_parts(
        &mut self,
        media: &ProgressiveMedia,
        target: DownloadTarget,
        reader: PartsFor,
    ) {
        self.streams.open(self.ids.next(), media, target, reader);
    }

    pub(crate) fn observe_video(&mut self, target: &DownloadTarget, reader: &crate::MediaStream) {
        self.streams.observe_video(target, reader);
    }

    /// Moves a queued background download ahead of other downloads while keeping active playback first.
    pub(crate) fn prioritize_parts(&mut self, target: &DownloadTarget) {
        self.streams.prioritize(target);
    }

    /// Returns the next stream that waits for a new file reference, with its old target.
    pub(crate) fn next_expired_stream(&mut self) -> Option<(u64, &DownloadTarget)> {
        self.streams.next_expired()
    }

    /// Goes on with the stream `job_id` from a target with a new file reference.
    pub(crate) fn renew_stream(&mut self, job_id: u64, target: DownloadTarget) {
        self.streams.renew(job_id, target);
    }

    /// Enqueues a cloud or Secret Chat upload, encrypting Secret Chat files with AES-256-IGE.
    pub fn enqueue_upload(&mut self, spec: NewUpload) -> Result<(), ClientError> {
        self.enqueue_upload_from(spec, None).map(|_| ())
    }

    pub(crate) fn upload_position(&self, job_id: u64) -> Option<(&UploadPayload, UploadPosition)> {
        let job = self.uploads.iter().find(|job| job.id == job_id)?;
        Some((
            &job.payload,
            UploadPosition {
                file_id: job.file_id,
                acknowledged: job.acked_parts,
            },
        ))
    }

    pub(crate) fn enqueue_upload_from(
        &mut self,
        spec: NewUpload,
        resume: Option<UploadPosition>,
    ) -> Result<u64, ClientError> {
        if spec.bytes.len() > MAX_FILE_BYTES {
            return Err(ClientError::Unsupported("file exceeds 64 MiB limit"));
        }
        let (data, payload) = match spec.payload {
            UploadPayload::SecretPhoto {
                chat_id,
                dims,
                caption,
                random_id,
                ..
            } => {
                let (ct, meta) = encrypt_for_secret(&spec.bytes)?;
                (
                    ct,
                    UploadPayload::SecretPhoto {
                        chat_id,
                        meta,
                        dims,
                        caption,
                        random_id,
                    },
                )
            }
            UploadPayload::SecretDocument {
                chat_id,
                file_name,
                mime_type,
                caption,
                random_id,
                ..
            } => {
                let (ct, meta) = encrypt_for_secret(&spec.bytes)?;
                (
                    ct,
                    UploadPayload::SecretDocument {
                        chat_id,
                        meta,
                        file_name,
                        mime_type,
                        caption,
                        random_id,
                    },
                )
            }
            UploadPayload::SecretVoice {
                chat_id,
                duration_secs,
                waveform,
                random_id,
                ..
            } => {
                let (ct, meta) = encrypt_for_secret(&spec.bytes)?;
                (
                    ct,
                    UploadPayload::SecretVoice {
                        chat_id,
                        meta,
                        duration_secs,
                        waveform,
                        random_id,
                    },
                )
            }
            other => (spec.bytes, other),
        };

        let total_parts = upload_part_count(&data);
        let (file_id, acknowledged) = if let Some(position) = resume {
            if payload.resumable().is_none() || !(0..total_parts).contains(&position.acknowledged) {
                return Err(ClientError::InvalidState("invalid cloud upload position"));
            }
            (position.file_id, position.acknowledged)
        } else {
            let mut id_bytes = [0u8; 8];
            fill_random(&mut id_bytes).map_err(|err| ClientError::Entropy(err.to_string()))?;
            (i64::from_le_bytes(id_bytes), 0)
        };
        let id = self.ids.next();
        self.uploads.push(UploadJob {
            id,
            file_id,
            file_name: spec.file_name,
            total_parts,
            next_part: acknowledged,
            acked_parts: acknowledged,
            data,
            in_flight: false,
            payload,
        });
        Ok(id)
    }

    /// Returns the distinct DC IDs that currently have an idle non-CDN download waiting to dispatch.
    #[must_use]
    pub fn idle_download_dcs(&mut self) -> Vec<i16> {
        self.streams.drop_closed();
        let now = unix_time_ms();
        self.streams.resume_due(now);
        for job in &mut self.downloads {
            job.wait_until_ms.take_if(|at| *at <= now);
        }
        let mut dcs: Vec<i16> = self
            .streams
            .dcs(PartSource::Storage, unix_time_ms())
            .collect();
        for job in &self.downloads {
            if job.can_ask() && job.cdn.is_none() && !dcs.contains(&job.dc_id) {
                dcs.push(job.dc_id);
            }
        }
        dcs
    }

    /// Returns the distinct CDN DC IDs that currently have an idle CDN download waiting to fetch.
    #[must_use]
    pub fn idle_cdn_download_dcs(&self) -> Vec<i16> {
        let mut dcs: Vec<i16> = self.streams.dcs(PartSource::Cdn, unix_time_ms()).collect();
        for job in &self.downloads {
            let ready_cdn = job
                .cdn
                .as_ref()
                .is_some_and(|cdn| !cdn.is_awaiting_home() && !cdn.eof_reached);
            if job.can_ask() && ready_cdn && !dcs.contains(&job.dc_id) {
                dcs.push(job.dc_id);
            }
        }
        dcs
    }

    /// Returns the next non-CDN chunk to ask from `dc_id` until enough of them are in flight.
    pub fn next_download_part_for_dc(&mut self, dc_id: i16) -> Option<OutboundDownloadPart> {
        let part = self
            .streams
            .next_request(dc_id, &mut self.ids, unix_time_ms());
        if part.is_some() || self.in_flight_downloads_for_dc(dc_id) >= MAX_DOWNLOADS_PER_DC {
            return part;
        }
        let job = self
            .downloads
            .iter_mut()
            .find(|job| job.dc_id == dc_id && job.can_ask() && job.cdn.is_none())?;
        job.in_flight = true;
        Some(build_download_part(job))
    }

    /// Returns the next chunk to ask from the CDN server `dc_id` until enough are in flight.
    pub fn next_cdn_download_part_for_dc(&mut self, dc_id: i16) -> Option<OutboundCdnDownloadPart> {
        let part = self
            .streams
            .next_cdn_request(dc_id, &mut self.ids, unix_time_ms());
        if part.is_some() || self.in_flight_downloads_for_dc(dc_id) >= MAX_DOWNLOADS_PER_DC {
            return part;
        }
        let job = self.downloads.iter_mut().find(|job| {
            job.dc_id == dc_id
                && job.can_ask()
                && job
                    .cdn
                    .as_ref()
                    .is_some_and(|cdn| !cdn.is_awaiting_home() && !cdn.eof_reached)
        })?;
        let cdn = job.cdn.as_ref()?;
        job.in_flight = true;
        Some(OutboundCdnDownloadPart {
            job_id: job.id,
            dc_id: cdn.route.dc_id,
            request: cdn.route.request(cdn.fetch_offset, DOWNLOAD_PART_BYTES),
        })
    }

    /// Returns the next CDN control RPC (`getCdnFileHashes` or `reuploadCdnFile`) for the home DC.
    pub fn next_cdn_home_request(&mut self) -> Option<CdnHomeRequest> {
        if let Some(request) = self.streams.next_home_request() {
            return Some(request);
        }
        for job in &mut self.downloads {
            if job.failed {
                continue;
            }
            let Some(cdn) = job.cdn.as_mut() else {
                continue;
            };
            if !cdn.reupload_in_flight
                && let Some(request_token) = cdn.reupload_token.as_ref()
            {
                cdn.reupload_in_flight = true;
                return Some(CdnHomeRequest::Reupload {
                    job_id: job.id,
                    request: functions::upload::ReuploadCdnFile {
                        file_token: cdn.route.file_token.clone(),
                        request_token: request_token.clone(),
                    },
                });
            }
            if !cdn.hashes_in_flight
                && let Some(offset) = cdn.hashes_requested_at
            {
                cdn.hashes_in_flight = true;
                return Some(CdnHomeRequest::GetHashes {
                    job_id: job.id,
                    request: functions::upload::GetCdnFileHashes {
                        file_token: cdn.route.file_token.clone(),
                        offset,
                    },
                });
            }
        }
        None
    }

    /// Returns how many download requests are currently in flight on `dc_id`.
    #[must_use]
    pub fn in_flight_downloads_for_dc(&self, dc_id: i16) -> usize {
        self.downloads
            .iter()
            .filter(|job| job.dc_id == dc_id && job.in_flight && !job.failed)
            .count()
    }

    /// Returns whether `dc_id` currently has a download request in flight.
    #[must_use]
    pub fn has_in_flight_download_for_dc(&self, dc_id: i16) -> bool {
        self.in_flight_downloads_for_dc(dc_id) > 0
    }

    /// Returns the next idle non-CDN download chunk ready to dispatch.
    pub fn next_download_part(&mut self) -> Option<OutboundDownloadPart> {
        let job = self
            .downloads
            .iter_mut()
            .find(|job| job.can_ask() && job.cdn.is_none())?;
        job.in_flight = true;
        Some(build_download_part(job))
    }

    /// Applies an `upload.File` response chunk or transitions the job to CDN mode on redirect.
    pub fn on_download_result(&mut self, job_id: u64, file: enums::upload::File) {
        let Some(file) = self.streams.on_part(job_id, file) else {
            return;
        };
        let Some(pos) = self.downloads.iter().position(|job| job.id == job_id) else {
            return;
        };
        match file {
            enums::upload::File::File(chunk) => {
                let job = &mut self.downloads[pos];
                job.in_flight = false;
                let chunk_len = chunk.bytes.len();
                if job.data.len().saturating_add(chunk_len) > job.target.byte_limit() {
                    self.fail_download_at(pos);
                    return;
                }
                job.data.extend_from_slice(&chunk.bytes);
                job.offset = job.offset.saturating_add(chunk_len as i64);
                if chunk_len < DOWNLOAD_PART_BYTES as usize {
                    self.finish_download(pos);
                }
            }
            enums::upload::File::CdnRedirect(redirect) => {
                let initial_offset = self.downloads[pos].offset;
                self.downloads[pos].in_flight = false;
                match CdnDownloadState::from_redirect(*redirect, initial_offset) {
                    Ok(cdn) => {
                        let job = &mut self.downloads[pos];
                        job.dc_id = cdn.route.dc_id;
                        job.cdn = Some(cdn);
                    }
                    Err(reason) => {
                        log::warn!(
                            "rejecting CDN redirect for {}: {reason}",
                            self.downloads[pos].cache_key
                        );
                        self.fail_download_at(pos);
                    }
                }
            }
        }
    }

    /// Decrypts, SHA-256-verifies, or requests reupload for an `upload.CdnFile` response.
    pub fn on_cdn_download_result(&mut self, job_id: u64, file: enums::upload::CdnFile) {
        let Some(file) = self.streams.on_cdn_part(job_id, file) else {
            return;
        };
        let Some(pos) = self.downloads.iter().position(|job| job.id == job_id) else {
            return;
        };
        match file {
            enums::upload::CdnFile::ReuploadNeeded(needed) => {
                let job = &mut self.downloads[pos];
                job.in_flight = false;
                let Some(cdn) = job.cdn.as_mut() else {
                    self.fail_download_at(pos);
                    return;
                };
                if cdn.reupload_attempts >= MAX_CDN_REUPLOAD_RETRIES {
                    log::warn!("CDN reupload retry limit reached for {}", job.cache_key);
                    self.fail_download_at(pos);
                    return;
                }
                cdn.reupload_attempts = cdn.reupload_attempts.saturating_add(1);
                cdn.reupload_token = Some(needed.request_token);
                cdn.reupload_in_flight = false;
            }
            enums::upload::CdnFile::CdnFile(mut chunk) => {
                let job = &mut self.downloads[pos];
                job.in_flight = false;
                let Some(cdn) = job.cdn.as_mut() else {
                    self.fail_download_at(pos);
                    return;
                };
                let chunk_offset = cdn.fetch_offset;
                if let Err(reason) = cdn.route.decrypt(chunk_offset, &mut chunk.bytes) {
                    log::warn!("{reason} {chunk_offset} for {}", job.cache_key);
                    self.fail_download_at(pos);
                    return;
                }
                let chunk_len = chunk.bytes.len();
                let total_len = job
                    .data
                    .len()
                    .saturating_add(cdn.unverified_buf.len())
                    .saturating_add(chunk_len);
                if total_len > job.target.byte_limit() {
                    self.fail_download_at(pos);
                    return;
                }
                cdn.unverified_buf.extend_from_slice(&chunk.bytes);
                cdn.fetch_offset = chunk_offset.saturating_add(chunk_len as i64);
                cdn.reupload_attempts = 0;
                if chunk_len < DOWNLOAD_PART_BYTES as usize {
                    cdn.eof_reached = true;
                }
                self.advance_cdn_verification(pos, None);
            }
        }
    }

    /// Merges hashes returned by `upload.getCdnFileHashes` and verifies buffered CDN bytes.
    pub fn on_cdn_hashes_result(&mut self, job_id: u64, hashes: Vec<types::FileHash>) {
        let Some(hashes) = self.streams.on_hashes(job_id, hashes) else {
            return;
        };
        let Some(pos) = self.downloads.iter().position(|job| job.id == job_id) else {
            return;
        };
        let requested_offset = {
            let Some(cdn) = self.downloads[pos].cdn.as_mut() else {
                return;
            };
            cdn.hashes_in_flight = false;
            cdn.route.add_hashes(hashes);
            cdn.hashes_requested_at.take()
        };
        self.advance_cdn_verification(pos, requested_offset);
    }

    /// Refreshes hashes returned by `upload.reuploadCdnFile` so the CDN chunk can retry.
    pub fn on_cdn_reupload_result(&mut self, job_id: u64, hashes: Vec<types::FileHash>) {
        let Some(hashes) = self.streams.on_hashes(job_id, hashes) else {
            return;
        };
        let Some(pos) = self.downloads.iter().position(|job| job.id == job_id) else {
            return;
        };
        if let Some(cdn) = self.downloads[pos].cdn.as_mut() {
            cdn.reupload_in_flight = false;
            cdn.reupload_token = None;
            cdn.route.add_hashes(hashes);
        }
    }

    /// Marks the specified download job failed and releases any buffered state.
    pub fn fail_download(&mut self, job_id: u64) {
        if self
            .streams
            .fail(job_id, "the data center refused the file")
        {
            return;
        }
        if let Some(pos) = self.downloads.iter().position(|job| job.id == job_id) {
            self.fail_download_at(pos);
        }
    }

    /// Fails every active CDN download targeting `dc_id` when no server endpoint is available.
    pub fn fail_cdn_downloads_for_dc(&mut self, dc_id: i16) {
        self.streams
            .fail_cdn(dc_id, "the CDN data center has no address");
        for pos in 0..self.downloads.len() {
            if !self.downloads[pos].failed
                && self.downloads[pos].dc_id == dc_id
                && self.downloads[pos].cdn.is_some()
            {
                self.fail_download_at(pos);
            }
        }
    }

    /// Handles a download RPC error, automatically retargeting `FILE_MIGRATE_X` redirects.
    pub fn on_download_error(&mut self, job_id: u64, error: &RpcErrorInfo) -> Option<i16> {
        let Some(pos) = self.downloads.iter().position(|job| job.id == job_id) else {
            return self.streams.on_error(job_id, error, unix_time_ms());
        };
        self.downloads[pos].in_flight = false;
        if let Some(target_dc) = error.migrate_dc() {
            let bare = target_dc.bare_id();
            log::debug!(
                "migrating download {} from DC {} to DC {bare}",
                self.downloads[pos].cache_key,
                self.downloads[pos].dc_id
            );
            self.downloads[pos].dc_id = bare;
            if let Some(cdn) = self.downloads[pos].cdn.as_mut() {
                cdn.route.dc_id = bare;
            }
            return Some(bare);
        }
        if let Some(seconds) = error.flood_wait_secs() {
            self.downloads[pos].wait_until_ms =
                Some(unix_time_ms().saturating_add(u64::from(seconds) * 1_000));
            return None;
        }
        log::debug!(
            "download {} failed on DC {}: {error}",
            self.downloads[pos].cache_key,
            self.downloads[pos].dc_id
        );
        self.fail_download_at(pos);
        None
    }

    fn advance_cdn_verification(&mut self, pos: usize, previous_request: Option<i64>) {
        let outcome = verify_cdn_buffer(&mut self.downloads[pos]);
        match outcome {
            VerifyOutcome::Ok => {
                let done = self.downloads[pos]
                    .cdn
                    .as_ref()
                    .is_some_and(|cdn| cdn.eof_reached && cdn.unverified_buf.is_empty());
                if done {
                    self.finish_download(pos);
                }
            }
            VerifyOutcome::NeedHashes(offset) => {
                if previous_request == Some(offset) {
                    log::warn!(
                        "CDN hashes missing for offset {offset} on {}",
                        self.downloads[pos].cache_key
                    );
                    self.fail_download_at(pos);
                    return;
                }
                if let Some(cdn) = self.downloads[pos].cdn.as_mut() {
                    cdn.hashes_requested_at = Some(offset);
                    cdn.hashes_in_flight = false;
                }
            }
            VerifyOutcome::Failed(reason) => {
                log::warn!(
                    "CDN verification failed for {}: {reason}",
                    self.downloads[pos].cache_key
                );
                self.fail_download_at(pos);
            }
        }
    }

    fn finish_download(&mut self, pos: usize) {
        let finished = self.downloads.remove(pos);
        if !finished.target.complete_size(finished.data.len()) {
            self.failed_downloads.push_back(finished.target);
            return;
        }
        let final_bytes = match &finished.target {
            DownloadTarget::SecretFile { meta, .. } => {
                match decrypt_secret_file(&finished.data, meta) {
                    Ok(plain) => plain,
                    Err(err) => {
                        log::warn!(
                            "failed to decrypt secret file {}: {err}",
                            finished.cache_key
                        );
                        self.failed_downloads.push_back(finished.target);
                        return;
                    }
                }
            }
            DownloadTarget::CloudPhoto { .. }
            | DownloadTarget::CloudDocument { .. }
            | DownloadTarget::CloudDocumentThumb { .. }
            | DownloadTarget::Ringtone { .. }
            | DownloadTarget::EffectSticker { .. }
            | DownloadTarget::CustomEmojiAsset { .. }
            | DownloadTarget::PeerAvatar { .. } => finished.data,
        };
        if finished.persist_to_disk
            && let Err(err) = save_media(&finished.cache_key, &final_bytes)
        {
            log::warn!("failed to cache media {}: {err}", finished.cache_key);
        }
        self.completed_downloads.push_back(CompletedDownload {
            target: finished.target,
            cache_key: finished.cache_key,
            bytes: final_bytes,
            persisted: finished.persist_to_disk,
        });
    }

    fn fail_download_at(&mut self, pos: usize) {
        let job = &mut self.downloads[pos];
        job.in_flight = false;
        job.failed = true;
        job.cdn = None;
        job.data.clear();
        self.failed_downloads.push_back(job.target.clone());
    }

    /// Returns the next idle upload part ready to send on the home DC.
    pub fn next_upload_part(&mut self) -> Option<OutboundUploadPart> {
        let job = self
            .uploads
            .iter_mut()
            .find(|job| !job.in_flight && job.next_part < job.total_parts)?;
        let part_idx = job.next_part;
        let query = upload_part_query(job.file_id, part_idx, &job.data)?;
        job.next_part += 1;
        job.in_flight = true;
        Some(OutboundUploadPart {
            job_id: job.id,
            query,
        })
    }

    /// Acknowledges an uploaded file part and emits a [`ReadyUpload`] once all parts finish.
    /// Returns the original payload on rejection so the sender can mark its row failed.
    pub fn on_upload_result(&mut self, job_id: u64, ack: UploadAck) -> Option<UploadPayload> {
        if ack == UploadAck::Rejected {
            return self.on_upload_error(job_id);
        }
        let pos = self.uploads.iter().position(|job| job.id == job_id)?;
        let job = &mut self.uploads[pos];
        job.in_flight = false;
        job.acked_parts += 1;
        if job.acked_parts < job.total_parts {
            return None;
        }
        let finished = self.uploads.remove(pos);
        let ready = match &finished.payload {
            UploadPayload::SecretPhoto { meta, .. }
            | UploadPayload::SecretDocument { meta, .. }
            | UploadPayload::SecretVoice { meta, .. } => {
                let input_file = if finished.data.len() > BIG_FILE_THRESHOLD {
                    enums::InputEncryptedFile::BigUploaded(types::InputEncryptedFileBigUploaded {
                        id: finished.file_id,
                        parts: finished.total_parts,
                        key_fingerprint: meta.key_fingerprint,
                    })
                } else {
                    enums::InputEncryptedFile::Uploaded(Box::new(
                        types::InputEncryptedFileUploaded {
                            id: finished.file_id,
                            parts: finished.total_parts,
                            md5_checksum: hex_encode(&md5(&finished.data)),
                            key_fingerprint: meta.key_fingerprint,
                        },
                    ))
                };
                ReadyUpload::Secret {
                    input_file,
                    payload: finished.payload,
                }
            }
            UploadPayload::CloudPhoto { .. }
            | UploadPayload::CloudDocument { .. }
            | UploadPayload::CloudVoice { .. }
            | UploadPayload::ContactProfilePhoto { .. }
            | UploadPayload::QuickReplyDocument { .. }
            | UploadPayload::ProfileMedia { .. }
            | UploadPayload::StoryMedia(_)
            | UploadPayload::AlbumItem(_)
            | UploadPayload::PollMedia(_)
            | UploadPayload::CreateStickerPack { .. }
            | UploadPayload::HistoryImport { .. }
            | UploadPayload::Ringtone { .. }
            | UploadPayload::EditedMedia { .. }
            | UploadPayload::EditedVideoCover { .. }
            | UploadPayload::EditedLivePhotoVideo { .. }
            | UploadPayload::RoundVideo { .. }
            | UploadPayload::ReplaceMessageMedia(_) => {
                let input_file = cloud_file(finished.file_id, finished.file_name, &finished.data);
                ReadyUpload::Cloud {
                    input_file,
                    payload: finished.payload,
                }
            }
        };
        self.ready_uploads.push_back(ready);
        None
    }

    /// Drops a failed upload job and returns its payload so optimistic UI entries can be marked failed.
    pub fn on_upload_error(&mut self, job_id: u64) -> Option<UploadPayload> {
        let pos = self.uploads.iter().position(|job| job.id == job_id)?;
        Some(self.uploads.remove(pos).payload)
    }

    /// Resets any `in_flight` download targeting `dc_id` after a link reconnect.
    pub fn reset_downloads_for_dc(&mut self, dc_id: i16) {
        self.streams.reset_dc(dc_id);
        for job in &mut self.downloads {
            if job.dc_id == dc_id {
                job.in_flight = false;
            }
        }
    }

    /// Resets in-flight CDN control RPCs targeting the home DC after a link reconnect.
    pub fn reset_cdn_home_requests(&mut self) {
        self.streams.reset_home();
        for job in &mut self.downloads {
            if let Some(cdn) = job.cdn.as_mut() {
                cdn.reupload_in_flight = false;
                cdn.hashes_in_flight = false;
            }
        }
    }

    /// Whether a contact-profile-photo upload is currently queued or awaiting submission for `user_id`.
    #[must_use]
    pub fn has_pending_contact_photo_upload(&self, user_id: i64) -> bool {
        self.uploads.iter().any(|job| {
            matches!(
                job.payload,
                UploadPayload::ContactProfilePhoto { user_id: uid, .. } if uid == user_id
            )
        }) || self.ready_uploads.iter().any(|ready| {
            matches!(
                ready,
                ReadyUpload::Cloud {
                    payload: UploadPayload::ContactProfilePhoto { user_id: uid, .. },
                    ..
                } if *uid == user_id
            )
        })
    }

    pub(crate) fn discard_poll_uploads(&mut self, batch: u64) {
        self.uploads.retain(|job| {
            !matches!(&job.payload,
            UploadPayload::PollMedia(spec) if spec.batch_id == batch)
        });
        self.ready_uploads.retain(|ready| {
            !matches!(ready,
            ReadyUpload::Cloud { payload: UploadPayload::PollMedia(spec), .. }
            if spec.batch_id == batch)
        });
    }

    /// Whether a sticker-pack creation upload is still queued or ready to submit.
    #[must_use]
    pub fn has_pending_sticker_pack_upload(&self) -> bool {
        self.uploads
            .iter()
            .any(|job| matches!(job.payload, UploadPayload::CreateStickerPack { .. }))
            || self.ready_uploads.iter().any(|ready| {
                matches!(
                    ready,
                    ReadyUpload::Cloud {
                        payload: UploadPayload::CreateStickerPack { .. },
                        ..
                    }
                )
            })
    }

    /// Resets every in-flight upload after the main DC disconnects so dropped parts resend.
    pub fn reset_uploads(&mut self) {
        for job in &mut self.uploads {
            if job.in_flight {
                job.in_flight = false;
                job.next_part = job.acked_parts;
            }
        }
    }

    /// Pops the next completed download.
    pub fn pop_completed_download(&mut self) -> Option<CompletedDownload> {
        self.completed_downloads.pop_front()
    }

    /// Pops the next failed download target so UI spinners can clear.
    pub fn pop_failed_download(&mut self) -> Option<DownloadTarget> {
        self.failed_downloads.pop_front()
    }

    /// Pops the next completed upload ready for sending.
    pub fn pop_ready_upload(&mut self) -> Option<ReadyUpload> {
        self.ready_uploads.pop_front()
    }

    /// Removes all queued downloads and uploads.
    pub fn clear(&mut self) {
        self.streams.clear();
        self.downloads.clear();
        self.uploads.clear();
        self.completed_downloads.clear();
        self.failed_downloads.clear();
        self.ready_uploads.clear();
    }
}

fn build_download_part(job: &DownloadJob) -> OutboundDownloadPart {
    OutboundDownloadPart {
        job_id: job.id,
        dc_id: job.dc_id,
        request: functions::upload::GetFile {
            precise: false,
            cdn_supported: !matches!(job.target, DownloadTarget::SecretFile { .. }),
            location: job.target.to_location(),
            offset: job.offset,
            limit: DOWNLOAD_PART_BYTES,
        },
    }
}

fn verify_cdn_buffer(job: &mut DownloadJob) -> VerifyOutcome {
    let Some(cdn) = job.cdn.as_mut() else {
        return VerifyOutcome::Failed("missing CDN download state");
    };
    while !cdn.unverified_buf.is_empty() {
        let cur_offset = job.data.len() as i64;
        let Some((&h_off, &(h_lim, expected_hash))) =
            cdn.route.hashes.range(..=cur_offset).next_back()
        else {
            return VerifyOutcome::NeedHashes(cur_offset);
        };
        if cur_offset >= h_off.saturating_add(i64::from(h_lim)) {
            return VerifyOutcome::NeedHashes(cur_offset);
        }
        let prefix_len = (cur_offset - h_off) as usize;
        let remaining_in_block = (h_lim as usize).saturating_sub(prefix_len);
        if remaining_in_block == 0 {
            return VerifyOutcome::NeedHashes(cur_offset);
        }
        if cdn.unverified_buf.len() < remaining_in_block && !cdn.eof_reached {
            return VerifyOutcome::Ok;
        }
        let take = remaining_in_block.min(cdn.unverified_buf.len());
        let actual = if prefix_len == 0 {
            sha256(&cdn.unverified_buf[..take])
        } else {
            // Mid-block redirect: hash verified prefix alongside the newly decrypted suffix.
            let mut combined = Vec::with_capacity(prefix_len + take);
            combined.extend_from_slice(&job.data[h_off as usize..]);
            combined.extend_from_slice(&cdn.unverified_buf[..take]);
            sha256(&combined)
        };
        if !constant_time_eq(&actual, &expected_hash) {
            return VerifyOutcome::Failed("SHA-256 mismatch");
        }
        job.data.extend_from_slice(&cdn.unverified_buf[..take]);
        cdn.unverified_buf.drain(..take);
        job.offset = job.data.len() as i64;
        cdn.route.hashes.remove(&h_off);
    }
    VerifyOutcome::Ok
}

const VOICE_PROGRESS_STEP_SAMPLES: u64 = OPUS_SAMPLE_RATE as u64 / 10;
const VOICE_RESAMPLE_SCRATCH: usize = 4096;

/// Clamps and normalizes a voice-note playback speed multiplier (`1.0`, `1.5`, or `2.0`).
#[must_use]
pub fn normalize_voice_speed(speed: f32) -> f32 {
    if !speed.is_finite() || speed < 1.25 {
        1.0
    } else if speed < 1.75 {
        1.5
    } else {
        2.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum VoicePlaybackTarget {
    Message(ChatId, i64),
    RecordingPreview,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum VoicePause {
    Manual,
    Interruption,
}

/// Live `.ogg` Opus voice-note playback controller writing progressively into [`CallAudioBridge`].
pub struct VoicePlayer {
    active: Option<VoicePlaybackTarget>,
    paused: Option<VoicePause>,
    pcm_48k: Vec<f32>,
    base_src_pos: f64,
    src_cursor: f64,
    speed: f32,
    played_samples: u64,
    last_reported_samples: u64,
}

impl Default for VoicePlayer {
    fn default() -> Self {
        Self::new()
    }
}

impl VoicePlayer {
    /// Creates an idle voice player at `1.0x` playback speed.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            active: None,
            paused: None,
            pcm_48k: Vec::new(),
            base_src_pos: 0.0,
            src_cursor: 0.0,
            speed: 1.0,
            played_samples: 0,
            last_reported_samples: 0,
        }
    }

    /// Returns the active playback speed multiplier (`1.0`, `1.5`, or `2.0`).
    #[must_use]
    pub const fn speed(&self) -> f32 {
        self.speed
    }

    /// Updates playback speed (`1.0`, `1.5`, or `2.0`), seamlessly continuing from the current position.
    pub fn set_speed(&mut self, speed: f32, bridge: &mut CallAudioBridge) -> bool {
        let normalized = normalize_voice_speed(speed);
        if (normalized - self.speed).abs() < 0.01 {
            return false;
        }
        if self.is_playing() {
            self.played_samples = bridge.playback_played_samples();
            let current_src = self.current_source_pos();
            self.speed = normalized;
            if let Err(err) = self.restart_at(current_src, bridge) {
                log::warn!("failed to restart playback after speed change: {err}");
            }
        } else {
            self.speed = normalized;
        }
        true
    }

    /// Reports whether the selected clip is feeding the audio output.
    #[must_use]
    pub fn is_playing(&self) -> bool {
        self.active.is_some() && self.paused.is_none()
    }

    fn pause(&mut self, reason: VoicePause, bridge: &mut CallAudioBridge) {
        // The ring may contain seconds of audio ahead of the listener.
        self.played_samples = bridge.playback_played_samples();
        self.position_at(self.current_source_pos());
        self.paused = Some(reason);
        bridge.stop_playback();
    }

    // A later focus gain must not restart a message underneath another player.
    pub(crate) fn pause_for_other_audio(&mut self, bridge: &mut CallAudioBridge) {
        if self.is_playing() {
            self.pause(VoicePause::Manual, bridge);
        } else if self.paused == Some(VoicePause::Interruption) {
            self.paused = Some(VoicePause::Manual);
        }
    }

    /// Applies a Cranpose audio interruption to the current note or local preview.
    /// A user pause always survives a later gain of focus.
    pub fn on_audio_focus(
        &mut self,
        focus: AudioFocus,
        bridge: &mut CallAudioBridge,
    ) -> Result<(), ClientError> {
        if self.active.is_none() {
            return Ok(());
        }
        match focus {
            AudioFocus::Lost if self.paused != Some(VoicePause::Manual) => self.stop(bridge),
            AudioFocus::LostTransient if self.is_preview() => self.stop(bridge),
            AudioFocus::LostTransient if self.is_playing() => {
                self.pause(VoicePause::Interruption, bridge)
            }
            AudioFocus::Gained if self.paused == Some(VoicePause::Interruption) => {
                self.restart_at(self.base_src_pos, bridge)?;
            }
            AudioFocus::Ducked | AudioFocus::Gained if self.is_playing() => {
                bridge.duck_voice(focus == AudioFocus::Ducked);
            }
            _ => {}
        }
        Ok(())
    }

    /// Starts, pauses or resumes the given `.ogg` Opus voice note.
    ///
    /// Returns `Ok(true)` if playback is now active, or `Ok(false)` if toggled off.
    pub fn toggle(
        &mut self,
        chat: ChatId,
        message_id: i64,
        ogg_bytes: &[u8],
        bridge: &mut CallAudioBridge,
    ) -> Result<bool, ClientError> {
        if self.active == Some(VoicePlaybackTarget::Message(chat, message_id)) {
            if self.paused.is_some() {
                self.restart_at(self.base_src_pos, bridge)?;
                return Ok(true);
            }
            self.pause(VoicePause::Manual, bridge);
            return Ok(false);
        }
        self.play_from(
            chat,
            message_id,
            ogg_bytes,
            std::time::Duration::ZERO,
            bridge,
        )?;
        Ok(true)
    }

    /// Opens or repositions a voice note before publishing its first audio samples.
    pub fn play_from(
        &mut self,
        chat: ChatId,
        message_id: i64,
        ogg_bytes: &[u8],
        position: std::time::Duration,
        bridge: &mut CallAudioBridge,
    ) -> Result<(), ClientError> {
        let target = position.as_secs_f64() * f64::from(OPUS_SAMPLE_RATE);
        let key = VoicePlaybackTarget::Message(chat, message_id);
        if self.active != Some(key) {
            let (pcm, _) = decode_voice_note(ogg_bytes)?;
            if target >= pcm.len() as f64 {
                return Ok(());
            }
            self.pcm_48k = pcm;
            self.active = Some(key);
        }
        if target < self.pcm_48k.len() as f64 {
            self.restart_at(target, bridge)?;
        }
        Ok(())
    }

    /// Plays a local 48 kHz mono PCM voice recording preview starting at `start_fraction` (`0.0..=1.0`).
    pub fn play_pcm_preview(
        &mut self,
        pcm: &[f32],
        start_fraction: f32,
        bridge: &mut CallAudioBridge,
    ) -> Result<(), ClientError> {
        if pcm.is_empty() {
            return Ok(());
        }
        let clamped = if start_fraction.is_finite() {
            start_fraction.clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.pcm_48k = pcm.to_vec();
        self.active = Some(VoicePlaybackTarget::RecordingPreview);
        let target = f64::from(clamped) * self.pcm_48k.len().saturating_sub(1) as f64;
        self.restart_at(target, bridge)
    }

    /// Seeks an active recording preview to `fraction` (`0.0..=1.0`).
    pub fn seek_preview(&mut self, fraction: f32, bridge: &mut CallAudioBridge) -> bool {
        if self.active != Some(VoicePlaybackTarget::RecordingPreview) || self.pcm_48k.is_empty() {
            return false;
        }
        let clamped = if fraction.is_finite() {
            fraction.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let target = f64::from(clamped) * self.pcm_48k.len().saturating_sub(1) as f64;
        if let Err(err) = self.restart_at(target, bridge) {
            log::warn!("failed to restart recording preview after seek: {err}");
        }
        true
    }

    /// Returns `true` when the active playback source is the composer voice preview.
    #[must_use]
    pub const fn is_preview(&self) -> bool {
        matches!(self.active, Some(VoicePlaybackTarget::RecordingPreview))
    }

    /// Returns normalized preview playback progress (`0.0..=1.0`) while previewing a recording.
    #[must_use]
    pub fn preview_progress(&self) -> Option<f32> {
        if !self.is_preview() {
            return None;
        }
        Some(if self.pcm_48k.is_empty() {
            0.0
        } else {
            (self.current_source_pos() / self.pcm_48k.len() as f64).clamp(0.0, 1.0) as f32
        })
    }

    fn position_at(&mut self, sample: f64) {
        self.base_src_pos = sample;
        self.src_cursor = sample;
        self.played_samples = 0;
        self.last_reported_samples = 0;
    }

    fn restart_at(&mut self, sample: f64, bridge: &mut CallAudioBridge) -> Result<(), ClientError> {
        self.position_at(sample);
        self.paused = None;
        bridge.clear_playback();
        if let Err(error) = bridge.start_playback() {
            self.stop(bridge);
            return Err(error);
        }
        bridge.duck_voice(cranpose_services::audio_focus() == AudioFocus::Ducked);
        self.pump(bridge);
        Ok(())
    }

    /// Seeks the selected voice note to `fraction` (`0.0..=1.0`).
    pub fn seek(
        &mut self,
        chat: ChatId,
        message_id: i64,
        fraction: f32,
        bridge: &mut CallAudioBridge,
    ) -> bool {
        if self.active != Some(VoicePlaybackTarget::Message(chat, message_id))
            || self.pcm_48k.is_empty()
        {
            return false;
        }
        let clamped = if fraction.is_finite() {
            fraction.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let target = f64::from(clamped) * self.pcm_48k.len().saturating_sub(1) as f64;
        if self.paused.is_some() {
            self.position_at(target);
        } else if let Err(err) = self.restart_at(target, bridge) {
            log::warn!("failed to restart playback after seek: {err}");
        }
        true
    }

    /// Feeds pending decoded samples into `bridge` and reports whether playback state changed.
    pub fn pump(&mut self, bridge: &mut CallAudioBridge) -> bool {
        if !self.is_playing() {
            return false;
        }
        let src_len = self.pcm_48k.len();
        let mut written = 0usize;
        if (self.src_cursor as usize) < src_len {
            let step = f64::from(self.speed);
            if (self.speed - 1.0).abs() < 0.01 {
                let start = self.src_cursor as usize;
                let end = (start + VOICE_PLAYBACK_CHUNK).min(src_len);
                written = bridge.push_playback(&self.pcm_48k[start..end]);
                self.src_cursor = (start + written) as f64;
            } else {
                let mut scratch = [0.0_f32; VOICE_RESAMPLE_SCRATCH];
                let mut pos = self.src_cursor;
                let mut produced = 0usize;
                let max_out = VOICE_RESAMPLE_SCRATCH.min(VOICE_PLAYBACK_CHUNK);
                while produced < max_out {
                    let idx = pos as usize;
                    if idx >= src_len {
                        break;
                    }
                    let next_idx = (idx + 1).min(src_len - 1);
                    let frac = (pos - idx as f64) as f32;
                    scratch[produced] =
                        self.pcm_48k[idx] + (self.pcm_48k[next_idx] - self.pcm_48k[idx]) * frac;
                    produced += 1;
                    pos += step;
                }
                if produced > 0 {
                    written = bridge.push_playback(&scratch[..produced]);
                    self.src_cursor += written as f64 * step;
                }
            }
        } else if bridge.playback_queued() == 0 {
            self.stop(bridge);
            return true;
        }
        self.played_samples = bridge.playback_played_samples();
        let progress_moved = self
            .played_samples
            .saturating_sub(self.last_reported_samples)
            >= VOICE_PROGRESS_STEP_SAMPLES;
        if progress_moved {
            self.last_reported_samples = self.played_samples;
            return true;
        }
        // Only mark dirty on buffer writes while the ring accepts new audio without stalling.
        written > 0 && self.played_samples == self.last_reported_samples
    }

    /// Stops playback immediately and clears queued samples.
    pub fn stop(&mut self, bridge: &mut CallAudioBridge) {
        if self.active.is_some() {
            // Pausing already released this output. It can now carry a phone call.
            if self.is_playing() {
                bridge.stop_playback();
            }
            self.active = None;
            self.paused = None;
            self.pcm_48k.clear();
            self.base_src_pos = 0.0;
            self.src_cursor = 0.0;
            self.played_samples = 0;
            self.last_reported_samples = 0;
        }
    }

    /// Returns the selected message and its heard fraction during playback or pause.
    #[must_use]
    pub fn state(&self) -> Option<(ChatId, i64, f32)> {
        let VoicePlaybackTarget::Message(chat, msg_id) = self.active? else {
            return None;
        };
        let progress = if self.pcm_48k.is_empty() {
            0.0
        } else {
            (self.current_source_pos() / self.pcm_48k.len() as f64).clamp(0.0, 1.0) as f32
        };
        Some((chat, msg_id, progress))
    }

    fn current_source_pos(&self) -> f64 {
        let max_pos = self.pcm_48k.len() as f64;
        (self.base_src_pos + self.played_samples as f64 * f64::from(self.speed)).min(max_pos)
    }
}

/// Encodes recorded mono PCM into an RFC 7845 `.ogg` Opus voice note with Telegram waveform.
pub fn encode_ogg_voice(pcm: &[f32], sample_rate: f32) -> Result<VoiceNoteEncoded, ClientError> {
    Ok(encode_voice_note(pcm, sample_rate)?)
}

/// Encodes raw bytes as lowercase hexadecimal.
#[must_use]
pub fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(char::from(HEX[usize::from(b >> 4)]));
        out.push(char::from(HEX[usize::from(b & 0x0f)]));
    }
    out
}

fn encrypt_for_secret(plaintext: &[u8]) -> Result<(Vec<u8>, EncryptedMediaMeta), ClientError> {
    let mut key = [0u8; 32];
    let mut iv = [0u8; 32];
    fill_random(&mut key).map_err(|err| ClientError::Entropy(err.to_string()))?;
    fill_random(&mut iv).map_err(|err| ClientError::Entropy(err.to_string()))?;
    Ok(encrypt_secret_file(plaintext, key, iv))
}
