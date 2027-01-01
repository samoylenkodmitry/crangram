//! Original files in a single protected Telegram post.
use std::{fmt, sync::Arc};

use coroflow::{MutableStateFlow, StateFlow};
use crangram_tl::api::enums::MessageExtendedMedia;

use crate::{ChatId, MessageAttachment, SharedBytes, media::DownloadTarget};

/// An item's position and Telegram file identity. An edit can change either one.
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub struct PaidItem {
    /// Conversation containing this post.
    pub chat: ChatId,
    /// Telegram message ID shared by the album.
    pub message_id: i64,
    /// Position in the server's ordered album.
    pub index: usize,
    /// Photo or video identity at this position.
    pub file: PaidFile,
}

/// Telegram photo IDs and document IDs occupy distinct namespaces.
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub enum PaidFile {
    /// Original image.
    Photo(i64),
    /// Video document.
    Video(i64),
}

/// Album tile metadata. The client retains file references for the current post only.
#[derive(Clone, Debug, PartialEq)]
pub struct PaidAlbumItem {
    /// Identity checked when opening or switching a page.
    pub key: PaidItem,
    /// Intrinsic width in pixels.
    pub width: i32,
    /// Intrinsic height in pixels.
    pub height: i32,
    /// Telegram's embedded thumbnail, if present.
    pub thumbnail: Option<SharedBytes>,
    /// Whether to hide this tile until explicitly revealed.
    pub spoiler: bool,
    /// Video stream metadata, absent for photos.
    pub video: Option<PaidVideo>,
}

/// Video information for a selected album item.
#[derive(Clone, Debug, PartialEq)]
pub struct PaidVideo {
    /// Server-declared content type.
    pub mime_type: String,
    /// Byte length used by the seekable stream.
    pub size: u64,
    /// Duration in seconds.
    pub seconds: i32,
}

/// The ordered pages of a fully available protected album.
#[derive(Clone)]
pub struct PaidAlbum {
    pages: Arc<[PaidAlbumItem]>,
    targets: Arc<[DownloadTarget]>,
}

impl fmt::Debug for PaidAlbum {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("PaidAlbum").field(&self.pages).finish()
    }
}
impl PartialEq for PaidAlbum {
    fn eq(&self, other: &Self) -> bool {
        self.pages == other.pages
    }
}

impl PaidAlbum {
    /// Returns the public metadata in display order.
    #[must_use]
    pub fn pages(&self) -> &[PaidAlbumItem] {
        &self.pages
    }

    pub(crate) fn target(&self, key: PaidItem) -> Option<&DownloadTarget> {
        self.pages.get(key.index).filter(|p| p.key == key)?;
        self.targets.get(key.index)
    }

    /// Accepts a complete list of ordinary photos and videos supplied by Telegram.
    /// A preview, timed file or unavailable file keeps the whole set out of the viewer.
    #[must_use]
    pub fn from_extended(
        chat: ChatId,
        message_id: i64,
        items: &[MessageExtendedMedia],
    ) -> Option<Self> {
        if items.len() < 2 {
            return None;
        }
        Self::from_items(chat, message_id, items)
    }

    pub(crate) fn from_items(
        chat: ChatId,
        message_id: i64,
        items: &[MessageExtendedMedia],
    ) -> Option<Self> {
        let users = std::collections::HashMap::new();
        let chats = std::collections::HashMap::new();
        let mut pages = Vec::with_capacity(items.len());
        let mut targets = Vec::with_capacity(items.len());
        for (index, item) in items.iter().enumerate() {
            let media = crate::paid_media::single(std::slice::from_ref(item))?;
            let (attachment, auto, deferred) =
                crate::updates::extract_media(chat, message_id, media, &users, &chats);
            let (file, width, height, thumbnail, spoiler, video, target) = match attachment? {
                MessageAttachment::Photo {
                    bytes,
                    width,
                    height,
                    spoiler,
                    ..
                } => {
                    let target = auto?;
                    let DownloadTarget::CloudPhoto { photo_id, .. } = target else {
                        return None;
                    };
                    (
                        PaidFile::Photo(photo_id),
                        width,
                        height,
                        bytes,
                        spoiler,
                        None,
                        target,
                    )
                }
                MessageAttachment::Video {
                    mime_type,
                    size_bytes,
                    duration_secs,
                    width,
                    height,
                    thumb_bytes,
                    spoiler,
                    ..
                } if size_bytes > 0 => {
                    let target = deferred?;
                    let DownloadTarget::CloudDocument { doc_id, .. } = target else {
                        return None;
                    };
                    let video = PaidVideo {
                        mime_type,
                        size: u64::try_from(size_bytes).ok()?,
                        seconds: duration_secs,
                    };
                    (
                        PaidFile::Video(doc_id),
                        width,
                        height,
                        thumb_bytes,
                        spoiler,
                        Some(video),
                        target,
                    )
                }
                _ => return None,
            };
            let key = PaidItem {
                chat,
                message_id,
                index,
                file,
            };
            pages.push(PaidAlbumItem {
                key,
                width,
                height,
                thumbnail,
                spoiler,
                video,
            });
            targets.push(target);
        }
        Some(Self {
            pages: pages.into(),
            targets: targets.into(),
        })
    }
}

/// Original album photo held only for the open page.
#[derive(Clone, Debug, PartialEq)]
pub enum PaidPhotoState {
    /// The client is retrieving the full file.
    Loading,
    /// The current page received its bytes.
    Ready(SharedBytes),
    /// A stale post, disconnect or failed transfer interrupted the load.
    Unavailable,
}

/// One cancellable photo request scoped to a visible gallery page.
#[derive(Clone)]
pub struct PaidPhoto {
    key: PaidItem,
    state: Arc<MutableStateFlow<PaidPhotoState>>,
}

impl fmt::Debug for PaidPhoto {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("PaidPhoto").field(&self.key).finish()
    }
}
impl PartialEq for PaidPhoto {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.state, &other.state)
    }
}
impl PaidPhoto {
    /// Creates an independent load for a new page or an explicit retry.
    #[must_use]
    pub fn new(key: PaidItem) -> Self {
        Self {
            key,
            state: Arc::new(MutableStateFlow::new(PaidPhotoState::Loading)),
        }
    }
    /// Identifies the intended album item.
    #[must_use]
    pub const fn key(&self) -> PaidItem {
        self.key
    }
    /// Observes the active page's bytes or error.
    #[must_use]
    pub fn state(&self) -> StateFlow<PaidPhotoState> {
        self.state.as_state_flow()
    }
    pub(crate) fn finish(&self, state: PaidPhotoState) {
        self.state.set(state);
    }
}
