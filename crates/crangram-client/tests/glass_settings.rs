//! Keeps the glass and the look of the app in the store of the platform.

use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};

use crangram_client::storage;
use cranpose_services::{
    BlobStore, BlobStoreError, clear_platform_blob_store, set_platform_blob_store,
};

#[derive(Default)]
struct MemoryStore(Mutex<BTreeMap<String, Vec<u8>>>);

impl BlobStore for MemoryStore {
    fn read(&self, _: &str, key: &str) -> Result<Option<Vec<u8>>, BlobStoreError> {
        Ok(self.0.lock().expect("read").get(key).cloned())
    }

    fn write(&self, _: &str, key: &str, data: &[u8]) -> Result<(), BlobStoreError> {
        let mut blobs = self.0.lock().expect("write");
        blobs.insert(key.into(), data.into());
        Ok(())
    }

    fn remove(&self, _: &str, key: &str) -> Result<(), BlobStoreError> {
        self.0.lock().expect("remove").remove(key);
        Ok(())
    }

    fn list_keys(&self, _: &str) -> Result<Vec<String>, BlobStoreError> {
        Ok(self.0.lock().expect("list").keys().cloned().collect())
    }
}

#[test]
fn the_store_returns_the_saved_glass_and_look_and_reports_a_damaged_record() {
    let store = Arc::new(MemoryStore::default());
    let shared: Arc<dyn BlobStore> = Arc::<MemoryStore>::clone(&store);
    set_platform_blob_store(shared);
    assert_eq!(storage::load_glass_tuning().expect("a new user"), None);
    store
        .write(storage::STORE_NAMESPACE, "glass", b"bars.bend = 35.298\n")
        .expect("the record of version 0.1.13");
    assert_eq!(storage::load_glass_tuning().expect("another meaning"), None);
    storage::save_glass_tuning("bars.blur = 20.000\n").expect("save");
    storage::save_theme_override(Some(true)).expect("save the theme");
    assert_eq!(
        storage::load_glass_tuning().expect("load").as_deref(),
        Some("bars.blur = 20.000\n")
    );
    store
        .write(storage::STORE_NAMESPACE, storage::GLASS_KEY, &[0xff, 0xfe])
        .expect("damage the record");
    assert!(storage::load_glass_tuning().is_err());

    assert_eq!(storage::load_appearance().expect("a new user"), None);
    storage::save_appearance("backdrop = tiles\ntint = gold\n").expect("save the look");
    assert_eq!(
        storage::load_appearance()
            .expect("load the look")
            .as_deref(),
        Some("backdrop = tiles\ntint = gold\n")
    );
    clear_platform_blob_store();
}
