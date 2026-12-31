//! Expired temporary parts of an otherwise complete cloud upload.

use crangram_client::{
    ClientCommand, ConnectionStatus, DeliveryState, MessageRecovery,
    media::{BIG_FILE_THRESHOLD, UPLOAD_PART_BYTES},
    storage::{load_cached_message_media, message_media_cache_key, save_media},
};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::functions::{
        messages::SendMedia,
        upload::{SaveBigFilePart, SaveFilePart},
    },
};

use super::{AfterReconnect, CHAT, Reply, SignedIn, accepted, media::send_document};

fn retry(app: &mut SignedIn, random_id: i64) -> AfterReconnect {
    let clock = AfterReconnect::advance();
    assert!(app.tick_until(|c| c.snapshot_ref().connection.can_submit_message()));
    app.client.dispatch(ClientCommand::RecoverMessage {
        chat: CHAT,
        random_id,
        action: MessageRecovery::Retry,
    });
    clock
}

pub(super) fn finished(app: &mut SignedIn) -> DeliveryState {
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .active_messages
            .iter()
            .any(|m| matches!(m.delivery, DeliveryState::Failed | DeliveryState::Sent))
    }));
    let rows = &app.client.snapshot_ref().active_messages;
    assert_eq!(rows.len(), 1);
    rows[0].delivery
}

// Temporary upload parts can expire while the sender is disconnected.
#[test]
fn a_missing_part_on_manual_retry_only_resends_the_lost_part() {
    let mut first = None;
    let mut sent_parts = Vec::new();
    let mut replies = 0;
    let mut app = SignedIn::new(move |query| {
        if let Ok(part) = SaveFilePart::from_bytes(query) {
            sent_parts.push((part.file_id, part.file_part));
            let file_id = sent_parts[0].0;
            let expected = [(file_id, 0), (file_id, 1), (file_id, 0)];
            assert!(expected.starts_with(&sent_parts));
            assert_eq!(
                part.bytes.len(),
                if part.file_part == 0 {
                    UPLOAD_PART_BYTES
                } else {
                    1
                }
            );
            return Reply::Result(true.to_bytes());
        }
        let Ok(_req) = SendMedia::from_bytes(query) else {
            return Reply::Silence;
        };
        assert_eq!(
            first.get_or_insert_with(|| query.to_vec()).as_slice(),
            query
        );
        replies += 1;
        match replies {
            1 => Reply::Disconnect,
            2 => Reply::Error(400, "FILE_PART_0_MISSING".into()),
            3 => {
                assert_eq!(sent_parts.len(), 3);
                accepted()
            }
            _ => panic!("unexpected repeated submission"),
        }
    });
    app.client.dispatch(send_document());
    assert!(app.tick_until(|c| matches!(c.snapshot_ref().connection, ConnectionStatus::Error(_))));
    let random_id = app.client.snapshot_ref().active_messages[0].id;
    let _clock = retry(&mut app, random_id);
    assert_eq!(finished(&mut app), DeliveryState::Sent);
    assert_eq!(app.client.snapshot_ref().active_messages[0].id, 91);
    assert!(load_cached_message_media(CHAT, random_id).is_none());
    assert_eq!(
        load_cached_message_media(CHAT, 91)
            .expect("confirmed document")
            .len(),
        UPLOAD_PART_BYTES + 1
    );
}

#[test]
fn a_big_document_repairs_the_short_tail_then_the_first_part() {
    let mut command = send_document();
    let ClientCommand::SendAttachment { bytes, .. } = &mut command else {
        panic!("expected a file");
    };
    bytes.resize(BIG_FILE_THRESHOLD, b'x');
    bytes.push(b'z');
    let count = i32::try_from(bytes.len().div_ceil(UPLOAD_PART_BYTES)).expect("part count");
    let mut uploads = 0;
    let mut file_id = None;
    let mut original = None;
    let mut app = SignedIn::new(move |query| {
        if let Ok(part) = SaveBigFilePart::from_bytes(query) {
            assert_eq!(*file_id.get_or_insert(part.file_id), part.file_id);
            assert_eq!(part.file_total_parts, count);
            let index = if uploads < count {
                uploads
            } else if uploads == count {
                count - 1
            } else {
                assert_eq!(uploads, count + 1);
                0
            };
            assert_eq!(part.file_part, index);
            if index == count - 1 {
                assert_eq!(part.bytes, b"z");
            } else {
                assert_eq!(part.bytes.len(), UPLOAD_PART_BYTES);
                assert!(part.bytes.iter().all(|b| *b == b'x'));
            }
            uploads += 1;
            return Reply::Result(true.to_bytes());
        }
        assert!(SaveFilePart::from_bytes(query).is_err());
        if SendMedia::from_bytes(query).is_err() {
            return Reply::Silence;
        }
        assert_eq!(
            original.get_or_insert_with(|| query.to_vec()).as_slice(),
            query
        );
        match uploads - count {
            0 => Reply::Error(400, format!("FILE_PART_{}_MISSING", count - 1)),
            1 => Reply::Error(400, "FILE_PART_0_MISSING".into()),
            2 => accepted(),
            _ => panic!("unexpected part count"),
        }
    });
    app.client.dispatch(command);
    assert_eq!(finished(&mut app), DeliveryState::Sent);
}

#[test]
fn a_repeated_request_for_the_same_part_stops_the_send() {
    let mut parts = Vec::new();
    let mut app = SignedIn::new(move |query| {
        if let Ok(part) = SaveFilePart::from_bytes(query) {
            parts.push(part.file_part);
            assert!([0, 1, 1, 0].starts_with(&parts));
            return Reply::Result(true.to_bytes());
        }
        if SendMedia::from_bytes(query).is_err() {
            return Reply::Silence;
        }
        match parts.len() {
            2 | 4 => Reply::Error(400, "FILE_PART_1_MISSING".into()),
            3 => Reply::Error(400, "FILE_PART_0_MISSING".into()),
            _ => panic!("invalid part sequence"),
        }
    });
    app.client.dispatch(send_document());
    assert_eq!(finished(&mut app), DeliveryState::Failed);
    assert!(
        app.client
            .snapshot_ref()
            .status_banner
            .as_deref()
            .is_some_and(|s| s.contains("Attach the file again"))
    );
}

#[test]
fn a_rejected_repair_cannot_submit_the_file_again() {
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };

    for answer in [
        Reply::Result(false.to_bytes()),
        Reply::Result(Vec::new()),
        Reply::Error(400, "FILE_PART_1_MISSING".into()),
    ] {
        let repaired = Arc::new(AtomicBool::new(false));
        let observer = Arc::clone(&repaired);
        let mut response = Some(answer);
        let mut uploads = 0;
        let mut app = SignedIn::new(move |query| {
            if SaveFilePart::from_bytes(query).is_ok() {
                uploads += 1;
                if uploads > 2 {
                    observer.store(true, Ordering::SeqCst);
                    return response.take().expect("one repair only");
                }
                return Reply::Result(true.to_bytes());
            }
            if SendMedia::from_bytes(query).is_ok() {
                assert_eq!(uploads, 2);
                return Reply::Error(400, "FILE_PART_1_MISSING".into());
            }
            Reply::Silence
        });
        app.client.dispatch(send_document());
        assert_eq!(finished(&mut app), DeliveryState::Failed);
        assert!(repaired.load(Ordering::SeqCst));
        let id = app.client.snapshot_ref().active_messages[0].id;
        assert!(load_cached_message_media(CHAT, id).is_some());
    }
}

#[test]
fn invalid_part_numbers_and_changed_cache_entries_never_send_bytes() {
    for (code, error) in [
        (400, "FILE_PART_2_MISSING"),
        (400, "FILE_PART_+1_MISSING"),
        (400, "FILE_PART_-1_MISSING"),
        (400, "FILE_PART_999999999999_MISSING"),
        (400, "FILE_PART_X_MISSING"),
        (500, "FILE_PART_1_MISSING"),
        (400, "FILE_PART_1_MISSING"),
    ] {
        let mut uploads = 0;
        let mut app = SignedIn::new(move |query| {
            if SaveFilePart::from_bytes(query).is_ok() {
                uploads += 1;
                assert!(uploads <= 2);
                return Reply::Result(true.to_bytes());
            }
            if let Ok(req) = SendMedia::from_bytes(query) {
                if code == 400 && error == "FILE_PART_1_MISSING" {
                    save_media(
                        &message_media_cache_key(CHAT, req.random_id),
                        &vec![b'y'; UPLOAD_PART_BYTES + 1],
                    )
                    .expect("replace cached document");
                }
                return Reply::Error(code, error.into());
            }
            Reply::Silence
        });
        app.client.dispatch(send_document());
        assert_eq!(finished(&mut app), DeliveryState::Failed);
        if code == 400 && matches!(error, "FILE_PART_1_MISSING" | "FILE_PART_2_MISSING") {
            assert!(
                app.client
                    .snapshot_ref()
                    .status_banner
                    .as_deref()
                    .is_some_and(|s| s.contains("Attach the file again"))
            );
        }
    }
}

#[test]
fn losing_the_repair_receipt_requires_another_manual_retry() {
    let mut attempts = 0;
    let mut parts = Vec::new();
    let mut original = None;
    let mut app = SignedIn::new(move |query| {
        if let Ok(part) = SaveFilePart::from_bytes(query) {
            parts.push(part.file_part);
            assert!([0, 1, 1, 1].starts_with(&parts));
            if parts.len() == 3 {
                return Reply::Disconnect;
            }
            return Reply::Result(true.to_bytes());
        }
        if SendMedia::from_bytes(query).is_err() {
            return Reply::Silence;
        }
        assert_eq!(
            original.get_or_insert_with(|| query.to_vec()).as_slice(),
            query
        );
        attempts += 1;
        match attempts {
            1 | 2 => Reply::Error(400, "FILE_PART_1_MISSING".into()),
            3 => {
                assert_eq!(parts.len(), 4);
                accepted()
            }
            _ => panic!("unexpected duplicate"),
        }
    });
    app.client.dispatch(send_document());
    assert!(app.tick_until(|c| {
        matches!(c.snapshot_ref().connection, ConnectionStatus::Error(_))
            || c.snapshot_ref()
                .active_messages
                .iter()
                .any(|m| m.delivery == DeliveryState::Failed)
    }));
    let row = &app.client.snapshot_ref().active_messages[0];
    assert_eq!(row.delivery, DeliveryState::Unconfirmed);
    let random_id = row.id;
    let _clock = retry(&mut app, random_id);
    assert_eq!(finished(&mut app), DeliveryState::Sent);
}

#[test]
fn a_late_message_id_during_repair_prevents_a_second_submission() {
    use crangram_tl::api::{enums, types};
    use cranpose_services::unix_time_secs;

    let mut sent = None;
    let mut uploads = 0;
    let mut app = SignedIn::new(move |query| {
        if let Ok(req) = SendMedia::from_bytes(query) {
            assert!(sent.replace(req.random_id).is_none(), "already delivered");
            return Reply::Error(400, "FILE_PART_0_MISSING".into());
        }
        if SaveFilePart::from_bytes(query).is_err() {
            return Reply::Silence;
        }
        uploads += 1;
        if uploads <= 2 {
            return Reply::Result(true.to_bytes());
        }
        assert_eq!(uploads, 3);
        let update = types::UpdateShort {
            update: enums::Update::MessageId(types::UpdateMessageId {
                random_id: sent.expect("pending request"),
                id: 92,
            }),
            date: unix_time_secs() as i32,
        };
        Reply::UpdateAndResult(update.to_bytes(), true.to_bytes())
    });
    app.client.dispatch(send_document());
    assert_eq!(finished(&mut app), DeliveryState::Sent);
    app.client.tick();
    assert_eq!(app.client.snapshot_ref().active_messages[0].id, 92);
    assert!(load_cached_message_media(CHAT, 92).is_some());
}
