//! A store in memory.

use std::{
    collections::HashMap,
    sync::{Mutex, MutexGuard, PoisonError},
};

use cranpose_services::{BlobStore, BlobStoreError};

/// A store in memory that tells a write with a flush from a cached one.
#[derive(Default)]
pub(crate) struct Blobs {
    kept: Mutex<HashMap<(String, String), Vec<u8>>>,
    pub(crate) flushed: Mutex<Vec<String>>,
    pub(crate) unavailable_size: Mutex<Option<String>>,
    pub(crate) reads: Mutex<usize>,
}

impl BlobStore for Blobs {
    fn read(&self, namespace: &str, key: &str) -> Result<Option<Vec<u8>>, BlobStoreError> {
        *lock(&self.reads) += 1;
        Ok(lock(&self.kept).get(&name(namespace, key)).cloned())
    }

    fn stored_bytes(&self, namespace: &str, key: &str) -> Result<Option<u64>, BlobStoreError> {
        if lock(&self.unavailable_size).as_deref() == Some(key) {
            return Err(BlobStoreError::Unavailable);
        }
        Ok(lock(&self.kept)
            .get(&name(namespace, key))
            .map(|data| data.len() as u64))
    }

    fn write(&self, namespace: &str, key: &str, data: &[u8]) -> Result<(), BlobStoreError> {
        lock(&self.flushed).push(key.to_owned());
        self.write_cached(namespace, key, data)
    }

    fn write_cached(&self, namespace: &str, key: &str, data: &[u8]) -> Result<(), BlobStoreError> {
        lock(&self.kept).insert(name(namespace, key), data.to_vec());
        Ok(())
    }

    fn remove(&self, namespace: &str, key: &str) -> Result<(), BlobStoreError> {
        lock(&self.kept).remove(&name(namespace, key));
        Ok(())
    }

    fn list_keys(&self, namespace: &str) -> Result<Vec<String>, BlobStoreError> {
        let kept = lock(&self.kept);
        let keys = kept.keys().filter(|(space, _)| space == namespace);
        Ok(keys.map(|(_, key)| key.clone()).collect())
    }
}

fn name(namespace: &str, key: &str) -> (String, String) {
    (namespace.to_owned(), key.to_owned())
}

pub(crate) fn lock<T>(shared: &Mutex<T>) -> MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}
