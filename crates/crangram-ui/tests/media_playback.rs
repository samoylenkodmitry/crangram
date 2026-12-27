//! Exercises video, audio, and voice-note playback UI interactions through the production tree.

#![cfg(feature = "preview")]

use std::{
    cell::RefCell,
    collections::BTreeMap,
    rc::Rc,
    sync::{Arc, Mutex, OnceLock},
};

mod support;

use crangram_client::{
    AppSnapshot, ChatMessage, ClientCommand, DeliveryState, MessageAttachment,
    storage::{message_media_cache_key, save_media},
};
use cranpose::prelude::{Key, KeyEvent};
use cranpose_services::{BlobStore, BlobStoreError, set_platform_blob_store};
use support::{CHAT, conversation, render};

#[derive(Default)]
struct MemoryBlobStore {
    entries: Mutex<BTreeMap<(String, String), Vec<u8>>>,
}

impl BlobStore for MemoryBlobStore {
    fn read(&self, namespace: &str, key: &str) -> Result<Option<Vec<u8>>, BlobStoreError> {
        let guard = self
            .entries
            .lock()
            .map_err(|err| BlobStoreError::Io(err.to_string()))?;
        Ok(guard.get(&(namespace.to_owned(), key.to_owned())).cloned())
    }

    fn write(&self, namespace: &str, key: &str, data: &[u8]) -> Result<(), BlobStoreError> {
        let mut guard = self
            .entries
            .lock()
            .map_err(|err| BlobStoreError::Io(err.to_string()))?;
        guard.insert((namespace.to_owned(), key.to_owned()), data.to_vec());
        Ok(())
    }

    fn remove(&self, namespace: &str, key: &str) -> Result<(), BlobStoreError> {
        let mut guard = self
            .entries
            .lock()
            .map_err(|err| BlobStoreError::Io(err.to_string()))?;
        guard.remove(&(namespace.to_owned(), key.to_owned()));
        Ok(())
    }

    fn list_keys(&self, namespace: &str) -> Result<Vec<String>, BlobStoreError> {
        let guard = self
            .entries
            .lock()
            .map_err(|err| BlobStoreError::Io(err.to_string()))?;
        Ok(guard
            .keys()
            .filter(|(ns, _)| ns == namespace)
            .map(|(_, k)| k.clone())
            .collect())
    }
}

fn ensure_memory_store() {
    static INSTALLED: OnceLock<()> = OnceLock::new();
    INSTALLED.get_or_init(|| {
        set_platform_blob_store(Arc::new(MemoryBlobStore::default()));
    });
}

fn message_with_attachment(id: i64, attachment: MessageAttachment) -> ChatMessage {
    ChatMessage {
        protected: false,
        comments: None,
        id,
        sender_id: None,
        sender_name: "Alice".into(),
        outgoing: false,
        text: String::new(),
        entities: vec![],
        date: 1_700_000_000 + (id as i32) * 10,
        time_label: "12:01".into(),
        edited: false,
        pinned: false,
        forwarded_from: None,
        forwarded_from_chat: None,
        reply_to_id: None,
        reply_preview: None,
        delivery: DeliveryState::Sent,
        reactions: vec![],
        attachment: Some(attachment),
        ttl_seconds: 0,
        ttl_remaining_secs: None,
        is_service: false,
        views: None,
        post_author: None,
        grouped_id: None,
    }
}

fn snapshot_with_message(msg: ChatMessage, voice_speed: f32) -> AppSnapshot {
    let mut snap = conversation();
    snap.active_messages = vec![msg];
    snap.voice_playback_speed = voice_speed;
    snap
}

#[test]
fn tapping_undownloaded_video_starts_download_instead_of_export() {
    ensure_memory_store();
    let commands = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&commands);
    let snap = snapshot_with_message(
        message_with_attachment(
            41,
            MessageAttachment::Video {
                file_name: "clip.mp4".into(),
                duration_secs: 18,
                width: 640,
                height: 360,
                is_gif: false,
                is_round: false,
                size_bytes: 512_000,
                thumb_bytes: None,
                downloaded: false,
                downloading: false,
            },
        ),
        1.0,
    );
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

    assert!(robot.find_by_tag("video-card-41").click());

    let recorded = commands.borrow();
    assert!(
        recorded.iter().any(|cmd| matches!(
            cmd,
            ClientCommand::DownloadDocument {
                chat: CHAT,
                message_id: 41
            }
        )),
        "expected DownloadDocument for uncached video, got: {recorded:?}"
    );
    assert!(
        !recorded
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::RequestExportMedia { .. })),
        "tapping video must play/download, not immediately export: {recorded:?}"
    );
}

#[test]
fn tapping_cached_video_opens_modal_and_escape_closes_it() {
    ensure_memory_store();
    let key = message_media_cache_key(CHAT, 42);
    save_media(&key, b"\x00\x00\x00\x18ftypisom\x00\x00\x02\x00isom").expect("cache video");

    let snap = snapshot_with_message(
        message_with_attachment(
            42,
            MessageAttachment::Video {
                file_name: "demo.mp4".into(),
                duration_secs: 12,
                width: 640,
                height: 360,
                is_gif: false,
                is_round: false,
                size_bytes: 20,
                thumb_bytes: None,
                downloaded: true,
                downloading: false,
            },
        ),
        1.0,
    );
    let mut robot = render(snap, |_| {});

    assert!(robot.find_by_tag("video-card-42").click());
    robot.wait_for_motion();
    robot.find_by_tag("video-player-modal").assert_exists();
    robot.find_by_text("demo.mp4").assert_exists();

    assert!(
        robot
            .shell_mut()
            .on_key_event(&KeyEvent::key_down(Key::Escape, ""))
    );
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("video-player-modal").exists());
}

#[test]
fn tapping_cached_audio_opens_persistent_global_audio_bar() {
    ensure_memory_store();
    let key = message_media_cache_key(CHAT, 43);
    save_media(&key, b"ID3\x03\x00\x00\x00\x00\x00\x00").expect("cache audio");

    let snap = snapshot_with_message(
        message_with_attachment(
            43,
            MessageAttachment::Audio {
                title: "Synthwave Track".into(),
                performer: Some("CranArtist".into()),
                duration_secs: 185,
                size_bytes: 1_234_567,
                downloaded: true,
                downloading: false,
            },
        ),
        1.0,
    );
    let mut robot = render(snap, |_| {});

    assert!(robot.find_by_tag("audio-card-43").click());
    robot.wait_for_motion();
    robot.find_by_tag("global-audio-bar").assert_exists();
}

#[test]
fn voice_note_speed_pill_cycles_speed_command() {
    ensure_memory_store();
    let speeds = Rc::new(RefCell::new(Vec::<f32>::new()));
    let sink = Rc::clone(&speeds);
    let snap = snapshot_with_message(
        message_with_attachment(
            44,
            MessageAttachment::VoiceNote {
                duration_secs: 25,
                waveform: vec![0.4; 24],
                playing: true,
                progress: 0.25,
                ogg_bytes: None,
            },
        ),
        1.0,
    );
    let mut robot = render(snap, move |cmd| {
        if let ClientCommand::SetVoicePlaybackSpeed(speed) = cmd {
            sink.borrow_mut().push(speed);
        }
    });

    assert!(robot.find_by_tag("voice-speed-44").click());
    robot.wait_for_motion();
    assert_eq!(speeds.borrow().as_slice(), &[1.5]);
}
