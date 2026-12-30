//! A single editor upload owns its selection until the final receipt.
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use crangram_client::{
    ChatId, ClientCommand, ConnectionStatus, DeliveryState, EditedMediaRequest, MediaEditSpec,
    MediaQuality, MessageRecovery, SendDeliveryMode, client::DraftTarget,
};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::functions::{
        messages::{GetAvailableEffects, SendMedia},
        upload::SaveFilePart,
    },
};

use super::{AfterReconnect, accepted};
use crate::support::{ACCOUNT, CHAT, Reply, SignedIn, effect_catalog::media_effects};

fn edit(chat: ChatId, effect: i64) -> ClientCommand {
    ClientCommand::SendEditedMedia {
        target: DraftTarget {
            chat,
            topic_id: None,
        },
        request: Box::new(EditedMediaRequest {
            effect_id: Some(effect),
            delivery: SendDeliveryMode::Silent,
            file_name: "photo.jpg".into(),
            mime_type: "image/jpeg".into(),
            bytes: vec![0xff, 0xd8, 0xff, 0xd9],
            decoded_rgba: None,
            caption: "The **photo**".into(),
            spec: MediaEditSpec {
                quality: MediaQuality::Original,
                ..Default::default()
            },
            reply: None,
        }),
    }
}

fn load_catalog(app: &mut SignedIn) {
    app.client.dispatch(ClientCommand::LoadMessageEffects);
    assert!(app.tick_until(|c| c.snapshot_ref().effects_dice_emoji.available_effects.len() == 3));
}

#[test]
fn lost_media_receipt_retries_the_same_effect_without_consuming_a_text_draft() {
    let parts = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&parts);
    let mut first = None;
    let mut app = SignedIn::new(move |query| {
        if GetAvailableEffects::from_bytes(query).is_ok() {
            return media_effects();
        }
        if SaveFilePart::from_bytes(query).is_ok() {
            count.fetch_add(1, Ordering::SeqCst);
            return Reply::Result(true.to_bytes());
        }
        let Ok(req) = SendMedia::from_bytes(query) else {
            return Reply::Silence;
        };
        assert_eq!(req.effect, Some(46));
        assert_eq!(req.message, "The photo");
        assert!(req.silent && !req.clear_draft);
        if let Some(original) = &first {
            assert_eq!(
                query, original,
                "retry must reuse the uploaded file and random ID"
            );
            return accepted();
        }
        first = Some(req.to_bytes());
        Reply::Disconnect
    });
    load_catalog(&mut app);
    app.client
        .dispatch(ClientCommand::SelectMessageEffect(Some(31)));
    app.client.dispatch(edit(CHAT, 46));
    assert!(app.tick_until(|c| matches!(c.snapshot_ref().connection, ConnectionStatus::Error(_))));
    let row = &app.client.snapshot_ref().active_messages[0];
    assert_eq!(row.delivery, DeliveryState::Unconfirmed);
    let random_id = row.id;
    let _clock = AfterReconnect::advance();
    assert!(app.tick_until(|c| c.snapshot_ref().connection.can_submit_message()));
    app.client.dispatch(ClientCommand::RecoverMessage {
        chat: CHAT,
        random_id,
        action: MessageRecovery::Retry,
    });
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .active_messages
            .iter()
            .any(|row| row.id == 91)
    }));
    let effects = &app.client.snapshot_ref().effects_dice_emoji;
    assert_eq!(effects.selected_effect_id, Some(31));
    assert!(effects.active_chat_message_effects.contains(&(91, 46)));
    assert_eq!(parts.load(Ordering::SeqCst), 1);
}

#[test]
fn private_media_rejects_locked_unknown_and_ineligible_effects_before_upload() {
    let mut app = SignedIn::new(|query| {
        if GetAvailableEffects::from_bytes(query).is_ok() {
            return media_effects();
        }
        assert!(SaveFilePart::from_bytes(query).is_err());
        assert!(SendMedia::from_bytes(query).is_err());
        Reply::Silence
    });
    load_catalog(&mut app);
    for (chat, id, reason) in [
        (CHAT, 77, "Premium"),
        (CHAT, 999, "no longer available"),
        (ChatId::User(ACCOUNT), 31, "private chat"),
        (ChatId::Group(45), 31, "private chat"),
        (ChatId::Secret(63), 31, "private chat"),
    ] {
        app.client.dispatch(edit(chat, id));
        app.client.tick();
        assert!(
            app.client
                .snapshot_ref()
                .status_banner
                .as_deref()
                .is_some_and(|message| message.contains(reason)),
            "{chat:?}: {reason}"
        );
        assert!(app.client.snapshot_ref().active_messages.is_empty());
    }
}

#[test]
fn catalog_change_during_upload_cannot_send_a_stale_effect_or_fall_back_to_plain_media() {
    let held = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let part = Arc::clone(&held);
    let mut app = SignedIn::new(move |query| {
        if let Ok(catalog) = GetAvailableEffects::from_bytes(query) {
            return match catalog.hash {
                0 => media_effects(),
                8 => Reply::Result(
                    crangram_tl::api::types::messages::AvailableEffects {
                        hash: 9,
                        effects: vec![],
                        documents: vec![],
                    }
                    .to_bytes(),
                ),
                9 => Reply::FlushOldestHeldResult(true.to_bytes()),
                hash => panic!("unexpected effects catalog {hash}"),
            };
        }
        if SaveFilePart::from_bytes(query).is_ok() {
            part.store(true, Ordering::SeqCst);
            return Reply::Hold;
        }
        assert!(
            SendMedia::from_bytes(query).is_err(),
            "withdrawn effect reached the wire"
        );
        Reply::Silence
    });
    load_catalog(&mut app);
    app.client.dispatch(edit(CHAT, 46));
    assert!(app.tick_until(|_| held.load(Ordering::SeqCst)));
    app.client.dispatch(ClientCommand::LoadMessageEffects);
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .effects_dice_emoji
            .available_effects
            .is_empty()
    }));
    app.client.dispatch(ClientCommand::LoadMessageEffects);
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .active_messages
            .iter()
            .any(|m| m.delivery == DeliveryState::Failed)
    }));
    assert!(
        app.client
            .snapshot_ref()
            .status_banner
            .as_deref()
            .is_some_and(|text| text.contains("no longer available"))
    );
}
