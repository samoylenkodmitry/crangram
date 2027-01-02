//! The fake DC sees upload parts separately from the final message request.

use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use crangram_client::{
    AttachmentOptions, ClientCommand, ConnectionStatus, DeliveryState, ExportContent,
    MessageRecovery,
    client::DraftTarget,
    media::UPLOAD_PART_BYTES,
    storage::{load_cached_message_media, load_drafts, message_media_cache_key, save_media},
};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::functions::{messages::SendMedia, upload::SaveFilePart},
};

use super::{AfterReconnect, CHAT, Reply, SignedIn, accepted};

pub(super) fn send_document() -> ClientCommand {
    ClientCommand::SendAttachment {
        target: DraftTarget {
            chat: CHAT,
            topic_id: None,
        },
        options: AttachmentOptions::default(),
        file_name: "notes.txt".into(),
        mime_type: "text/plain".into(),
        bytes: vec![b'x'; UPLOAD_PART_BYTES + 1],
        caption: "Reading notes".into(),
    }
}

#[test]
fn media_lost_receipt_reuses_the_upload_and_keeps_the_document_exportable() {
    let parts = Arc::new(AtomicUsize::new(0));
    let observer = Arc::clone(&parts);
    let mut expected = None;
    let mut app = SignedIn::new(move |query| {
        if let Ok(part) = SaveFilePart::from_bytes(query) {
            assert_eq!(
                part.file_part as usize,
                observer.fetch_add(1, Ordering::SeqCst)
            );
            return Reply::Result(true.to_bytes());
        }
        let Ok(mut req) = SendMedia::from_bytes(query) else {
            return Reply::Silence;
        };
        assert_eq!(req.message, "Reading notes");
        if let Some(original) = &expected {
            assert_eq!(query, original);
            return accepted();
        }
        req.clear_draft = false;
        expected = Some(req.to_bytes());
        Reply::Disconnect
    });
    app.client.dispatch(send_document());
    assert!(app.tick_until(|client| matches!(
        client.snapshot_ref().connection,
        ConnectionStatus::Error(_)
    )));
    let row = &app.client.snapshot_ref().active_messages[0];
    assert_eq!(row.delivery, DeliveryState::Unconfirmed);
    let random_id = row.id;
    let other = crangram_client::ChatId::Channel(72);
    save_media(&message_media_cache_key(other, random_id), b"download").expect("cache");
    app.client.dispatch(ClientCommand::ClearCache);
    app.client.tick();
    assert!(load_cached_message_media(other, random_id).is_none());
    assert!(load_cached_message_media(CHAT, random_id).is_some());
    assert!(matches!(
        app.client.snapshot_ref().active_messages[0].attachment,
        Some(crangram_client::MessageAttachment::Document {
            downloaded: true,
            ..
        })
    ));
    let _clock = AfterReconnect::advance();
    assert!(app.tick_until(|c| c.snapshot_ref().connection.can_submit_message()));
    app.client.dispatch(ClientCommand::SaveDraft {
        chat: CHAT,
        text: "Later".into(),
    });
    for _ in 0..2 {
        app.client.dispatch(ClientCommand::RecoverMessage {
            chat: CHAT,
            random_id,
            action: MessageRecovery::Retry,
        });
    }
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .active_messages
            .first()
            .is_some_and(|m| m.id == 91)
    }));
    let [row] = app.client.snapshot_ref().active_messages.as_slice() else {
        panic!("one document")
    };
    assert_eq!(row.delivery, DeliveryState::Sent);
    assert_eq!(parts.load(Ordering::SeqCst), 2);
    assert_eq!(load_drafts().expect("drafts")[&CHAT.stable_key()], "Later");
    app.client.dispatch(ClientCommand::RequestExportMedia {
        chat: CHAT,
        message_id: 91,
    });
    app.client.tick();
    let export = app
        .client
        .snapshot_ref()
        .pending_export
        .as_ref()
        .expect("export of confirmed upload");
    assert_eq!(export.file_name, "notes.txt");
    let ExportContent::Bytes(bytes) = &export.content else {
        panic!("cached bytes")
    };
    assert_eq!(bytes.as_slice(), vec![b'x'; UPLOAD_PART_BYTES + 1]);
    assert!(load_cached_message_media(CHAT, random_id).is_none());
}

#[test]
fn media_lost_receipt_a_rejected_part_cannot_leave_the_clock_running() {
    let parts = Arc::new(AtomicUsize::new(0));
    let observer = Arc::clone(&parts);
    let mut app = SignedIn::new(move |query| {
        assert!(SendMedia::from_bytes(query).is_err());
        if SaveFilePart::from_bytes(query).is_ok() {
            observer.fetch_add(1, Ordering::SeqCst);
            return Reply::Result(false.to_bytes());
        }
        Reply::Silence
    });
    app.client.dispatch(send_document());
    assert!(app.tick_until(|_| parts.load(Ordering::SeqCst) > 0));
    app.client.tick();
    let row = &app.client.snapshot_ref().active_messages[0];
    assert_eq!(row.delivery, DeliveryState::Failed);
    let id = row.id;
    let account = app
        .client
        .snapshot_ref()
        .accounts
        .active_account
        .expect("signed in");
    app.client.dispatch(ClientCommand::ClearChatCache {
        account,
        chat: CHAT,
    });
    assert!(load_cached_message_media(CHAT, id).is_some());
    app.client.dispatch(ClientCommand::ClearCache);
    assert!(load_cached_message_media(CHAT, id).is_some());
    let usage = app.client.storage_scan().measure();
    assert_eq!(usage.unsent_bytes, (UPLOAD_PART_BYTES + 1) as u64);
    assert_eq!(usage.total_bytes(), usage.unsent_bytes);
}

#[test]
fn media_lost_receipt_before_the_final_part_only_resumes_unacknowledged_bytes() {
    let mut upload_id = None;
    let mut parts = Vec::new();
    let mut app = SignedIn::new(move |query| {
        if let Ok(part) = SaveFilePart::from_bytes(query) {
            assert_eq!(*upload_id.get_or_insert(part.file_id), part.file_id);
            parts.push(part.file_part);
            return match parts.as_slice() {
                [0] | [0, 1, 1] => Reply::Result(true.to_bytes()),
                [0, 1] => Reply::Disconnect,
                _ => panic!("unexpected part sequence {parts:?}"),
            };
        }
        if SendMedia::from_bytes(query).is_ok() {
            assert_eq!(parts, [0, 1, 1]);
            return accepted();
        }
        Reply::Silence
    });
    app.client.dispatch(send_document());
    assert!(app.tick_until(|client| matches!(
        client.snapshot_ref().connection,
        ConnectionStatus::Error(_)
    )));
    let row = &app.client.snapshot_ref().active_messages[0];
    assert_eq!(row.delivery, DeliveryState::Pending);
    let random_id = row.id;
    app.client.dispatch(ClientCommand::ClearCache);
    assert!(load_cached_message_media(CHAT, random_id).is_some());
    let _clock = AfterReconnect::advance();
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .active_messages
            .first()
            .is_some_and(|m| m.id == 91)
    }));
    assert_eq!(
        app.client.snapshot_ref().active_messages[0].delivery,
        DeliveryState::Sent
    );
    assert!(load_cached_message_media(CHAT, random_id).is_none());
    assert!(load_cached_message_media(CHAT, 91).is_some());
    app.client.dispatch(ClientCommand::ClearCache);
    assert!(load_cached_message_media(CHAT, 91).is_none());
}

#[test]
fn media_lost_receipt_dismissal_discards_only_the_pending_file() {
    let mut sent = false;
    let mut app = SignedIn::new(move |query| {
        if SaveFilePart::from_bytes(query).is_ok() {
            return Reply::Result(true.to_bytes());
        }
        if SendMedia::from_bytes(query).is_ok() {
            assert!(!sent);
            sent = true;
            return Reply::Disconnect;
        }
        Reply::Silence
    });
    app.client.dispatch(send_document());
    assert!(app.tick_until(|client| matches!(
        client.snapshot_ref().connection,
        ConnectionStatus::Error(_)
    )));
    let random_id = app.client.snapshot_ref().active_messages[0].id;
    app.client.dispatch(ClientCommand::ClearCache);
    assert!(load_cached_message_media(CHAT, random_id).is_some());
    app.client.dispatch(ClientCommand::RecoverMessage {
        chat: CHAT,
        random_id,
        action: MessageRecovery::Dismiss,
    });
    app.client.tick();
    assert!(app.client.snapshot_ref().active_messages.is_empty());
    assert!(load_cached_message_media(CHAT, random_id).is_none());
    let _clock = AfterReconnect::advance();
    assert!(app.tick_until(|c| c.snapshot_ref().connection.can_submit_message()));
    app.client.dispatch(ClientCommand::RecoverMessage {
        chat: CHAT,
        random_id,
        action: MessageRecovery::Retry,
    });
    app.client.tick();
    assert!(app.client.snapshot_ref().active_messages.is_empty());
}

#[test]
fn a_music_upload_keeps_its_filename_separate_from_its_display_title() {
    use crangram_client::MessageAttachment;
    use crangram_tl::api::enums::{DocumentAttribute, InputMedia};

    const NAME: &str = "Night_Recording_2.m4a";
    let mut app = SignedIn::new(|query| {
        if SaveFilePart::from_bytes(query).is_ok() {
            return Reply::Result(true.to_bytes());
        }
        let Ok(req) = SendMedia::from_bytes(query) else {
            return Reply::Silence;
        };
        let InputMedia::UploadedDocument(file) = req.media else {
            panic!("music upload")
        };
        assert!(
            file.attributes
                .iter()
                .any(|attr| matches!(attr, DocumentAttribute::Filename(f) if f.file_name == NAME))
        );
        assert!(file.attributes.iter().any(
            |attr| matches!(attr, DocumentAttribute::Audio(a) if a.title.is_none() && !a.voice)
        ));
        accepted()
    });
    app.client.dispatch(ClientCommand::SendAttachment {
        target: DraftTarget {
            chat: CHAT,
            topic_id: None,
        },
        options: AttachmentOptions::default(),
        file_name: NAME.into(),
        mime_type: "audio/mp4".into(),
        bytes: b"audio sample".to_vec(),
        caption: String::new(),
    });
    assert!(app.tick_until(|c| c.snapshot_ref().active_messages.iter().any(|m| m.id == 91)));
    assert!(
        matches!(&app.client.snapshot_ref().active_messages[0].attachment,
        Some(MessageAttachment::Audio { title, .. }) if title == "Night Recording 2")
    );
}

#[test]
fn original_file_preserves_the_selected_jpeg_and_never_clears_a_text_draft() {
    use crangram_client::{AttachmentKind, MessageAttachment};
    use crangram_tl::api::enums::{DocumentAttribute, InputMedia};
    for kind in [AttachmentKind::File, AttachmentKind::Media] {
        let mut app = SignedIn::new(move |query| {
            if let Ok(part) = SaveFilePart::from_bytes(query) {
                assert_eq!(part.bytes, b"unchanged image payload");
                return Reply::Result(true.to_bytes());
            }
            let Ok(req) = SendMedia::from_bytes(query) else {
                return Reply::Silence;
            };
            assert!(!req.clear_draft);
            match (kind, req.media) {
                (AttachmentKind::File, InputMedia::UploadedDocument(file)) => {
                    assert!(file.force_file);
                    assert_eq!(file.mime_type, "image/jpeg");
                    assert!(
                        matches!(file.attributes.as_slice(),[DocumentAttribute::Filename(name)] if name.file_name=="cover.jpg")
                    );
                }
                (AttachmentKind::Media, InputMedia::UploadedPhoto(_)) => {}
                _ => panic!("wrong upload kind"),
            }
            accepted()
        });
        app.client.dispatch(ClientCommand::SaveDraft {
            chat: CHAT,
            text: "Keep this text".into(),
        });
        app.client.dispatch(ClientCommand::SendAttachment {
            target: DraftTarget {
                chat: CHAT,
                topic_id: None,
            },
            options: AttachmentOptions {
                kind,
                ..AttachmentOptions::default()
            },
            file_name: "cover.jpg".into(),
            mime_type: "image/jpeg".into(),
            bytes: b"unchanged image payload".to_vec(),
            caption: "Cover".into(),
        });
        assert!(app.tick_until(|c| {
            c.snapshot_ref()
                .active_messages
                .first()
                .is_some_and(|m| m.id == 91)
        }));
        let row = &app.client.snapshot_ref().active_messages[0];
        assert!(matches!(
            (kind, &row.attachment),
            (
                AttachmentKind::File,
                Some(MessageAttachment::Document {
                    downloaded: true,
                    ..
                })
            ) | (
                AttachmentKind::Media,
                Some(MessageAttachment::Photo { bytes: Some(_), .. })
            )
        ));
        assert_eq!(
            load_drafts().expect("drafts")[&CHAT.stable_key()],
            "Keep this text"
        );
        assert_eq!(
            load_cached_message_media(CHAT, 91)
                .expect("original")
                .as_slice(),
            b"unchanged image payload"
        );
    }
}

#[test]
fn a_picker_uses_the_original_topic_and_the_quote_survives_upload() {
    use crangram_client::{AttachmentKind, AttachmentReply, ChatId, MessageQuote, TopicHistory};
    use crangram_tl::api::enums::InputReplyTo;

    use super::super::{forum::FORUM, topic_actions::forum_with};
    let chat = ChatId::Channel(FORUM);
    let mut app = forum_with(|query| {
        if SaveFilePart::from_bytes(query).is_ok() {
            return Reply::Result(true.to_bytes());
        }
        let Ok(req) = SendMedia::from_bytes(query) else {
            return Reply::Silence;
        };
        let Some(InputReplyTo::Message(reply)) = req.reply_to else {
            panic!("lost quoted reply")
        };
        assert_eq!(reply.top_msg_id, Some(42));
        assert_eq!(reply.reply_to_msg_id, 77);
        assert_eq!(reply.quote_text.as_deref(), Some("notes"));
        assert_eq!(reply.quote_offset, Some(3));
        assert!(!req.clear_draft);
        accepted()
    });
    let open = |id| ClientCommand::SelectForumTopic {
        chat,
        topic_id: Some(id),
    };
    let picked = || ClientCommand::SendAttachment {
        target: DraftTarget {
            chat,
            topic_id: Some(42),
        },
        options: AttachmentOptions {
            delivery: crangram_client::SendDeliveryMode::Normal,
            kind: AttachmentKind::File,
            reply: Some(AttachmentReply {
                message_id: 77,
                quote: MessageQuote::selected("🦀 notes", &[], 5, 10),
            }),
        },
        file_name: "notes.txt".into(),
        mime_type: "text/plain".into(),
        bytes: b"notes".to_vec(),
        caption: "Notes".into(),
    };
    app.client.dispatch(open(42));
    app.client.dispatch(open(TopicHistory::GENERAL));
    app.client.dispatch(picked());
    app.client.tick();
    let snap = app.client.snapshot_ref();
    assert_eq!(snap.active_forum_topic_id, Some(TopicHistory::GENERAL));
    assert!(snap.active_messages.iter().all(|msg| msg.text != "Notes"));
    assert!(
        snap.status_banner
            .as_ref()
            .is_some_and(|text| text.contains("topic changed"))
    );
    app.client.dispatch(open(42));
    app.client.dispatch(picked());
    assert!(app.tick_until(|c| c.snapshot_ref().active_messages.iter().any(|m| m.id == 91)));
    let row = app
        .client
        .snapshot_ref()
        .active_messages
        .iter()
        .find(|m| m.id == 91)
        .expect("delivered");
    assert_eq!(row.reply_to_id, Some(77));
    assert_eq!(row.reply_preview.as_deref(), Some("notes"));
}

#[test]
fn scheduled_attachments_confirm_only_the_original_topic_without_entering_live_history() {
    use crangram_client::{
        AttachmentKind, AttachmentReply, ChatId, MessageQuote, ScheduledSend, SendDeliveryMode,
        schedule_now,
    };
    use crangram_tl::api::{
        enums::{InputMedia, InputReplyTo, Update},
        types,
    };

    use super::super::{
        forum::{FORUM, message},
        topic_actions::forum_with,
    };

    let chat = ChatId::Channel(FORUM);
    let at = i32::try_from(schedule_now() + 3600).expect("future schedule");
    for (kind, ack_topic) in [(AttachmentKind::File, 42), (AttachmentKind::Media, 91)] {
        let mut app = forum_with(move |query| {
            if SaveFilePart::from_bytes(query).is_ok() {
                return Reply::Result(true.to_bytes());
            }
            let Ok(req) = SendMedia::from_bytes(query) else {
                return Reply::Silence;
            };
            assert_eq!(req.schedule_date, Some(at));
            assert!(!req.clear_draft);
            assert_eq!(req.message, "notes");
            assert!(matches!(
                (kind, req.media),
                (AttachmentKind::File, InputMedia::UploadedDocument(_))
                    | (AttachmentKind::Media, InputMedia::UploadedPhoto(_))
            ));
            let Some(InputReplyTo::Message(header)) = req.reply_to else {
                panic!("missing quote")
            };
            assert_eq!((header.top_msg_id, header.reply_to_msg_id), (Some(42), 77));
            assert_eq!(header.quote_text.as_deref(), Some("notes"));
            assert_eq!(header.quote_offset, Some(3));
            Reply::Result(
                types::UpdateShort {
                    update: Update::NewScheduledMessage(types::UpdateNewScheduledMessage {
                        message: message(22, at, "notes", Some(ack_topic)),
                    }),
                    date: at,
                }
                .to_bytes(),
            )
        });
        app.client.dispatch(ClientCommand::SelectForumTopic {
            chat,
            topic_id: Some(42),
        });
        app.client.dispatch(ClientCommand::SendAttachment {
            target: DraftTarget {
                chat,
                topic_id: Some(42),
            },
            options: AttachmentOptions {
                kind,
                delivery: SendDeliveryMode::Scheduled(at),
                reply: Some(AttachmentReply {
                    message_id: 77,
                    quote: MessageQuote::selected("🦀 notes", &[], 5, 10),
                }),
            },
            file_name: "cover.jpg".into(),
            mime_type: "image/jpeg".into(),
            bytes: vec![b'x'; UPLOAD_PART_BYTES + 1],
            caption: "notes".into(),
        });
        app.client.tick();
        assert!(
            !app.client
                .snapshot_ref()
                .active_messages
                .iter()
                .any(|m| m.text == "notes")
        );
        app.client.dispatch(ClientCommand::SelectForumTopic {
            chat,
            topic_id: Some(91),
        });
        assert!(app.tick_until(|c| {
            c.snapshot_ref()
                .status_banner
                .as_deref()
                .is_some_and(|msg| {
                    if ack_topic == 42 {
                        msg == "Attachment scheduled"
                    } else {
                        msg.contains("did not confirm")
                    }
                })
        }));
        let snap = app.client.snapshot_ref();
        assert!(!snap.active_messages.iter().any(|m| m.text == "notes"));
        assert_eq!(snap.scheduled_send, ScheduledSend::Idle);
    }
}

#[test]
fn a_stale_or_forbidden_file_schedule_cannot_upload_or_send_immediately() {
    use crangram_client::{SendDeliveryMode, schedule_now};
    let mut app = SignedIn::new(|data| {
        assert!(SaveFilePart::from_bytes(data).is_err());
        assert!(SendMedia::from_bytes(data).is_err());
        Reply::Silence
    });
    for delivery in [
        SendDeliveryMode::Scheduled(i32::try_from(schedule_now() - 1).expect("expired")),
        SendDeliveryMode::WhenOnline,
    ] {
        let mut cmd = send_document();
        if let ClientCommand::SendAttachment { options, .. } = &mut cmd {
            options.delivery = delivery;
        }
        app.client.dispatch(cmd);
        app.client.tick();
        assert!(app.client.snapshot_ref().status_banner.is_some());
        assert!(app.client.snapshot_ref().active_messages.is_empty());
    }
}

#[test]
fn a_silent_file_keeps_the_delivery_choice_through_the_upload() {
    let mut app = SignedIn::new(|query| {
        if SaveFilePart::from_bytes(query).is_ok() {
            return Reply::Result(true.to_bytes());
        }
        if let Ok(req) = SendMedia::from_bytes(query) {
            assert!(req.silent);
            assert!(!req.clear_draft);
            assert_eq!(req.schedule_date, None);
            return accepted();
        }
        Reply::Silence
    });
    let mut cmd = send_document();
    if let ClientCommand::SendAttachment { options, .. } = &mut cmd {
        options.delivery = crangram_client::SendDeliveryMode::Silent;
    }
    app.client.dispatch(cmd);
    assert!(app.tick_until(|c| c.snapshot_ref().active_messages.iter().any(|m| m.id == 91)));
}

#[test]
fn edited_photos_and_video_notes_schedule_without_live_bubbles_or_lost_metadata() {
    use crangram_client::{
        CaptionPlacement, ChatId, EditedMediaRequest, MediaEditSpec, MediaSpoilerMode, RgbaImage,
        RoundVideoUpload, SendDeliveryMode, encode_png, schedule_now,
    };
    use crangram_tl::api::{
        enums::{DocumentAttribute, InputMedia, Update},
        types,
    };

    use super::super::{
        forum::{FORUM, message},
        topic_actions::forum_with,
    };
    let chat = ChatId::Channel(FORUM);
    let at = i32::try_from(schedule_now() + 3600).expect("future");
    let delivery = SendDeliveryMode::Scheduled(at);
    let target = DraftTarget {
        chat,
        topic_id: Some(42),
    };
    let photo = RgbaImage::new(4, 4, vec![255; 4 * 4 * 4]).expect("pixels");
    for cmd in [
        ClientCommand::SendEditedMedia {
            target,
            request: Box::new(EditedMediaRequest {
                effect_id: None,
                delivery,
                file_name: "preview.png".into(),
                mime_type: "image/png".into(),
                bytes: encode_png(&photo, 6).expect("encoded"),
                decoded_rgba: None,
                caption: "Caption".into(),
                spec: MediaEditSpec {
                    spoiler: MediaSpoilerMode::Spoiler,
                    caption_placement: CaptionPlacement::Above,
                    ..MediaEditSpec::default()
                },
                reply: None,
            }),
        },
        ClientCommand::SendRoundVideo {
            target,
            video: Box::new(RoundVideoUpload {
                delivery,
                file_name: "note.mp4".into(),
                mime_type: "video/mp4".into(),
                bytes: b"synthetic clip".to_vec(),
                duration_secs: 12,
                width: 384,
                height: 384,
                reply: None,
            }),
        },
    ] {
        let is_note = matches!(cmd, ClientCommand::SendRoundVideo { .. });
        let mut app = forum_with(move |query| {
            if SaveFilePart::from_bytes(query).is_ok() {
                return Reply::Result(true.to_bytes());
            }
            let Ok(request) = SendMedia::from_bytes(query) else {
                return Reply::Silence;
            };
            assert_eq!(request.schedule_date, Some(at));
            assert!(!request.clear_draft);
            match request.media {
                InputMedia::UploadedPhoto(photo) if !is_note => {
                    assert!(photo.spoiler && request.invert_media);
                    assert_eq!(request.message, "Caption");
                }
                InputMedia::UploadedDocument(file) if is_note => {
                    assert!(file.attributes.iter().any(|a| matches!(a,DocumentAttribute::Video(v) if v.round_message && v.duration == 12.0)));
                }
                _ => panic!("incorrect upload format"),
            }
            Reply::Result(
                types::UpdateShort {
                    update: Update::NewScheduledMessage(types::UpdateNewScheduledMessage {
                        message: message(45, at, &request.message, Some(42)),
                    }),
                    date: at,
                }
                .to_bytes(),
            )
        });
        app.client.dispatch(ClientCommand::SelectForumTopic {
            chat,
            topic_id: target.topic_id,
        });
        app.client.dispatch(cmd);
        app.client.tick();
        assert!(
            app.client
                .snapshot_ref()
                .active_messages
                .iter()
                .all(|m| m.delivery != DeliveryState::Pending)
        );
        assert!(app.tick_until(
            |c| c.snapshot_ref().status_banner.as_deref() == Some("Attachment scheduled")
        ));
        assert!(
            app.client
                .snapshot_ref()
                .active_messages
                .iter()
                .all(|m| m.id != 45 && m.delivery != DeliveryState::Pending)
        );
    }
}

#[test]
fn a_deadline_that_passes_during_upload_cannot_turn_into_an_immediate_message() {
    use crangram_client::{SendDeliveryMode, schedule_now};

    let parts = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&parts);
    let mut app = SignedIn::new(move |query| {
        if SaveFilePart::from_bytes(query).is_ok() {
            count.fetch_add(1, Ordering::SeqCst);
            return Reply::Result(true.to_bytes());
        }
        assert!(SendMedia::from_bytes(query).is_err(), "deadline expired");
        Reply::Silence
    });
    let mut cmd = send_document();
    if let ClientCommand::SendAttachment { options, .. } = &mut cmd {
        options.delivery =
            SendDeliveryMode::Scheduled(i32::try_from(schedule_now() + 30).expect("future"));
    }
    app.client.dispatch(cmd);
    let _clock = AfterReconnect::advance();
    assert!(app.tick_until(
        |c| c.snapshot_ref().status_banner.as_deref() == Some("Choose a later delivery time.")
    ));
    assert_eq!(parts.load(Ordering::SeqCst), 2);
    assert!(app.client.snapshot_ref().active_messages.is_empty());
    app.client.dispatch(ClientCommand::Scheduled(
        CHAT,
        crangram_client::ScheduledAction::Open,
    ));
    app.client.tick();
    let uploads = &app
        .client
        .snapshot_ref()
        .outbox
        .as_ref()
        .expect("schedule")
        .uploads;
    assert_eq!(uploads.len(), 1);
    assert_eq!(uploads[0].file_name, "notes.txt");
}

#[test]
fn shared_files_keep_the_confirmed_topic_independently_of_the_visible_composer() {
    use crangram_client::{ChatId, TopicHistory, client::DispatchFeedback};
    use crangram_tl::api::enums::InputReplyTo;

    use super::super::{forum::FORUM, topic_actions::forum_with};

    let chat = ChatId::Channel(FORUM);
    let sent = Arc::new(AtomicUsize::new(0));
    let sends = Arc::clone(&sent);
    let mut app = forum_with(move |query| {
        if SaveFilePart::from_bytes(query).is_ok() {
            return Reply::Result(true.to_bytes());
        }
        let Ok(req) = SendMedia::from_bytes(query) else {
            return Reply::Silence;
        };
        let Some(InputReplyTo::Message(reply)) = req.reply_to else {
            panic!("lost the shared file's topic")
        };
        assert_eq!(reply.reply_to_msg_id, 42);
        assert!(!req.clear_draft);
        sends.fetch_add(1, Ordering::Relaxed);
        accepted()
    });
    app.client.dispatch(ClientCommand::SelectForumTopic {
        chat,
        topic_id: Some(TopicHistory::GENERAL),
    });
    app.client
        .dispatch(ClientCommand::ReviewShareForum(Some(chat)));
    app.client.tick();
    let share = |topic_id| ClientCommand::SendSharedAttachment {
        target: DraftTarget { chat, topic_id },
        file_name: "notes.bin".into(),
        mime_type: "application/octet-stream".into(),
        bytes: vec![1, 2, 3],
    };
    assert_eq!(
        app.client.dispatch_with_feedback(share(None)),
        DispatchFeedback::KeepDraft
    );
    assert_eq!(
        app.client.dispatch_with_feedback(share(Some(999))),
        DispatchFeedback::KeepDraft
    );
    assert_eq!(
        app.client.dispatch_with_feedback(share(Some(42))),
        DispatchFeedback::Handled
    );
    assert!(app.tick_until(|_| sent.load(Ordering::Relaxed) == 1));
    let snapshot = app.client.snapshot_ref();
    assert_eq!(snapshot.active_forum_topic_id, Some(TopicHistory::GENERAL));
    assert!(snapshot.active_messages.iter().all(|row| !row.outgoing));
}
