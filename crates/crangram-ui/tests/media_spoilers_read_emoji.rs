//! End-to-end UI tests for:
//! 1. Incoming photo/video spoiler veils (`media-spoiler-veil-{id}`) blocking lightbox/playback until tapped,
//! 2. 1:1 private chat exact read timestamp (`Read time` / `LoadMessageReadBy`),
//! 3. Inline custom emoji rendering via Cranpose `BasicTextWithInlineContent`.

#![cfg(feature = "preview")]

mod support;

use std::{cell::RefCell, rc::Rc};

use crangram_client::{
    ChatMessage, ClientCommand, DeliveryState, MessageAttachment, MessageReadByState,
    ReadReceiptParticipant, SharedBytes, TextSpan, TextStyleKind,
};
use support::{CHAT, conversation, render};

fn tiny_png() -> SharedBytes {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, 4, 4);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().expect("png header");
    writer
        .write_image_data(&[255u8; 4 * 4 * 4])
        .expect("png data");
    drop(writer);
    SharedBytes::from(out)
}

#[test]
fn spoilered_photo_and_video_stay_veiled_until_tapped_to_reveal() {
    let mut snap = conversation();
    snap.active_messages = vec![
        ChatMessage {
            id: 501,
            text: String::new(),
            attachment: Some(MessageAttachment::Photo {
                bytes: Some(tiny_png()),
                width: 320,
                height: 240,
                caption: "Secret view".into(),
                still: crangram_client::PhotoStill::Original,
                spoiler: true,
            }),
            ..snap.active_messages[0].clone()
        },
        ChatMessage {
            id: 502,
            text: String::new(),
            attachment: Some(MessageAttachment::Video {
                file_name: "reveal.mp4".into(),
                mime_type: "video/mp4".into(),
                duration_secs: 9,
                width: 640,
                height: 360,
                is_gif: false,
                is_round: false,
                size_bytes: 120_000,
                thumb_bytes: None,
                downloaded: false,
                downloading: false,
                spoiler: true,
            }),
            ..snap.active_messages[0].clone()
        },
    ];

    let mut robot = render(snap, |_| {});

    // Both spoiler veils are visible and block lightbox/video modal before reveal.
    robot.find_by_tag("media-spoiler-veil-501").assert_exists();
    robot.find_by_tag("media-spoiler-veil-502").assert_exists();

    assert!(robot.find_by_tag("media-spoiler-veil-501").click());
    robot.wait_for_motion();
    assert!(
        !robot.find_by_tag("media-spoiler-veil-501").exists(),
        "tapping photo spoiler veil must uncover the photo"
    );
    assert!(
        !robot.find_by_tag("lightbox-close").exists(),
        "revealing a photo spoiler must not immediately open the lightbox"
    );
    robot.find_by_tag("media-spoiler-veil-502").assert_exists();

    // Tapping the video spoiler uncovers the video without immediately launching the player modal.
    assert!(robot.find_by_tag("media-spoiler-veil-502").click());
    robot.wait_for_motion();
    assert!(
        !robot.find_by_tag("media-spoiler-veil-502").exists(),
        "tapping video spoiler veil must uncover the video"
    );
    assert!(
        !robot.find_by_tag("video-player-modal").exists(),
        "revealing a video spoiler must not immediately open the player modal"
    );
}

#[test]
fn private_chat_outgoing_read_message_requests_and_renders_read_time() {
    let commands = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&commands);

    let mut snap = conversation();
    snap.active_messages[0].outgoing = true;
    snap.active_messages[0].delivery = DeliveryState::Read;
    snap.message_read_by = Some(MessageReadByState {
        chat: CHAT,
        message_id: 1,
        loading: false,
        readers: vec![ReadReceiptParticipant {
            user_id: 42,
            name: "Alice".into(),
            read_time_label: "14:32".into(),
        }],
    });

    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
    assert!(robot.find_by_text("12:00").click());
    robot.wait_for_motion();

    robot.find_by_text("Read time").assert_exists();
    robot.find_by_text("Alice · 14:32").assert_exists();
    assert!(robot.find_by_tag("msg-action-seen-by").click());
    robot.wait_for_motion();
    assert!(
        commands.borrow().iter().any(|cmd| matches!(
            cmd,
            ClientCommand::LoadMessageReadBy {
                chat,
                message_id: 1
            } if *chat == CHAT
        )),
        "expected LoadMessageReadBy for 1:1 outgoing read message"
    );
}

#[test]
fn inline_custom_emoji_entity_renders_via_cranpose_inline_content() {
    let text = "🚀 together";
    let start = text.find('🚀').expect("emoji start");
    let end = start + '🚀'.len_utf8();
    let doc_id = 5_368_324_170_671_202_286i64;

    let mut snap = conversation();
    snap.active_messages[0].text = text.into();
    snap.active_messages[0].entities = vec![TextSpan {
        start,
        end,
        kind: TextStyleKind::CustomEmoji {
            document_id: doc_id,
        },
    }];

    let loads = Rc::new(RefCell::new(Vec::new()));
    let requests = Rc::clone(&loads);
    let sent = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&sent);
    let mut robot = render(snap, move |cmd| {
        if let ClientCommand::SendText {
            reply_to_id, quote, ..
        } = cmd
        {
            log.borrow_mut().push((reply_to_id, quote));
        } else if let ClientCommand::LoadInlineEmoji {
            chat: CHAT,
            documents,
        } = cmd
        {
            requests.borrow_mut().extend(documents);
        }
    });
    robot
        .find_by_tag(&format!("custom-emoji-{doc_id}"))
        .assert_exists();
    // Lazy items may re-enter composition. The client coalesces matching requests.
    assert!(!loads.borrow().is_empty());
    assert!(loads.borrow().iter().all(|&id| id == doc_id));
    robot
        .shell_mut()
        .set_pointer_source(cranpose::prelude::PointerSource::Touch);
    assert!(robot.find_by_text(text).long_press());
    robot.wait_for_motion();
    assert!(robot.find_by_text("Quote").click());
    robot.wait_for_motion();
    assert!(
        robot
            .shell_mut()
            .on_ime_action(cranpose::prelude::ImeAction::Send)
    );
    robot.wait_for_motion();
    let replies = sent.borrow();
    assert_eq!(replies.len(), 1);
    assert_eq!(replies[0].0, Some(1));
    let quote = replies[0].1.as_ref().expect("quoted text");
    let offset = text.find(quote.text()).expect("original text");
    assert!(offset >= end);
    assert_eq!(
        usize::try_from(quote.offset()).expect("offset"),
        text[..offset].encode_utf16().count()
    );
}

#[test]
fn hidden_text_spoiler_renders_animated_particle_cover_and_tapping_reveals_text() {
    let text = "The ending is secret plot twist today.";
    let start = text.find("secret plot twist").expect("spoiler start");
    let end = start + "secret plot twist".len();

    let mut snap = conversation();
    snap.active_messages[0] = ChatMessage {
        id: 612,
        text: text.into(),
        entities: vec![TextSpan {
            start,
            end,
            kind: TextStyleKind::Spoiler,
        }],
        ..snap.active_messages[0].clone()
    };

    let mut reduced = snap.clone();
    reduced.appearance_prefs.reduce_motion = true;
    // Reduced motion renders the particle cover without starting an infinite animation clock.
    let mut reduced_robot = render(reduced, |_| {});
    reduced_robot
        .find_by_tag("text-spoiler-particles-612")
        .assert_exists();
    drop(reduced_robot);

    let store = cranpose_coroflow::ViewModelStore::default();
    store.put((), crangram_ui::PreviewCommands::new(|_| {}));
    let mut robot = cranpose_testing::create_headless_robot_test(480, 800, move || {
        cranpose_coroflow::ProvideViewModelStore(store.clone(), || {
            crangram_ui::CrangramPreview(snap.clone(), crangram_ui::PreviewOverlays::default());
        });
    });
    robot.wait_for_idle();
    robot
        .find_by_tag("text-spoiler-particles-612")
        .assert_exists();
    robot.advance_time(16_666_667);
    assert!(
        robot.shell_mut().has_active_animations(),
        "unrevealed text spoiler must animate through Cranpose infinite transition"
    );
    assert!(robot.find_by_tag("text-spoiler-particles-612").click());
    robot.wait_for_motion();
    assert!(
        !robot.find_by_tag("text-spoiler-particles-612").exists(),
        "tapping the animated particle cover must reveal the text spoiler"
    );
}

#[test]
fn inline_custom_emoji_renders_live_lottie_and_webm_animations_inside_text() {
    let text = "✨ and 🎬";
    let spark_start = text.find('✨').expect("spark start");
    let spark_end = spark_start + '✨'.len_utf8();
    let film_start = text.find('🎬').expect("film start");
    let film_end = film_start + '🎬'.len_utf8();
    let lottie_doc_id = 5_368_000_000_000_000_001i64;
    let webm_doc_id = 5_368_000_000_000_000_002i64;

    let lottie_json = br#"{"v":"5.7.4","fr":30,"ip":0,"op":30,"w":64,"h":64,"nm":"ce","ddd":0,"assets":[],"layers":[]}"#;
    let webm_bytes =
        include_bytes!("../../crangram-client/tests/fixtures/transparent_sticker.webm");

    let mut snap = conversation();
    snap.active_messages[0].text = text.into();
    snap.active_messages[0].entities = vec![
        TextSpan {
            start: spark_start,
            end: spark_end,
            kind: TextStyleKind::CustomEmoji {
                document_id: lottie_doc_id,
            },
        },
        TextSpan {
            start: film_start,
            end: film_end,
            kind: TextStyleKind::CustomEmoji {
                document_id: webm_doc_id,
            },
        },
    ];
    let thumbs = std::sync::Arc::make_mut(&mut snap.effects_dice_emoji.inline_thumbnails);
    thumbs.insert(lottie_doc_id, SharedBytes::from(lottie_json.to_vec()));
    thumbs.insert(webm_doc_id, SharedBytes::from(webm_bytes.to_vec()));

    let store = cranpose_coroflow::ViewModelStore::default();
    store.put((), crangram_ui::PreviewCommands::new(|_| {}));
    let mut robot = cranpose_testing::create_headless_robot_test(480, 800, move || {
        cranpose_coroflow::ProvideViewModelStore(store.clone(), || {
            crangram_ui::CrangramPreview(snap.clone(), crangram_ui::PreviewOverlays::default());
        });
    });
    robot.wait_for_idle();
    robot
        .find_by_tag(&format!("custom-emoji-lottie-{lottie_doc_id}"))
        .assert_exists();
    robot
        .find_by_tag(&format!("custom-emoji-webm-{webm_doc_id}"))
        .assert_exists();
}
