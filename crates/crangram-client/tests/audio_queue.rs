//! Integration tests for persistent audio queue, shuffle, repeat, and secret-chat filtering (`C04`).

use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};

use crangram_client::{
    AudioQueueState, AudioQueueTrack, AudioRepeatMode, AudioStepTrigger, ChatId,
    clear_audio_queue_storage, load_audio_queue, save_audio_queue,
};
use cranpose_services::{
    BlobStore, BlobStoreError, clear_platform_blob_store, set_platform_blob_store,
};

#[derive(Default)]
struct MemoryBlobs {
    entries: Mutex<BTreeMap<(String, String), Vec<u8>>>,
}

impl BlobStore for MemoryBlobs {
    fn read(&self, namespace: &str, key: &str) -> Result<Option<Vec<u8>>, BlobStoreError> {
        let map = self.entries.lock().expect("blobs lock");
        Ok(map.get(&(namespace.to_owned(), key.to_owned())).cloned())
    }

    fn write(&self, namespace: &str, key: &str, data: &[u8]) -> Result<(), BlobStoreError> {
        let mut map = self.entries.lock().expect("blobs lock");
        map.insert((namespace.to_owned(), key.to_owned()), data.to_vec());
        Ok(())
    }

    fn remove(&self, namespace: &str, key: &str) -> Result<(), BlobStoreError> {
        let mut map = self.entries.lock().expect("blobs lock");
        map.remove(&(namespace.to_owned(), key.to_owned()));
        Ok(())
    }

    fn list_keys(&self, namespace: &str) -> Result<Vec<String>, BlobStoreError> {
        let map = self.entries.lock().expect("blobs lock");
        Ok(map
            .keys()
            .filter(|(ns, _)| ns == namespace)
            .map(|(_, k)| k.clone())
            .collect())
    }
}

struct BlobGuard;
impl Drop for BlobGuard {
    fn drop(&mut self) {
        clear_platform_blob_store();
    }
}

fn track(chat: ChatId, id: i64, title: &str) -> AudioQueueTrack {
    AudioQueueTrack {
        chat,
        message_id: id,
        title: title.to_owned(),
        performer: Some("CranArtist".to_owned()),
        mime_type: "audio/mpeg".to_owned(),
        size_bytes: 120_000,
        duration_secs: 180,
    }
}

#[test]
fn audio_queue_persists_shuffle_repeat_and_omits_secret_chats() {
    set_platform_blob_store(Arc::new(MemoryBlobs::default()));
    let _guard = BlobGuard;
    let account = 99_001;
    let channel = ChatId::Channel(500);
    let secret = ChatId::Secret(77);

    let mut queue = AudioQueueState::default();
    queue.load_playlist(
        vec![
            track(channel, 10, "Track One"),
            track(secret, 11, "Secret Track"),
            track(channel, 12, "Track Two"),
            track(channel, 13, "Track Three"),
        ],
        channel,
        12,
        42,
    );
    queue.toggle_shuffle(42);
    queue.cycle_repeat(); // All
    assert_eq!(queue.repeat, AudioRepeatMode::All);
    assert!(queue.shuffle);
    assert_eq!(queue.current().expect("current").message_id, 12);

    save_audio_queue(account, &queue);
    let restored = load_audio_queue(account);
    assert!(restored.shuffle);
    assert_eq!(restored.repeat, AudioRepeatMode::All);
    assert_eq!(
        restored.tracks.len(),
        3,
        "secret chat tracks must never be persisted to disk"
    );
    assert_eq!(restored.current().expect("restored current").message_id, 12);

    // Repeat::One stays on same track on AutoEnd, advances on Manual.
    let mut seq = AudioQueueState::default();
    seq.load_playlist(
        vec![track(channel, 1, "A"), track(channel, 2, "B")],
        channel,
        1,
        1,
    );
    seq.cycle_repeat(); // All
    seq.cycle_repeat(); // One
    assert_eq!(seq.repeat, AudioRepeatMode::One);
    assert_eq!(
        seq.step_next(AudioStepTrigger::AutoEnd)
            .expect("repeat one")
            .message_id,
        1
    );
    assert_eq!(
        seq.step_next(AudioStepTrigger::Manual)
            .expect("manual next")
            .message_id,
        2
    );

    // Repeat::Off stops at end of queue.
    seq.cycle_repeat(); // Off
    assert_eq!(seq.step_next(AudioStepTrigger::AutoEnd), None);
    assert_eq!(seq.step_previous().expect("prev").message_id, 1);

    clear_audio_queue_storage(account);
    assert!(load_audio_queue(account).tracks.is_empty());
}
