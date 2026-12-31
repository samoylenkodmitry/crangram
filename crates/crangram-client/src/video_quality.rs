//! Telegram video renditions. Only resolution and length cross the presentation boundary.
use std::sync::Arc;

use crangram_tl::api::{enums, types};

/// A selectable video file on the current message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VideoQuality {
    /// Shorter display dimension, in pixels.
    pub pixels: u32,
    /// File size of this rendition, in bytes.
    pub size: u64,
}

#[derive(Clone)]
pub(crate) struct Rendition {
    pub(crate) quality: VideoQuality,
    pub(crate) id: i64,
    pub(crate) access_hash: i64,
    pub(crate) file_reference: Vec<u8>,
    pub(crate) dc_id: i16,
}

/// The alternative files offered with a primary Telegram video.
#[derive(Clone, Default)]
pub struct VideoAlternatives(Option<Arc<[Rendition]>>);

impl std::fmt::Debug for VideoAlternatives {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.debug_list()
            .entries(self.files().iter().map(|f| f.quality))
            .finish()
    }
}

impl VideoAlternatives {
    pub(crate) fn from_media(
        media: &types::MessageMediaDocument,
        primary: &types::Document,
    ) -> Self {
        let Some(other) = &media.alt_documents else {
            return Self::default();
        };
        let Some(original) = Rendition::from_document(primary) else {
            return Self::default();
        };
        let mut files = vec![original];
        for item in other {
            let enums::Document::Document(doc) = item else {
                continue;
            };
            let Some(file) = Rendition::from_document(doc) else {
                continue;
            };
            if !files
                .iter()
                .any(|old| old.id == file.id || old.quality.pixels == file.quality.pixels)
            {
                files.push(file);
            }
        }
        if files.len() < 2 {
            return Self::default();
        }
        files[1..].sort_unstable_by_key(|file| std::cmp::Reverse(file.quality.pixels));
        Self(Some(files.into()))
    }

    pub(crate) fn files(&self) -> &[Rendition] {
        self.0.as_deref().unwrap_or_default()
    }

    pub(crate) fn qualities(&self) -> Arc<[VideoQuality]> {
        self.files().iter().map(|file| file.quality).collect()
    }

    pub(crate) fn primary(&self) -> Option<i64> {
        self.files().first().map(|entry| entry.id)
    }
}

impl Rendition {
    fn from_document(doc: &types::Document) -> Option<Self> {
        if doc.mime_type != "video/mp4" || doc.size <= 0 || doc.dc_id <= 0 {
            return None;
        }
        let pixels = doc.attributes.iter().find_map(|attr| match attr {
            enums::DocumentAttribute::Video(video)
                if !video.round_message && video.w > 0 && video.h > 0 =>
            {
                u32::try_from(video.w.min(video.h)).ok()
            }
            _ => None,
        })?;
        Some(Self {
            quality: VideoQuality {
                pixels,
                size: u64::try_from(doc.size).ok()?,
            },
            id: doc.id,
            access_hash: doc.access_hash,
            file_reference: doc.file_reference.clone(),
            dc_id: i16::try_from(doc.dc_id).ok()?,
        })
    }
}
