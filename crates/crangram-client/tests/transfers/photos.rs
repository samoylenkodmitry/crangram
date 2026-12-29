//! Photos of a chat travel from a data center to the screen and to the store.

use crangram_client::{
    TelegramClient,
    model::MessageAttachment,
    storage::{load_media, media_blob_key},
};
use crangram_tl::api::functions;

use crate::support::{CHAT, Reply, SignedIn, blobs::lock, calls, file, file_part, history, photo};

const PHOTOS: i32 = 12;
const PHOTO_BYTES: usize = 300 << 10;

fn photo_bytes(id: i64) -> Vec<u8> {
    (0..PHOTO_BYTES)
        .map(|at| (at as i64 * 31 + id * 7) as u8)
        .collect()
}

fn answer(query: &[u8]) -> Reply {
    if calls::<functions::messages::GetHistory>(query) {
        let photos: Vec<_> = (1..=PHOTOS)
            .rev()
            .map(|id| (id, photo(id, PHOTO_BYTES)))
            .collect();
        return Reply::Result(history(&photos));
    }
    let Some((id, offset, limit)) = file_part(query) else {
        return Reply::unknown();
    };
    let photo = photo_bytes(id);
    let end = photo.len().min(offset + limit);
    file(photo[offset.min(end)..end].to_vec())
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
    let mut app = SignedIn::new(answer);

    assert!(app.tick_until(|client| shown_photos(client) == PHOTOS as usize));

    for id in 1..=i64::from(PHOTOS) {
        let key = format!("photo_{}_{id}_{id}_x", CHAT.stable_key());
        assert_eq!(load_media(&key).ok().flatten(), Some(photo_bytes(id)));
        assert!(
            !lock(&app.blobs.flushed).contains(&media_blob_key(&key)),
            "photo {id} waited for the disk"
        );
    }
}

#[test]
fn an_export_requires_a_current_source_even_with_a_cached_file() {
    use crangram_client::{
        ChatId, ClientCommand,
        storage::{message_media_cache_key, save_media},
    };
    let mut app = SignedIn::new(|_| Reply::Silence);
    for chat in [CHAT, ChatId::Secret(6)] {
        let key = message_media_cache_key(chat, 44);
        save_media(&key, b"test file").expect("cache");
        app.client.dispatch(ClientCommand::RequestExportMedia {
            chat,
            message_id: 44,
        });
        app.client.tick();
        assert!(
            app.client.snapshot_ref().pending_export.is_none(),
            "A stale cache entry cannot authorize an export"
        );
    }
}

#[test]
fn an_available_photo_can_be_exported_but_a_protected_photo_cannot() {
    use crangram_client::ClientCommand;
    use crangram_tl::{
        TlDeserialize, TlSerialize,
        api::{enums, types},
    };
    let mut app = SignedIn::new(|data| {
        if calls::<functions::messages::GetHistory>(data) {
            let bytes = history(&[(2, photo(2, PHOTO_BYTES)), (1, photo(1, PHOTO_BYTES))]);
            let mut response = types::messages::Messages::from_bytes(&bytes).expect("history");
            if let enums::Message::Message(m) = &mut response.messages[0] {
                m.noforwards = true;
            }
            return Reply::Result(response.to_bytes());
        }
        answer(data)
    });
    assert!(app.tick_until(|client| shown_photos(client) == 2));
    for (id, allowed) in [(2, false), (1, true)] {
        app.client.dispatch(ClientCommand::RequestExportMedia {
            chat: CHAT,
            message_id: id,
        });
        app.client.tick();
        assert_eq!(app.client.snapshot_ref().pending_export.is_some(), allowed);
    }
}
