//! The file of a message as its player sees it.

use std::{
    fmt, io,
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use cranpose_services::{MediaByteSource, ProgressiveMedia};

use crate::{model::ChatId, storage::load_media};

/// A video or an audio file of a chat that plays before all of it is here.
///
/// The player reads it on a thread of its own. The first read waits until the client says where
/// the bytes are. The parts that nobody has yet load in the order of the player.
#[derive(Clone)]
pub struct MediaStream(Arc<Shared>);

struct Shared {
    chat: ChatId,
    message_id: i64,
    size: u64,
    source: Mutex<Source>,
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
            found: Condvar::new(),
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
