//! Photos of a chat travel from a data center to the screen and to the store.

mod support;

use std::{
    collections::HashMap,
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};

use crangram_client::{
    TelegramClient,
    model::{ChatId, ClientCommand, MessageAttachment},
    storage::{SessionRecord, load_media, media_blob_key, save_session},
};
use crangram_tl::{
    TlSerialize, TlWriter,
    api::{enums, functions, types},
};
use cranpose_services::{
    BlobStore, BlobStoreError, clear_platform_blob_store, clear_platform_sockets,
    set_platform_blob_store, set_platform_sockets,
};
use support::{AUTH_KEY, FakeDc, calls, file_part};

const CHAT: ChatId = ChatId::User(77);
const PHOTOS: i32 = 12;
const PHOTO_BYTES: usize = 300 << 10;

/// A store in memory that tells a write with a flush from a cached one.
#[derive(Default)]
struct Blobs {
    kept: Mutex<HashMap<String, Vec<u8>>>,
    flushed: Mutex<Vec<String>>,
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

fn lock<T>(shared: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

fn photo_bytes(id: i64) -> Vec<u8> {
    (0..PHOTO_BYTES)
        .map(|at| (at as i64 * 31 + id * 7) as u8)
        .collect()
}

fn history() -> Vec<u8> {
    let mut wire = TlWriter::new();
    wire.write_u32(types::messages::Messages::CONSTRUCTOR_ID);
    wire.write_u32(0x1cb5_c415);
    wire.write_i32(PHOTOS);
    for id in (1..=PHOTOS).rev() {
        write_photo_message(&mut wire, id);
    }
    for _ in 0..3 {
        wire.write_u32(0x1cb5_c415);
        wire.write_i32(0);
    }
    wire.into_bytes()
}

fn write_photo_message(wire: &mut TlWriter, id: i32) {
    wire.write_u32(types::Message::CONSTRUCTOR_ID);
    wire.write_u32(1 << 9);
    wire.write_u32(0);
    wire.write_i32(id);
    types::PeerUser { user_id: 77 }.serialize_boxed(wire);
    wire.write_i32(1_700_000_000 + id);
    wire.write_str("");
    types::MessageMediaPhoto {
        spoiler: false,
        live_photo: false,
        photo: Some(enums::Photo::Photo(Box::new(types::Photo {
            has_stickers: false,
            id: i64::from(id),
            access_hash: 1,
            file_reference: vec![1],
            date: 1_700_000_000,
            sizes: vec![enums::PhotoSize::PhotoSize(Box::new(types::PhotoSize {
                r#type: "x".to_owned(),
                w: 800,
                h: 600,
                size: PHOTO_BYTES as i32,
            }))],
            video_sizes: None,
            dc_id: 2,
        }))),
        ttl_seconds: None,
        video: None,
    }
    .serialize_boxed(wire);
}

fn answer(query: &[u8]) -> Option<Vec<u8>> {
    if calls::<functions::messages::GetHistory>(query) {
        return Some(history());
    }
    let (id, offset, limit) = file_part(query)?;
    let photo = photo_bytes(id);
    let end = photo.len().min(offset + limit);
    Some(
        types::upload::File {
            r#type: enums::storage::FileType::FileJpeg(types::storage::FileJpeg {}),
            mtime: 0,
            bytes: photo[offset.min(end)..end].to_vec(),
        }
        .to_bytes(),
    )
}

fn shown_photos(client: &TelegramClient) -> usize {
    client
        .snapshot_ref()
        .active_messages
        .iter()
        .filter(|message| {
            matches!(
                &message.attachment,
                Some(MessageAttachment::Photo { bytes: Some(bytes), .. })
                    if bytes.as_slice() == photo_bytes(message.id)
            )
        })
        .count()
}

#[test]
fn the_photos_of_a_chat_arrive_whole_and_are_kept_without_a_flush() {
    let blobs = Arc::new(Blobs::default());
    set_platform_blob_store(Arc::<Blobs>::clone(&blobs));
    set_platform_sockets(Arc::new(FakeDc::new(answer)));
    save_session(&SessionRecord {
        api_id: 1,
        api_hash: "hash".to_owned(),
        auth_key: Some(AUTH_KEY),
        user_id: Some(5),
        ..SessionRecord::default()
    })
    .expect("a session");

    let mut client = TelegramClient::new();
    let start = Instant::now();
    client.tick();
    client.tick();
    client.dispatch(ClientCommand::OpenChat(Some(CHAT)));
    while shown_photos(&client) < PHOTOS as usize && start.elapsed() < Duration::from_secs(10) {
        client.tick();
    }

    assert_eq!(shown_photos(&client), PHOTOS as usize);
    for id in 1..=i64::from(PHOTOS) {
        let key = format!("photo_{}_{id}_{id}_x", CHAT.stable_key());
        assert_eq!(load_media(&key).ok().flatten(), Some(photo_bytes(id)));
        assert!(
            !lock(&blobs.flushed).contains(&media_blob_key(&key)),
            "photo {id} waited for the disk"
        );
    }
    clear_platform_sockets();
    clear_platform_blob_store();
}
