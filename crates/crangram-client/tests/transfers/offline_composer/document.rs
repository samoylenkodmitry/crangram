//! Only an explicit user retry can resume a submitted file after restart.
use crangram_client::{
    ClientCommand, ConnectionStatus, DeliveryState, MessageRecovery,
    media::UPLOAD_PART_BYTES,
    storage::{load_cached_message_media, message_media_cache_key, save_media},
};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::functions::{messages::SendMedia, upload::SaveFilePart},
};

use super::{CHAT, Reply, SignedIn, accepted, media::send_document, repair::finished};

// A restart must not turn an unconfirmed upload into disposable download cache.
#[test]
fn an_interrupted_document_survives_restart_and_cache_clear_until_the_user_decides() {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    let sent = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&sent);
    let mut original = None;
    let mut uploads = 0;
    let mut app = SignedIn::new(move |query| {
        if SaveFilePart::from_bytes(query).is_ok() {
            uploads += 1;
            assert!(uploads <= 2);
            return Reply::Result(true.to_bytes());
        }
        if SendMedia::from_bytes(query).is_err() {
            return Reply::Silence;
        }
        assert_eq!(uploads, 2);
        match counter.fetch_add(1, Ordering::SeqCst) {
            0 => {
                original = Some(query.to_vec());
                Reply::Disconnect
            }
            1 => {
                assert_eq!(original.as_deref(), Some(query));
                accepted()
            }
            _ => panic!("duplicate send"),
        }
    });
    app.client.dispatch(send_document());
    assert!(app.tick_until(|c| matches!(c.snapshot_ref().connection, ConnectionStatus::Error(_))));
    let row = &app.client.snapshot_ref().active_messages[0];
    assert_eq!(row.delivery, DeliveryState::Unconfirmed);
    let id = row.id;
    assert!(load_cached_message_media(CHAT, id).is_some());
    super::restart(&mut app);
    assert_eq!(sent.load(Ordering::SeqCst), 1);
    let restored = app.client.snapshot_ref().active_messages.iter().any(|row| {
        row.id == id && row.delivery == DeliveryState::Unconfirmed && row.attachment.is_some()
    });
    let before_clear = load_cached_message_media(CHAT, id).is_some();
    app.client.dispatch(ClientCommand::ClearCache);
    app.client.tick();
    let after_clear = load_cached_message_media(CHAT, id).is_some();
    assert_eq!((restored, before_clear, after_clear), (true, true, true));
    app.client.dispatch(ClientCommand::RecoverMessage {
        chat: CHAT,
        random_id: id,
        action: MessageRecovery::Retry,
    });
    assert_eq!(finished(&mut app), DeliveryState::Sent);
    assert_eq!(sent.load(Ordering::SeqCst), 2);
    assert!(load_cached_message_media(CHAT, 91).is_some());
    super::restart(&mut app);
    assert!(
        !app.client
            .snapshot_ref()
            .active_messages
            .iter()
            .any(|row| row.id == id)
    );
}

// Only a local fake data center sees these requests.
fn unconfirmed_document() -> (SignedIn, i64) {
    let mut sent = false;
    let mut app = SignedIn::new(move |query| {
        if SaveFilePart::from_bytes(query).is_ok() {
            assert!(
                !sent,
                "a restart must not re-upload a document automatically"
            );
            return Reply::Result(true.to_bytes());
        }
        if SendMedia::from_bytes(query).is_ok() {
            assert!(!sent, "a restart must not retry automatically");
            sent = true;
            return Reply::Disconnect;
        }
        Reply::Silence
    });
    app.client.dispatch(send_document());
    assert!(app.tick_until(|c| matches!(c.snapshot_ref().connection, ConnectionStatus::Error(_))));
    let row = &app.client.snapshot_ref().active_messages[0];
    assert_eq!(row.delivery, DeliveryState::Unconfirmed);
    let id = row.id;
    assert!(load_cached_message_media(CHAT, id).is_some());
    (app, id)
}

#[test]
fn pending_file_survives_automatic_expiry_after_restart() {
    use crangram_client::{CacheRetention, storage::record_media_timestamp};
    let (mut app, id) = unconfirmed_document();
    app.client
        .dispatch(ClientCommand::SetCacheRetention(CacheRetention::OneDay));
    app.client.tick();
    let old = cranpose_services::unix_time_ms()
        .saturating_div(1000)
        .saturating_sub(3 * 86_400);
    let other = message_media_cache_key(CHAT, 55);
    save_media(&other, b"download").expect("cache");
    record_media_timestamp(&other, old);
    record_media_timestamp(&message_media_cache_key(CHAT, id), old);
    super::restart(&mut app);
    assert!(
        load_cached_message_media(CHAT, 55).is_none(),
        "stale download is evicted"
    );
    assert!(
        load_cached_message_media(CHAT, id).is_some(),
        "pending file is not a disposable download"
    );
}

#[test]
fn pending_file_survives_cache_clear_in_a_second_account() {
    use crangram_client::storage::{load_session, save_account_session, save_session};
    let (mut app, id) = unconfirmed_document();
    let owner = load_session().expect("load").expect("original");
    let mut second = owner.clone();
    second.user_id = Some(8001);
    save_account_session(second.account_key().expect("second"), &second).expect("store");
    save_session(&second).expect("activate");
    super::restart(&mut app);
    assert!(app.client.snapshot_ref().active_messages.is_empty());
    app.client.dispatch(ClientCommand::ClearCache);
    app.client.tick();
    let owner_key = owner.account_key().expect("owner");
    app.client.dispatch(ClientCommand::SwitchAccount(owner_key));
    assert!(app.tick_until(|c| c.snapshot_ref().accounts.active_account == Some(owner_key)));
    app.client.dispatch(ClientCommand::OpenChat(Some(CHAT)));
    assert!(app.tick_until(|c| c.snapshot_ref().active_messages.iter().any(|m| m.id == id)));
    assert!(
        app.client
            .snapshot_ref()
            .active_messages
            .iter()
            .find(|m| m.id == id)
            .expect("restored row")
            .can_save_attachment(),
        "a live account switch must retain the original file"
    );
    super::restart(&mut app);
    assert!(
        load_cached_message_media(CHAT, id).is_some(),
        "other account removed owner's pending document"
    );
    assert!(
        app.client
            .snapshot_ref()
            .active_messages
            .iter()
            .any(|m| m.id == id && m.delivery == DeliveryState::Unconfirmed)
    );
}

#[test]
fn a_changed_file_cannot_be_retried_and_dismissal_releases_it() {
    let (mut app, id) = unconfirmed_document();
    let key = message_media_cache_key(CHAT, id);
    save_media(&key, &vec![b'y'; UPLOAD_PART_BYTES + 1]).expect("replace with equal length data");
    super::restart(&mut app);
    let recover = |action| ClientCommand::RecoverMessage {
        chat: CHAT,
        random_id: id,
        action,
    };
    app.client.dispatch(recover(MessageRecovery::Retry));
    app.client.tick();
    let state = app.client.snapshot_ref();
    assert!(
        state
            .status_banner
            .as_deref()
            .is_some_and(|message| message.contains("changed"))
    );
    assert_eq!(
        state.active_messages[0].delivery,
        DeliveryState::Unconfirmed
    );
    assert!(!state.active_messages[0].can_save_attachment());
    app.client.dispatch(recover(MessageRecovery::Dismiss));
    super::restart(&mut app);
    assert!(app.client.snapshot_ref().active_messages.is_empty());
    assert!(load_cached_message_media(CHAT, id).is_none());
}

#[test]
fn a_receipt_after_restart_moves_the_original_document_without_another_send() {
    let (mut app, random_id) = unconfirmed_document();
    super::restart(&mut app);
    deliver_late_receipt(&mut app, random_id);
    assert!(load_cached_message_media(CHAT, random_id).is_none());
    assert!(load_cached_message_media(CHAT, 92).is_some());
    super::restart(&mut app);
    assert!(app.client.snapshot_ref().active_messages.is_empty());
    app.client.dispatch(ClientCommand::ClearCache);
    app.client.tick();
    assert!(load_cached_message_media(CHAT, 92).is_none());
}

#[test]
fn signing_out_clears_both_the_pending_row_and_its_file() {
    use crangram_client::storage::{load_session, save_account_session, save_session};
    let (mut app, id) = unconfirmed_document();
    let owner = load_session().expect("load").expect("original");
    app.client.dispatch(ClientCommand::LogOut);
    assert!(app.tick_until(|c| c.snapshot_ref().accounts.active_account != owner.account_key()));
    save_account_session(owner.account_key().expect("original account"), &owner).expect("save");
    save_session(&owner).expect("activate");
    super::restart(&mut app);
    assert!(app.client.snapshot_ref().active_messages.is_empty());
    assert!(load_cached_message_media(CHAT, id).is_none());
}

#[test]
fn retry_after_restart_keeps_the_caption_reply_and_silent_flag_during_part_repair() {
    use crangram_client::{AttachmentKind, AttachmentReply, SendDeliveryMode};
    let mut original = None;
    let mut requests = 0;
    let mut parts = 0;
    let mut app = SignedIn::new(move |query| {
        if let Ok(part) = SaveFilePart::from_bytes(query) {
            parts += 1;
            if parts > 2 {
                assert_eq!((requests, parts, part.file_part), (2, 3, 1));
                assert_eq!(part.bytes, b"x");
            }
            return Reply::Result(true.to_bytes());
        }
        let Ok(send) = SendMedia::from_bytes(query) else {
            return Reply::Silence;
        };
        requests += 1;
        if requests == 1 {
            assert!(send.silent && send.reply_to.is_some() && send.entities.is_some());
            original = Some(query.to_vec());
            return Reply::Disconnect;
        }
        assert_eq!(original.as_deref(), Some(query));
        match requests {
            2 => Reply::Error(400, "FILE_PART_1_MISSING".into()),
            3 if parts == 3 => accepted(),
            _ => panic!("unexpected document submission"),
        }
    });
    let mut command = send_document();
    let ClientCommand::SendAttachment {
        options, caption, ..
    } = &mut command
    else {
        panic!("document");
    };
    options.kind = AttachmentKind::File;
    options.delivery = SendDeliveryMode::Silent;
    options.reply = Some(AttachmentReply {
        message_id: 51,
        quote: None,
    });
    *caption = "**Important** notes".into();
    app.client.dispatch(command);
    assert!(app.tick_until(|c| matches!(c.snapshot_ref().connection, ConnectionStatus::Error(_))));
    super::restart(&mut app);
    let row = &app.client.snapshot_ref().active_messages[0];
    assert_eq!(row.reply_to_id, Some(51));
    app.client.dispatch(ClientCommand::RecoverMessage {
        chat: CHAT,
        random_id: row.id,
        action: MessageRecovery::Retry,
    });
    assert_eq!(finished(&mut app), DeliveryState::Sent);
}

pub(super) fn deliver_late_receipt(app: &mut SignedIn, random_id: i64) {
    use crangram_tl::api::{enums, types};
    app.deliver(
        types::UpdateShort {
            update: enums::Update::MessageId(types::UpdateMessageId { random_id, id: 92 }),
            date: cranpose_services::unix_time_secs() as i32,
        }
        .to_bytes(),
    );
    assert_eq!(finished(app), DeliveryState::Sent);
    assert_eq!(app.client.snapshot_ref().active_messages[0].id, 92);
}

#[test]
fn a_late_receipt_never_publishes_replaced_bytes_as_the_confirmed_file() {
    let (mut app, id) = unconfirmed_document();
    save_media(&message_media_cache_key(CHAT, id), b"changed").expect("replace");
    super::restart(&mut app);
    deliver_late_receipt(&mut app, id);
    assert!(load_cached_message_media(CHAT, 92).is_none());
    assert!(matches!(
        &app.client.snapshot_ref().active_messages[0].attachment,
        Some(crangram_client::MessageAttachment::Document {
            downloaded: false,
            ..
        })
    ));
    assert!(load_cached_message_media(CHAT, id).is_none());
    super::restart(&mut app);
    assert!(app.client.snapshot_ref().active_messages.is_empty());
}

#[test]
fn a_captionless_document_stays_in_its_topic_and_all_messages_after_restart() {
    use crangram_client::{ChatId, TelegramClient, TopicHistory};

    use super::super::{forum::FORUM, topic_actions::forum_with};
    let chat = ChatId::Channel(FORUM);
    let mut original = None;
    let mut app = forum_with(move |query| {
        if SaveFilePart::from_bytes(query).is_ok() {
            assert!(original.is_none());
            return Reply::Result(true.to_bytes());
        }
        if let Ok(send) = SendMedia::from_bytes(query) {
            if let Some(first) = &original {
                assert_eq!(first, query);
                return accepted();
            }
            assert!(send.message.is_empty());
            assert!(send.reply_to.is_some());
            original = Some(query.to_vec());
            return Reply::Disconnect;
        }
        Reply::Silence
    });
    let select = |topic_id| ClientCommand::SelectForumTopic { chat, topic_id };
    app.client.dispatch(select(Some(42)));
    let mut command = send_document();
    let ClientCommand::SendAttachment {
        target, caption, ..
    } = &mut command
    else {
        panic!("document");
    };
    target.chat = chat;
    target.topic_id = Some(42);
    caption.clear();
    app.client.dispatch(command);
    assert!(app.tick_until(|c| matches!(c.snapshot_ref().connection, ConnectionStatus::Error(_))));
    let id = app
        .client
        .snapshot_ref()
        .active_messages
        .iter()
        .find(|m| m.delivery == DeliveryState::Unconfirmed)
        .expect("pending file")
        .id;
    app.client = TelegramClient::new();
    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.iter().any(|d| d.id == chat)));
    app.client.dispatch(ClientCommand::OpenChat(Some(chat)));
    for (topic, visible) in [
        (None, true),
        (Some(TopicHistory::GENERAL), false),
        (Some(42), true),
    ] {
        app.client.dispatch(select(topic));
        app.client.tick();
        assert_eq!(
            app.client
                .snapshot_ref()
                .active_messages
                .iter()
                .any(|m| m.id == id
                    && m.attachment.is_some()
                    && m.delivery == DeliveryState::Unconfirmed),
            visible
        );
        if !visible {
            app.client.dispatch(ClientCommand::RecoverMessage {
                chat,
                random_id: id,
                action: MessageRecovery::Dismiss,
            });
        }
    }
    app.client.dispatch(ClientCommand::RecoverMessage {
        chat,
        random_id: id,
        action: MessageRecovery::Retry,
    });
    assert!(app.tick_until(|c| c.snapshot_ref().active_messages.iter().any(|m| m.id == 91)));
}

#[test]
fn a_missing_local_file_has_no_save_action_and_a_late_receipt_still_resolves_it() {
    let (mut app, id) = unconfirmed_document();
    crangram_client::storage::remove_media(&message_media_cache_key(CHAT, id));
    super::restart(&mut app);
    let row = &app.client.snapshot_ref().active_messages[0];
    assert_eq!(row.delivery, DeliveryState::Unconfirmed);
    assert!(!row.can_save_attachment());
    let before = app.client.snapshot_ref().status_banner.clone();
    app.client.dispatch(ClientCommand::DownloadDocument {
        chat: CHAT,
        message_id: id,
    });
    app.client.tick();
    assert_eq!(app.client.snapshot_ref().status_banner, before);
    app.client.dispatch(ClientCommand::RequestExportMedia {
        chat: CHAT,
        message_id: id,
    });
    app.client.tick();
    assert!(app.client.snapshot_ref().pending_export.is_none());
    app.client.dispatch(ClientCommand::RecoverMessage {
        chat: CHAT,
        random_id: id,
        action: MessageRecovery::Retry,
    });
    app.client.tick();
    assert_eq!(
        app.client.snapshot_ref().active_messages[0].delivery,
        DeliveryState::Unconfirmed
    );
    deliver_late_receipt(&mut app, id);
    assert!(app.client.snapshot_ref().active_messages[0].can_save_attachment());
}

#[test]
fn a_replaced_document_is_detected_on_save_before_retry() {
    let (mut app, id) = unconfirmed_document();
    super::restart(&mut app);
    assert!(app.client.snapshot_ref().active_messages[0].can_save_attachment());
    save_media(
        &message_media_cache_key(CHAT, id),
        &vec![b'y'; UPLOAD_PART_BYTES + 1],
    )
    .expect("replace");
    app.client.dispatch(ClientCommand::RequestExportMedia {
        chat: CHAT,
        message_id: id,
    });
    app.client.tick();
    let state = app.client.snapshot_ref();
    assert!(
        state.pending_export.is_none(),
        "Save copy offered data from a different document"
    );
    assert!(!state.active_messages[0].can_save_attachment());
    assert!(
        state
            .status_banner
            .as_deref()
            .is_some_and(|message| message.contains("changed"))
    );
    assert_eq!(
        state.active_messages[0].delivery,
        DeliveryState::Unconfirmed
    );
    super::restart(&mut app);
    assert!(!app.client.snapshot_ref().active_messages[0].can_save_attachment());
    deliver_late_receipt(&mut app, id);
    assert!(load_cached_message_media(CHAT, 92).is_none());
}

#[test]
fn an_outbox_document_still_exports_its_verified_bytes_on_restart() {
    let (mut app, id) = unconfirmed_document();
    super::restart(&mut app);
    app.client.dispatch(ClientCommand::RequestExportMedia {
        chat: CHAT,
        message_id: id,
    });
    app.client.tick();
    let export = app
        .client
        .snapshot_ref()
        .pending_export
        .as_ref()
        .expect("verified file");
    let crangram_client::ExportContent::Bytes(bytes) = &export.content else {
        panic!("local bytes");
    };
    assert_eq!(bytes.len(), UPLOAD_PART_BYTES + 1);
    assert!(bytes.iter().all(|byte| *byte == b'x'));
}
