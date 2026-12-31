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

pub(super) const PEER_USER_ID: i64 = 7_700_222;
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

pub(super) fn edited_photo(spec: MediaEditSpec, width: u32, height: u32) -> ClientCommand {
    ClientCommand::SendEditedMedia {
        target: DraftTarget {
            chat: ChatId::User(PEER_USER_ID),
            topic_id: None,
        },
        request: Box::new(EditedMediaRequest {
            effect_id: None,
            file_name: "sample.png".into(),
            mime_type: "image/png".into(),
            bytes: test_rgba_png(width, height),
            decoded_rgba: None,
            caption: "Draft".into(),
            spec,
            reply: None,
            delivery: crangram_client::SendDeliveryMode::Normal,
        }),
    }
}

pub(super) fn photo_session(mut handle: impl FnMut(&[u8]) -> Reply + Send + 'static) -> SignedIn {
    let mut app = SignedIn::new(move |body| {
        if let Ok(req) = GetDialogs::from_bytes(body)
            && req.folder_id != Some(1)
        {
            return dialogs_reply();
        }
        handle(body)
    });
    let chat = ChatId::User(PEER_USER_ID);
    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.iter().any(|d| d.id == chat)));
    app.client.dispatch(ClientCommand::OpenChat(Some(chat)));
    app
}

#[test]
fn live_photo_does_not_upload_a_still_when_the_companion_is_invalid_or_rejected() {
    use crangram_client::{LivePhotoMode, SharedBytes};
    let mut app = photo_session(|body| {
        if SaveFilePart::from_bytes(body).is_ok() {
            return Reply::Result(true.to_bytes());
        }
        if crangram_tl::api::functions::messages::UploadMedia::from_bytes(body).is_ok() {
            return Reply::Result(enums::MessageMedia::Empty(types::MessageMediaEmpty).to_bytes());
        }
        assert!(
            SendMedia::from_bytes(body).is_err(),
            "missing video cannot send a photo"
        );
        Reply::Silence
    });
    let request = |clip| {
        edited_photo(
            MediaEditSpec {
                live_photo: LivePhotoMode::Motion,
                live_video_bytes: clip,
                ..MediaEditSpec::default()
            },
            16,
            16,
        )
    };
    for clip in [None, Some(SharedBytes::from(b"ftypisom".to_vec()))] {
        app.client.dispatch(request(clip));
        app.client.tick();
        assert!(app.client.snapshot_ref().active_messages.is_empty());
        assert!(
            app.client
                .snapshot_ref()
                .status_banner
                .as_deref()
                .is_some_and(|s| s.contains("valid MP4"))
        );
    }
    let clip = synthetic_multi_keyframe_mp4(4, 250, 64, 64);
    app.client.dispatch(request(Some(SharedBytes::from(clip))));
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .status_banner
            .as_deref()
            .is_some_and(|s| s.contains("did not accept the motion clip"))
    }));
}

#[test]
fn photo_quality_changes_upload_dimensions_without_upscaling_the_original() {
    for (quality, width, expected) in [
        (MediaQuality::Standard, 2800, 1280),
        (MediaQuality::High, 2800, 2560),
        (MediaQuality::High, 360, 360),
    ] {
        let uploaded = Arc::new(Mutex::new(Vec::new()));
        let capture = Arc::clone(&uploaded);
        let mut app = photo_session(move |body| {
            if let Ok(part) = SaveFilePart::from_bytes(body) {
                lock(&capture).extend_from_slice(&part.bytes);
                return Reply::Result(true.to_bytes());
            }
            Reply::Silence
        });
        app.client.dispatch(edited_photo(
            MediaEditSpec {
                quality,
                ..MediaEditSpec::default()
            },
            width,
            width / 8,
        ));
        assert!(app.tick_until(|_| decode_png(&lock(&uploaded)).is_ok()));
        let image = decode_png(&lock(&uploaded)).expect("uploaded photo");
        assert_eq!((image.width, image.height), (expected, expected / 8));
    }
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

pub(super) fn synthetic_multi_keyframe_mp4(
    frame_count: usize,
    step_ms: u64,
    w: u32,
    h: u32,
) -> Vec<u8> {
    let frames: Vec<crangram_client::CapturedRgbaFrame> = (0..frame_count)
        .map(|idx| {
            let mut rgba = vec![0u8; (w as usize) * (h as usize) * 4];
            let r = ((idx * 41) % 255) as u8;
            let g = ((idx * 73 + 40) % 255) as u8;
            let b = ((idx * 109 + 80) % 255) as u8;
            for px in rgba.as_chunks_mut::<4>().0 {
                *px = [r, g, b, 255];
            }
            crangram_client::CapturedRgbaFrame::new(w, h, rgba, (idx as u64) * step_ms)
                .expect("valid captured frame")
        })
        .collect();
    crangram_client::recompress_rgba_video(&frames, MediaQuality::Original)
        .expect("encode multi-keyframe mp4")
}

#[test]
fn video_trim_and_recompress_clips_keyframes_reduces_size_and_scales_rgba() {
    let source = synthetic_multi_keyframe_mp4(6, 500, 64, 64);
    let probe = crangram_client::probe_video_mp4(&source).expect("probe mp4");
    assert_eq!(probe.width, 64);
    assert_eq!(probe.height, 64);
    assert_eq!(probe.sample_count, 6);
    assert!(
        probe.duration_ms >= 2500,
        "duration_ms={}",
        probe.duration_ms
    );
    assert_eq!(probe.keyframe_ms.len(), 6);

    // Keyframe-aligned trim to [500ms, 1500ms) keeps 2 samples (500ms and 1000ms).
    let trimmed = crangram_client::process_media_bytes(
        &source,
        "demo.mp4",
        "video/mp4",
        None,
        &MediaEditSpec {
            quality: MediaQuality::Original,
            video_trim: crangram_client::VideoTrimRange {
                start_ms: 500,
                end_ms: 1500,
            },
            ..MediaEditSpec::default()
        },
    )
    .expect("trim video");
    let trimmed_probe = crangram_client::probe_video_mp4(&trimmed.bytes).expect("probe trimmed");
    assert_eq!(trimmed_probe.sample_count, 2);
    assert!(trimmed_probe.duration_ms < probe.duration_ms);
    assert!(trimmed.bytes.len() < source.len());

    // Compact recompression decimates multi-IDR stream while preserving total clip duration.
    let recompressed = crangram_client::process_media_bytes(
        &source,
        "demo.mp4",
        "video/mp4",
        None,
        &MediaEditSpec {
            quality: MediaQuality::Compact,
            ..MediaEditSpec::default()
        },
    )
    .expect("recompress video");
    let compact_probe =
        crangram_client::probe_video_mp4(&recompressed.bytes).expect("probe compact");
    assert!(
        compact_probe.sample_count < probe.sample_count,
        "compact recompress must thin frames ({} vs {})",
        compact_probe.sample_count,
        probe.sample_count
    );
    assert!(
        recompressed.bytes.len() < source.len(),
        "compact recompress must shrink MP4 bytes ({} vs {})",
        recompressed.bytes.len(),
        source.len()
    );

    // Spatial RGBA recompression scales 640x480 down to <= 480px on Compact quality.
    let big_frames = vec![
        crangram_client::CapturedRgbaFrame::new(640, 480, vec![90u8; 640 * 480 * 4], 0)
            .expect("frame 0"),
        crangram_client::CapturedRgbaFrame::new(640, 480, vec![160u8; 640 * 480 * 4], 500)
            .expect("frame 1"),
    ];
    let scaled_mp4 = crangram_client::recompress_rgba_video(&big_frames, MediaQuality::Compact)
        .expect("recompress scaled mp4");
    let scaled_probe = crangram_client::probe_video_mp4(&scaled_mp4).expect("probe scaled");
    assert_eq!(scaled_probe.width, 480);
    assert_eq!(scaled_probe.height, 368);
}

#[test]
fn send_edited_video_with_trim_and_custom_cover_uploads_cover_and_sets_video_cover_and_timestamp() {
    let upload_media_calls = Arc::new(Mutex::new(0usize));
    let upload_media_c = Arc::clone(&upload_media_calls);
    let observed_doc = Arc::new(Mutex::new(
        None::<(Option<i64>, Option<i32>, bool, bool, bool, f64, Option<i64>)>,
    ));
    let observed_c = Arc::clone(&observed_doc);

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
        if SaveFilePart::from_bytes(body).is_ok() {
            return Reply::Result(true.to_bytes());
        }
        if crangram_tl::api::functions::messages::UploadMedia::from_bytes(body).is_ok() {
            *lock(&upload_media_c) += 1;
            let media = enums::MessageMedia::Photo(types::MessageMediaPhoto {
                spoiler: false,
                live_photo: false,
                photo: Some(enums::Photo::Photo(Box::new(types::Photo {
                    has_stickers: false,
                    id: 9001,
                    access_hash: 777,
                    file_reference: vec![1, 2, 3],
                    date: 1_700_000_000,
                    sizes: vec![],
                    video_sizes: None,
                    dc_id: 2,
                }))),
                video: None,
                ttl_seconds: None,
            });
            return Reply::Result(media.to_bytes());
        }
        if let Ok(send) = SendMedia::from_bytes(body) {
            if let enums::InputMedia::UploadedDocument(doc) = send.media {
                let cover_id = match doc.video_cover {
                    Some(enums::InputPhoto::InputPhoto(p)) => Some(p.id),
                    _ => None,
                };
                let (has_streaming, dur) = doc
                    .attributes
                    .iter()
                    .find_map(|a| match a {
                        enums::DocumentAttribute::Video(v) => {
                            Some((v.supports_streaming, v.duration))
                        }
                        _ => None,
                    })
                    .unwrap_or((false, 0.0));
                *lock(&observed_c) = Some((
                    cover_id,
                    doc.video_timestamp,
                    doc.thumb.is_some(),
                    doc.nosound_video,
                    has_streaming,
                    dur,
                    send.effect,
                ));
            }
            return Reply::Result(
                enums::Updates::Updates(Box::new(types::Updates {
                    updates: vec![enums::Update::MessageId(types::UpdateMessageId {
                        id: 503,
                        random_id: send.random_id,
                    })],
                    users: vec![],
                    chats: vec![],
                    date: 1_700_000_203,
                    seq: 4,
                }))
                .to_bytes(),
            );
        }
        Reply::Silence
    });

    let chat = ChatId::User(PEER_USER_ID);
    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.iter().any(|d| d.id == chat)));
    app.client.dispatch(ClientCommand::OpenChat(Some(chat)));

    let video_bytes = synthetic_multi_keyframe_mp4(6, 500, 64, 64);
    let cover_png = test_rgba_png(32, 32);
    let request = EditedMediaRequest {
        effect_id: None,
        file_name: "trip.mp4".to_owned(),
        mime_type: "video/mp4".to_owned(),
        bytes: video_bytes,
        decoded_rgba: None,
        caption: "Trimmed highlight".to_owned(),
        spec: MediaEditSpec {
            quality: MediaQuality::Original,
            delivery: MediaDeliveryFormat::CompressedPhoto,
            video_trim: crangram_client::VideoTrimRange {
                start_ms: 500,
                end_ms: 2500,
            },
            video_cover: crangram_client::VideoCoverSelection::CustomImage {
                bytes: cover_png,
                timestamp_ms: Some(1500),
            },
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

    assert!(app.tick_until(|_| lock(&observed_doc).is_some()));
    assert_eq!(
        *lock(&upload_media_calls),
        1,
        "custom video cover must upload through messages.uploadMedia"
    );
    let (cover_id, video_ts, has_thumb, nosound, supports_streaming, duration, _effect) =
        lock(&observed_doc).expect("SendMedia observed");
    assert_eq!(
        cover_id,
        Some(9001),
        "video_cover must carry uploaded InputPhoto"
    );
    assert_eq!(
        video_ts,
        Some(1),
        "video_timestamp must be shifted relative to trimmed start (1500ms - 500ms = 1s)"
    );
    assert!(
        has_thumb,
        "custom video cover must also attach thumb InputFile"
    );
    assert!(!nosound, "normal trimmed video must keep sound enabled");
    assert!(
        supports_streaming,
        "trimmed MP4 must set supports_streaming"
    );
    assert!(
        (duration - 2.0).abs() < 0.25,
        "trimmed duration should be ~2.0s, got {duration}"
    );
}
