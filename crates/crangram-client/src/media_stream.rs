//! The bytes of a file in a chat, which arrive while a player reads them.

use std::{
    collections::BTreeMap,
    fmt, io,
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak},
    time::Duration,
};

use crate::{media::DOWNLOAD_PART_BYTES, model::ChatId, storage::load_media};

/// The bytes of one part. A request to a data center asks for one part.
pub(crate) const PART_BYTES: u64 = DOWNLOAD_PART_BYTES as u64;

// A reader that just began or jumped gets four parts ahead of it. Each byte it reads in a row
// adds two bytes, up to eight mebibytes. A probe of the index at the end of a file stays cheap.
const FIRST_AHEAD: u64 = 4 * PART_BYTES;
const MOST_AHEAD: u64 = 64 * PART_BYTES;
const KEPT_BEHIND: u64 = 8;
const MOST_CURSORS: usize = 4;
// A place that nobody reads during this many reads elsewhere gets no new parts.
const IDLE_AFTER: u64 = 64;
const MOST_PARTS: usize = MOST_CURSORS * (MOST_AHEAD / PART_BYTES + KEPT_BEHIND) as usize;

/// A video or an audio file of a chat that plays before all of it is here.
///
/// The player reads it on a thread of its own. The client sees where the player reads and asks
/// the data center for those parts first. The download ends when the last handle goes away.
#[derive(Clone)]
pub struct MediaStream(Arc<Shared>);

/// The side of a [`MediaStream`] that the download queue holds. It keeps no stream alive.
pub(crate) struct StreamFeed(Weak<Shared>);

struct Shared {
    chat: ChatId,
    message_id: i64,
    size: u64,
    state: Mutex<State>,
    arrived: Condvar,
}

#[derive(Default)]
struct State {
    parts: BTreeMap<u64, Arc<[u8]>>,
    cursors: Vec<Cursor>,
    reads: u64,
    whole: Whole,
    failure: Option<String>,
}

/// The complete file, when an earlier download left it in the store.
#[derive(Default)]
enum Whole {
    #[default]
    Absent,
    Stored(String),
    Loaded(Arc<[u8]>),
}

struct Cursor {
    next: u64,
    in_a_row: u64,
    last_read: u64,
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
            state: Mutex::default(),
            arrived: Condvar::new(),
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

    /// The bytes of the whole file.
    #[must_use]
    pub fn size(&self) -> u64 {
        self.0.size
    }

    /// Copies bytes at `offset` into `out` and returns their number, which is zero at the end.
    ///
    /// The call waits for the first byte up to `patience` and then fails with
    /// [`io::ErrorKind::TimedOut`]. It asks the client for the bytes in any case.
    pub fn read_at(&self, offset: u64, out: &mut [u8], patience: Duration) -> io::Result<usize> {
        if out.is_empty() || offset >= self.0.size {
            return Ok(0);
        }
        self.load_whole();
        let part = offset / PART_BYTES;
        let mut state = self.0.lock();
        state.follow(offset);
        if !patience.is_zero() && !state.answers(part) {
            state = self
                .0
                .arrived
                .wait_timeout_while(state, patience, |state| !state.answers(part))
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        if let Some(reason) = &state.failure {
            return Err(io::Error::other(reason.clone()));
        }
        let (bytes, start) = match &state.whole {
            Whole::Loaded(bytes) => (Arc::clone(bytes), offset),
            _ => match state.parts.get(&part) {
                Some(bytes) => (Arc::clone(bytes), offset % PART_BYTES),
                None => return Err(io::ErrorKind::TimedOut.into()),
            },
        };
        let rest = usize::try_from(start)
            .ok()
            .and_then(|start| bytes.get(start..))
            .unwrap_or_default();
        let len = rest.len().min(out.len());
        state.advance(offset, len as u64);
        drop(state);
        out[..len].copy_from_slice(&rest[..len]);
        Ok(len)
    }

    /// Takes the bytes from the media file that the store keeps under `key`.
    pub(crate) fn use_stored(&self, key: String) {
        self.0.lock().whole = Whole::Stored(key);
        self.0.arrived.notify_all();
    }

    pub(crate) fn fail(&self, reason: &str) {
        self.0.fail(reason);
    }

    pub(crate) fn feed(&self) -> StreamFeed {
        StreamFeed(Arc::downgrade(&self.0))
    }

    // The file is read on the thread of the player and without the lock, for the client
    // takes the lock in its frame.
    fn load_whole(&self) {
        let mut state = self.0.lock();
        let Whole::Stored(key) = &mut state.whole else {
            return;
        };
        let key = std::mem::take(key);
        drop(state);
        let loaded = load_media(&key);
        let mut state = self.0.lock();
        match loaded {
            Ok(Some(bytes)) if bytes.len() as u64 == self.0.size => {
                state.whole = Whole::Loaded(bytes.into());
            }
            _ => state.failure = Some("the stored file is damaged".to_owned()),
        }
        self.0.arrived.notify_all();
    }
}

impl StreamFeed {
    pub(crate) fn is_read(&self) -> bool {
        self.0.strong_count() > 0
    }

    /// The part that the player needs next and that is neither here nor `on_the_way`.
    pub(crate) fn wanted(&self, on_the_way: impl Fn(u64) -> bool) -> Option<u64> {
        let shared = self.0.upgrade()?;
        let state = shared.lock();
        if state.failure.is_some() {
            return None;
        }
        let parts = shared.size.div_ceil(PART_BYTES);
        state
            .cursors
            .iter()
            .filter(|cursor| state.reads - cursor.last_read <= IDLE_AFTER)
            .filter_map(|cursor| {
                let window = cursor.window();
                let end = window.end.min(parts);
                let missing = (window.start..end)
                    .find(|part| !state.parts.contains_key(part) && !on_the_way(*part))?;
                Some((missing - window.start, missing))
            })
            .min()
            .map(|(_, part)| part)
    }

    pub(crate) fn size(&self) -> Option<u64> {
        Some(self.0.upgrade()?.size)
    }

    pub(crate) fn deliver(&self, part: u64, bytes: Vec<u8>) {
        let Some(shared) = self.0.upgrade() else {
            return;
        };
        let bytes = Arc::from(bytes);
        let mut state = shared.lock();
        state.parts.insert(part, bytes);
        state.forget_far_parts();
        drop(state);
        shared.arrived.notify_all();
    }

    pub(crate) fn fail(&self, reason: &str) {
        if let Some(shared) = self.0.upgrade() {
            shared.fail(reason);
        }
    }
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn fail(&self, reason: &str) {
        self.lock().failure = Some(reason.to_owned());
        self.arrived.notify_all();
    }
}

impl State {
    fn answers(&self, part: u64) -> bool {
        self.failure.is_some()
            || self.parts.contains_key(&part)
            || matches!(self.whole, Whole::Loaded(_))
    }

    // A read within one part of the place where a cursor stands belongs to that cursor.
    fn follow(&mut self, offset: u64) {
        self.reads += 1;
        let near = self
            .cursors
            .iter_mut()
            .find(|cursor| cursor.next.abs_diff(offset) <= PART_BYTES);
        if let Some(cursor) = near {
            cursor.next = offset;
            cursor.last_read = self.reads;
            return;
        }
        if self.cursors.len() == MOST_CURSORS
            && let Some(oldest) = (0..MOST_CURSORS).min_by_key(|&at| self.cursors[at].last_read)
        {
            self.cursors.swap_remove(oldest);
        }
        self.cursors.push(Cursor {
            next: offset,
            in_a_row: 0,
            last_read: self.reads,
        });
    }

    fn advance(&mut self, offset: u64, len: u64) {
        if let Some(cursor) = self.cursors.iter_mut().find(|cursor| cursor.next == offset) {
            cursor.next += len;
            cursor.in_a_row += len;
        }
    }

    fn forget_far_parts(&mut self) {
        while self.parts.len() > MOST_PARTS
            && let Some(far) = self
                .parts
                .keys()
                .copied()
                .max_by_key(|&part| self.distance(part))
        {
            self.parts.remove(&far);
        }
    }

    fn distance(&self, part: u64) -> u64 {
        self.cursors
            .iter()
            .map(|cursor| {
                let at = cursor.next / PART_BYTES;
                if part >= at {
                    part - at
                } else {
                    (at - part) * (MOST_AHEAD / PART_BYTES / KEPT_BEHIND)
                }
            })
            .min()
            .unwrap_or(0)
    }
}

impl Cursor {
    fn window(&self) -> std::ops::Range<u64> {
        let ahead = (FIRST_AHEAD + 2 * self.in_a_row).min(MOST_AHEAD);
        self.next / PART_BYTES..(self.next + ahead).div_ceil(PART_BYTES)
    }
}
