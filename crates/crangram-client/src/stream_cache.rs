//! The pieces of streamed files that stay on the disk up to a limit.

use std::{
    collections::BTreeSet,
    sync::{Mutex, MutexGuard, PoisonError},
};

use cranpose_services::blob_store;

const NAMESPACE: &str = "crangram-stream";
const ORDER_KEY: &str = "order";
// A piece has one mebibyte at most, so this is half a gibibyte.
const MOST_PIECES: usize = 512;

/// The streamed files on the disk. Only the threads of players read and write pieces.
#[derive(Default)]
pub(crate) struct StreamCache(Mutex<Option<Shelf>>);

// The file that a player opened last stands at the end.
struct Shelf(Vec<StoredFile>);

struct StoredFile {
    key: String,
    pieces: BTreeSet<u64>,
}

impl StreamCache {
    /// Marks the file as the one in use and returns the numbers of its pieces.
    pub(crate) fn open(&self, key: &str) -> BTreeSet<u64> {
        let mut shelf = self.lock();
        let shelf = shelf.get_or_insert_with(Shelf::from_store);
        let at = shelf.0.iter().position(|file| file.key == key);
        let file = at.map_or_else(
            || StoredFile {
                key: key.to_owned(),
                pieces: BTreeSet::new(),
            },
            |at| shelf.0.remove(at),
        );
        let pieces = file.pieces.clone();
        shelf.0.push(file);
        shelf.save_order();
        pieces
    }

    pub(crate) fn load(&self, key: &str, piece: u64) -> Option<Vec<u8>> {
        let read = blob_store().read(NAMESPACE, &piece_key(key, piece));
        read.unwrap_or_else(|error| {
            log::warn!("cannot read a piece of a streamed file: {error}");
            None
        })
    }

    /// Keeps a piece and drops the oldest ones above the limit. It returns whether the disk took
    /// the piece.
    pub(crate) fn save(&self, key: &str, piece: u64, bytes: &[u8]) -> bool {
        let mut shelf = self.lock();
        let shelf = shelf.get_or_insert_with(Shelf::from_store);
        if let Err(error) = blob_store().write_cached(NAMESPACE, &piece_key(key, piece), bytes) {
            log::warn!("cannot keep a piece of a streamed file: {error}");
            return false;
        }
        match shelf.0.iter_mut().find(|file| file.key == key) {
            Some(file) => {
                file.pieces.insert(piece);
            }
            None => shelf.0.push(StoredFile {
                key: key.to_owned(),
                pieces: BTreeSet::from([piece]),
            }),
        }
        shelf.shrink();
        true
    }

    pub(crate) fn clear(&self) {
        let mut shelf = self.lock();
        let store = blob_store();
        for key in store.list_keys(NAMESPACE).unwrap_or_default() {
            if let Err(error) = store.remove(NAMESPACE, &key) {
                log::warn!("cannot remove a piece of a streamed file: {error}");
            }
        }
        *shelf = None;
    }

    fn lock(&self) -> MutexGuard<'_, Option<Shelf>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Shelf {
    // A file that the order does not name counts as the oldest.
    fn from_store() -> Self {
        let store = blob_store();
        let mut files: Vec<StoredFile> = Vec::new();
        for name in store.list_keys(NAMESPACE).unwrap_or_default() {
            let Some((key, piece)) = name.rsplit_once('_') else {
                continue;
            };
            let Ok(piece) = piece.parse() else {
                continue;
            };
            match files.iter_mut().find(|file| file.key == key) {
                Some(file) => {
                    file.pieces.insert(piece);
                }
                None => files.push(StoredFile {
                    key: key.to_owned(),
                    pieces: BTreeSet::from([piece]),
                }),
            }
        }
        let order = store.read(NAMESPACE, ORDER_KEY).ok().flatten();
        let order = String::from_utf8(order.unwrap_or_default()).unwrap_or_default();
        let order: Vec<&str> = order.lines().collect();
        files.sort_by_key(|file| order.iter().position(|key| *key == file.key));
        Self(files)
    }

    fn save_order(&self) {
        let keys: Vec<_> = self.0.iter().map(|file| file.key.as_str()).collect();
        let order = keys.join("\n");
        if let Err(error) = blob_store().write_cached(NAMESPACE, ORDER_KEY, order.as_bytes()) {
            log::warn!("cannot keep the order of the streamed files: {error}");
        }
    }

    fn shrink(&mut self) {
        let mut count: usize = self.0.iter().map(|file| file.pieces.len()).sum();
        while count > MOST_PIECES
            && let Some(oldest) = self.0.first_mut()
        {
            if let Some(piece) = oldest.pieces.pop_first() {
                count -= 1;
                if let Err(error) = blob_store().remove(NAMESPACE, &piece_key(&oldest.key, piece)) {
                    log::warn!("cannot remove a piece of a streamed file: {error}");
                }
            }
            if oldest.pieces.is_empty() {
                self.0.remove(0);
            }
        }
    }
}

fn piece_key(key: &str, piece: u64) -> String {
    format!("{key}_{piece}")
}
