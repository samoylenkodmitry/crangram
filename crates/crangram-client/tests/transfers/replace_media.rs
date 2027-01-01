//! Replacing attachments on sent cloud messages (`messages.editMessage` with `media`,
//! `README.md:318`) through public client commands against an in-memory MTProto data center.

use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};

use crangram_client::{
    AttachmentKind, ChatId, ClientCommand, ExportContent, MessageAttachment,
    ReplaceMessageMediaDraft,
    storage::{load_media, message_media_cache_key, save_media},
};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{
        enums,
        functions::{
            messages::{EditMessage, GetHistory, SetTyping},
            upload::{GetFile, SaveFilePart},
        },
        types,
    },
};

use super::support::{CHAT, Reply, SignedIn, blobs::lock, cinema, file, photo};

fn cloud_media_message(
    id: i32,
    out: bool,
    text: &str,
    media: enums::MessageMedia,
) -> enums::Message {
    enums::Message::Message(Box::new(types::Message {
        out,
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
        from_id: Some(enums::Peer::User(types::PeerUser {
            user_id: if out { 5 } else { 77 },
        })),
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

fn outgoing_media_message(id: i32, text: &str, media: enums::MessageMedia) -> enums::Message {
    cloud_media_message(id, true, text, media)
}

fn spoiler_photo(id: i32, size: usize) -> enums::MessageMedia {
    let mut media = photo(id, size);
    if let enums::MessageMedia::Photo(ref mut p) = media {
        p.spoiler = true;
    }
    media
}

fn gif_media_with_thumb(id: i64, name: &str, size: i64, is_gif: bool) -> enums::MessageMedia {
    let mut attributes = vec![
        enums::DocumentAttribute::Filename(types::DocumentAttributeFilename {
            file_name: name.into(),
        }),
        enums::DocumentAttribute::Video(Box::new(types::DocumentAttributeVideo {
            round_message: false,
            supports_streaming: !is_gif,
            nosound: is_gif,
            duration: 3.0,
            w: 320,
            h: 240,
            preload_prefix_size: None,
            video_start_ts: None,
            video_codec: None,
        })),
    ];
    if is_gif {
        attributes.push(enums::DocumentAttribute::Animated(
            types::DocumentAttributeAnimated,
        ));
    }
    enums::MessageMedia::Document(Box::new(types::MessageMediaDocument {
        nopremium: false,
        spoiler: false,
        video: true,
        round: false,
        voice: false,
        document: Some(enums::Document::Document(Box::new(types::Document {
            id,
            access_hash: 11,
            file_reference: vec![1, 2],
            date: 1_700_000_000,
            mime_type: "video/mp4".into(),
            size,
            thumbs: Some(vec![enums::PhotoSize::PhotoSize(Box::new(
                types::PhotoSize {
                    r#type: "m".into(),
                    w: 160,
                    h: 120,
                    size: 16,
                },
            ))]),
            video_thumbs: None,
            dc_id: 2,
            attributes,
        }))),
        alt_documents: None,
        video_cover: None,
        video_timestamp: None,
        ttl_seconds: None,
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
                        cloud_media_message(104, false, "Incoming photo", photo(7004, 512)),
                        outgoing_media_message(105, "Hidden surprise", spoiler_photo(7005, 512)),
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
                Some(enums::InputMedia::UploadedPhoto(p)) => {
                    let mut m = photo(7002 + msg_id, 777);
                    if let enums::MessageMedia::Photo(ref mut mp) = m {
                        mp.spoiler = p.spoiler;
                    }
                    m
                }
                Some(enums::InputMedia::UploadedDocument(d)) => {
                    let mut m = if d.mime_type.starts_with("video/") {
                        gif_media_with_thumb(8002 + i64::from(msg_id), "clip.mp4", 2048, false)
                    } else {
                        doc_media(8002, "spec_v2.pdf", "application/pdf", 2048)
                    };
                    if let enums::MessageMedia::Document(ref mut md) = m {
                        md.spoiler = d.spoiler;
                    }
                    m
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

    assert!(app.tick_until(|c| c.snapshot_ref().active_messages.len() == 5));

    // 1. Validation rejects non-replaceable poll, secret chat, empty bytes, unsent id <= 0,
    //    missing message, incoming message, and replacing a spoiler photo with a plain file.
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
        ReplaceMessageMediaDraft {
            chat: CHAT,
            message_id: 999,
            caption: None,
            kind: AttachmentKind::Media,
            file_name: "missing.png".into(),
            mime_type: "image/png".into(),
            bytes: vec![1, 2, 3],
        },
        ReplaceMessageMediaDraft {
            chat: CHAT,
            message_id: 104,
            caption: None,
            kind: AttachmentKind::Media,
            file_name: "incoming.png".into(),
            mime_type: "image/png".into(),
            bytes: vec![1, 2, 3],
        },
        ReplaceMessageMediaDraft {
            chat: CHAT,
            message_id: 105,
            caption: None,
            kind: AttachmentKind::File,
            file_name: "unhidden.pdf".into(),
            mime_type: "application/pdf".into(),
            bytes: b"%PDF-1.7".to_vec(),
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
    assert!(app.client.snapshot_ref().status_banner.is_some());

    // 2. Replacing photo 101 with a PNG (kind=Media, caption=None) uploads and calls
    //    messages.editMessage with UploadedPhoto(spoiler=false) and message=None.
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
    //    UploadedDocument(force_file=true, spoiler=false) + formatted entities.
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

    // 4. Replacing spoiler photo 105 with a new photo preserves spoiler=true, and replacing
    //    it again with a video also preserves spoiler=true on UploadedDocument.
    app.client
        .dispatch(ClientCommand::ReplaceMessageMedia(Box::new(
            ReplaceMessageMediaDraft {
                chat: CHAT,
                message_id: 105,
                caption: None,
                kind: AttachmentKind::Media,
                file_name: "spoiler_next.png".into(),
                mime_type: "image/png".into(),
                bytes: vec![0x89, b'P', b'N', b'G', 9, 9],
            },
        )));
    assert!(app.tick_until(|c| {
        c.snapshot_ref().active_messages.iter().any(|m| {
            m.id == 105
                && m.edited
                && matches!(
                    &m.attachment,
                    Some(MessageAttachment::Photo { spoiler: true, .. })
                )
        })
    }));
    app.client
        .dispatch(ClientCommand::ReplaceMessageMedia(Box::new(
            ReplaceMessageMediaDraft {
                chat: CHAT,
                message_id: 105,
                caption: None,
                kind: AttachmentKind::Media,
                file_name: "spoiler_clip.mp4".into(),
                mime_type: "video/mp4".into(),
                bytes: b"\x00\x00\x00\x18ftypmp42".to_vec(),
            },
        )));
    assert!(app.tick_until(|c| {
        c.snapshot_ref().active_messages.iter().any(|m| {
            m.id == 105
                && matches!(
                    &m.attachment,
                    Some(MessageAttachment::Video { spoiler: true, .. })
                )
        })
    }));

    let edits = lock(&edit_requests).clone();
    assert_eq!(edits.len(), 4);
    assert_eq!(edits[0].id, 101);
    assert_eq!(edits[0].message, None);
    assert!(matches!(
        &edits[0].media,
        Some(enums::InputMedia::UploadedPhoto(p)) if !p.spoiler
    ));
    assert_eq!(edits[1].id, 102);
    assert_eq!(edits[1].message.as_deref(), Some("Updated spec"));
    assert!(matches!(
        &edits[1].media,
        Some(enums::InputMedia::UploadedDocument(doc))
            if doc.force_file && !doc.spoiler && doc.mime_type == "application/pdf"
    ));
    assert!(edits[1].entities.as_ref().is_some_and(|e| e.len() == 1));
    assert!(matches!(
        &edits[2].media,
        Some(enums::InputMedia::UploadedPhoto(p)) if p.spoiler
    ));
    assert!(matches!(
        &edits[3].media,
        Some(enums::InputMedia::UploadedDocument(doc))
            if !doc.force_file && doc.spoiler && doc.mime_type == "video/mp4"
    ));
    assert_eq!(lock(&uploaded_parts).len(), 4);
}

#[test]
fn replace_media_evicts_disk_cache_drops_late_old_media_and_plays_exports_new_attachment() {
    const OLD_GIF: &[u8] = b"OLD_GIF_CONTENT_1234";
    const NEW_GIF: &[u8] = b"NEW_GIF_CONTENT_567890";
    const OLD_THUMB: &[u8] = b"OLD_THUMB_BYTES";
    const NEW_THUMB: &[u8] = b"NEW_THUMB_BYTES";
    const OLD_PHOTO: &[u8] = b"STALE_LATE_OLD_PHOTO";
    const NEW_PHOTO: &[u8] = b"FRESH_REPLACED_PHOTO";
    const OLD_VID: &[u8] = b"OLD_VIDEO_STREAM_DATA";
    const NEW_VID: &[u8] = b"NEW_VIDEO_STREAM_DATA_2";

    let old_photo_held = Arc::new(AtomicBool::new(false));
    let held_flag = Arc::clone(&old_photo_held);
    let old_photo_flushed = Arc::new(AtomicBool::new(false));
    let flushed_flag = Arc::clone(&old_photo_flushed);
    let allow_new_photo = Arc::new(AtomicBool::new(false));
    let allow_new_flag = Arc::clone(&allow_new_photo);
    let requested_ids = Arc::new(Mutex::new(Vec::<(i64, bool)>::new()));
    let requested_dc = Arc::clone(&requested_ids);

    let mut app = SignedIn::new(move |query| {
        if GetHistory::from_bytes(query).is_ok() {
            return Reply::Result(
                enums::messages::Messages::Messages(Box::new(types::messages::Messages {
                    messages: vec![
                        outgoing_media_message(
                            201,
                            "Gif post",
                            gif_media_with_thumb(8201, "old.mp4", OLD_GIF.len() as i64, true),
                        ),
                        outgoing_media_message(202, "Race photo", photo(7201, OLD_PHOTO.len())),
                        outgoing_media_message(
                            203,
                            "Video post",
                            gif_media_with_thumb(8301, "old_clip.mp4", OLD_VID.len() as i64, false),
                        ),
                    ],
                    topics: vec![],
                    chats: vec![],
                    users: vec![],
                }))
                .to_bytes(),
            );
        }
        if SaveFilePart::from_bytes(query).is_ok() {
            return Reply::Result(true.to_bytes());
        }
        if SetTyping::from_bytes(query).is_ok() {
            flushed_flag.store(true, Ordering::SeqCst);
            return Reply::FlushOldestHeldResult(
                types::upload::File {
                    r#type: enums::storage::FileType::FileUnknown(types::storage::FileUnknown {}),
                    mtime: 0,
                    bytes: OLD_PHOTO.to_vec(),
                }
                .to_bytes(),
            );
        }
        if let Ok(req) = EditMessage::from_bytes(query) {
            let updated_media = match req.id {
                201 => gif_media_with_thumb(8202, "new.mp4", NEW_GIF.len() as i64, true),
                202 => photo(7202, NEW_PHOTO.len()),
                203 => gif_media_with_thumb(8302, "new_clip.mp4", NEW_VID.len() as i64, false),
                _ => return Reply::Error(400, "MSG_ID_INVALID".into()),
            };
            let mut edited = outgoing_media_message(req.id, "Edited", updated_media);
            if let enums::Message::Message(ref mut m) = edited {
                m.edit_date = Some(1_700_001_000 + req.id);
            }
            let updates = enums::Updates::Updates(Box::new(types::Updates {
                updates: vec![enums::Update::EditMessage(types::UpdateEditMessage {
                    message: edited,
                    pts: 700 + req.id,
                    pts_count: 1,
                })],
                users: vec![],
                chats: vec![],
                date: 1_700_001_000 + req.id,
                seq: 2,
            }));
            return Reply::Result(updates.to_bytes());
        }
        if let Ok(req) = GetFile::from_bytes(query) {
            match req.location {
                enums::InputFileLocation::InputPhotoFileLocation(loc) => {
                    lock(&requested_dc).push((loc.id, false));
                    match loc.id {
                        7201 => {
                            held_flag.store(true, Ordering::SeqCst);
                            return Reply::Hold;
                        }
                        7202 => {
                            if allow_new_flag.load(Ordering::SeqCst) {
                                return file(NEW_PHOTO.to_vec());
                            }
                            return Reply::Error(420, "FLOOD_WAIT_0".into());
                        }
                        _ => {}
                    }
                }
                enums::InputFileLocation::InputDocumentFileLocation(loc) => {
                    let is_thumb = !loc.thumb_size.is_empty();
                    lock(&requested_dc).push((loc.id, is_thumb));
                    let payload: &[u8] = match (loc.id, is_thumb) {
                        (8201 | 8301, true) => OLD_THUMB,
                        (8202 | 8302, true) => NEW_THUMB,
                        (8201, false) => OLD_GIF,
                        (8202, false) => NEW_GIF,
                        (8301, false) => OLD_VID,
                        (8302, false) => NEW_VID,
                        _ => return Reply::unknown(),
                    };
                    let offset = usize::try_from(req.offset).unwrap_or(0);
                    let limit = usize::try_from(req.limit).unwrap_or(payload.len());
                    let end = payload.len().min(offset.saturating_add(limit));
                    return file(payload[offset.min(end)..end].to_vec());
                }
                _ => {}
            }
        }
        Reply::Silence
    });

    // Warm up disk caches for GIF 201 (stream) and video 203 (thumb + stream),
    // while keeping photo 202's old download in flight (held on the server).
    assert!(app.tick_until(|c| {
        old_photo_held.load(Ordering::SeqCst)
            && c.snapshot_ref().active_messages.iter().any(|m| {
                m.id == 201
                    && matches!(
                        &m.attachment,
                        Some(MessageAttachment::Video {
                            downloaded: true,
                            ..
                        })
                    )
            })
            && c.snapshot_ref().active_messages.iter().any(|m| {
                m.id == 203
                    && matches!(
                        &m.attachment,
                        Some(MessageAttachment::Video { thumb_bytes: Some(b), .. })
                            if b.as_slice() == OLD_THUMB
                    )
            })
    }));
    let old_animation = cinema::stream(&mut app, 201, OLD_GIF.len());
    assert_eq!(
        cinema::read(&mut app, &old_animation, 0, OLD_GIF.len()).expect("old animation"),
        OLD_GIF
    );
    // An upgrade may leave a legacy message-keyed blob alongside the current stream.
    let gif_cache_key = message_media_cache_key(CHAT, 201);
    save_media(&gif_cache_key, OLD_GIF).expect("legacy animation cache");
    let vid_thumb_key = format!("cloud_thumb_{}_203", CHAT.stable_key());
    assert_eq!(
        load_media(&gif_cache_key).ok().flatten(),
        Some(OLD_GIF.to_vec())
    );
    assert_eq!(
        load_media(&vid_thumb_key).ok().flatten(),
        Some(OLD_THUMB.to_vec())
    );

    // Warm up old video 203 playback too.
    let old_stream = cinema::stream(&mut app, 203, OLD_VID.len());
    assert_eq!(
        cinema::read(&mut app, &old_stream, 0, OLD_VID.len()).expect("old video"),
        OLD_VID
    );

    // 1. Replace photo 202 while old photo 7201 is in flight. Deliver the stale 7201 reply
    //    late via SetTyping BEFORE allowing 7202 to succeed: stale 7201 must be dropped,
    //    never overwriting 202, and then 7202 renders and exports NEW_PHOTO.
    app.client
        .dispatch(ClientCommand::ReplaceMessageMedia(Box::new(
            ReplaceMessageMediaDraft {
                chat: CHAT,
                message_id: 202,
                caption: None,
                kind: AttachmentKind::Media,
                file_name: "fresh.png".into(),
                mime_type: "image/png".into(),
                bytes: NEW_PHOTO.to_vec(),
            },
        )));
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .active_messages
            .iter()
            .any(|m| m.id == 202 && m.edited)
    }));
    app.client.dispatch(ClientCommand::SendTyping(CHAT));
    assert!(app.tick_until(|_| old_photo_flushed.load(Ordering::SeqCst)));
    for _ in 0..8 {
        app.client.tick();
    }
    assert!(app.client.snapshot_ref().active_messages.iter().any(|m| {
        m.id == 202
            && !matches!(
                &m.attachment,
                Some(MessageAttachment::Photo { bytes: Some(b), .. }) if b.as_slice() == OLD_PHOTO
            )
    }));
    allow_new_photo.store(true, Ordering::SeqCst);
    assert!(app.tick_until(|c| {
        c.snapshot_ref().active_messages.iter().any(|m| {
            m.id == 202
                && matches!(
                    &m.attachment,
                    Some(MessageAttachment::Photo { bytes: Some(b), still: crangram_client::PhotoStill::Original, .. })
                        if b.as_slice() == NEW_PHOTO
                )
        })
    }));
    app.client.dispatch(ClientCommand::RequestExportMedia {
        chat: CHAT,
        message_id: 202,
    });
    assert!(app.tick_until(|c| c.snapshot_ref().pending_export.is_some()));
    let photo_export = app
        .client
        .snapshot_ref()
        .pending_export
        .clone()
        .expect("exported photo");
    assert!(matches!(
        photo_export.content,
        ExportContent::Bytes(bytes) if bytes.as_slice() == NEW_PHOTO
    ));
    app.client.dispatch(ClientCommand::ClearPendingExport);

    // 2. Replace warmed-up GIF 201: old disk blob must be evicted so 8202 is fetched fresh,
    //    and playback + export both serve NEW_GIF (never OLD_GIF).
    app.client
        .dispatch(ClientCommand::ReplaceMessageMedia(Box::new(
            ReplaceMessageMediaDraft {
                chat: CHAT,
                message_id: 201,
                caption: None,
                kind: AttachmentKind::Media,
                file_name: "new.gif".into(),
                mime_type: "image/gif".into(),
                bytes: NEW_GIF.to_vec(),
            },
        )));
    assert!(app.tick_until(|c| {
        c.snapshot_ref().active_messages.iter().any(|m| {
            m.id == 201
                && m.edited
                && matches!(
                    &m.attachment,
                    Some(MessageAttachment::Video {
                        file_name,
                        downloaded: true,
                        ..
                    }) if file_name == "new.mp4"
                )
        })
    }));
    assert!(lock(&requested_ids).contains(&(8202, false)));
    assert_eq!(
        load_media(&gif_cache_key).expect("legacy animation lookup"),
        None
    );
    let new_gif_stream = cinema::stream(&mut app, 201, NEW_GIF.len());
    assert_eq!(
        cinema::read(&mut app, &new_gif_stream, 0, NEW_GIF.len()).expect("new gif playback"),
        NEW_GIF
    );
    app.client.dispatch(ClientCommand::RequestExportMedia {
        chat: CHAT,
        message_id: 201,
    });
    assert!(app.tick_until(|c| c.snapshot_ref().pending_export.is_some()));
    let gif_export = app
        .client
        .snapshot_ref()
        .pending_export
        .clone()
        .expect("exported gif");
    assert_stream_export(gif_export.content, NEW_GIF);
    app.client.dispatch(ClientCommand::ClearPendingExport);

    // 3. Replace warmed-up streaming video 203: old message-keyed thumbnail on disk must be
    //    evicted so 8302's thumbnail downloads fresh, and playback + file export serve NEW_VID.
    app.client
        .dispatch(ClientCommand::ReplaceMessageMedia(Box::new(
            ReplaceMessageMediaDraft {
                chat: CHAT,
                message_id: 203,
                caption: None,
                kind: AttachmentKind::Media,
                file_name: "new_clip.mp4".into(),
                mime_type: "video/mp4".into(),
                bytes: NEW_VID.to_vec(),
            },
        )));
    assert!(app.tick_until(|c| {
        c.snapshot_ref().active_messages.iter().any(|m| {
            m.id == 203
                && m.edited
                && matches!(
                    &m.attachment,
                    Some(MessageAttachment::Video {
                        file_name,
                        thumb_bytes: Some(tb),
                        ..
                    }) if file_name == "new_clip.mp4" && tb.as_slice() == NEW_THUMB
                )
        })
    }));
    assert!(lock(&requested_ids).contains(&(8302, true)));
    assert_eq!(
        load_media(&vid_thumb_key).ok().flatten(),
        Some(NEW_THUMB.to_vec())
    );
    let new_vid_stream = cinema::stream(&mut app, 203, NEW_VID.len());
    assert_eq!(
        cinema::read(&mut app, &new_vid_stream, 0, NEW_VID.len()).expect("new video playback"),
        NEW_VID
    );
    app.client.dispatch(ClientCommand::RequestExportMedia {
        chat: CHAT,
        message_id: 203,
    });
    assert!(app.tick_until(|c| c.snapshot_ref().pending_export.is_some()));
    let vid_export = app
        .client
        .snapshot_ref()
        .pending_export
        .clone()
        .expect("exported video");
    assert_stream_export(vid_export.content, NEW_VID);
}

fn assert_stream_export(content: ExportContent, expected: &[u8]) {
    let ExportContent::File(media) = content else {
        panic!("expected a file export for streamed media");
    };
    let mut exported = vec![0u8; expected.len()];
    let read = cranpose_services::MediaByteSource::read_at(
        &media,
        0,
        &mut exported,
        std::time::Duration::ZERO,
    )
    .expect("read complete export");
    assert_eq!(&exported[..read], expected);
}
