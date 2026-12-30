//! A draft and its cloud acknowledgement share one account-scoped write.

use std::{collections::HashMap, hash::Hash};

use super::{ClientError, MAX_STORED_ITEMS, SliceReader};

/// Last Telegram update and the status of a local edit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct DraftSync {
    pub(crate) date: Option<i32>,
    pub(crate) pending: bool,
}

#[derive(Default)]
pub(crate) struct DraftCache<K> {
    pub(crate) texts: HashMap<K, String>,
    pub(crate) sync: HashMap<K, DraftSync>,
}

impl<K: Eq + Hash> DraftCache<K> {
    pub(crate) fn get(&self, key: &K) -> Option<&String> {
        self.texts.get(key)
    }

    pub(crate) fn pending_clear(&self, key: &K) -> bool {
        self.sync.get(key).is_some_and(|state| state.pending) && !self.texts.contains_key(key)
    }

    pub(crate) fn clear(&mut self) {
        self.texts.clear();
        self.sync.clear();
    }

    pub(crate) fn checkpoint(&mut self, key: K, state: DraftSync) {
        if state.pending || self.texts.contains_key(&key) {
            self.sync.insert(key, state);
        } else {
            self.sync.remove(&key);
        }
    }
}

// Older CGDR and CGTD readers stop after the last text. Keep that prefix
// unchanged so they can still open every local draft.
const SYNC_MAGIC: [u8; 4] = *b"CGDS";

pub(super) fn write_sync<K>(
    out: &mut Vec<u8>,
    sync: &HashMap<K, DraftSync>,
    write_key: impl Fn(&mut Vec<u8>, &K),
) -> Result<(), ClientError> {
    if sync.is_empty() {
        return Ok(());
    }
    if sync.len() > MAX_STORED_ITEMS {
        return Err(ClientError::InvalidState("too many draft states"));
    }
    let count = u32::try_from(sync.len())
        .map_err(|_| ClientError::InvalidState("draft state count overflow"))?;
    out.extend_from_slice(&SYNC_MAGIC);
    out.extend_from_slice(&count.to_le_bytes());
    for (target, state) in sync {
        write_key(out, target);
        out.push(u8::from(state.pending));
        out.push(u8::from(state.date.is_some()));
        if let Some(date) = state.date {
            out.extend_from_slice(&date.to_le_bytes());
        }
    }
    Ok(())
}

pub(super) fn read_sync<K: Eq + Hash>(
    r: &mut SliceReader<'_>,
    read_key: impl Fn(&mut SliceReader<'_>) -> Result<K, ClientError>,
) -> Result<HashMap<K, DraftSync>, ClientError> {
    if r.remaining() == 0 {
        return Ok(HashMap::new());
    }
    if r.fixed::<4>()? != SYNC_MAGIC {
        return Err(ClientError::InvalidState("invalid draft state record"));
    }
    let count = usize::try_from(r.u32()?)
        .map_err(|_| ClientError::InvalidState("draft state count overflow"))?;
    if count > MAX_STORED_ITEMS {
        return Err(ClientError::InvalidState("too many draft states"));
    }
    let mut sync = HashMap::with_capacity(count);
    for _ in 0..count {
        let key = read_key(r)?;
        let pending = r.bool_u8()?;
        let date = r.bool_u8()?.then(|| r.i32()).transpose()?;
        sync.insert(key, DraftSync { date, pending });
    }
    Ok(sync)
}
