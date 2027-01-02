//! The file of a message as its player sees it.

use std::{
    fmt, io,
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use coroflow::{MutableStateFlow, StateFlow};
use cranpose_services::{MediaByteSource, ProgressiveMedia};

use crate::{VideoQuality, model::ChatId, storage::load_media};

/// A video or an audio file of a chat that plays before all of it is here.
///
/// The player reads it on a thread of its own. The first read waits until the client says where
/// the bytes are. The parts that nobody has yet load in the order of the player.
#[derive(Clone)]
pub struct MediaStream(Arc<Shared>);

/// A file lookup or optional app configuration query may outlive the player. A pending
/// reply must not retain a reader or its progressive download.
#[derive(Clone, Debug)]
pub(crate) struct PendingStream(std::sync::Weak<Shared>);

impl PendingStream {
    pub(crate) fn reader(&self) -> Option<MediaStream> {
        self.0.upgrade().map(MediaStream)
    }
}

struct Shared {
    chat: ChatId,
    message_id: i64,
    size: u64,
    source: Mutex<Source>,
    qualities: MutableStateFlow<Arc<[VideoQuality]>>,
    bandwidth: MutableStateFlow<Option<u32>>,
    selection: Option<(i64, VideoQuality)>,
    primary_id: std::sync::OnceLock<i64>,
    found: Condvar,
}

/// The place of the bytes.
#[derive(Clone, Default)]
enum Source {
    #[default]
    Unknown,
    /// The parts come from the data center and stay on the disk.
    Parts(ProgressiveMedia),
    /// The blob store has the whole file under this key.
    Stored(String),
    Whole(Arc<[u8]>),
    Missing(String),
}

impl fmt::Debug for MediaStream {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("MediaStream")
            .field("chat", &self.0.chat)
            .field("message_id", &self.0.message_id)
            .field("size", &self.0.size)
            .finish_non_exhaustive()
    }
}

impl PartialEq for MediaStream {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for MediaStream {}

impl MediaStream {
    /// A stream of the file in message `message_id` of `chat`, which has `size` bytes.
    ///
    /// Its bytes come after a [`ClientCommand::StreamMedia`](crate::ClientCommand::StreamMedia).
    #[must_use]
    pub fn new(chat: ChatId, message_id: i64, size: u64) -> Self {
        Self(Arc::new(Shared {
            chat,
            message_id,
            size,
            source: Mutex::default(),
            qualities: MutableStateFlow::new(Arc::from([])),
            bandwidth: MutableStateFlow::new(None),
            primary_id: std::sync::OnceLock::new(),
            selection: None,
            found: Condvar::new(),
        }))
    }

    /// Creates a seekable reader for a complete local file without a second cache read.
    #[must_use]
    pub fn from_cached(chat: ChatId, message_id: i64, bytes: &crate::SharedBytes) -> Self {
        let stream = Self::new(chat, message_id, bytes.len() as u64);
        stream.0.set(Source::Whole(bytes.to_arc()));
        stream
    }

    pub(crate) fn pending_reader(&self) -> PendingStream {
        PendingStream(Arc::downgrade(&self.0))
    }

    /// Measured Telegram video throughput in bits per second. A complete local
    /// file, a new reader or a disconnected route has no active measurement.
    pub fn video_bandwidth(&self) -> StateFlow<Option<u32>> {
        self.0.bandwidth.as_state_flow()
    }

    pub(crate) fn observe_bandwidth(&self, rate: Option<u32>) {
        let active = match self.0.lock().clone() {
            Source::Parts(media) => !media.is_whole() && media.loaded_bytes() < media.size(),
            _ => false,
        };
        self.0.bandwidth.set(rate.filter(|_| active));
    }

    /// Available resolutions, with the original file first. An empty list means
    /// the source offers no manual quality switch.
    pub fn video_qualities(&self) -> StateFlow<Arc<[VideoQuality]>> {
        self.0.qualities.as_state_flow()
    }

    /// Supplies a verified set of files for an open primary video. Playback
    /// sources call this once after checking the application configuration.
    pub fn offer_video_qualities(&self, original: i64, choices: Arc<[VideoQuality]>) {
        if choices.len() > 1
            && choices[0].size == self.size()
            && self.0.primary_id.set(original).is_ok()
        {
            self.0.qualities.set(choices);
        }
    }

    /// The size of the original file, independent of manual quality switches.
    #[must_use]
    pub fn original_size(&self) -> u64 {
        self.0
            .qualities
            .value()
            .first()
            .map_or_else(|| self.size(), |q| q.size)
    }

    /// Returns the active rendition, or no value for a new stream.
    #[must_use]
    pub fn video_quality(&self) -> Option<VideoQuality> {
        self.0.selection.map(|(_, selection)| selection)
    }

    pub(crate) fn selection(&self) -> Option<(i64, VideoQuality)> {
        self.0.selection
    }

    /// Creates a reader for another file offered with this exact message.
    /// The client checks the source again when it handles StreamMedia.
    #[must_use]
    pub fn with_video_quality(&self, choice: VideoQuality) -> Option<Self> {
        let primary = *self.0.primary_id.get()?;
        let qualities = self.0.qualities.value();
        if !qualities.contains(&choice) || choice == self.video_quality().unwrap_or(qualities[0]) {
            return None;
        }
        Some(self.rendition(primary, choice))
    }

    /// Creates a new reader for the same playback selection after a fatal
    /// source or decoder error. Dispatch [`crate::ClientCommand::StreamMedia`]
    /// to renew demand for missing parts. The client rechecks the document.
    #[must_use]
    pub fn reopened(&self) -> Self {
        if let Some((primary, choice)) = self.selection() {
            return self.rendition(primary, choice);
        }
        if let Some(&primary) = self.0.primary_id.get()
            && let Some(&original) = self.0.qualities.value().first()
        {
            return self.rendition(primary, original);
        }
        Self::new(self.chat(), self.message_id(), self.size())
    }

    fn rendition(&self, primary: i64, choice: VideoQuality) -> Self {
        Self(Arc::new(Shared {
            chat: self.chat(),
            message_id: self.message_id(),
            size: choice.size,
            source: Mutex::default(),
            found: Condvar::new(),
            qualities: self.0.qualities.clone(),
            bandwidth: MutableStateFlow::new(None),
            primary_id: std::sync::OnceLock::from(primary),
            selection: Some((primary, choice)),
        }))
    }

    /// The chat of the message.
    #[must_use]
    pub fn chat(&self) -> ChatId {
        self.0.chat
    }

    /// The message that carries the file.
    #[must_use]
    pub fn message_id(&self) -> i64 {
        self.0.message_id
    }

    /// Whether this is the file in message `message_id` of `chat`.
    #[must_use]
    pub fn is_of(&self, chat: ChatId, message_id: i64) -> bool {
        self.0.chat == chat && self.0.message_id == message_id
    }

    /// The bytes of the whole file.
    #[must_use]
    pub fn size(&self) -> u64 {
        self.0.size
    }

    /// Gives the reader the parts of `media`.
    pub fn play_parts(&self, media: ProgressiveMedia) {
        self.0.set(Source::Parts(media));
    }

    /// Gives the reader the media file that the blob store has under `key`.
    pub(crate) fn play_stored(&self, key: String) {
        self.0.set(Source::Stored(key));
    }

    pub(crate) fn fail(&self, reason: impl Into<String>) {
        self.0.set(Source::Missing(reason.into()));
    }

    /// Copies bytes at `offset` into `out` and returns their number, which is zero at the end.
    ///
    /// The call waits for the first byte up to `patience` and then fails with
    /// [`io::ErrorKind::TimedOut`]. It asks for the bytes in any case.
    pub fn read_at(&self, offset: u64, out: &mut [u8], patience: Duration) -> io::Result<usize> {
        match self.0.source(patience) {
            Source::Unknown => Err(io::ErrorKind::TimedOut.into()),
            Source::Parts(media) => media.read_at(offset, out, patience),
            Source::Stored(key) => {
                let bytes = self.0.load(&key)?;
                Ok(copy_at(&bytes, offset, out))
            }
            Source::Whole(bytes) => Ok(copy_at(&bytes, offset, out)),
            Source::Missing(reason) => Err(io::Error::other(reason)),
        }
    }
}

impl MediaByteSource for MediaStream {
    fn size(&self) -> u64 {
        Self::size(self)
    }

    fn read_at(&self, offset: u64, out: &mut [u8], patience: Duration) -> io::Result<usize> {
        Self::read_at(self, offset, out, patience)
    }
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Source> {
        self.source.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn set(&self, source: Source) {
        *self.lock() = source;
        self.found.notify_all();
    }

    fn source(&self, patience: Duration) -> Source {
        let is_unknown = |source: &mut Source| matches!(source, Source::Unknown);
        let waited = self
            .found
            .wait_timeout_while(self.lock(), patience, is_unknown);
        waited.unwrap_or_else(PoisonError::into_inner).0.clone()
    }

    // The thread of the player reads the file without the lock, for the client takes the lock in
    // its frame.
    fn load(&self, key: &str) -> io::Result<Arc<[u8]>> {
        let source = match load_media(key) {
            Ok(Some(bytes)) if bytes.len() as u64 == self.size => Source::Whole(bytes.into()),
            _ => Source::Missing("the stored file is damaged".to_owned()),
        };
        self.set(source.clone());
        match source {
            Source::Whole(bytes) => Ok(bytes),
            _ => Err(io::Error::other("the stored file is damaged")),
        }
    }
}

fn copy_at(bytes: &[u8], offset: u64, out: &mut [u8]) -> usize {
    let rest = usize::try_from(offset)
        .ok()
        .and_then(|offset| bytes.get(offset..))
        .unwrap_or_default();
    let len = rest.len().min(out.len());
    out[..len].copy_from_slice(&rest[..len]);
    len
}
