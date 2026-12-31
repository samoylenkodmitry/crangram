//! Live extended media updates in the in-memory Telegram connection.
use crangram_client::{ClientCommand, MediaStream, MessageAttachment, PaidPhoto, PaidPhotoState};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{enums, functions::messages, types},
};

use super::support::{
    Reply, SignedIn,
    cinema::{PART, film, film_message_of, read},
    file, file_part, history, photo,
};

fn full_item(user_id: i64, id: i32) -> enums::Update {
    enums::Update::MessageExtendedMedia(types::UpdateMessageExtendedMedia {
        peer: enums::Peer::User(types::PeerUser { user_id }),
        msg_id: id,
        extended_media: vec![enums::MessageExtendedMedia::MessageExtendedMedia(Box::new(
            types::MessageExtendedMedia {
                media: Box::new(photo(id, 128)),
            },
        ))],
    })
}

#[test]
fn full_item_only_replaces_the_matching_paid_preview() {
    let mut app = SignedIn::new(|query| {
        if messages::GetHistory::from_bytes(query).is_err() {
            return Reply::Silence;
        }
        let paid = enums::MessageMedia::PaidMedia(types::MessageMediaPaidMedia {
            stars_amount: 17,
            extended_media: vec![enums::MessageExtendedMedia::Preview(Box::new(
                types::MessageExtendedMediaPreview {
                    w: None,
                    h: None,
                    thumb: None,
                    video_duration: None,
                },
            ))],
        });
        Reply::Result(history(&[
            (7, paid),
            (8, enums::MessageMedia::Empty(types::MessageMediaEmpty {})),
        ]))
    });
    assert!(app.tick_until(|c| c.snapshot_ref().active_messages.len() == 2));
    let event = |updates| {
        types::Updates {
            updates,
            users: vec![],
            chats: vec![],
            date: 1,
            seq: 0,
        }
        .to_bytes()
    };
    // A message in a different chat can have the same local ID.
    app.deliver(event(vec![full_item(78, 7), full_item(77, 8)]));
    let messages = &app.client.snapshot_ref().active_messages;
    let locked = messages.iter().find(|m| m.id == 7).expect("locked post");
    assert!(matches!(&locked.attachment,
        Some(MessageAttachment::PaidPreview { price, .. }) if price == "17 Stars"
    ));
    let order: Vec<_> = messages.iter().map(|m| m.id).collect();
    app.deliver(event(vec![full_item(77, 7)]));
    assert!(
        app.client
            .snapshot_ref()
            .active_messages
            .iter()
            .map(|m| m.id)
            .eq(order)
    );
    for message in &app.client.snapshot_ref().active_messages {
        if message.id == 7 {
            assert!(matches!(
                message.attachment,
                Some(MessageAttachment::Photo { .. })
            ));
            assert!(message.protected);
        } else {
            assert!(message.attachment.is_none());
        }
    }
}

fn preview(duration: Option<i32>, bytes: &[u8]) -> enums::MessageExtendedMedia {
    enums::MessageExtendedMedia::Preview(Box::new(types::MessageExtendedMediaPreview {
        w: Some(800),
        h: Some(600),
        video_duration: duration,
        thumb: Some(enums::PhotoSize::PhotoCachedSize(Box::new(
            types::PhotoCachedSize {
                r#type: "s".to_owned(),
                w: 40,
                h: 30,
                bytes: bytes.to_vec(),
            },
        ))),
    }))
}

#[test]
fn album_previews_refresh_in_order_and_reject_a_single_file_replacement() {
    let mut app = SignedIn::new(|query| {
        if messages::GetHistory::from_bytes(query).is_ok() {
            let post = enums::MessageMedia::PaidMedia(types::MessageMediaPaidMedia {
                stars_amount: 29,
                extended_media: vec![preview(None, &[1, 2]), preview(Some(65), &[])],
            });
            return Reply::Result(history(&[(9, post)]));
        }
        assert!(crangram_tl::api::functions::upload::GetFile::from_bytes(query).is_err());
        Reply::Silence
    });
    assert!(app.tick_until(|c| !c.snapshot_ref().active_messages.is_empty()));
    let check = |app: &SignedIn, expected: &[u8]| {
        let post = &app.client.snapshot_ref().active_messages[0];
        assert!(post.protected);
        let Some(MessageAttachment::PaidPreview { price, items }) = &post.attachment else {
            panic!("locked album")
        };
        assert_eq!(price, "29 Stars");
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].description, "Photo · 800 × 600");
        assert_eq!(items[0].thumbnail.as_deref(), Some(expected));
        assert_eq!(items[1].description, "Video · 1:05 · 800 × 600");
        assert!(items[1].thumbnail.is_none());
    };
    check(&app, &[1, 2]);
    let refresh = enums::Update::MessageExtendedMedia(types::UpdateMessageExtendedMedia {
        peer: enums::Peer::User(types::PeerUser { user_id: 77 }),
        msg_id: 9,
        extended_media: vec![preview(None, &[3, 4]), preview(Some(65), &[])],
    });
    app.deliver(
        types::Updates {
            updates: vec![refresh, full_item(77, 9)],
            users: vec![],
            chats: vec![],
            date: 1,
            seq: 0,
        }
        .to_bytes(),
    );
    check(&app, &[3, 4]);
}

#[test]
fn reconnect_checks_only_visible_stale_posts_in_one_request() {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    use crangram_client::{ClientCommand, ConnectionStatus};

    use super::{offline_composer::AfterReconnect, support::CHAT};
    let requests = Arc::new(AtomicUsize::new(0));
    let sent = Arc::clone(&requests);
    let mut app = SignedIn::new(move |q| {
        if messages::GetHistory::from_bytes(q).is_ok() {
            let post = enums::MessageMedia::PaidMedia(types::MessageMediaPaidMedia {
                stars_amount: 3,
                extended_media: vec![preview(None, &[])],
            });
            return Reply::Result(history(&[(7, post.clone()), (8, post.clone()), (9, post)]));
        }
        if messages::SetTyping::from_bytes(q).is_ok() {
            return Reply::Disconnect;
        }
        if let Ok(req) = messages::GetExtendedMedia::from_bytes(q) {
            assert!(matches!(req.peer, enums::InputPeer::User(u) if u.user_id == 77));
            if sent.fetch_add(1, Ordering::SeqCst) == 1 {
                assert_eq!(req.id, vec![9]);
                return Reply::Silence;
            }
            assert_eq!(req.id, vec![7, 9]);
            return Reply::Result(
                types::Updates {
                    updates: vec![full_item(77, 7)],
                    chats: vec![],
                    users: vec![],
                    date: 1,
                    seq: 0,
                }
                .to_bytes(),
            );
        }
        Reply::Silence
    });
    let visible = || ClientCommand::RefreshPaidPreviews {
        chat: CHAT,
        visible: vec![7, 7, 9, 123],
    };
    assert!(app.tick_until(|c| c.snapshot_ref().active_messages.len() == 3));
    app.client.dispatch(visible());
    app.client.dispatch(ClientCommand::SendTyping(CHAT));
    assert!(app.tick_until(|c| matches!(c.snapshot_ref().connection, ConnectionStatus::Error(_))));
    assert_eq!(requests.load(Ordering::SeqCst), 0);
    let clock = AfterReconnect::advance();
    assert!(app.tick_until(|c| c.snapshot_ref().connection.can_submit_message()));
    assert_eq!(app.client.snapshot_ref().stale_paid_previews.len(), 3);
    app.client.dispatch(visible());
    app.client.dispatch(visible());
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .active_messages
            .iter()
            .any(|m| m.id == 7 && matches!(m.attachment, Some(MessageAttachment::Photo { .. })))
    }));
    app.client.dispatch(visible());
    app.client.tick();
    assert_eq!(requests.load(Ordering::SeqCst), 1);
    let stale = &app.client.snapshot_ref().stale_paid_previews;
    assert!(stale.contains(&8) && stale.contains(&9) && !stale.contains(&7));
    // A passive update after reconnect supersedes the cached preview before it scrolls into view.
    let update = enums::Update::MessageExtendedMedia(types::UpdateMessageExtendedMedia {
        peer: enums::Peer::User(types::PeerUser { user_id: 77 }),
        msg_id: 8,
        extended_media: vec![preview(Some(45), &[])],
    });
    app.deliver(
        types::Updates {
            updates: vec![update],
            users: vec![],
            chats: vec![],
            date: 1,
            seq: 0,
        }
        .to_bytes(),
    );
    assert_eq!(app.client.snapshot_ref().stale_paid_previews, vec![9]);
    app.client.dispatch(ClientCommand::RefreshPaidPreviews {
        chat: CHAT,
        visible: vec![8],
    });
    clock.elapse(std::time::Duration::from_secs(15));
    app.client.dispatch(visible());
    app.client.tick();
    assert_eq!(requests.load(Ordering::SeqCst), 1);
    clock.elapse(std::time::Duration::from_millis(1));
    app.client.dispatch(visible());
    assert!(app.tick_until(|_| requests.load(Ordering::SeqCst) == 2));
}

fn original(media: enums::MessageMedia) -> enums::MessageExtendedMedia {
    enums::MessageExtendedMedia::MessageExtendedMedia(Box::new(types::MessageExtendedMedia {
        media: Box::new(media),
    }))
}

#[test]
fn protected_album_switches_originals_and_rejects_replaced_files() {
    let mut app = SignedIn::new(|query| {
        if messages::GetHistory::from_bytes(query).is_ok() {
            return Reply::Result(history(&[(
                8,
                enums::MessageMedia::PaidMedia(types::MessageMediaPaidMedia {
                    stars_amount: 12,
                    extended_media: vec![original(photo(41, 128)), original(photo(42, 128))],
                }),
            )]));
        }
        if let Some((id, _, _)) = file_part(query) {
            assert!(matches!(id, 41 | 42));
            return file(vec![id as u8; 128]);
        }
        Reply::Silence
    });
    assert!(app.tick_until(|c| !c.snapshot_ref().active_messages.is_empty()));
    let post = &app.client.snapshot_ref().active_messages[0];
    assert!(post.protected && !post.can_save_attachment());
    let Some(MessageAttachment::PaidAlbum(album)) = &post.attachment else {
        panic!("unlocked photos")
    };
    let first = album.pages()[0].key;
    let second = album.pages()[1].key;
    let open = |app: &mut SignedIn, key| {
        let request = PaidPhoto::new(key);
        app.client
            .dispatch(ClientCommand::OpenPaidPhoto(request.clone()));
        request
    };
    let old = open(&mut app, first);
    let current = open(&mut app, second);
    app.client
        .dispatch(ClientCommand::ClosePaidPhoto(old.clone()));
    assert_eq!(old.state().value(), PaidPhotoState::Unavailable);
    assert!(app.tick_until(
        |_| matches!(current.state().value(),PaidPhotoState::Ready(bytes) if *bytes==[42;128])
    ));
    let mut stale = second;
    stale.index = first.index;
    let denied = open(&mut app, stale);
    assert_eq!(denied.state().value(), PaidPhotoState::Unavailable);
    let back = open(&mut app, first);
    assert!(app.tick_until(
        |_| matches!(back.state().value(),PaidPhotoState::Ready(bytes) if *bytes==[41;128])
    ));
}

#[test]
fn partial_unlock_stays_locked_until_complete_album_then_seeks_in_the_video() {
    const SIZE: usize = 8 * PART;
    let mut app = SignedIn::new(|query| {
        if messages::GetHistory::from_bytes(query).is_ok() {
            return Reply::Result(history(&[(
                8,
                enums::MessageMedia::PaidMedia(types::MessageMediaPaidMedia {
                    stars_amount: 12,
                    extended_media: vec![preview(None, &[]), preview(Some(90), &[])],
                }),
            )]));
        }
        if let Some((id, offset, limit)) = file_part(query) {
            assert_eq!(id, 44);
            return file(film(offset..SIZE.min(offset + limit)));
        }
        Reply::Silence
    });
    assert!(app.tick_until(|c| !c.snapshot_ref().active_messages.is_empty()));
    let replacement = |last| {
        types::Updates {
            updates: vec![enums::Update::MessageExtendedMedia(
                types::UpdateMessageExtendedMedia {
                    peer: enums::Peer::User(types::PeerUser { user_id: 77 }),
                    msg_id: 8,
                    extended_media: vec![original(photo(43, 128)), last],
                },
            )],
            users: vec![],
            chats: vec![],
            date: 1,
            seq: 0,
        }
        .to_bytes()
    };
    app.deliver(replacement(preview(Some(90), &[])));
    assert!(matches!(
        app.client.snapshot_ref().active_messages[0].attachment,
        Some(MessageAttachment::PaidPreview { .. })
    ));
    app.deliver(replacement(original(film_message_of(44, SIZE))));
    let post = &app.client.snapshot_ref().active_messages[0];
    assert!(post.protected);
    let Some(MessageAttachment::PaidAlbum(album)) = &post.attachment else {
        panic!("full mixed album")
    };
    let item = album.pages()[1].key;
    let stream = MediaStream::new(item.chat, item.message_id, SIZE as u64);
    app.client.dispatch(ClientCommand::PlayPaidVideo {
        item,
        stream: stream.clone(),
    });
    assert_eq!(
        read(&mut app, &stream, SIZE - 512, 512).expect("video end"),
        film(SIZE - 512..SIZE)
    );
    assert_eq!(
        read(&mut app, &stream, 0, 128).expect("video start"),
        film(0..128)
    );
}

#[test]
fn an_expired_album_video_renews_only_its_own_file_reference() {
    use super::support::{cinema::film_with_reference, reference_of};
    const SIZE: usize = 16 * PART;
    let mut reference = 0;
    let mut app = SignedIn::new(move |q| {
        if messages::GetHistory::from_bytes(q).is_ok() {
            reference += 1;
            assert!(reference <= 2, "only one renewal");
            let album = enums::MessageMedia::PaidMedia(types::MessageMediaPaidMedia {
                stars_amount: 9,
                extended_media: vec![
                    original(film_message_of(71, SIZE)),
                    original(film_with_reference(72, SIZE, reference)),
                ],
            });
            return Reply::Result(history(&[(10, album)]));
        }
        if let Some((id, offset, limit)) = file_part(q) {
            assert_eq!(id, 72);
            if reference_of(q) == Some(1) {
                return Reply::Error(400, "FILE_REFERENCE_EXPIRED".into());
            }
            assert_eq!(reference_of(q), Some(2));
            return file(film(offset..SIZE.min(offset + limit)));
        }
        Reply::Silence
    });
    assert!(app.tick_until(|c| !c.snapshot_ref().active_messages.is_empty()));
    let Some(MessageAttachment::PaidAlbum(album)) =
        &app.client.snapshot_ref().active_messages[0].attachment
    else {
        panic!("album")
    };
    let item = album.pages()[1].key;
    let stream = MediaStream::new(item.chat, item.message_id, SIZE as u64);
    app.client.dispatch(ClientCommand::PlayPaidVideo {
        item,
        stream: stream.clone(),
    });
    assert_eq!(
        read(&mut app, &stream, 0, 256).expect("fresh second video"),
        film(0..256)
    );
}

#[test]
fn a_new_client_reads_the_current_entitlement_and_cannot_export_an_old_photo() {
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };

    use crangram_client::{TelegramClient, storage::load_cached_message_media};

    use super::support::CHAT;

    let unlocked = Arc::new(AtomicBool::new(false));
    let server = Arc::clone(&unlocked);
    let mut app = SignedIn::new(move |q| {
        if messages::GetHistory::from_bytes(q).is_ok() {
            let extended_media = if server.load(Ordering::SeqCst) {
                vec![original(photo(45, 128)), original(photo(46, 128))]
            } else {
                vec![preview(None, &[]), preview(None, &[])]
            };
            return Reply::Result(history(&[(
                12,
                enums::MessageMedia::PaidMedia(types::MessageMediaPaidMedia {
                    stars_amount: 8,
                    extended_media,
                }),
            )]));
        }
        if let Some((id, _, _)) = file_part(q) {
            assert!(server.load(Ordering::SeqCst));
            assert_eq!(id, 46);
            return file(vec![46; 128]);
        }
        Reply::Silence
    });
    let locked = |app: &mut SignedIn| {
        assert!(app.tick_until(|c| {
            c.snapshot_ref()
                .active_messages
                .iter()
                .any(|m| matches!(m.attachment, Some(MessageAttachment::PaidPreview { .. })))
        }));
    };
    let restart = |app: &mut SignedIn| {
        app.client = TelegramClient::new();
        assert!(app.tick_until(|c| c.snapshot_ref().connection.can_submit_message()));
        app.client.dispatch(ClientCommand::OpenChat(Some(CHAT)));
    };
    locked(&mut app);
    unlocked.store(true, Ordering::SeqCst);
    restart(&mut app);
    assert!(app.tick_until(|c| !c.snapshot_ref().active_messages.is_empty()));
    let Some(MessageAttachment::PaidAlbum(album)) =
        &app.client.snapshot_ref().active_messages[0].attachment
    else {
        panic!("restored album")
    };
    let key = album.pages()[1].key;
    let request = PaidPhoto::new(key);
    app.client
        .dispatch(ClientCommand::OpenPaidPhoto(request.clone()));
    assert!(app.tick_until(|_| matches!(request.state().value(), PaidPhotoState::Ready(_))));
    assert!(load_cached_message_media(CHAT, 12).is_none());
    unlocked.store(false, Ordering::SeqCst);
    restart(&mut app);
    locked(&mut app);
    let stale = PaidPhoto::new(key);
    app.client
        .dispatch(ClientCommand::OpenPaidPhoto(stale.clone()));
    assert_eq!(stale.state().value(), PaidPhotoState::Unavailable);
    assert!(load_cached_message_media(CHAT, 12).is_none());
}
