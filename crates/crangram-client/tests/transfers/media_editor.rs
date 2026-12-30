//! Offline integration tests for pre-send media editing (`M02`).

use std::sync::{Arc, Mutex};

use crangram_client::{
    CaptionPlacement, ClientCommand, CropHandle, CropPreset, CropRect, DrawPoint, DrawStroke,
    DrawStrokeColor, EditedMediaRequest, MediaDeliveryFormat, MediaEditSpec, MediaOverlay,
    MediaQuality, MediaRotation, MediaSpoilerMode, PhotoAdjustments, RgbaImage, StickerBadgeKind,
    adjust_crop_rect, apply_media_edits,
    client::DraftTarget,
    decode_png, encode_png,
    model::{ChatId, MessageAttachment},
};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{
        enums,
        functions::{
            messages::{GetDialogs, GetHistory, SendMedia},
            upload::SaveFilePart,
        },
        types,
    },
};

use super::support::{Reply, SignedIn, blobs::lock};

const PEER_USER_ID: i64 = 7_700_222;
const PEER_ACCESS_HASH: i64 = 88_222;

fn peer_user(id: i64, access_hash: i64) -> enums::User {
    enums::User::User(Box::new(types::User {
        self_: false,
        contact: true,
        mutual_contact: true,
        deleted: false,
        bot: false,
        bot_chat_history: false,
        bot_nochats: false,
        verified: false,
        restricted: false,
        min: false,
        bot_inline_geo: false,
        support: false,
        scam: false,
        apply_min_photo: false,
        fake: false,
        bot_attach_menu: false,
        premium: false,
        attach_menu_enabled: false,
        bot_can_edit: false,
        close_friend: false,
        stories_hidden: false,
        stories_unavailable: false,
        contact_require_premium: false,
        bot_business: false,
        bot_has_main_app: false,
        bot_forum_view: false,
        bot_forum_can_manage_topics: false,
        bot_can_manage_bots: false,
        bot_guestchat: false,
        bot_guard: false,
        bot_forum_sidebar: false,
        id,
        access_hash: Some(access_hash),
        first_name: Some("Alice".into()),
        last_name: None,
        username: Some("alice".into()),
        phone: None,
        photo: None,
        status: None,
        bot_info_version: None,
        restriction_reason: None,
        bot_inline_placeholder: None,
        lang_code: None,
        emoji_status: None,
        usernames: None,
        stories_max_id: None,
        color: None,
        profile_color: None,
        bot_active_users: None,
        bot_verification_icon: None,
        send_paid_messages_stars: None,
        linked_community_id: None,
    }))
}

fn dialogs_reply() -> Reply {
    Reply::Result(
        enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
            dialogs: vec![enums::Dialog::Dialog(Box::new(types::Dialog {
                pinned: false,
                unread_mark: false,
                view_forum_as_messages: false,
                spam: false,
                peer: enums::Peer::User(types::PeerUser {
                    user_id: PEER_USER_ID,
                }),
                top_message: 1,
                read_inbox_max_id: 1,
                read_outbox_max_id: 1,
                unread_count: 0,
                unread_mentions_count: 0,
                unread_reactions_count: 0,
                unread_poll_votes_count: 0,
                notify_settings: types::PeerNotifySettings {
                    show_previews: None,
                    silent: None,
                    mute_until: None,
                    ios_sound: None,
                    android_sound: None,
                    other_sound: None,
                    stories_muted: None,
                    stories_hide_sender: None,
                    stories_ios_sound: None,
                    stories_android_sound: None,
                    stories_other_sound: None,
                },
                pts: None,
                draft: None,
                folder_id: None,
                ttl_period: None,
            }))],
            messages: vec![],
            chats: vec![],
            users: vec![peer_user(PEER_USER_ID, PEER_ACCESS_HASH)],
            topics: None,
        }))
        .to_bytes(),
    )
}

fn test_rgba_png(width: u32, height: u32) -> Vec<u8> {
    let mut pixels = vec![0u8; (width as usize) * (height as usize) * 4];
    for y in 0..height {
        for x in 0..width {
            let idx = ((y as usize) * (width as usize) + (x as usize)) * 4;
            pixels[idx] = ((x * 255) / width.max(1)) as u8;
            pixels[idx + 1] = ((y * 255) / height.max(1)) as u8;
            pixels[idx + 2] = 60;
            pixels[idx + 3] = 255;
        }
    }
    let img = RgbaImage::new(width, height, pixels).expect("valid test rgba");
    encode_png(&img, 6).expect("encode test png")
}

#[test]
fn send_edited_media_crops_rotates_draws_scales_and_sets_spoiler_and_invert_media() {
    let uploaded_bytes = Arc::new(Mutex::new(Vec::<u8>::new()));
    let uploaded_c = Arc::clone(&uploaded_bytes);
    let observed_send = Arc::new(Mutex::new(Option::<(bool, bool, String)>::None));
    let send_c = Arc::clone(&observed_send);

    let mut app = SignedIn::new(move |body| {
        if let Ok(req) = GetDialogs::from_bytes(body) {
            if req.folder_id == Some(1) {
                return Reply::Result(
                    enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
                        dialogs: vec![],
                        messages: vec![],
                        chats: vec![],
                        users: vec![],
                        topics: None,
                    }))
                    .to_bytes(),
                );
            }
            return dialogs_reply();
        }
        if GetHistory::from_bytes(body).is_ok() {
            return Reply::Result(
                enums::messages::Messages::Messages(Box::new(types::messages::Messages {
                    messages: vec![],
                    topics: vec![],
                    chats: vec![],
                    users: vec![peer_user(PEER_USER_ID, PEER_ACCESS_HASH)],
                }))
                .to_bytes(),
            );
        }
        if let Ok(part) = SaveFilePart::from_bytes(body) {
            lock(&uploaded_c).extend_from_slice(&part.bytes);
            return Reply::Result(true.to_bytes());
        }
        if let Ok(send) = SendMedia::from_bytes(body) {
            let spoiler = match send.media {
                enums::InputMedia::UploadedPhoto(photo) => photo.spoiler,
                other => panic!("expected UploadedPhoto, got {other:?}"),
            };
            *lock(&send_c) = Some((spoiler, send.invert_media, send.message));
            return Reply::Result(
                enums::Updates::Updates(Box::new(types::Updates {
                    updates: vec![enums::Update::MessageId(types::UpdateMessageId {
                        id: 500,
                        random_id: send.random_id,
                    })],
                    users: vec![],
                    chats: vec![],
                    date: 1_700_000_200,
                    seq: 1,
                }))
                .to_bytes(),
            );
        }
        Reply::Silence
    });

    let chat = ChatId::User(PEER_USER_ID);
    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.iter().any(|d| d.id == chat)));
    app.client.dispatch(ClientCommand::OpenChat(Some(chat)));

    let source_png = test_rgba_png(1000, 800);
    let request = EditedMediaRequest {
        effect_id: None,
        file_name: "sunset.jpg".to_owned(),
        mime_type: "image/jpeg".to_owned(),
        bytes: source_png,
        decoded_rgba: None,
        caption: "Look **here**".to_owned(),
        spec: MediaEditSpec {
            crop: CropRect::from_preset(CropPreset::Square, 1000, 800),
            rotation: MediaRotation::Deg90,
            adjustments: PhotoAdjustments::default(),
            strokes: vec![DrawStroke {
                color: DrawStrokeColor::Crimson,
                radius_permille: 40,
                points: vec![DrawPoint {
                    x_permille: 500,
                    y_permille: 500,
                }],
            }],
            overlays: Vec::new(),
            spoiler: MediaSpoilerMode::Spoiler,
            caption_placement: CaptionPlacement::Above,
            quality: MediaQuality::Compact,
            delivery: MediaDeliveryFormat::CompressedPhoto,
        },
        delivery: crangram_client::SendDeliveryMode::Normal,
        reply: None,
    };

    app.client.dispatch(ClientCommand::SendEditedMedia {
        target: DraftTarget {
            chat,
            topic_id: None,
        },
        request: Box::new(request),
    });

    assert!(app.tick_until(|_| lock(&observed_send).is_some()));

    let (spoiler, invert_media, message) = lock(&observed_send)
        .clone()
        .expect("messages.sendMedia called");
    assert!(spoiler, "MediaSpoilerMode::Spoiler must set spoiler");
    assert!(
        invert_media,
        "CaptionPlacement::Above must set invert_media"
    );
    assert_eq!(message, "Look here");

    let decoded = decode_png(&lock(&uploaded_bytes)).expect("uploaded bytes must be edited PNG");
    assert_eq!(decoded.width, 720);
    assert_eq!(decoded.height, 720);
    assert_eq!(decoded.pixel(360, 360), DrawStrokeColor::Crimson.rgba());

    let snap = app.client.snapshot_ref();
    let msg = snap
        .active_messages
        .iter()
        .find(|m| m.outgoing)
        .expect("optimistic edited photo");
    assert!(matches!(
        msg.attachment,
        Some(MessageAttachment::Photo {
            width: 720,
            height: 720,
            ..
        })
    ));
}

#[test]
fn send_edited_media_as_original_file_preserves_bytes_and_sets_force_file() {
    let uploaded_bytes = Arc::new(Mutex::new(Vec::<u8>::new()));
    let uploaded_c = Arc::clone(&uploaded_bytes);
    let observed_doc = Arc::new(Mutex::new(Option::<(bool, bool, bool, String)>::None));
    let doc_c = Arc::clone(&observed_doc);

    let mut app = SignedIn::new(move |body| {
        if let Ok(req) = GetDialogs::from_bytes(body) {
            if req.folder_id == Some(1) {
                return Reply::Result(
                    enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
                        dialogs: vec![],
                        messages: vec![],
                        chats: vec![],
                        users: vec![],
                        topics: None,
                    }))
                    .to_bytes(),
                );
            }
            return dialogs_reply();
        }
        if GetHistory::from_bytes(body).is_ok() {
            return Reply::Result(
                enums::messages::Messages::Messages(Box::new(types::messages::Messages {
                    messages: vec![],
                    topics: vec![],
                    chats: vec![],
                    users: vec![peer_user(PEER_USER_ID, PEER_ACCESS_HASH)],
                }))
                .to_bytes(),
            );
        }
        if let Ok(part) = SaveFilePart::from_bytes(body) {
            lock(&uploaded_c).extend_from_slice(&part.bytes);
            return Reply::Result(true.to_bytes());
        }
        if let Ok(send) = SendMedia::from_bytes(body) {
            let (force_file, spoiler, mime) = match send.media {
                enums::InputMedia::UploadedDocument(doc) => {
                    (doc.force_file, doc.spoiler, doc.mime_type)
                }
                other => panic!("expected UploadedDocument, got {other:?}"),
            };
            *lock(&doc_c) = Some((force_file, spoiler, send.invert_media, mime));
            return Reply::Result(
                enums::Updates::Updates(Box::new(types::Updates {
                    updates: vec![enums::Update::MessageId(types::UpdateMessageId {
                        id: 501,
                        random_id: send.random_id,
                    })],
                    users: vec![],
                    chats: vec![],
                    date: 1_700_000_201,
                    seq: 2,
                }))
                .to_bytes(),
            );
        }
        Reply::Silence
    });

    let chat = ChatId::User(PEER_USER_ID);
    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.iter().any(|d| d.id == chat)));
    app.client.dispatch(ClientCommand::OpenChat(Some(chat)));

    let raw_bytes = b"exact-original-uncompressed-payload".to_vec();
    let request = EditedMediaRequest {
        effect_id: None,
        file_name: "raw_capture.jpg".to_owned(),
        mime_type: "image/jpeg".to_owned(),
        bytes: raw_bytes.clone(),
        decoded_rgba: None,
        caption: "Original".to_owned(),
        spec: MediaEditSpec {
            crop: CropRect::FULL,
            rotation: MediaRotation::Deg0,
            adjustments: PhotoAdjustments::default(),
            strokes: Vec::new(),
            overlays: Vec::new(),
            spoiler: MediaSpoilerMode::Visible,
            caption_placement: CaptionPlacement::Below,
            quality: MediaQuality::Original,
            delivery: MediaDeliveryFormat::OriginalFile,
        },
        delivery: crangram_client::SendDeliveryMode::Normal,
        reply: None,
    };

    app.client.dispatch(ClientCommand::SendEditedMedia {
        target: DraftTarget {
            chat,
            topic_id: None,
        },
        request: Box::new(request),
    });

    assert!(app.tick_until(|_| lock(&observed_doc).is_some()));

    let (force_file, spoiler, invert_media, mime) = lock(&observed_doc)
        .clone()
        .expect("messages.sendMedia called");
    assert!(force_file, "OriginalFile must set force_file");
    assert!(!spoiler);
    assert!(!invert_media);
    assert_eq!(mime, "image/jpeg");
    assert_eq!(*lock(&uploaded_bytes), raw_bytes);
}

#[test]
fn freeform_crop_adjustments_blur_and_movable_overlays_transform_output_pixels() {
    let (w, h) = (80u32, 60u32);
    let mut pixels = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let i = ((y * w + x) * 4) as usize;
            let rgba = if x < w / 2 {
                [30, 60, 180, 255]
            } else {
                [210, 80, 50, 255]
            };
            pixels[i..i + 4].copy_from_slice(&rgba);
        }
    }
    let src = RgbaImage::new(w, h, pixels).expect("valid source");

    let crop = adjust_crop_rect(CropRect::FULL, CropHandle::TopLeft, 100, 100);
    let crop = adjust_crop_rect(crop, CropHandle::BottomRight, -100, -100);
    assert_eq!(crop.left_permille, 100);
    assert_eq!(crop.top_permille, 100);
    assert_eq!(crop.width_permille, 800);
    assert_eq!(crop.height_permille, 800);

    let mut spec = MediaEditSpec {
        crop,
        adjustments: PhotoAdjustments {
            exposure: 40,
            contrast: 20,
            saturation: -100,
            warmth: 0,
            blur_radius: 3,
        },
        quality: MediaQuality::Original,
        ..MediaEditSpec::default()
    };
    let adjusted = apply_media_edits(&src, &spec).expect("apply adjustments");
    assert_eq!(adjusted.width, 64);
    assert_eq!(adjusted.height, 48);
    let left_px = adjusted.pixel(4, 24);
    assert_eq!(left_px[0], left_px[1]);
    assert_eq!(left_px[1], left_px[2]);
    let seam_px = adjusted.pixel(31, 24);
    assert!(
        seam_px[0] > left_px[0],
        "separable blur must blend bright right half across seam"
    );

    let mut text = MediaOverlay::Text {
        text: "HI".to_owned(),
        color: DrawStrokeColor::White,
        x_permille: 250,
        y_permille: 250,
        scale_permille: 120,
    };
    text.translate(500, 500);
    assert_eq!(text.center_permille(), (750, 750));

    let arrow = MediaOverlay::Arrow {
        start: DrawPoint {
            x_permille: 150,
            y_permille: 500,
        },
        end: DrawPoint {
            x_permille: 850,
            y_permille: 500,
        },
        color: DrawStrokeColor::Emerald,
        thickness_permille: 20,
    };
    let sticker = MediaOverlay::Sticker {
        badge: StickerBadgeKind::Star,
        color: DrawStrokeColor::Amber,
        x_permille: 250,
        y_permille: 250,
        scale_permille: 220,
    };
    spec.adjustments = PhotoAdjustments::default();
    spec.overlays = vec![text, arrow, sticker];
    let with_overlays = apply_media_edits(&src, &spec).expect("apply overlays");
    let plain = apply_media_edits(
        &src,
        &MediaEditSpec {
            crop,
            quality: MediaQuality::Original,
            ..MediaEditSpec::default()
        },
    )
    .expect("plain crop");
    assert_ne!(
        with_overlays.pixels, plain.pixels,
        "text, arrow, and sticker overlays must rasterize onto output"
    );
    let star_px = with_overlays.pixel(16, 12);
    assert_eq!(star_px, DrawStrokeColor::Amber.rgba());
}

#[test]
fn send_edited_video_muted_gif_sets_nosound_video_and_animated_attribute() {
    let uploaded = Arc::new(Mutex::new(Vec::<u8>::new()));
    let parts = Arc::clone(&uploaded);
    let observed = Arc::new(Mutex::new(None::<(bool, bool, bool, bool)>));
    let observed_c = Arc::clone(&observed);

    let mut app = SignedIn::new(move |body| {
        if let Ok(req) = GetDialogs::from_bytes(body) {
            if req.folder_id == Some(1) {
                return Reply::Result(
                    enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
                        dialogs: vec![],
                        messages: vec![],
                        chats: vec![],
                        users: vec![],
                        topics: None,
                    }))
                    .to_bytes(),
                );
            }
            return dialogs_reply();
        }
        if GetHistory::from_bytes(body).is_ok() {
            return Reply::Result(
                enums::messages::Messages::Messages(Box::new(types::messages::Messages {
                    messages: vec![],
                    topics: vec![],
                    chats: vec![],
                    users: vec![peer_user(PEER_USER_ID, PEER_ACCESS_HASH)],
                }))
                .to_bytes(),
            );
        }
        if let Ok(part) = SaveFilePart::from_bytes(body) {
            lock(&parts).extend_from_slice(&part.bytes);
            return Reply::Result(true.to_bytes());
        }
        if let Ok(send) = SendMedia::from_bytes(body) {
            if let enums::InputMedia::UploadedDocument(doc) = send.media {
                let has_animated = doc
                    .attributes
                    .iter()
                    .any(|a| matches!(a, enums::DocumentAttribute::Animated(_)));
                let has_nosound_attr = doc
                    .attributes
                    .iter()
                    .any(|a| matches!(a, enums::DocumentAttribute::Video(v) if v.nosound && v.w == 32 && v.h == 24 && v.duration > 0.0));
                *lock(&observed_c) = Some((
                    doc.nosound_video,
                    doc.force_file,
                    has_animated,
                    has_nosound_attr,
                ));
            }
            return Reply::Result(
                enums::Updates::Updates(Box::new(types::Updates {
                    updates: vec![enums::Update::MessageId(types::UpdateMessageId {
                        id: 502,
                        random_id: send.random_id,
                    })],
                    users: vec![],
                    chats: vec![],
                    date: 1_700_000_202,
                    seq: 3,
                }))
                .to_bytes(),
            );
        }
        Reply::Silence
    });

    let chat = ChatId::User(PEER_USER_ID);
    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.iter().any(|d| d.id == chat)));
    app.client.dispatch(ClientCommand::OpenChat(Some(chat)));

    let request = EditedMediaRequest {
        effect_id: None,
        file_name: "clip.mp4".to_owned(),
        mime_type: "video/mp4".to_owned(),
        bytes: include_bytes!("../support/tone.mp4").to_vec(),
        decoded_rgba: None,
        caption: String::new(),
        spec: MediaEditSpec {
            quality: MediaQuality::Original,
            delivery: MediaDeliveryFormat::MutedGif,
            ..MediaEditSpec::default()
        },
        delivery: crangram_client::SendDeliveryMode::Normal,
        reply: None,
    };
    app.client.dispatch(ClientCommand::SendEditedMedia {
        target: DraftTarget {
            chat,
            topic_id: None,
        },
        request: Box::new(request),
    });

    assert!(app.tick_until(|_| lock(&observed).is_some()));
    // This synthetic clip has three video frames and a separate AAC test tone.
    let bytes = lock(&uploaded);
    let movie = mp4_track::Mp4Reader::open(std::io::Cursor::new(bytes.as_slice())).expect("MP4");
    assert_eq!(
        movie.tracks().len(),
        1,
        "the upload must omit the audio track"
    );
    let track = &movie.tracks()[0];
    assert_eq!(track.kind, mp4_track::TrackKind::Video);
    assert_eq!(track.sample_count, 3);
    let source = include_bytes!("../support/tone.mp4");
    let input = mp4_track::Mp4Reader::open(std::io::Cursor::new(source)).expect("source MP4");
    let audio = input
        .tracks()
        .iter()
        .find(|track| track.kind == mp4_track::TrackKind::Audio)
        .expect("audio fixture");
    for info in input.samples(audio.id).expect("AAC samples") {
        let offset = info.offset as usize;
        let encoded = &source[offset..offset + info.size as usize];
        assert!(
            !bytes.windows(encoded.len()).any(|w| w == encoded),
            "AAC bytes leaked"
        );
    }
    let (nosound_video, force_file, has_animated, has_nosound_attr) =
        lock(&observed).expect("SendMedia dispatched");
    assert!(nosound_video, "MutedGif must set nosound_video");
    assert!(!force_file, "MutedGif must not send as plain file");
    assert!(
        has_animated,
        "MutedGif must attach DocumentAttributeAnimated"
    );
    assert!(
        has_nosound_attr,
        "MutedGif must attach DocumentAttributeVideo with nosound=true"
    );
}

#[test]
fn muted_gif_rejects_unsupported_input_without_exposing_the_original() {
    let spec = MediaEditSpec {
        quality: MediaQuality::Original,
        delivery: MediaDeliveryFormat::MutedGif,
        ..MediaEditSpec::default()
    };
    assert!(
        crangram_client::process_media_bytes(b"bad clip", "clip.mp4", "video/mp4", None, &spec)
            .is_err()
    );
}
