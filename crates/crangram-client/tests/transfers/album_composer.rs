//! End-to-end client tests for multi-photo/video album composition, reordering,
//! per-item Markdown captions, `messages.uploadMedia`, and `messages.sendMultiMedia` (`M01`).

use std::sync::{Arc, Mutex};

use crangram_client::{
    AlbumCaptionPosition, AlbumMoveDirection, AlbumSendSilence, AlbumSpoilerMode, ChatId,
    ClientCommand, MAX_ALBUM_ITEMS,
};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{enums, functions, types},
};

use crate::support::{CHAT, Reply, SignedIn};

struct SeenMultiMedia {
    silent: bool,
    invert_media: bool,
    items: Vec<(bool, String, bool, bool)>, // (is_photo, caption, has_bold, spoiler)
}

#[test]
fn album_uploads_reordered_photo_and_video_with_per_item_captions_and_options() {
    let seen = Arc::new(Mutex::new(None::<SeenMultiMedia>));
    let slot = Arc::clone(&seen);

    let mut app = SignedIn::new(move |data| {
        if functions::upload::SaveFilePart::from_bytes(data).is_ok()
            || functions::upload::SaveBigFilePart::from_bytes(data).is_ok()
        {
            return Reply::Result(true.to_bytes());
        }
        if let Ok(req) = functions::messages::UploadMedia::from_bytes(data) {
            return match req.media {
                enums::InputMedia::UploadedPhoto(p) => Reply::Result(
                    enums::MessageMedia::Photo(types::MessageMediaPhoto {
                        spoiler: p.spoiler,
                        live_photo: false,
                        photo: Some(enums::Photo::Photo(Box::new(types::Photo {
                            has_stickers: false,
                            id: 1001,
                            access_hash: 2001,
                            file_reference: vec![1, 2, 3],
                            date: 1_760_000_000,
                            sizes: vec![],
                            video_sizes: None,
                            dc_id: 2,
                        }))),
                        ttl_seconds: None,
                        video: None,
                    })
                    .to_bytes(),
                ),
                enums::InputMedia::UploadedDocument(d) => Reply::Result(
                    enums::MessageMedia::Document(Box::new(types::MessageMediaDocument {
                        nopremium: false,
                        spoiler: d.spoiler,
                        video: true,
                        round: false,
                        voice: false,
                        document: Some(enums::Document::Document(Box::new(types::Document {
                            id: 1002,
                            access_hash: 2002,
                            file_reference: vec![4, 5, 6],
                            date: 1_760_000_000,
                            mime_type: d.mime_type,
                            size: 16,
                            thumbs: None,
                            video_thumbs: None,
                            dc_id: 2,
                            attributes: vec![],
                        }))),
                        alt_documents: None,
                        video_cover: None,
                        video_timestamp: None,
                        ttl_seconds: None,
                    }))
                    .to_bytes(),
                ),
                _ => Reply::Silence,
            };
        }
        if let Ok(req) = functions::messages::SendMultiMedia::from_bytes(data) {
            let items = req
                .multi_media
                .into_iter()
                .map(|m| {
                    let (is_photo, spoiler) = match m.media {
                        enums::InputMedia::Photo(p) => (true, p.spoiler),
                        enums::InputMedia::Document(d) => (false, d.spoiler),
                        _ => (false, false),
                    };
                    let has_bold = m.entities.as_ref().is_some_and(|ents| {
                        ents.iter()
                            .any(|e| matches!(e, enums::MessageEntity::Bold(_)))
                    });
                    (is_photo, m.message, has_bold, spoiler)
                })
                .collect();
            *slot.lock().expect("lock") = Some(SeenMultiMedia {
                silent: req.silent,
                invert_media: req.invert_media,
                items,
            });
            return Reply::Result(
                enums::Updates::Updates(Box::new(types::Updates {
                    updates: vec![],
                    users: vec![],
                    chats: vec![],
                    date: 1_760_000_010,
                    seq: 1,
                }))
                .to_bytes(),
            );
        }
        Reply::Silence
    });

    app.client
        .dispatch(ClientCommand::OpenAlbumComposer { chat: CHAT });
    app.client.dispatch(ClientCommand::AddAlbumItem {
        chat: CHAT,
        file_name: "sunset.jpg".into(),
        mime_type: "image/jpeg".into(),
        bytes: vec![0xFF, 0xD8, 0xFF, 0xD9],
        caption: String::new(),
        spoiler: AlbumSpoilerMode::Visible,
    });
    app.client.dispatch(ClientCommand::AddAlbumItem {
        chat: CHAT,
        file_name: "clip.mp4".into(),
        mime_type: "video/mp4".into(),
        bytes: vec![0, 0, 0, 24, b'f', b't', b'y', b'p'],
        caption: "Clip first".into(),
        spoiler: AlbumSpoilerMode::Visible,
    });
    app.client.tick();
    assert_eq!(app.client.snapshot().album_composer.items.len(), 2);
    let photo_id = app.client.snapshot().album_composer.items[0].id;
    let video_id = app.client.snapshot().album_composer.items[1].id;

    // Move video up to slot #1, set bold caption + spoiler on photo (#2), set Above + Silent.
    app.client.dispatch(ClientCommand::MoveAlbumItem {
        item_id: video_id,
        direction: AlbumMoveDirection::Up,
    });
    app.client.dispatch(ClientCommand::UpdateAlbumItemCaption {
        item_id: photo_id,
        caption: "**Sunset** view".into(),
    });
    app.client.dispatch(ClientCommand::SetAlbumItemSpoiler {
        item_id: photo_id,
        spoiler: AlbumSpoilerMode::Spoiler,
    });
    app.client.dispatch(ClientCommand::SetAlbumCaptionPosition(
        AlbumCaptionPosition::Above,
    ));
    app.client
        .dispatch(ClientCommand::SetAlbumSendSilence(AlbumSendSilence::Silent));
    app.client.dispatch(ClientCommand::SendAlbum);
    app.client.tick();

    assert!(app.tick_until(
        |c| !c.snapshot().album_composer.sending && c.snapshot().album_composer.chat.is_none()
    ));
    let captured = seen
        .lock()
        .expect("lock")
        .take()
        .expect("sendMultiMedia sent");
    assert!(captured.silent);
    assert!(captured.invert_media);
    assert_eq!(captured.items.len(), 2);
    // Slot 0: Video ("Clip first")
    assert_eq!(
        captured.items[0],
        (false, "Clip first".into(), false, false)
    );
    // Slot 1: Photo ("Sunset view" with Bold entity + Spoiler)
    assert_eq!(captured.items[1], (true, "Sunset view".into(), true, true));
}

#[test]
fn album_rejects_secret_chat_unsupported_mime_and_item_limit() {
    let mut app = SignedIn::new(|_| Reply::Silence);

    app.client.dispatch(ClientCommand::OpenAlbumComposer {
        chat: ChatId::Secret(99),
    });
    app.client.tick();
    assert!(app.client.snapshot().album_composer.chat.is_none());
    assert!(
        app.client
            .snapshot()
            .album_composer
            .error
            .as_deref()
            .is_some_and(|e| e.contains("secret"))
    );

    app.client
        .dispatch(ClientCommand::OpenAlbumComposer { chat: CHAT });
    app.client.dispatch(ClientCommand::AddAlbumItem {
        chat: CHAT,
        file_name: "notes.pdf".into(),
        mime_type: "application/pdf".into(),
        bytes: vec![1, 2, 3],
        caption: String::new(),
        spoiler: AlbumSpoilerMode::Visible,
    });
    app.client.tick();
    assert!(app.client.snapshot().album_composer.items.is_empty());
    assert!(app.client.snapshot().album_composer.error.is_some());

    for i in 0..=MAX_ALBUM_ITEMS {
        app.client.dispatch(ClientCommand::AddAlbumItem {
            chat: CHAT,
            file_name: format!("p{i}.jpg"),
            mime_type: "image/jpeg".into(),
            bytes: vec![0xFF, 0xD8],
            caption: String::new(),
            spoiler: AlbumSpoilerMode::Visible,
        });
    }
    app.client.tick();
    assert_eq!(
        app.client.snapshot().album_composer.items.len(),
        MAX_ALBUM_ITEMS
    );
    assert!(
        app.client
            .snapshot()
            .album_composer
            .error
            .as_deref()
            .is_some_and(|e| e.contains("10"))
    );
}
