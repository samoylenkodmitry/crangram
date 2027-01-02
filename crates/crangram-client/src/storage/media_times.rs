//! When each cached file was last used, for the rules that say how long files stay.
//!
//! The index of an account names all its files. A list that scrolls loads dozens of files a
//! second, so their times wait in memory and go to the index together.

use std::{
    collections::{BTreeMap, HashMap},
    sync::{Mutex, MutexGuard, PoisonError},
};

use cranpose_services::{blob_store, unix_time_ms};

use super::{
    ClientError, MAX_STORED_ITEMS, STORE_NAMESPACE, SliceReader, scoped_key_for_active,
    write_string,
};

pub(super) const KEY: &str = "cache_timestamps_v1";
const MAGIC: [u8; 4] = *b"CGMT";
const VERSION: u8 = 1;

// The changes that the stored indexes do not have yet.
struct Unsaved {
    since_ms: Option<u64>,
    // By index, then by file. `None` is a file that is gone.
    indexes: BTreeMap<String, HashMap<String, Option<u64>>>,
}

static UNSAVED: Mutex<Unsaved> = Mutex::new(Unsaved {
    since_ms: None,
    indexes: BTreeMap::new(),
});

fn unsaved() -> MutexGuard<'static, Unsaved> {
    UNSAVED.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Notes that the active account used `file` at `unix_secs`.
pub(super) fn record(file: &str, unix_secs: u64) {
    change(file, Some(unix_secs));
}

/// Notes that `file` is gone.
pub(super) fn forget(file: &str) {
    change(file, None);
}

fn change(file: &str, used: Option<u64>) {
    let index = scoped_key_for_active(KEY);
    let mut unsaved = unsaved();
    unsaved.since_ms.get_or_insert_with(unix_time_ms);
    let changes = unsaved.indexes.entry(index).or_default();
    changes.insert(file.to_owned(), used);
}

/// When the oldest change came that the stored indexes do not have.
pub(crate) fn unsaved_since_ms() -> Option<u64> {
    unsaved().since_ms
}

/// Stores the changes that wait in memory.
pub(crate) fn save_unsaved() {
    let indexes: Vec<String> = {
        let mut unsaved = unsaved();
        unsaved.since_ms = None;
        unsaved.indexes.keys().cloned().collect()
    };
    for index in indexes {
        if let Err(error) = read(&index) {
            log::warn!("failed to save when cached files were used: {error}");
        }
    }
}

/// Drops the changes that wait for `index`, as its account leaves this device.
pub(super) fn discard(index: &str) {
    unsaved().indexes.remove(index);
}

/// The times of the files in `index`. Stores the changes that waited for it.
pub(super) fn read(index: &str) -> Result<HashMap<String, u64>, ClientError> {
    let changes = unsaved().indexes.remove(index);
    let mut times = read_stored(index)?;
    let mut is_changed = false;
    for (file, used) in changes.into_iter().flatten() {
        is_changed |= match used {
            Some(unix_secs) => times.insert(file, unix_secs) != used,
            None => times.remove(&file).is_some(),
        };
    }
    if is_changed {
        save(index, &times);
    }
    Ok(times)
}

fn read_stored(index: &str) -> Result<HashMap<String, u64>, ClientError> {
    let Some(bytes) = blob_store().read(STORE_NAMESPACE, index)? else {
        return Ok(HashMap::new());
    };
    let mut r = SliceReader::new(&bytes);
    if r.fixed::<4>()? != MAGIC || r.u8()? != VERSION {
        return Err(ClientError::InvalidState("unknown media index"));
    }
    let count = r.u32()? as usize;
    if count > MAX_STORED_ITEMS {
        return Err(ClientError::InvalidState("too many media timestamps"));
    }
    let mut times = HashMap::with_capacity(count.min(256));
    for _ in 0..count {
        let file = r.string()?;
        times.insert(file, r.u64()?);
    }
    Ok(times)
}

/// Replaces `index`.
pub(super) fn save(index: &str, times: &HashMap<String, u64>) {
    let count = times.len().min(MAX_STORED_ITEMS);
    let mut out = Vec::with_capacity(9 + count * 32);
    out.extend_from_slice(&MAGIC);
    out.push(VERSION);
    #[expect(
        clippy::cast_possible_truncation,
        reason = "count is capped at MAX_STORED_ITEMS"
    )]
    out.extend_from_slice(&(count as u32).to_le_bytes());
    for (file, &unix_secs) in times.iter().take(count) {
        write_string(&mut out, file);
        out.extend_from_slice(&unix_secs.to_le_bytes());
    }
    let _ = blob_store().write_cached(STORE_NAMESPACE, index, &out);
}
