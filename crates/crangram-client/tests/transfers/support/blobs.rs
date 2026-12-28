//! A store in memory.

use std::{
    collections::HashMap,
    sync::{Mutex, MutexGuard, PoisonError},
};

use cranpose_services::{BlobStore, BlobStoreError};

/// A store in memory that tells a write with a flush from a cached one.
#[derive(Default)]
pub(crate) struct Blobs {
    pub(crate) kept: Mutex<HashMap<String, Vec<u8>>>,
    pub(crate) flushed: Mutex<Vec<String>>,
}

impl BlobStore for Blobs {
    fn read(&self, _: &str, key: &str) -> Result<Option<Vec<u8>>, BlobStoreError> {
        Ok(lock(&self.kept).get(key).cloned())
    }

    fn write(&self, namespace: &str, key: &str, data: &[u8]) -> Result<(), BlobStoreError> {
        lock(&self.flushed).push(key.to_owned());
        self.write_cached(namespace, key, data)
    }

    fn write_cached(&self, _: &str, key: &str, data: &[u8]) -> Result<(), BlobStoreError> {
        lock(&self.kept).insert(key.to_owned(), data.to_vec());
        Ok(())
    }

    fn remove(&self, _: &str, key: &str) -> Result<(), BlobStoreError> {
        lock(&self.kept).remove(key);
        Ok(())
    }

    fn list_keys(&self, _: &str) -> Result<Vec<String>, BlobStoreError> {
        Ok(lock(&self.kept).keys().cloned().collect())
    }
}

pub(crate) fn lock<T>(shared: &Mutex<T>) -> MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}
