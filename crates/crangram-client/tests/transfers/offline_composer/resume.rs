//! A disconnected transfer must not turn into a new send after a restart.

use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use crangram_client::{
    ClientCommand, ConnectionStatus, DeliveryState, MessageRecovery,
    media::UPLOAD_PART_BYTES,
    storage::{load_cached_message_media, message_media_cache_key, save_media},
};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::functions::{messages::SendMedia, upload::SaveFilePart},
};

use super::{CHAT, Reply, SignedIn, accepted, media::send_document, repair::finished, restart};

fn recover(id: i64, action: MessageRecovery) -> ClientCommand {
    ClientCommand::RecoverMessage {
        chat: CHAT,
        random_id: id,
        action,
    }
}

fn interrupted(app: &mut SignedIn) -> i64 {
    app.client.dispatch(send_document());
    assert!(app.tick_until(|c| matches!(c.snapshot_ref().connection, ConnectionStatus::Error(_))));
    let id = app.client.snapshot_ref().active_messages[0].id;
    restart(app);
    let row = app
        .client
        .snapshot_ref()
        .active_messages
        .iter()
        .find(|m| m.id == id)
        .expect("restart must offer the interrupted document");
    assert_eq!(row.delivery, DeliveryState::UploadPaused);
    assert_eq!(row.text, "Reading notes");
    assert!(row.can_save_attachment());
    id
}

#[test]
fn an_explicit_resume_skips_saved_parts_and_keeps_the_original_receipt_id() {
    let attempts = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&attempts);
    let mut file_id = None;
    let mut submitted = None;
    let mut app = SignedIn::new(move |query| {
        if let Ok(part) = SaveFilePart::from_bytes(query) {
            assert_eq!(*file_id.get_or_insert(part.file_id), part.file_id);
            return match seen.fetch_add(1, Ordering::SeqCst) {
                0 if part.file_part == 0 => Reply::Result(true.to_bytes()),
                1 if part.file_part == 1 => Reply::Disconnect,
                2 if part.file_part == 1 && part.bytes == b"x" => Reply::Result(true.to_bytes()),
                _ => panic!("duplicate or incorrect upload part"),
            };
        }
        if let Ok(request) = SendMedia::from_bytes(query) {
            assert_eq!(seen.load(Ordering::SeqCst), 3);
            assert_eq!(request.message, "Reading notes");
            assert!(!request.clear_draft);
            if let Some(original) = &submitted {
                assert_eq!(original, query);
                return accepted();
            }
            submitted = Some(query.to_vec());
            return Reply::Disconnect;
        }
        Reply::Silence
    });
    let id = interrupted(&mut app);
    app.client.dispatch(ClientCommand::ClearCache);
    app.client.tick();
    assert_eq!(attempts.load(Ordering::SeqCst), 2);
    assert!(load_cached_message_media(CHAT, id).is_some());
    app.client.dispatch(recover(id, MessageRecovery::Retry));
    app.client.dispatch(recover(id, MessageRecovery::Retry));
    assert!(app.tick_until(|c| matches!(c.snapshot_ref().connection, ConnectionStatus::Error(_))));
    restart(&mut app);
    let row = app
        .client
        .snapshot_ref()
        .active_messages
        .iter()
        .find(|m| m.id == id)
        .expect("receipt");
    assert_eq!(row.delivery, DeliveryState::Unconfirmed);
    app.client.dispatch(recover(id, MessageRecovery::Retry));
    assert_eq!(finished(&mut app), DeliveryState::Sent);
    assert_eq!(attempts.load(Ordering::SeqCst), 3);
    assert!(load_cached_message_media(CHAT, id).is_none());
    assert!(load_cached_message_media(CHAT, 91).is_some());
}

#[test]
fn dismissing_a_paused_upload_releases_the_bytes_without_publishing_it() {
    let mut app = SignedIn::new(|query| {
        assert!(SendMedia::from_bytes(query).is_err());
        if SaveFilePart::from_bytes(query).is_ok() {
            return Reply::Disconnect;
        }
        Reply::Silence
    });
    let id = interrupted(&mut app);
    app.client.dispatch(recover(id, MessageRecovery::Dismiss));
    app.client.tick();
    restart(&mut app);
    assert!(
        app.client
            .snapshot_ref()
            .active_messages
            .iter()
            .all(|m| m.id != id)
    );
    assert!(load_cached_message_media(CHAT, id).is_none());
}

#[test]
fn changed_bytes_cannot_resume_and_do_not_imply_a_message_was_submitted() {
    let mut disconnected = false;
    let mut app = SignedIn::new(move |query| {
        assert!(SendMedia::from_bytes(query).is_err());
        if SaveFilePart::from_bytes(query).is_ok() {
            assert!(!disconnected, "must not upload replaced bytes");
            disconnected = true;
            return Reply::Disconnect;
        }
        Reply::Silence
    });
    let id = interrupted(&mut app);
    save_media(
        &message_media_cache_key(CHAT, id),
        &vec![b'y'; UPLOAD_PART_BYTES + 1],
    )
    .expect("replace with equal length bytes");
    app.client.dispatch(recover(id, MessageRecovery::Retry));
    app.client.tick();
    let state = app.client.snapshot_ref();
    assert_eq!(
        state.status_banner.as_deref(),
        Some("The original file has changed. Attach it again.")
    );
    assert_eq!(
        state.active_messages[0].delivery,
        DeliveryState::UploadPaused
    );
    assert!(!state.active_messages[0].can_save_attachment());
    assert!(load_cached_message_media(CHAT, id).is_none());
}

#[test]
fn an_invalid_upload_handle_clears_the_checkpoint_after_rejection() {
    let mut attempts = 0;
    let mut app = SignedIn::new(move |query| {
        assert!(SendMedia::from_bytes(query).is_err());
        if let Ok(part) = SaveFilePart::from_bytes(query) {
            assert_eq!(part.file_part, 0);
            attempts += 1;
            return match attempts {
                1 => Reply::Disconnect,
                2 => Reply::Error(400, "FILE_ID_INVALID".into()),
                _ => panic!("replayed a rejected upload"),
            };
        }
        Reply::Silence
    });
    let id = interrupted(&mut app);
    app.client.dispatch(recover(id, MessageRecovery::Retry));
    assert_eq!(finished(&mut app), DeliveryState::Failed);
    restart(&mut app);
    assert!(
        app.client
            .snapshot_ref()
            .active_messages
            .iter()
            .all(|m| m.id != id || !m.delivery.can_recover())
    );
}

#[test]
fn a_late_receipt_after_two_restarts_prevents_a_stale_retry_from_sending_twice() {
    let receipt = Arc::new(std::sync::OnceLock::new());
    let accepted_id = Arc::clone(&receipt);
    let mut first = true;
    let mut app = SignedIn::new(move |query| {
        if SaveFilePart::from_bytes(query).is_ok() {
            assert!(accepted_id.get().is_none());
            if std::mem::take(&mut first) {
                return Reply::Disconnect;
            }
            return Reply::Result(true.to_bytes());
        }
        if let Ok(request) = SendMedia::from_bytes(query) {
            accepted_id
                .set(request.random_id)
                .expect("duplicate delivery");
            return Reply::Disconnect;
        }
        Reply::Silence
    });
    let id = interrupted(&mut app);
    app.client.dispatch(recover(id, MessageRecovery::Retry));
    assert!(app.tick_until(|c| matches!(c.snapshot_ref().connection, ConnectionStatus::Error(_))));
    restart(&mut app);
    assert_eq!(receipt.get(), Some(&id));
    super::document::deliver_late_receipt(&mut app, id);
    app.client.dispatch(recover(id, MessageRecovery::Retry));
    app.client.tick();
    assert_eq!(app.client.snapshot_ref().active_messages.len(), 1);
    assert!(load_cached_message_media(CHAT, 92).is_some());
    restart(&mut app);
    assert!(
        app.client
            .snapshot_ref()
            .active_messages
            .iter()
            .all(|m| m.id != id)
    );
}
