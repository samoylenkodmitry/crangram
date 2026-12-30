//! Replacing attachments on sent cloud messages (`messages.editMessage` with `media`,
//! `README.md:318`) through public client commands against an in-memory MTProto data center.

use std::sync::{Arc, Mutex};

use crangram_client::{
    AttachmentKind, ChatId, ClientCommand, MessageAttachment, ReplaceMessageMediaDraft,
};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{
        enums,
        functions::{
            messages::{EditMessage, GetHistory},
            upload::SaveFilePart,
        },
        types,
    },
};

use super::support::{CHAT, Reply, SignedIn, blobs::lock, photo};

fn outgoing_media_message(id: i32, text: &str, media: enums::MessageMedia) -> enums::Message {
    enums::Message::Message(Box::new(types::Message {
        out: true,
        mentioned: false,
        media_unread: false,
        silent: false,
        post: false,
        from_scheduled: false,
        legacy: false,
        edit_hide: false,
        pinned: false,
        noforwards: false,
        invert_media: false,
        offline: false,
        video_processing_pending: false,
        paid_suggested_post_stars: false,
        paid_suggested_post_ton: false,
        guestchat_via_from: None,
        id,
        from_id: Some(enums::Peer::User(types::PeerUser { user_id: 5 })),
        from_boosts_applied: None,
        from_rank: None,
        peer_id: enums::Peer::User(types::PeerUser { user_id: 77 }),
        saved_peer_id: None,
        fwd_from: None,
        via_bot_id: None,
        via_business_bot_id: None,
        reply_to: None,
        date: 1_700_000_000 + id,
        message: text.into(),
        media: Some(media),
        reply_markup: None,
        entities: None,
        views: None,
        forwards: None,
        replies: None,
        edit_date: None,
        post_author: None,
        grouped_id: None,
        reactions: None,
        restriction_reason: None,
        ttl_period: None,
        quick_reply_shortcut_id: None,
        effect: None,
        factcheck: None,
        report_delivery_until_date: None,
        paid_message_stars: None,
        suggested_post: None,
        schedule_repeat_period: None,
        summary_from_language: None,
        rich_message: None,
    }))
}

fn doc_media(id: i64, name: &str, mime: &str, size: i64) -> enums::MessageMedia {
    enums::MessageMedia::Document(Box::new(types::MessageMediaDocument {
        nopremium: false,
        spoiler: false,
        video: false,
        round: false,
        voice: false,
        document: Some(enums::Document::Document(Box::new(types::Document {
            id,
            access_hash: 11,
            file_reference: vec![1, 2],
            date: 1_700_000_000,
            mime_type: mime.into(),
            size,
            thumbs: None,
            video_thumbs: None,
            dc_id: 2,
            attributes: vec![enums::DocumentAttribute::Filename(
                types::DocumentAttributeFilename {
                    file_name: name.into(),
                },
            )],
        }))),
        alt_documents: None,
        video_cover: None,
        video_timestamp: None,
        ttl_seconds: None,
    }))
}

fn poll_media(id: i64) -> enums::MessageMedia {
    enums::MessageMedia::Poll(Box::new(types::MessageMediaPoll {
        poll: types::Poll {
            id,
            closed: false,
            public_voters: false,
            multiple_choice: false,
            quiz: false,
            open_answers: false,
            revoting_disabled: false,
            shuffle_answers: false,
            hide_results_until_close: false,
            creator: true,
            subscribers_only: false,
            question: types::TextWithEntities {
                text: "Lunch?".into(),
                entities: vec![],
            },
            answers: vec![],
            close_period: None,
            close_date: None,
            countries_iso2: None,
            hash: 0,
        },
        results: Box::new(types::PollResults {
            min: false,
            has_unread_votes: false,
            can_view_stats: false,
            results: None,
            total_voters: Some(0),
            recent_voters: None,
            solution: None,
            solution_entities: None,
            solution_media: None,
        }),
        attached_media: None,
    }))
}

#[test]
fn replace_message_media_uploads_photo_and_document_edits_server_message_and_rejects_invalid() {
    let uploaded_parts = Arc::new(Mutex::new(Vec::<(i64, usize)>::new()));
    let edit_requests = Arc::new(Mutex::new(Vec::<EditMessage>::new()));

    let parts_dc = Arc::clone(&uploaded_parts);
    let edits_dc = Arc::clone(&edit_requests);

    let mut app = SignedIn::new(move |query| {
        if GetHistory::from_bytes(query).is_ok() {
            return Reply::Result(
                enums::messages::Messages::Messages(Box::new(types::messages::Messages {
                    messages: vec![
                        outgoing_media_message(101, "Old photo caption", photo(7001, 512)),
                        outgoing_media_message(
                            102,
                            "Original spec",
                            doc_media(8001, "spec_v1.pdf", "application/pdf", 1024),
                        ),
                        outgoing_media_message(103, "", poll_media(9001)),
                    ],
                    topics: vec![],
                    chats: vec![],
                    users: vec![],
                }))
                .to_bytes(),
            );
        }
        if let Ok(req) = SaveFilePart::from_bytes(query) {
            lock(&parts_dc).push((req.file_id, req.bytes.len()));
            return Reply::Result(true.to_bytes());
        }
        if let Ok(req) = EditMessage::from_bytes(query) {
            let msg_id = req.id;
            let new_text = req.message.clone();
            let updated_media = match req.media.as_ref() {
                Some(enums::InputMedia::UploadedPhoto(_)) => photo(7002, 777),
                Some(enums::InputMedia::UploadedDocument(_)) => {
                    doc_media(8002, "spec_v2.pdf", "application/pdf", 2048)
                }
                _ => return Reply::Error(400, "MEDIA_INVALID".into()),
            };
            lock(&edits_dc).push(req);
            let mut edited = outgoing_media_message(
                msg_id,
                new_text.as_deref().unwrap_or("Old photo caption"),
                updated_media,
            );
            if let enums::Message::Message(ref mut m) = edited {
                m.edit_date = Some(1_700_000_999);
            }
            let updates = enums::Updates::Updates(Box::new(types::Updates {
                updates: vec![enums::Update::EditMessage(types::UpdateEditMessage {
                    message: edited,
                    pts: 500 + msg_id,
                    pts_count: 1,
                })],
                users: vec![],
                chats: vec![],
                date: 1_700_000_999,
                seq: 1,
            }));
            return Reply::Result(updates.to_bytes());
        }
        Reply::Silence
    });

    assert!(app.tick_until(|c| c.snapshot_ref().active_messages.len() == 3));

    // 1. Validation rejects non-replaceable poll, secret chat, empty bytes, and unsent id <= 0.
    for invalid in [
        ReplaceMessageMediaDraft {
            chat: CHAT,
            message_id: 103,
            caption: None,
            kind: AttachmentKind::File,
            file_name: "a.bin".into(),
            mime_type: "application/octet-stream".into(),
            bytes: vec![1, 2, 3],
        },
        ReplaceMessageMediaDraft {
            chat: ChatId::Secret(7),
            message_id: 101,
            caption: None,
            kind: AttachmentKind::Media,
            file_name: "a.png".into(),
            mime_type: "image/png".into(),
            bytes: vec![1, 2, 3],
        },
        ReplaceMessageMediaDraft {
            chat: CHAT,
            message_id: 101,
            caption: None,
            kind: AttachmentKind::Media,
            file_name: "empty.png".into(),
            mime_type: "image/png".into(),
            bytes: vec![],
        },
        ReplaceMessageMediaDraft {
            chat: CHAT,
            message_id: -5,
            caption: None,
            kind: AttachmentKind::Media,
            file_name: "pending.png".into(),
            mime_type: "image/png".into(),
            bytes: vec![1, 2, 3],
        },
    ] {
        app.client
            .dispatch(ClientCommand::ReplaceMessageMedia(Box::new(invalid)));
    }
    for _ in 0..6 {
        app.client.tick();
    }
    assert!(lock(&uploaded_parts).is_empty());
    assert!(lock(&edit_requests).is_empty());

    // 2. Replacing photo 101 with a PNG (kind=Media, caption=None) uploads and calls
    //    messages.editMessage with UploadedPhoto and message=None, preserving caption.
    app.client
        .dispatch(ClientCommand::ReplaceMessageMedia(Box::new(
            ReplaceMessageMediaDraft {
                chat: CHAT,
                message_id: 101,
                caption: None,
                kind: AttachmentKind::Media,
                file_name: "new_photo.png".into(),
                mime_type: "image/png".into(),
                bytes: vec![0x89, b'P', b'N', b'G', 1, 2, 3, 4],
            },
        )));
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .active_messages
            .iter()
            .any(|m| m.id == 101 && m.edited)
    }));

    // 3. Replacing document 102 with a PDF + updated bold caption calls EditMessage with
    //    UploadedDocument(force_file=true) + formatted entities, updating file name & caption.
    app.client
        .dispatch(ClientCommand::ReplaceMessageMedia(Box::new(
            ReplaceMessageMediaDraft {
                chat: CHAT,
                message_id: 102,
                caption: Some("Updated **spec**".into()),
                kind: AttachmentKind::File,
                file_name: "spec_v2.pdf".into(),
                mime_type: "application/pdf".into(),
                bytes: b"%PDF-1.7 replacement".to_vec(),
            },
        )));
    assert!(app.tick_until(|c| {
        c.snapshot_ref().active_messages.iter().any(|m| {
            m.id == 102
                && m.edited
                && m.text == "Updated spec"
                && matches!(
                    &m.attachment,
                    Some(MessageAttachment::Document { file_name, .. }) if file_name == "spec_v2.pdf"
                )
        })
    }));

    let edits = lock(&edit_requests).clone();
    assert_eq!(edits.len(), 2);
    assert_eq!(edits[0].id, 101);
    assert_eq!(edits[0].message, None);
    assert!(matches!(
        edits[0].media,
        Some(enums::InputMedia::UploadedPhoto(_))
    ));
    assert_eq!(edits[1].id, 102);
    assert_eq!(edits[1].message.as_deref(), Some("Updated spec"));
    assert!(matches!(
        &edits[1].media,
        Some(enums::InputMedia::UploadedDocument(doc))
            if doc.force_file && doc.mime_type == "application/pdf"
    ));
    assert!(edits[1].entities.as_ref().is_some_and(|e| e.len() == 1));
    assert_eq!(lock(&uploaded_parts).len(), 2);
}
