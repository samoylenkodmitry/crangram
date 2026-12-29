//! Headless UI tests for voice/video transcription cards, message/caption translation,
//! context menu exclusions, and Language & Translation Settings (`C06`).

#![cfg(feature = "preview")]

use std::{cell::RefCell, rc::Rc};

#[path = "support/scroll.rs"]
mod scroll;
mod support;

use crangram_client::{
    ChatMessage, ClientCommand, DeliveryState, ExcludedLanguageAction, MessageAttachment,
    TranscriptionQuota, TranscriptionRating, TranscriptionStatus, TranslationPreferences,
    TranslationStatus,
};
use scroll::scroll_to;
use support::{CHAT, conversation, render};

#[test]
fn voice_transcription_card_and_message_translation_dispatch_commands() {
    let mut snap = conversation();
    snap.active_messages = vec![
        ChatMessage {
            id: 1,
            sender_id: Some(CHAT),
            sender_name: "Alice".into(),
            outgoing: false,
            text: "Привет мир".into(),
            entities: vec![],
            date: 100,
            time_label: "12:00".into(),
            edited: false,
            pinned: false,
            forwarded_from: None,
            forwarded_from_chat: None,
            reply_to_id: None,
            reply_preview: None,
            delivery: DeliveryState::Read,
            reactions: vec![],
            attachment: None,
            ttl_seconds: 0,
            ttl_remaining_secs: None,
            is_service: false,
            views: None,
            post_author: None,
            grouped_id: None,
            protected: false,
            comments: None,
            fact_check: None,
        },
        ChatMessage {
            id: 2,
            sender_id: Some(CHAT),
            sender_name: "Alice".into(),
            outgoing: false,
            text: String::new(),
            entities: vec![],
            date: 101,
            time_label: "12:01".into(),
            edited: false,
            pinned: false,
            forwarded_from: None,
            forwarded_from_chat: None,
            reply_to_id: None,
            reply_preview: None,
            delivery: DeliveryState::Read,
            reactions: vec![],
            attachment: Some(MessageAttachment::VoiceNote {
                duration_secs: 14,
                waveform: vec![0.4, 0.8, 0.5],
                playing: false,
                progress: 0.0,
                ogg_bytes: None,
            }),
            ttl_seconds: 0,
            ttl_remaining_secs: None,
            is_service: false,
            views: None,
            post_author: None,
            grouped_id: None,
            protected: false,
            comments: None,
            fact_check: None,
        },
        ChatMessage {
            id: 3,
            sender_id: Some(CHAT),
            sender_name: "Alice".into(),
            outgoing: false,
            text: String::new(),
            entities: vec![],
            date: 102,
            time_label: "12:02".into(),
            edited: false,
            pinned: false,
            forwarded_from: None,
            forwarded_from_chat: None,
            reply_to_id: None,
            reply_preview: None,
            delivery: DeliveryState::Read,
            reactions: vec![],
            attachment: Some(MessageAttachment::VoiceNote {
                duration_secs: 9,
                waveform: vec![0.5, 0.6],
                playing: false,
                progress: 0.0,
                ogg_bytes: None,
            }),
            ttl_seconds: 0,
            ttl_remaining_secs: None,
            is_service: false,
            views: None,
            post_author: None,
            grouped_id: None,
            protected: false,
            comments: None,
            fact_check: None,
        },
    ];
    snap.transcribe_translate.translations.insert(
        (CHAT, 1),
        TranslationStatus::Ready {
            target_lang: "en".into(),
            text: "Hello world".into(),
        },
    );
    snap.transcribe_translate.transcriptions.insert(
        (CHAT, 3),
        TranscriptionStatus::Ready {
            transcription_id: 55,
            text: "Meet at five".into(),
            rated: None,
        },
    );

    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

    // Inline translation card renders and dispatches DismissMessageTranslation.
    robot.find_by_tag("msg-translation-card-1").assert_exists();
    robot.find_by_text("Hello world").assert_exists();
    assert!(robot.find_by_tag("msg-translation-dismiss-1").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::DismissMessageTranslation {
            chat: CHAT,
            message_id: 1
        }
    )));

    // Untranscribed voice note shows inline Transcribe pill.
    assert!(robot.find_by_tag("msg-transcribe-2").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::TranscribeAudio {
            chat: CHAT,
            message_id: 2
        }
    )));

    // Transcribed voice note shows transcript, Helpful rating, and Hide.
    robot.find_by_tag("msg-transcript-card-3").assert_exists();
    robot.find_by_text("Meet at five").assert_exists();
    assert!(robot.find_by_tag("msg-transcript-good-3").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::RateTranscription {
            chat: CHAT,
            message_id: 3,
            rating: TranscriptionRating::Good,
        }
    )));
}

#[test]
fn settings_translation_modal_updates_target_language_and_exclusions() {
    let mut snap = conversation();
    snap.active_chat = None;
    snap.transcribe_translate.preferences = TranslationPreferences {
        target_lang: "en".into(),
        excluded_langs: vec!["en".into()],
        show_translate_button: true,
    };
    snap.transcribe_translate.transcription_quota = TranscriptionQuota {
        trial_remains_num: Some(2),
        trial_remains_until_date: None,
    };

    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

    assert!(robot.find_by_tag("open-settings-btn").click());
    robot.wait_for_motion();
    let sheet = robot
        .find_by_tag("settings-sheet")
        .bounds()
        .expect("settings sheet");
    scroll_to(
        &mut robot,
        "settings-translation",
        sheet.y + sheet.height - 16.0,
    );
    assert!(robot.find_by_tag("settings-translation").click());
    robot.wait_for_motion();

    robot
        .find_by_tag("translation-settings-dialog")
        .assert_exists();
    assert!(robot.find_by_tag("translation-target-de").click());
    robot.wait_for_motion();
    assert!(
        commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::SetTranslationTargetLanguage(l) if l == "de"))
    );

    let dialog = robot
        .find_by_tag("translation-settings-dialog")
        .bounds()
        .expect("translation dialog");
    scroll_to(
        &mut robot,
        "translation-exclude-ru",
        dialog.y + dialog.height - 16.0,
    );
    assert!(robot.find_by_tag("translation-exclude-ru").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::UpdateExcludedLanguage {
            lang,
            action: ExcludedLanguageAction::Exclude,
        } if lang == "ru"
    )));

    scroll_to(
        &mut robot,
        "transcription-quota-card",
        dialog.y + dialog.height - 16.0,
    );
    robot
        .find_by_tag("transcription-quota-card")
        .assert_exists();
}
