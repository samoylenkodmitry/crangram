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

    let report = app.client.storage_scan().measure();
    assert_eq!(report.chats[0].chat, CHAT);
    assert_eq!(
        report.chats[0].bytes,
        (PHOTOS as usize * PHOTO_BYTES) as u64
    );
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
fn a_photo_over_the_selected_limit_waits_for_the_exact_variant() {
    use crangram_client::{AutoDownloadRuleSet, ClientCommand, NetworkKind, PhotoStill};
    let mut app = SignedIn::new(answer);
    app.client.dispatch(ClientCommand::SaveAutoDownloadRules {
        network: NetworkKind::WiFi,
        rules: AutoDownloadRuleSet {
            photo_size_max: 0,
            ..AutoDownloadRuleSet::default_wifi()
        },
    });
    assert!(
        app.tick_until(|client| client.snapshot_ref().active_messages.len() == PHOTOS as usize)
    );
    let first = |client: &TelegramClient| {
        client
            .snapshot_ref()
            .active_messages
            .iter()
            .find(|row| row.id == 1)
            .and_then(|row| match &row.attachment {
                Some(MessageAttachment::Photo { still, .. }) => Some(*still),
                _ => None,
            })
    };
    let deferred = Some(PhotoStill::Deferred {
        photo_id: 1,
        size: Some(PHOTO_BYTES as u64),
    });
    assert_eq!(first(&app.client), deferred);
    app.client.dispatch(ClientCommand::DownloadPhoto {
        chat: CHAT,
        message_id: 1,
        photo_id: 2,
    });
    assert_eq!(first(&app.client), deferred);
    app.client.dispatch(ClientCommand::DownloadPhoto {
        chat: CHAT,
        message_id: 1,
        photo_id: 1,
    });
    assert!(app.tick_until(|client| first(client) == Some(PhotoStill::Original)));
    assert_eq!(shown_photos(&app.client), 1);
}

#[test]
fn a_truncated_original_offers_retry_instead_of_export() {
    use crangram_client::{ClientCommand, PhotoStill};
    let mut first = true;
    let mut app = SignedIn::new(move |query| {
        if calls::<functions::messages::GetHistory>(query) {
            return Reply::Result(history(&[(1, photo(1, PHOTO_BYTES))]));
        }
        if first && file_part(query).is_some() {
            first = false;
            return file(vec![1, 2, 3]);
        }
        answer(query)
    });
    assert!(app.tick_until(
        |client| client.snapshot_ref().active_messages.iter().any(|row| {
            matches!(
                &row.attachment,
                Some(MessageAttachment::Photo {
                    still: PhotoStill::Deferred { photo_id: 1, .. },
                    ..
                })
            ) && row
                .attachment
                .as_ref()
                .and_then(MessageAttachment::original_photo)
                .is_none()
        })
    ));
    app.client.dispatch(ClientCommand::DownloadPhoto {
        chat: CHAT,
        message_id: 1,
        photo_id: 1,
    });
    assert!(app.tick_until(|client| shown_photos(client) == 1));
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

fn gallery_app() -> SignedIn {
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
    app
}

#[test]
fn an_available_photo_can_be_exported_but_a_protected_photo_cannot() {
    use crangram_client::ClientCommand;
    let mut app = gallery_app();
    for (id, allowed) in [(2, false), (1, true)] {
        app.client.dispatch(ClientCommand::RequestExportMedia {
            chat: CHAT,
            message_id: id,
        });
        app.client.tick();
        assert_eq!(app.client.snapshot_ref().pending_export.is_some(), allowed);
    }
}

#[test]
fn a_photo_in_the_picker_loses_access_after_its_message_is_deleted() {
    use crangram_client::ClientCommand;
    use crangram_tl::{
        TlSerialize,
        api::{enums, types},
    };
    let mut app = gallery_app();
    app.client.dispatch(ClientCommand::RequestExportMedia {
        chat: CHAT,
        message_id: 1,
    });
    app.client.tick();
    let retained = app
        .client
        .snapshot_ref()
        .pending_export
        .clone()
        .expect("photo for Save");
    app.client.dispatch(ClientCommand::ClearPendingExport);
    app.client.tick();
    assert!(app.client.can_export(&retained));
    app.deliver(
        types::UpdateShort {
            update: enums::Update::DeleteMessages(types::UpdateDeleteMessages {
                messages: vec![1],
                pts: 1,
                pts_count: 1,
            }),
            date: 1,
        }
        .to_bytes(),
    );
    assert!(!app.client.can_export(&retained));
}

#[test]
fn gallery_requires_the_current_original_and_conversation_at_handoff() {
    use crangram_client::{
        ClientCommand, DiscussionTarget,
        model::{ExportContent, GalleryPhoto, PhotoDestination},
    };
    let mut app = gallery_app();
    let source = GalleryPhoto {
        chat: CHAT,
        message_id: 1,
        discussion: None,
        original: photo_bytes(1).into(),
    };
    let protected = GalleryPhoto {
        message_id: 2,
        original: photo_bytes(2).into(),
        ..source
    };
    let stale = GalleryPhoto {
        original: photo_bytes(3).into(),
        ..source
    };
    let thread = GalleryPhoto {
        discussion: Some(DiscussionTarget {
            channel_id: 8,
            post_id: Some(1),
        }),
        ..source.clone()
    };
    for destination in [PhotoDestination::Save, PhotoDestination::Share] {
        for photo in [&protected, &stale, &thread] {
            app.client.dispatch(ClientCommand::RequestGalleryPhoto(
                photo.clone(),
                destination,
            ));
            app.client.tick();
            assert!(app.client.snapshot_ref().pending_export.is_none());
        }
        app.client.dispatch(ClientCommand::RequestGalleryPhoto(
            source.clone(),
            destination,
        ));
        app.client.tick();
        let export = app
            .client
            .snapshot_ref()
            .pending_export
            .as_ref()
            .expect("current photo");
        assert_eq!(
            export.content,
            ExportContent::Gallery(source.clone(), destination)
        );
        app.client.dispatch(ClientCommand::ClearPendingExport);
        app.client.tick();
    }
    app.client.dispatch(ClientCommand::SelectForumTopic {
        chat: CHAT,
        topic_id: Some(42),
    });
    app.client.tick();
    assert!(!app.client.can_export_photo(&source));
    app.client.dispatch(ClientCommand::OpenChat(None));
    app.client.tick();
    assert!(!app.client.can_export_photo(&source));
    app.client.dispatch(ClientCommand::RequestGalleryPhoto(
        source,
        PhotoDestination::Share,
    ));
    app.client.tick();
    assert!(app.client.snapshot_ref().pending_export.is_none());
}
