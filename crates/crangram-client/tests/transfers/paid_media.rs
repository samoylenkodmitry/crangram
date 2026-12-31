//! Live extended media updates in the in-memory Telegram connection.
use crangram_client::MessageAttachment;
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{enums, functions::messages, types},
};

use super::support::{Reply, SignedIn, history, photo};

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
