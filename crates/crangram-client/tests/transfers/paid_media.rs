//! Live extended media updates in the in-memory Telegram connection.
use crangram_client::MessageAttachment;
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{enums, functions::messages, types},
};

use super::support::{Reply, SignedIn, history, photo};

fn full_item(id: i32) -> enums::Update {
    enums::Update::MessageExtendedMedia(types::UpdateMessageExtendedMedia {
        peer: enums::Peer::User(types::PeerUser { user_id: 77 }),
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
    let messages = &app.client.snapshot_ref().active_messages;
    assert!(messages.iter().any(|m|m.id==7 && matches!(&m.attachment,Some(MessageAttachment::InfoCard{title,..}) if title=="17 Stars")));
    app.deliver(
        types::Updates {
            updates: vec![full_item(8), full_item(7)],
            users: vec![],
            chats: vec![],
            date: 1,
            seq: 0,
        }
        .to_bytes(),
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
