//! A disconnected transfer must not turn into a new send after a restart.

use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use crangram_client::{
    AttachmentKind, ClientCommand, ConnectionStatus, DeliveryState, MessageRecovery,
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
fn an_interrupted_schedule_stays_out_of_history_and_can_only_resume_for_a_future_delivery() {
    use crangram_client::{ScheduleDate, ScheduledAction, SendDeliveryMode, schedule_now};
    use crangram_tl::api::functions::messages::GetDialogs;

    let initial = i32::try_from(schedule_now() + 3600).expect("future");
    let changed = initial + 3600;
    let calls = Arc::new(AtomicUsize::new(0));
    let sent = Arc::clone(&calls);
    let mut parts = 0;
    let mut app = SignedIn::new(move |query| {
        if GetDialogs::from_bytes(query).is_ok() {
            return Reply::Result(crate::forwarding::dialogs_reply());
        }
        if let Ok(part) = SaveFilePart::from_bytes(query) {
            parts += 1;
            assert_eq!(part.file_part, if parts == 1 { 0 } else { 1 });
            return if parts == 2 {
                Reply::Disconnect
            } else {
                Reply::Result(true.to_bytes())
            };
        }
        if let Ok(req) = SendMedia::from_bytes(query) {
            assert_eq!(req.schedule_date, Some(changed));
            assert_eq!(req.message, "Reading notes");
            sent.fetch_add(1, Ordering::SeqCst);
            return Reply::Disconnect;
        }
        Reply::Silence
    });
    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.len() >= 3));
    let mut command = send_document();
    if let ClientCommand::SendAttachment { options, .. } = &mut command {
        options.delivery = SendDeliveryMode::Scheduled(initial);
    }
    app.client.dispatch(command);
    assert!(app.tick_until(|c| matches!(c.snapshot_ref().connection, ConnectionStatus::Error(_))));
    restart(&mut app);
    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.len() >= 3));
    let queue = |action| ClientCommand::Scheduled(CHAT, action);
    app.client.dispatch(queue(ScheduledAction::Open));
    app.client.tick();
    let state = app.client.snapshot_ref();
    let original = state.outbox.as_ref().expect("queue").uploads[0].clone();
    assert_eq!(original.date, ScheduleDate::At(initial));
    assert!(
        !state
            .active_messages
            .iter()
            .any(|row| row.id == original.random_id)
    );
    let resume = |at| {
        queue(ScheduledAction::ResumeUpload {
            original: original.clone(),
            at: Some(at),
        })
    };
    app.client
        .dispatch(resume(i32::try_from(schedule_now() - 1).expect("expired")));
    app.client.tick();
    assert!(
        app.client
            .snapshot_ref()
            .outbox
            .as_ref()
            .expect("queue")
            .upload_error
            .is_some()
    );
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    app.client.dispatch(resume(changed));
    app.client.dispatch(resume(changed));
    assert!(app.tick_until(|c| matches!(c.snapshot_ref().connection, ConnectionStatus::Error(_))));
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    restart(&mut app);
    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.len() >= 3));
    app.client.dispatch(queue(ScheduledAction::Open));
    app.client.tick();
    assert!(
        app.client
            .snapshot_ref()
            .outbox
            .as_ref()
            .expect("queue")
            .uploads
            .is_empty()
    );
    assert!(load_cached_message_media(CHAT, original.random_id).is_none());
}

#[test]
fn a_rejected_schedule_survives_restart_and_only_resumes_on_request() {
    use crangram_client::{ScheduleDate, ScheduledAction, SendDeliveryMode, schedule_now};
    use crangram_tl::api::functions::messages::GetDialogs;

    let at = i32::try_from(schedule_now() + 3600).expect("future time");
    let attempts = Arc::new(AtomicUsize::new(0));
    let sent = Arc::clone(&attempts);
    let mut file = None;
    let mut id = None;
    let mut parts = Vec::new();
    let mut app = SignedIn::new(move |query| {
        if GetDialogs::from_bytes(query).is_ok() {
            return Reply::Result(crate::forwarding::dialogs_reply());
        }
        if let Ok(part) = SaveFilePart::from_bytes(query) {
            assert_eq!(*file.get_or_insert(part.file_id), part.file_id);
            parts.push(part.file_part);
            return Reply::Result(true.to_bytes());
        }
        if let Ok(req) = SendMedia::from_bytes(query) {
            assert_eq!(req.schedule_date, Some(at));
            assert_eq!(req.message, "Reading notes");
            assert_eq!(*id.get_or_insert(req.random_id), req.random_id);
            return match sent.fetch_add(1, Ordering::SeqCst) {
                0 if parts == [0, 1] => Reply::Error(400, "SCHEDULE_TOO_MUCH".into()),
                1 if parts == [0, 1, 1] => Reply::Error(400, "FILE_PART_0_MISSING".into()),
                2 if parts == [0, 1, 1, 0, 1] => Reply::Error(400, "RANDOM_ID_DUPLICATE".into()),
                _ => panic!("unexpected resubmission"),
            };
        }
        Reply::Silence
    });
    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.len() >= 3));
    let mut command = send_document();
    if let ClientCommand::SendAttachment { options, .. } = &mut command {
        options.delivery = SendDeliveryMode::Scheduled(at);
    }
    let queue = |action| ClientCommand::Scheduled(CHAT, action);
    app.client.dispatch(queue(ScheduledAction::Open));
    app.client.dispatch(command);
    let mut previous = None;
    for attempt in 1..=2 {
        assert!(app.tick_until(|c| {
            c.snapshot_ref()
                .outbox
                .as_ref()
                .is_some_and(|view| view.uploads.len() == 1 && view.upload_error.is_some())
        }));
        restart(&mut app);
        assert!(app.tick_until(|c| c.snapshot_ref().dialogs.len() >= 3));
        app.client.dispatch(queue(ScheduledAction::Open));
        app.client.tick();
        let view = app
            .client
            .snapshot_ref()
            .outbox
            .as_ref()
            .expect("scheduled messages");
        let original = view.uploads[0].clone();
        assert_eq!(original.date, ScheduleDate::At(at));
        assert_eq!(
            *previous.get_or_insert(original.random_id),
            original.random_id
        );
        assert!(load_cached_message_media(CHAT, original.random_id).is_some());
        assert_eq!(attempts.load(Ordering::SeqCst), attempt);
        app.client
            .dispatch(queue(ScheduledAction::ResumeUpload { original, at: None }));
    }
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .status_banner
            .as_deref()
            .is_some_and(|s| s.contains("Check scheduled messages"))
    }));
    assert_eq!(attempts.load(Ordering::SeqCst), 3);
    assert!(
        app.client
            .snapshot_ref()
            .outbox
            .as_ref()
            .expect("queue")
            .uploads
            .is_empty()
    );
    assert!(load_cached_message_media(CHAT, previous.expect("upload")).is_none());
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

fn send_media(name: &str, mime: &str, kind: AttachmentKind) -> ClientCommand {
    let mut send = send_document();
    let ClientCommand::SendAttachment {
        options,
        file_name,
        mime_type,
        caption,
        ..
    } = &mut send
    else {
        panic!("upload")
    };
    options.kind = kind;
    *file_name = name.into();
    *mime_type = mime.into();
    *caption = "Clip caption".into();

    send
}

#[test]
fn an_uploaded_video_or_animation_keeps_its_attributes_after_two_restarts() {
    check_media("clip.mp4", "video/mp4", AttachmentKind::Media);
    check_media("motion.gif", "image/gif", AttachmentKind::Media);
}

#[test]
fn a_photo_keeps_its_caption_and_upload_mode_across_two_restarts() {
    check_media("trip.jpg", "image/jpeg", AttachmentKind::Media);
}

#[test]
fn an_audio_file_keeps_its_name_and_track_attributes_across_two_restarts() {
    check_media("Artist - Session.m4a", "audio/mp4", AttachmentKind::Media);
}

#[test]
fn a_photo_or_track_sent_as_a_file_stays_a_file_after_restart() {
    check_media("trip.jpg", "image/jpeg", AttachmentKind::File);
    check_media("track.m4a", "audio/mp4", AttachmentKind::File);
}

fn assert_sent_as(
    media: crangram_tl::api::enums::InputMedia,
    kind: AttachmentKind,
    name: &str,
    mime: &str,
    file: Option<i64>,
) {
    use crangram_tl::api::enums::{DocumentAttribute, InputFile, InputMedia};
    match media {
        InputMedia::UploadedPhoto(photo) => {
            assert_eq!(kind, AttachmentKind::Media);
            assert_eq!(mime, "image/jpeg");
            assert!(!photo.spoiler && !photo.live_photo && photo.ttl_seconds.is_none());
            assert!(
                matches!(photo.file, InputFile::InputFile(f) if f.name == name && Some(f.id) == file)
            );
        }
        InputMedia::UploadedDocument(doc) => {
            assert!(!doc.spoiler && doc.ttl_seconds.is_none());
            assert_eq!(doc.force_file, kind == AttachmentKind::File);
            assert_eq!(doc.mime_type, mime);
            assert!(
                matches!(&doc.attributes[0], DocumentAttribute::Filename(f) if f.file_name == name)
            );
            if kind == AttachmentKind::File {
                assert_eq!(doc.attributes.len(), 1);
                return;
            }
            match &doc.attributes[1] {
                DocumentAttribute::Animated(_) => assert_eq!(mime, "image/gif"),
                DocumentAttribute::Video(v) => {
                    assert!(mime == "video/mp4" && v.supports_streaming && !v.round_message);
                }
                DocumentAttribute::Audio(audio) => {
                    assert_eq!(mime, "audio/mp4");
                    assert!(!audio.voice && audio.waveform.is_none());
                }
                _ => panic!("missing media attributes"),
            }
        }
        _ => panic!("unexpected media"),
    }
}

fn check_media(name: &'static str, mime: &'static str, kind: AttachmentKind) {
    use crangram_client::MessageAttachment;
    let mut order = [0, 1, 1].into_iter();
    let mut file = None;
    let mut sent = None;
    let mut app = SignedIn::new(move |query| {
        if let Ok(part) = SaveFilePart::from_bytes(query) {
            assert_eq!(part.file_id, *file.get_or_insert(part.file_id));
            assert_eq!(order.next(), Some(part.file_part));
            return if order.len() == 1 {
                Reply::Disconnect
            } else {
                Reply::Result(true.to_bytes())
            };
        }
        if let Ok(request) = SendMedia::from_bytes(query) {
            assert_eq!(request.message, "Clip caption");
            assert_sent_as(request.media, kind, name, mime, file);
            if let Some(original) = &sent {
                assert_eq!(original, query);
                return accepted();
            }
            sent = Some(query.to_vec());
            return Reply::Disconnect;
        }
        Reply::Silence
    });
    app.client.dispatch(send_media(name, mime, kind));
    assert!(app.tick_until(|c| matches!(c.snapshot_ref().connection, ConnectionStatus::Error(_))));
    let id = app.client.snapshot_ref().active_messages[0].id;
    for stage in [DeliveryState::UploadPaused, DeliveryState::Unconfirmed] {
        restart(&mut app);
        let view = app.client.snapshot_ref();
        let row = view
            .active_messages
            .iter()
            .find(|row| row.id == id)
            .expect("the upload survives restart");
        assert_eq!(row.delivery, stage);
        match row.attachment.as_ref().expect("attachment") {
            MessageAttachment::Video {
                is_gif,
                downloaded: true,
                file_name,
                ..
            } => {
                assert_eq!(*is_gif, mime == "image/gif");
                assert_eq!(file_name, name);
            }
            MessageAttachment::Document {
                file_name,
                mime_type,
                downloaded: true,
                ..
            } => {
                assert!(matches!(mime, "image/jpeg" | "audio/mp4"));
                assert_eq!(file_name, name);
                assert_eq!(mime_type, mime);
            }
            _ => panic!("a pending upload needs the original file"),
        }
        app.client.dispatch(recover(id, MessageRecovery::Retry));
        if stage == DeliveryState::UploadPaused {
            assert!(
                app.tick_until(|c| matches!(
                    c.snapshot_ref().connection,
                    ConnectionStatus::Error(_)
                ))
            );
        }
    }
    assert_eq!(finished(&mut app), DeliveryState::Sent);
    match &app.client.snapshot_ref().active_messages[0].attachment {
        Some(MessageAttachment::Document {
            file_name,
            downloaded: true,
            ..
        }) => {
            assert_eq!(kind, AttachmentKind::File);
            assert_eq!(file_name, name);
        }
        Some(MessageAttachment::Photo {
            bytes: Some(bytes), ..
        }) => {
            assert_eq!(kind, AttachmentKind::Media);
            assert_eq!(mime, "image/jpeg");
            assert_eq!(bytes.len(), UPLOAD_PART_BYTES + 1);
        }
        Some(MessageAttachment::Audio {
            mime_type,
            downloaded: true,
            ..
        }) => {
            assert_eq!(kind, AttachmentKind::Media);
            assert_eq!(mime_type, mime);
        }
        Some(MessageAttachment::Video { .. }) => assert!(matches!(mime, "image/gif" | "video/mp4")),
        _ => panic!("the receipt must restore the media bubble"),
    }
}

#[test]
fn a_replaced_video_is_unavailable_for_resume_or_export() {
    let mut interrupted = false;
    let mut app = SignedIn::new(move |query| {
        if SaveFilePart::from_bytes(query).is_ok() {
            assert!(!interrupted);
            interrupted = true;
            return Reply::Disconnect;
        }
        assert!(SendMedia::from_bytes(query).is_err());
        Reply::Silence
    });
    app.client
        .dispatch(send_media("clip.mp4", "video/mp4", AttachmentKind::Media));
    assert!(app.tick_until(|c| matches!(c.snapshot_ref().connection, ConnectionStatus::Error(_))));
    let id = app.client.snapshot_ref().active_messages[0].id;
    restart(&mut app);
    assert!(app.client.snapshot_ref().active_messages[0].can_save_attachment());
    save_media(
        &message_media_cache_key(CHAT, id),
        &vec![b'y'; UPLOAD_PART_BYTES + 1],
    )
    .expect("replaced clip");
    app.client.dispatch(ClientCommand::RequestExportMedia {
        chat: CHAT,
        message_id: id,
    });
    app.client.tick();
    let view = app.client.snapshot_ref();
    assert!(view.pending_export.is_none());
    assert!(!view.active_messages[0].can_save_attachment());
    assert_eq!(
        view.status_banner.as_deref(),
        Some("The original file has changed. Attach it again.")
    );
    app.client.dispatch(recover(id, MessageRecovery::Retry));
    app.client.tick();
    assert_eq!(
        app.client.snapshot_ref().active_messages[0].delivery,
        DeliveryState::UploadPaused
    );
}
