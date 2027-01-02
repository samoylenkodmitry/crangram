//! Exercises video, audio, and voice-note playback UI interactions through the production tree.

#![cfg(feature = "preview")]

use std::{
    cell::RefCell,
    collections::BTreeMap,
    rc::Rc,
    sync::{Arc, Mutex, OnceLock},
    thread::{self, ThreadId},
};

#[path = "support/call.rs"]
mod call;
mod support;

use crangram_client::{
    AppSnapshot, ChatMessage, ClientCommand, DeliveryState, MessageAttachment,
    storage::{media_blob_key, message_media_cache_key, save_media},
};
use crangram_ui::{CrangramPreview, PreviewCommands, PreviewOverlays};
use cranpose::prelude::{
    CompositionLocalProvider, EdgeInsets, Key, KeyEvent, local_safe_area_insets,
};
use cranpose_coroflow::{ProvideViewModelStore, ViewModelStore};
use cranpose_services::{BlobStore, BlobStoreError, set_platform_blob_store};
use cranpose_testing::create_headless_robot_test;
use support::{CHAT, Robot, conversation, render};

#[derive(Default)]
struct MemoryBlobStore {
    entries: Mutex<BTreeMap<(String, String), Vec<u8>>>,
}

// The thread that read the file of the GIF last.
static GIF_READER: Mutex<Option<ThreadId>> = Mutex::new(None);
const GIF: i64 = 44;

impl BlobStore for MemoryBlobStore {
    fn read(&self, namespace: &str, key: &str) -> Result<Option<Vec<u8>>, BlobStoreError> {
        if key == media_blob_key(&message_media_cache_key(CHAT, GIF)) {
            *GIF_READER.lock().expect("reader") = Some(thread::current().id());
        }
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
        fact_check: None,
    }
}

fn snapshot_with_message(msg: ChatMessage, voice_speed: f32) -> AppSnapshot {
    let mut snap = conversation();
    snap.active_messages = vec![msg];
    snap.voice_playback_speed = voice_speed;
    snap
}

// The spinner of a waiting player never settles, so these tests let half a second pass.
fn pass_half_a_second(robot: &mut Robot) {
    for _ in 0..30 {
        robot.advance_time(16_666_667);
    }
    robot.wait_for_idle();
}

#[test]
fn tapping_cached_video_opens_modal_and_escape_closes_it() {
    ensure_memory_store();
    let key = message_media_cache_key(CHAT, 42);
    save_media(&key, b"\x00\x00\x00\x18ftypisom\x00\x00\x02\x00isom").expect("cache video");

    let mut snap = snapshot_with_message(
        message_with_attachment(
            42,
            MessageAttachment::Video {
                file_name: "demo.mp4".into(),
                mime_type: "video/mp4".into(),
                duration_secs: 12,
                width: 640,
                height: 360,
                is_gif: false,
                is_round: false,
                size_bytes: 20,
                thumb_bytes: None,
                downloaded: true,
                downloading: false,
                spoiler: false,
            },
        ),
        1.0,
    );
    let updates = coroflow::MutableStateFlow::new(snap.clone());
    let commands = PreviewCommands::new(|_| {}).with_snapshots(updates.as_state_flow());
    let mut robot = support::render_commands(snap.clone(), commands, None);
    robot.find_by_tag("video-save-42").assert_exists();
    assert!(robot.find_by_tag("video-card-42").click());
    pass_half_a_second(&mut robot);
    robot.find_by_tag("video-player-modal").assert_exists();
    robot.find_by_text("demo.mp4").assert_exists();
    robot.find_by_tag("video-player-save").assert_exists();
    snap.active_messages[0].protected = true;
    updates.set(snap);
    robot.wait_for_idle();
    robot.find_by_tag("video-player-modal").assert_exists();
    assert!(!robot.find_by_tag("video-player-save").exists());

    assert!(
        robot
            .shell_mut()
            .on_key_event(&KeyEvent::key_down(Key::Escape, ""))
    );
    pass_half_a_second(&mut robot);
    assert!(!robot.find_by_tag("video-player-modal").exists());
}

#[test]
fn protected_document_does_not_offer_a_copy() {
    let mut message = message_with_attachment(
        52,
        MessageAttachment::Document {
            file_name: "sample.pdf".to_owned(),
            mime_type: "application/pdf".to_owned(),
            size_bytes: 512,
            downloaded: true,
            downloading: false,
        },
    );
    message.protected = true;
    let mut robot = render(snapshot_with_message(message, 1.0), |cmd| {
        assert!(!matches!(cmd, ClientCommand::RequestExportMedia { .. }));
    });
    robot.find_by_text("Protected content").assert_exists();
    assert!(!robot.find_by_text("Save copy").exists());
    robot.find_by_tag("document-card-52").click();
    robot.wait_for_idle();
}

#[test]
fn the_ground_of_the_video_player_reaches_under_the_bars_of_the_system() {
    ensure_memory_store();
    let snap = snapshot_with_message(
        message_with_attachment(
            45,
            MessageAttachment::Video {
                file_name: "bars.mp4".into(),
                mime_type: "video/mp4".into(),
                duration_secs: 12,
                width: 640,
                height: 360,
                is_gif: false,
                is_round: false,
                size_bytes: 20,
                thumb_bytes: None,
                downloaded: false,
                downloading: false,
                spoiler: false,
            },
        ),
        1.0,
    );
    let bars = EdgeInsets::from_components(0.0, 47.0, 0.0, 34.0);
    let store = ViewModelStore::default();
    store.put((), PreviewCommands::new(|_| {}));
    let mut robot = create_headless_robot_test(480, 800, move || {
        CompositionLocalProvider([local_safe_area_insets().provides(bars)], || {
            ProvideViewModelStore(store.clone(), || {
                CrangramPreview(snap.clone(), PreviewOverlays::default());
            });
        });
    });
    robot.wait_for_motion();

    assert!(robot.find_by_tag("video-card-45").click());
    pass_half_a_second(&mut robot);

    let player = robot.find_by_tag("video-player-modal").bounds();
    let player = player.expect("a player");
    assert_eq!((player.y, player.height), (0.0, 800.0));
    let title = robot.find_by_text("bars.mp4").bounds().expect("a title");
    assert!(title.y > bars.top, "the title is under the status bar");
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
                mime_type: "audio/mpeg".into(),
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
    pass_half_a_second(&mut robot);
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

fn reply_to_note() -> AppSnapshot {
    let note = message_with_attachment(
        391,
        MessageAttachment::VoiceNote {
            duration_secs: 130,
            waveform: vec![0.3, 0.7],
            playing: false,
            progress: 0.0,
            ogg_bytes: None,
        },
    );
    let mut reply = note.clone();
    reply.id = 392;
    reply.attachment = None;
    reply.text = "1:42".into();
    reply.reply_to_id = Some(note.id);
    reply.reply_preview = Some("Voice note".into());
    let mut snap = snapshot_with_message(note, 1.0);
    snap.active_messages.push(reply);
    snap
}

fn ready_note(snapshot: &mut AppSnapshot) {
    if let Some(MessageAttachment::VoiceNote { ogg_bytes, .. }) =
        &mut snapshot.active_messages[0].attachment
    {
        *ogg_bytes = Some(crangram_client::SharedBytes::from(vec![1, 2, 3]));
    }
}

#[test]
fn a_waveform_selects_a_start_time_before_play_and_can_cancel_pending_audio() {
    let initial = reply_to_note();
    let server = coroflow::MutableStateFlow::new(initial.clone());
    let log = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&log);
    let commands = PreviewCommands::new(move |command| match command {
        ClientCommand::DownloadDocument {
            chat: CHAT,
            message_id: 391,
        } => sink.borrow_mut().push(None),
        ClientCommand::PlayVoiceAt {
            chat: CHAT,
            message_id: 391,
            position,
        } => sink.borrow_mut().push(Some(position.as_secs_f32())),
        ClientCommand::ToggleVoicePlayback { .. } | ClientCommand::SeekVoicePlayback { .. } => {
            panic!("an unopened note has no active player")
        }
        _ => {}
    })
    .with_snapshots(server.as_state_flow());
    let mut robot = support::render_commands(initial, commands, None);
    assert!(robot.find_by_tag("voice-waveform-391").click());
    robot.wait_for_idle();
    assert!(log.borrow().is_empty());
    assert!(robot.find_by_tag("voice-play-391").click());
    robot.wait_for_idle();
    assert_eq!(&*log.borrow(), &[None]);
    assert!(robot.find_by_tag("voice-play-391").click());
    robot.wait_for_idle();
    let mut next = server.value();
    ready_note(&mut next);
    server.set(next);
    robot.wait_for_idle();
    assert_eq!(&*log.borrow(), &[None]);

    assert!(robot.find_by_tag("voice-waveform-391").click());
    robot.wait_for_idle();
    assert!(robot.find_by_tag("voice-play-391").click());
    robot.wait_for_idle();
    assert!(matches!(log.borrow().as_slice(), [None, Some(at)] if (*at - 65.0).abs() < 1.0));
}

#[test]
fn dragging_a_playing_note_seeks_once_without_toggling_it() {
    let mut snap = reply_to_note();
    ready_note(&mut snap);
    if let Some(MessageAttachment::VoiceNote { playing, .. }) =
        &mut snap.active_messages[0].attachment
    {
        *playing = true;
    }
    let seeks = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&seeks);
    let mut robot = render(snap, move |command| match command {
        ClientCommand::SeekVoicePlayback {
            chat: CHAT,
            message_id: 391,
            fraction,
        } => sink.borrow_mut().push(fraction),
        ClientCommand::ToggleVoicePlayback { .. } | ClientCommand::PlayVoiceAt { .. } => {
            panic!("seek changed playback")
        }
        _ => {}
    });
    let bounds = robot
        .find_by_tag("voice-waveform-391")
        .bounds()
        .expect("voice waveform");
    let y = bounds.y + bounds.height * 0.5;
    robot.drag(
        bounds.x + bounds.width * 0.1,
        y,
        bounds.x + bounds.width * 0.8,
        y,
    );
    robot.wait_for_idle();
    assert!(matches!(seeks.borrow().as_slice(), [value] if (*value - 0.8).abs() < 0.02));
}

#[test]
fn a_reply_seeks_the_original_voice_note_once_when_its_data_arrives() {
    let initial = reply_to_note();
    let server = coroflow::MutableStateFlow::new(initial.clone());
    let log = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&log);
    let commands = PreviewCommands::new(move |command| match command {
        ClientCommand::DownloadDocument {
            chat: CHAT,
            message_id: 391,
        } => sink.borrow_mut().push(None),
        ClientCommand::PlayVoiceAt {
            chat: CHAT,
            message_id: 391,
            position,
        } => sink.borrow_mut().push(Some(position.as_secs())),
        ClientCommand::ToggleVoicePlayback { .. } => {
            panic!("a timestamp should never toggle playback")
        }
        _ => {}
    })
    .with_snapshots(server.as_state_flow());
    let mut robot = support::render_commands(initial, commands, None);
    assert!(robot.find_by_text("1:42").click());
    robot.wait_for_idle();
    assert_eq!(&*log.borrow(), &[None]);
    let mut next = server.value();
    ready_note(&mut next);
    server.set(next);
    robot.wait_for_idle();
    assert_eq!(&*log.borrow(), &[None, Some(102)]);
}

#[test]
fn an_active_voice_note_seeks_instead_of_toggling_to_pause() {
    let mut snap = reply_to_note();
    ready_note(&mut snap);
    if let Some(MessageAttachment::VoiceNote { playing, .. }) =
        &mut snap.active_messages[0].attachment
    {
        *playing = true;
    }
    let log = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&log);
    let mut robot = render(snap, move |command| match command {
        ClientCommand::PlayVoiceAt {
            chat: CHAT,
            message_id: 391,
            position,
        } => sink.borrow_mut().push(position.as_secs()),
        ClientCommand::ToggleVoicePlayback { .. } | ClientCommand::DownloadDocument { .. } => {
            panic!("expected only a seek")
        }
        _ => {}
    });
    assert!(robot.find_by_text("1:42").click());
    robot.wait_for_idle();
    assert_eq!(&*log.borrow(), &[102]);
}

#[test]
fn a_call_cancels_a_pending_voice_seek_even_if_the_file_arrives_after_hangup() {
    let initial = reply_to_note();
    let server = coroflow::MutableStateFlow::new(initial.clone());
    let log = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&log);
    let commands = PreviewCommands::new(move |command| match command {
        ClientCommand::DownloadDocument {
            chat: CHAT,
            message_id: 391,
        } => sink.borrow_mut().push("load"),
        ClientCommand::PlayVoiceAt { .. } | ClientCommand::ToggleVoicePlayback { .. } => {
            sink.borrow_mut().push("play")
        }
        _ => {}
    })
    .with_snapshots(server.as_state_flow());
    let mut robot = support::render_commands(initial.clone(), commands, None);
    assert!(robot.find_by_text("1:42").click());
    robot.wait_for_idle();
    let mut ringing = initial.clone();
    ringing.active_call = Some(call::incoming());
    server.set(ringing);
    robot.wait_for_idle();
    let mut finished = initial;
    ready_note(&mut finished);
    server.set(finished);
    robot.wait_for_idle();
    assert_eq!(&*log.borrow(), &["load"]);
}

#[test]
fn leaving_before_a_voice_download_finishes_cancels_the_timestamp() {
    let initial = reply_to_note();
    let server = coroflow::MutableStateFlow::new(initial.clone());
    let log = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&log);
    let commands = PreviewCommands::new(move |command| match command {
        ClientCommand::DownloadDocument {
            chat: CHAT,
            message_id: 391,
        } => sink.borrow_mut().push("load"),
        ClientCommand::PlayVoiceAt { .. } => sink.borrow_mut().push("late playback"),
        _ => {}
    })
    .with_snapshots(server.as_state_flow());
    let mut robot = support::render_commands(initial.clone(), commands, None);
    assert!(robot.find_by_text("1:42").click());
    robot.wait_for_idle();
    assert_eq!(&*log.borrow(), &["load"]);
    let mut other = initial.clone();
    let different = crangram_client::ChatId::User(2002);
    other.active_chat = Some(different);
    other.dialogs[0].id = different;
    ready_note(&mut other);
    server.set(other);
    robot.wait_for_motion();
    let mut original = initial;
    original.active_messages[0].pinned = true;
    ready_note(&mut original);
    server.set(original);
    robot.wait_for_motion();
    robot.find_by_text("1:42").assert_exists();
    assert_eq!(&*log.borrow(), &["load"]);
}

#[cfg(feature = "video")]
mod players {
    use std::{cell::Cell, time::Duration};

    use crangram_client::{
        MediaStream,
        media::{CloudDocKind, DOWNLOAD_PART_BYTES, DownloadTarget, MediaQueue, PartsFor},
        model::FileProgress,
    };
    use cranpose_services::{
        AudioRole, LoadControl, MediaByteSourceRef, MediaCache, MediaItem, MediaProperties,
        PlaybackParameters, PlayerBackend, PlayerBackendFactory, PlayerError, PlayerSink,
        PlayerState, TrackSelectionParameters, set_platform_player_factory,
    };
    use cranpose_testing::placed_semantics_from_shell;

    use super::*;

    const FILM: i64 = 45;
    const TRACK: i64 = 46;
    const FILM_BYTES: i64 = 3 << 30;

    // What the players of all tests opened: the bytes of a clip or the size of a stream.
    struct Clip {
        bytes: Arc<[u8]>,
        role: AudioRole,
        sink: Arc<PlayerSink>,
    }
    static CLIPS: Mutex<Vec<Clip>> = Mutex::new(Vec::new());
    struct StreamOpen {
        source: MediaByteSourceRef,
        start: Duration,
        screen: Screen,
    }
    static STREAMS: Mutex<Vec<StreamOpen>> = Mutex::new(Vec::new());

    static OPENS: Mutex<Vec<(u64, Duration)>> = Mutex::new(Vec::new());

    struct Players;

    #[derive(Clone)]
    struct Screen {
        sink: Arc<PlayerSink>,
        role: AudioRole,
        seeks: Arc<Mutex<Vec<Duration>>>,
    }

    impl PlayerBackendFactory for Players {
        fn create(
            &self,
            sink: PlayerSink,
            _: LoadControl,
            role: AudioRole,
        ) -> Result<Arc<dyn PlayerBackend>, PlayerError> {
            Ok(Arc::new(Screen {
                sink: Arc::new(sink),
                role,
                seeks: Arc::default(),
            }))
        }
    }

    impl PlayerBackend for Screen {
        fn open(&self, item: &MediaItem, position: Duration) {
            if let Some(bytes) = &item.bytes {
                CLIPS.lock().expect("clips").push(Clip {
                    bytes: Arc::clone(bytes),
                    role: self.role,
                    sink: Arc::clone(&self.sink),
                });
            }
            if let Some(source) = &item.source {
                OPENS
                    .lock()
                    .expect("open calls")
                    .push((source.size(), position));
                let mut streams = STREAMS.lock().expect("streams");
                streams.push(StreamOpen {
                    source: source.clone(),
                    start: position,
                    screen: self.clone(),
                });
            }
            self.sink.set_playback_state(PlayerState::Buffering);
        }
        fn play(&self) {}
        fn pause(&self) {}
        fn stop(&self) {}
        fn seek_to(&self, position: Duration) {
            self.seeks.lock().expect("seek").push(position);
        }
        fn set_volume(&self, _: f32) {}
        fn set_playback_parameters(&self, _: PlaybackParameters) {}
        fn set_track_selection(&self, _: &TrackSelectionParameters) {}
        fn release(&self) {
            // A lazy list can dispose a measured item before its visible player opens.
            CLIPS
                .lock()
                .expect("clips")
                .retain(|item| !Arc::ptr_eq(&item.sink, &self.sink));
            STREAMS
                .lock()
                .expect("streams")
                .retain(|stream| !Arc::ptr_eq(&stream.screen.sink, &self.sink));
        }
    }

    fn install_players() {
        ensure_memory_store();
        set_platform_player_factory(Arc::new(Players));
    }

    // Whether a player shows that it loads.
    fn waits(robot: &mut Robot) -> bool {
        robot.shell_mut().set_semantics_enabled(true);
        placed_semantics_from_shell(robot.shell_mut())
            .expect("the screen")
            .flatten()
            .iter()
            .any(|node| node.label.as_deref() == Some("Loading"))
    }

    // The list lets go of the player, for its sink keeps the item.
    fn player_of(size: i64) -> Option<PlayerSink> {
        stream_player(size).map(|(player, _)| player)
    }
    fn stream_player(size: i64) -> Option<(PlayerSink, AudioRole)> {
        let screen = take_stream(size)?.screen;
        Some(((*screen.sink).clone(), screen.role))
    }

    fn take_stream(size: i64) -> Option<StreamOpen> {
        let mut streams = STREAMS.lock().expect("streams");
        let at = streams
            .iter()
            .position(|stream| stream.source.size() == size as u64)?;
        Some(streams.swap_remove(at))
    }

    fn open_round_video(size: i64) -> (Robot, StreamOpen, coroflow::MutableStateFlow<AppSnapshot>) {
        install_players();
        let mut clip = film(false);
        if let MessageAttachment::Video {
            size_bytes,
            is_round,
            downloaded,
            ..
        } = &mut clip
        {
            *size_bytes = size;
            *is_round = true;
            *downloaded = true;
        }
        let snapshot = snapshot_with_message(message_with_attachment(FILM, clip), 1.0);
        let server = coroflow::MutableStateFlow::new(snapshot.clone());
        let mut robot = support::render_commands(
            snapshot,
            PreviewCommands::new(|_| {}).with_snapshots(server.as_state_flow()),
            None,
        );
        assert!(robot.find_by_tag("video-card-45").click());
        robot.wait_for_idle();
        let main = take_stream(size).expect("video note stream");
        main.screen.sink.set_playback_state(PlayerState::Ready);
        main.screen.sink.notify_rendered_first_frame();
        robot.wait_for_motion();
        (robot, main, server)
    }

    #[test]
    fn round_video_controls_stay_outside_the_disc_with_full_touch_targets() {
        let (mut robot, _main, _server) = open_round_video(FILM_BYTES + 201);
        let disc = robot
            .find_by_tag("round-video-active-surface")
            .bounds()
            .expect("disc");
        let bar = robot
            .find_by_tag("round-video-controls")
            .bounds()
            .expect("controls");
        assert!(
            bar.y >= disc.y + disc.height,
            "circle clips controls {bar:?} inside {disc:?}"
        );
        let mut edge = bar.x;
        for name in ["pause", "mute", "speed", "stop"] {
            let tag = format!("round-video-{name}-btn");
            let rect = robot.find_by_tag(&tag).bounds().expect("touch target");
            assert!(
                rect.width >= 44.0 && rect.height >= 44.0,
                "{name}: {rect:?}"
            );
            assert!(rect.x >= edge && rect.x + rect.width <= bar.x + bar.width);
            edge = rect.x + rect.width;
            assert!(robot.find_by_tag(&tag).click());
            robot.wait_for_idle();
            if name == "speed" {
                robot.find_by_text("1.5×").assert_exists();
            }
        }
        assert!(!robot.find_by_tag("round-video-controls").exists());
        robot.find_by_tag("video-card-45").assert_exists();
    }

    fn assert_picture_position(robot: &mut Robot) {
        let disc = robot
            .find_by_tag("round-video-active-surface")
            .bounds()
            .expect("disc");
        let picture = robot
            .find_by_tag("round-video-picture")
            .bounds()
            .expect("decoded picture");
        assert_eq!(picture, disc);
    }

    #[test]
    fn round_video_follows_the_listener_between_chats_without_reopening_the_stream() {
        let size = FILM_BYTES + 202;
        let (mut robot, main, server) = open_round_video(size);
        let original = server.value();
        assert_picture_position(&mut robot);
        assert!(!robot.find_by_tag("round-video-floating").exists());
        assert!(robot.find_by_tag("round-video-speed-btn").click());
        robot.wait_for_idle();
        let mut other = original.clone();
        let next = crangram_client::ChatId::User(2002);
        other.active_chat = Some(next);
        other.dialogs[0].id = next;
        other.active_messages.clear();
        server.set(other);
        robot.wait_for_motion();
        assert!(
            robot.find_by_tag("round-video-floating").exists(),
            "inline {:?}, player {:?}, controls {:?}",
            robot.find_by_tag("video-card-45").bounds(),
            robot.find_by_tag("round-video-active-surface").bounds(),
            robot.find_by_tag("round-video-controls").bounds(),
        );
        robot.find_by_text("1.5×").assert_exists();
        assert_picture_position(&mut robot);
        let before = robot
            .find_by_tag("round-video-active-surface")
            .center()
            .expect("floating disc");
        robot.drag(before.x, before.y, before.x - 90.0, before.y + 90.0);
        robot.wait_for_idle();
        let after = robot
            .find_by_tag("round-video-active-surface")
            .center()
            .expect("moved disc");
        assert!(
            after.x < before.x && after.y > before.y,
            "{before:?} -> {after:?}"
        );
        assert_picture_position(&mut robot);
        server.set(original);
        robot.wait_for_motion();
        assert_picture_position(&mut robot);
        assert!(!robot.find_by_tag("round-video-floating").exists());
        robot.find_by_text("1.5×").assert_exists();
        assert!(take_stream(size).is_none(), "the decoder reopened");
        main.screen.sink.set_playback_state(PlayerState::Ended);
        robot.wait_for_idle();
        assert!(!robot.find_by_tag("round-video-controls").exists());
    }

    #[test]
    fn round_video_stops_when_the_chat_removes_the_playing_note() {
        let (mut robot, _main, server) = open_round_video(FILM_BYTES + 203);
        robot.find_by_tag("round-video-controls").assert_exists();
        let mut snapshot = server.value();
        snapshot.active_messages.clear();
        server.set(snapshot);
        robot.wait_for_motion();
        assert!(!robot.find_by_tag("round-video-floating").exists());
        assert!(!robot.find_by_tag("round-video-controls").exists());
    }

    #[test]
    fn round_video_stops_when_the_sender_sets_a_timer() {
        let (mut robot, _main, server) = open_round_video(FILM_BYTES + 204);
        let mut snapshot = server.value();
        snapshot.active_messages[0].ttl_seconds = 15;
        server.set(snapshot);
        robot.wait_for_motion();
        assert!(!robot.find_by_tag("round-video-controls").exists());
    }

    fn sponsored_plan(chat: crangram_client::ChatId) -> Arc<crangram_client::VideoSchedule> {
        use crangram_client::{SponsoredCard, SponsoredKey, VideoOffer, VideoSchedule};
        let entry = |id: u8| VideoOffer {
            card: Arc::new(SponsoredCard {
                key: SponsoredKey {
                    chat,
                    random_id: Arc::from([id]),
                },
                title: format!("Offer {id}"),
                text: "A channel promotion".into(),
                recommended: false,
                can_report: true,
                entities: vec![],
                url: "https://example.org/offer".into(),
                button: "About".into(),
                sponsor: None,
                additional: None,
                avatar: None,
                preview: None,
            }),
            minimum: Duration::from_secs(3),
            maximum: Duration::from_secs(10),
        };
        Arc::new(VideoSchedule {
            chat,
            start: Duration::from_secs(5),
            between: Duration::from_secs(10),
            offers: vec![entry(1), entry(2)],
        })
    }

    #[test]
    fn sponsored_video_counts_playback_excludes_buffering_and_cancels_on_close() {
        use crangram_client::{ChatId, SponsoredAction};
        use cranpose_services::{
            LifecycleState, current_lifecycle_state, dispatch_lifecycle_state,
        };
        let initial = current_lifecycle_state();
        dispatch_lifecycle_state(LifecycleState::Resumed);
        install_players();
        let size = FILM_BYTES + 914;
        let mut clip = film(false);
        if let MessageAttachment::Video { size_bytes, .. } = &mut clip {
            *size_bytes = size;
        }
        let mut snap = snapshot_with_message(message_with_attachment(FILM, clip), 1.);
        let chat = ChatId::Channel(700);
        snap.active_chat = Some(chat);
        snap.dialogs[0].id = chat;
        snap.dialogs[0].is_channel = true;
        let server = coroflow::MutableStateFlow::new(snap.clone());
        let calls = Rc::new(RefCell::new(Vec::new()));
        let sink = Rc::clone(&calls);
        let commands = PreviewCommands::new(move |cmd| sink.borrow_mut().push(cmd))
            .with_snapshots(server.as_state_flow());
        let time = Rc::new(coroflow::TestScheduler::new());
        let mut robot = support::render_commands(snap.clone(), commands, Some(Rc::clone(&time)));
        let advance = |robot: &mut Robot, sec: u64| {
            time.advance_time_by(Duration::from_secs(sec));
            time.run_current();
            // Buffering has an indeterminate animation. Settle composition and flow events.
            robot.wait_for_idle();
            time.run_current();
            robot.wait_for_idle();
        };
        advance(&mut robot, 0);
        assert!(robot.find_by_tag("video-card-45").click());
        advance(&mut robot, 0);
        let stream = take_stream(size).expect("fullscreen video");
        assert!(
            !calls
                .borrow()
                .iter()
                .any(|c| matches!(c, ClientCommand::SponsoredPlayback(Some(_))))
        );
        let player = &stream.screen.sink;
        player.set_playback_state(PlayerState::Ready);
        player.notify_rendered_first_frame();
        advance(&mut robot, 0);
        assert!(
            calls.borrow().iter().any(
                |c| matches!(c,ClientCommand::SponsoredPlayback(Some((ch,FILM))) if *ch==chat)
            )
        );
        snap.sponsored_video = Some(sponsored_plan(chat));
        server.set(snap);
        advance(&mut robot, 0);
        advance(&mut robot, 3);
        player.set_playback_state(PlayerState::Buffering);
        advance(&mut robot, 0);
        advance(&mut robot, 20);
        assert!(!robot.find_by_tag("video-offer").exists());
        player.set_playback_state(PlayerState::Ready);
        player.set_progress(Duration::from_secs(120), Duration::from_secs(5400));
        advance(&mut robot, 0);
        advance(&mut robot, 2);
        robot.find_by_text("Offer 1").assert_exists();
        assert!(!robot.find_by_tag("video-offer-hide").exists());
        advance(&mut robot, 3);
        assert!(robot.find_by_tag("video-offer-hide").click());
        advance(&mut robot, 9);
        assert!(!robot.find_by_tag("video-offer").exists());
        advance(&mut robot, 1);
        robot.find_by_text("Offer 2").assert_exists();
        advance(&mut robot, 10);
        assert!(!robot.find_by_tag("video-offer").exists());
        assert!(
            robot
                .shell_mut()
                .on_key_event(&KeyEvent::key_down(Key::Escape, ""))
        );
        advance(&mut robot, 0);
        let calls = calls.borrow();
        assert_eq!(
            calls
                .iter()
                .filter(|cmd| matches!(cmd, ClientCommand::SponsoredPlayback(Some(_))))
                .count(),
            1
        );
        assert!(
            calls
                .iter()
                .any(|cmd| matches!(cmd, ClientCommand::SponsoredPlayback(None)))
        );
        let seen = calls
            .iter()
            .filter_map(|cmd| match cmd {
                ClientCommand::Sponsored(key, SponsoredAction::Viewed) => Some(&*key.random_id),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(seen, [&[1][..], &[2][..]]);
        drop(robot);
        dispatch_lifecycle_state(initial);
    }

    #[test]
    fn video_time_link_opens_once_at_the_requested_second_and_copies_the_current_position() {
        use crangram_client::ChatId;
        install_players();
        let size = FILM_BYTES + 742;
        let mut clip = film(false);
        if let MessageAttachment::Video { size_bytes, .. } = &mut clip {
            *size_bytes = size;
        }
        let mut snap = snapshot_with_message(message_with_attachment(FILM, clip), 1.0);
        let chat = ChatId::Channel(700);
        snap.active_chat = Some(chat);
        snap.dialogs[0].id = chat;
        snap.dialogs[0].username = Some("public_test".into());
        let server = coroflow::MutableStateFlow::new(snap.clone());
        let acknowledged = Rc::new(Cell::new(false));
        let seen = Rc::clone(&acknowledged);
        let commands = PreviewCommands::new(move |command| {
            if let ClientCommand::AcknowledgeJump {
                chat: peer,
                message_id: FILM,
            } = command
            {
                seen.set(chat == peer);
            }
        })
        .with_snapshots(server.as_state_flow());
        let mut robot = support::render_commands(snap.clone(), commands, None);
        assert!(take_stream(size).is_none());
        snap.jump_target_message_id = Some(FILM);
        snap.jump_media_time = Some(Duration::from_secs(83));
        server.set(snap);
        robot.wait_for_idle();
        let opened = take_stream(size).expect("video link must start playback");
        assert_eq!(opened.start, Duration::from_secs(83));
        assert!(acknowledged.get());
        opened.screen.sink.set_playback_state(PlayerState::Ready);
        opened.screen.sink.notify_rendered_first_frame();
        opened
            .screen
            .sink
            .set_progress(Duration::from_millis(124_500), Duration::from_secs(5400));
        robot.wait_for_idle();
        assert!(robot.find_by_tag("video-copy-time").click());
        let copy = robot
            .shell_mut()
            .app_context()
            .enter(cranpose::clipboard_session::clipboard_read_text);
        assert_eq!(copy.as_deref(), Some("https://t.me/public_test/45?t=124"));
        robot.wait_for_idle();
        robot.find_by_text("Copied at 02:04").assert_exists();
        assert!(take_stream(size).is_none());
    }

    #[test]
    fn video_time_link_is_hidden_in_personal_chats_and_protected_channels() {
        use crangram_client::ChatId;
        install_players();
        for (chat, protected, off) in [
            (ChatId::User(1), false, 756),
            (ChatId::Channel(700), true, 757),
        ] {
            let size = FILM_BYTES + off;
            let mut clip = film(false);
            if let MessageAttachment::Video { size_bytes, .. } = &mut clip {
                *size_bytes = size;
            }
            let mut row = message_with_attachment(FILM, clip);
            row.protected = protected;
            let mut snap = snapshot_with_message(row, 1.0);
            snap.active_chat = Some(chat);
            snap.dialogs[0].id = chat;
            let mut robot = render(snap, |_| {});
            assert!(robot.find_by_tag("video-card-45").click());
            robot.wait_for_idle();
            assert!(take_stream(size).is_some());
            robot.find_by_tag("video-controls-bar").assert_exists();
            assert!(!robot.find_by_tag("video-copy-time").exists());
        }
    }

    #[test]
    fn video_time_link_skips_expiring_messages_and_invalid_positions() {
        install_players();
        for (off, ttl, at) in [(751, 5, 83), (752, 0, 5400)] {
            let size = FILM_BYTES + off;
            let mut clip = film(false);
            if let MessageAttachment::Video { size_bytes, .. } = &mut clip {
                *size_bytes = size;
            }
            let mut row = message_with_attachment(FILM, clip);
            row.ttl_seconds = ttl;
            let mut snap = snapshot_with_message(row, 1.0);
            snap.jump_target_message_id = Some(FILM);
            snap.jump_media_time = Some(Duration::from_secs(at));
            let mut robot = render(snap, |_| {});
            robot.wait_for_idle();
            assert!(take_stream(size).is_none());
        }
    }

    #[test]
    fn video_quality_switches_to_an_offered_file_at_the_current_position() {
        use crangram_client::VideoQuality;
        install_players();
        let original = FILM_BYTES + 321;
        let compact = FILM_BYTES / 2 + 321;
        let mut clip = film(false);
        if let MessageAttachment::Video { size_bytes, .. } = &mut clip {
            *size_bytes = original;
        }
        let snap = snapshot_with_message(message_with_attachment(FILM, clip), 1.0);
        let offers = Rc::new(RefCell::new(None));
        let setup = Rc::clone(&offers);
        let mut robot = render(snap, move |command| {
            if let ClientCommand::StreamMedia(stream) = command
                && stream.video_quality().is_none()
            {
                setup.replace(Some(stream));
            }
        });
        assert!(robot.find_by_tag("video-card-45").click());
        robot.wait_for_idle();
        let main = take_stream(original).expect("primary");
        assert!(!robot.find_by_tag("video-quality-btn").exists());
        let source = offers.borrow_mut().take().expect("player opened");
        source.offer_video_qualities(
            FILM,
            Arc::from([
                VideoQuality {
                    pixels: 1080,
                    size: original as u64,
                },
                VideoQuality {
                    pixels: 432,
                    size: compact as u64,
                },
            ]),
        );
        main.screen.sink.set_media_properties(MediaProperties {
            duration: Some(Duration::from_secs(200)),
            is_live: false,
            is_seekable: true,
        });
        main.screen.sink.set_playback_state(PlayerState::Ready);
        main.screen
            .sink
            .set_progress(Duration::from_secs(37), Duration::from_secs(80));
        main.screen.sink.notify_rendered_first_frame();
        robot.wait_for_motion();
        robot.find_by_text("Auto · 1080p").assert_exists();
        assert!(robot.find_by_tag("video-quality-btn").click());
        robot.wait_for_motion();
        assert!(robot.find_by_tag("video-quality-1080").click());
        robot.wait_for_motion();
        robot.find_by_text("Quality: 1080p").assert_exists();
        assert!(
            take_stream(original).is_none(),
            "pinning reopened the reader"
        );
        assert!(robot.find_by_tag("video-quality-btn").click());
        robot.wait_for_motion();
        assert!(robot.find_by_tag("video-quality-auto").click());
        robot.wait_for_motion();
        robot.find_by_text("Auto · 1080p").assert_exists();
        assert!(
            take_stream(original).is_none(),
            "auto reopened the reader without a rate"
        );
        assert!(robot.find_by_tag("video-quality-btn").click());
        robot.wait_for_motion();
        assert!(!robot.find_by_tag("video-quality-720").exists());
        assert!(robot.find_by_tag("video-quality-432").click());
        robot.wait_for_idle();
        let selected = take_stream(compact).expect("compact source");
        assert_eq!(selected.start.as_secs(), 37);
        assert!(
            take_stream(compact).is_none(),
            "quality change opened the file twice"
        );
        robot.find_by_text("Quality: 432p").assert_exists();
        selected.screen.sink.set_playback_state(PlayerState::Ready);
        selected.screen.sink.notify_rendered_first_frame();
        selected
            .screen
            .sink
            .set_progress(Duration::from_secs(68), Duration::from_secs(90));
        robot.wait_for_motion();
        assert!(robot.find_by_tag("video-pip-btn").click());
        robot.wait_for_motion();
        assert!(robot.find_by_tag("video-pip-expand-btn").click());
        robot.wait_for_motion();
        assert!(
            take_stream(compact).is_none(),
            "PiP reopened the selected file"
        );
        robot.find_by_text("Quality: 432p").assert_exists();
        selected
            .screen
            .sink
            .report_error(PlayerError::Network("connection lost".into()));
        robot.wait_for_idle();
        assert!(robot.find_by_tag("video-retry").click());
        robot.wait_for_idle();
        let retried = take_stream(compact).expect("retry selected file");
        assert_eq!(retried.start.as_secs(), 68);
        assert!(take_stream(compact).is_none());
        assert!(!robot.find_by_tag("video-retry").exists());
        retried
            .screen
            .sink
            .report_error(PlayerError::Decoder("unsupported rendition".into()));
        robot.wait_for_idle();
        assert!(robot.find_by_tag("video-retry-original").click());
        robot.wait_for_idle();
        let restored = take_stream(original).expect("original reader");
        restored.screen.sink.set_playback_state(PlayerState::Ready);
        restored.screen.sink.notify_rendered_first_frame();
        robot.wait_for_motion();
        assert_eq!(restored.start.as_secs(), 68);
        robot.find_by_text("Quality: 1080p").assert_exists();
    }

    fn open_seekable_film(size: i64) -> (Robot, StreamOpen, Rc<Cell<usize>>) {
        install_players();
        let mut clip = film(false);
        if let MessageAttachment::Video { size_bytes, .. } = &mut clip {
            *size_bytes = size;
        }
        let requests = Rc::new(Cell::new(0));
        let count = Rc::clone(&requests);
        let snapshot = snapshot_with_message(message_with_attachment(FILM, clip), 1.0);
        let mut robot = render(snapshot, move |cmd| {
            if matches!(cmd, ClientCommand::StreamMedia(_)) {
                count.set(count.get() + 1);
            }
        });
        robot.shell_mut().set_semantics_enabled(true);
        assert!(robot.find_by_tag("video-card-45").click());
        robot.wait_for_idle();
        let main = take_stream(size).expect("primary video");
        main.screen.sink.set_media_properties(MediaProperties {
            duration: Some(Duration::from_secs(100)),
            is_live: false,
            is_seekable: true,
        });
        main.screen.sink.set_playback_state(PlayerState::Ready);
        main.screen.sink.notify_rendered_first_frame();
        // The opening transition moves the timeline until the modal settles.
        robot.wait_for_motion();
        (robot, main, requests)
    }

    #[test]
    fn video_zoom_consumes_the_first_double_tap_then_the_edges_seek() {
        let (mut robot, main, requests) = open_seekable_film(FILM_BYTES + 102);
        let center = robot
            .find_by_tag("video-player-modal")
            .center()
            .expect("film");
        let double_tap = |robot: &mut Robot, x| {
            robot.click_at(x, center.y);
            robot.click_at(x, center.y);
            robot.wait_for_idle();
        };
        robot.mouse_move(center.x, center.y);
        assert!(robot.shell_mut().pointer_zoomed(2.0));
        robot.wait_for_idle();
        assert!(robot.find_by_text("2.0×").exists());
        let left = center.x * 0.3;
        let right = center.x * 1.7;
        double_tap(&mut robot, left);
        assert!(!robot.find_by_text("2.0×").exists());
        assert!(main.screen.seeks.lock().expect("reset").is_empty());
        double_tap(&mut robot, right);
        double_tap(&mut robot, left);
        let seeks = main.screen.seeks.lock().expect("edge jumps");
        assert_eq!(seeks.len(), 2);
        assert!(
            seeks[0].abs_diff(Duration::from_secs(10)) < Duration::from_secs(1),
            "{seeks:?}"
        );
        assert!(seeks[1] < Duration::from_secs(1), "{seeks:?}");
        assert_eq!(requests.get(), 1);
    }

    #[test]
    fn scrubbing_a_stream_decodes_a_muted_preview_and_seeks_once_on_release() {
        let size = FILM_BYTES + 101;
        let (mut robot, main, requests) = open_seekable_film(size);
        let bounds = placed_semantics_from_shell(robot.shell_mut())
            .expect("player")
            .flatten()
            .into_iter()
            .find(|node| node.label.as_deref() == Some("Position"))
            .expect("video slider")
            .target_bounds();
        let point = |fraction: f32| bounds.x + bounds.width * fraction;
        let y = bounds.y + bounds.height * 0.5;
        robot.mouse_move(point(0.25), y);
        robot.mouse_down();
        robot.wait_for_idle();
        let preview = take_stream(size).expect("frame under the finger");
        assert_eq!(preview.screen.role, AudioRole::Muted);
        assert_eq!(main.source, preview.source);
        assert!(preview.start.abs_diff(Duration::from_secs(25)) < Duration::from_secs(1));
        robot.mouse_move(point(0.75), y);
        robot.wait_for_idle();
        let target = *preview
            .screen
            .seeks
            .lock()
            .expect("drag")
            .last()
            .expect("preview seek");
        assert!(
            target.abs_diff(Duration::from_secs(75)) < Duration::from_secs(1),
            "target {target:?}, track {bounds:?}, seeks {:?}",
            preview.screen.seeks
        );
        assert!(main.screen.seeks.lock().expect("film").is_empty());
        assert!(take_stream(size).is_none(), "one preview per drag");
        robot.mouse_up();
        robot.wait_for_idle();
        assert_eq!(*main.screen.seeks.lock().expect("film"), [target]);
        assert_eq!(requests.get(), 1, "preview reads from the existing stream");
    }

    fn film(is_gif: bool) -> MessageAttachment {
        MessageAttachment::Video {
            file_name: "film.mp4".into(),
            mime_type: "video/mp4".into(),
            duration_secs: 5400,
            width: 640,
            height: 360,
            is_gif,
            is_round: false,
            size_bytes: FILM_BYTES,
            thumb_bytes: None,
            downloaded: false,
            downloading: false,
            spoiler: false,
        }
    }

    #[test]
    fn a_caption_timestamp_starts_the_first_video_frame_at_the_chosen_second() {
        install_players();
        let size = FILM_BYTES + 100;
        let mut clip = film(false);
        if let MessageAttachment::Video {
            size_bytes,
            duration_secs,
            ..
        } = &mut clip
        {
            *size_bytes = size;
            *duration_secs = 300;
        }
        let mut message = message_with_attachment(FILM, clip);
        message.text = "1:23".into();
        message.fact_check = Some(crangram_client::MessageFactCheck {
            need_check: false,
            country: None,
            text: "0:42".into(),
            entities: Vec::new(),
            hash: 42,
            loading: false,
            error: None,
        });
        let first = snapshot_with_message(message, 1.0);
        let server = coroflow::MutableStateFlow::new(first.clone());
        let mut robot = support::render_commands(
            first.clone(),
            PreviewCommands::new(|_| {}).with_snapshots(server.as_state_flow()),
            None,
        );
        let note = robot.find_by_text("0:42").center().expect("fact check");
        robot.click_at(note.x, note.y);
        robot.wait_for_idle();
        assert!(
            player_of(size).is_none(),
            "fact check must leave the video closed"
        );
        assert!(robot.find_by_text("1:23").click());
        robot.wait_for_idle();
        let player = player_of(size).expect("caption opens its video");
        let positions = || {
            OPENS
                .lock()
                .expect("open calls")
                .iter()
                .filter_map(|(bytes, start)| (*bytes == size as u64).then_some(start.as_secs()))
                .collect::<Vec<_>>()
        };
        assert_eq!(positions(), [83]);
        player.set_progress(Duration::from_secs(182), Duration::from_secs(250));
        robot.wait_for_idle();
        assert!(
            robot
                .shell_mut()
                .on_key_event(&KeyEvent::key_down(Key::Escape, ""))
        );
        robot.wait_for_idle();
        let mut another = first.clone();
        let peer = crangram_client::ChatId::User(2002);
        another.active_chat = Some(peer);
        another.dialogs[0].id = peer;
        another.active_messages[0].text = "Other chat".into();
        server.set(another);
        robot.wait_for_motion();
        robot.find_by_text("Other chat").assert_exists();
        assert!(robot.find_by_tag("video-card-45").click());
        robot.wait_for_idle();
        assert_eq!(positions(), [83, 0]);
        let _other = player_of(size).expect("same id in a different chat");
        assert!(
            robot
                .shell_mut()
                .on_key_event(&KeyEvent::key_down(Key::Escape, ""))
        );
        robot.wait_for_idle();
        server.set(first);
        robot.wait_for_motion();
        robot.find_by_text("1:23").assert_exists();
        assert!(robot.find_by_tag("video-card-45").click());
        robot.wait_for_idle();
        assert_eq!(positions(), [83, 0, 182]);
        let reopened = player_of(size).expect("reopened");
        reopened.set_playback_state(PlayerState::Ended);
        robot.wait_for_idle();
        assert!(
            robot
                .shell_mut()
                .on_key_event(&KeyEvent::key_down(Key::Escape, ""))
        );
        robot.wait_for_idle();
        assert!(robot.find_by_tag("video-card-45").click());
        robot.wait_for_idle();
        assert_eq!(positions(), [83, 0, 182, 0]);
    }

    // Asks for the first part of each stream, like the client does for a player that reads.
    fn download(queue: &mut MediaQueue, cache: &MediaCache, stream: &MediaStream) {
        let media = cache.open_media("film", stream.size(), DOWNLOAD_PART_BYTES as u64);
        stream.play_parts(media.clone());
        stream
            .read_at(0, &mut [0; 1], Duration::ZERO)
            .expect_err("a part that is not here");
        let target = DownloadTarget::CloudDocument {
            alternatives: Default::default(),
            chat: stream.chat(),
            message_id: stream.message_id(),
            doc_id: 1,
            access_hash: 1,
            file_reference: vec![1],
            dc_id: 2,
            kind: CloudDocKind::Video,
            file_name: "film.mp4".to_owned(),
            mime_type: "video/mp4".to_owned(),
        };
        queue.bring_parts(&media, target, PartsFor::Playback);
    }

    #[test]
    fn a_film_plays_before_it_is_here_and_its_download_ends_with_the_player() {
        install_players();
        let folder = tempfile::TempDir::new().expect("a folder");
        let cache = MediaCache::open(folder.path(), 1 << 20).expect("a cache");
        let queue = Rc::new(RefCell::new(MediaQueue::new()));
        let whole_file = Rc::new(Cell::new(false));
        let (sink, asked) = (Rc::clone(&queue), Rc::clone(&whole_file));
        let message = message_with_attachment(FILM, film(false));
        let mut robot = render(snapshot_with_message(message, 1.0), move |cmd| match cmd {
            ClientCommand::StreamMedia(stream) => download(&mut sink.borrow_mut(), &cache, &stream),
            ClientCommand::DownloadDocument { .. } | ClientCommand::RequestExportMedia { .. } => {
                asked.set(true);
            }
            _ => {}
        });

        assert!(robot.find_by_tag("video-card-45").click());
        pass_half_a_second(&mut robot);

        let player = player_of(FILM_BYTES).expect("a player with the stream");
        assert!(!whole_file.get(), "the tap asked for the whole file");
        assert_eq!(queue.borrow_mut().idle_download_dcs(), [2]);
        assert!(waits(&mut robot));
        player.set_playback_state(PlayerState::Ready);
        pass_half_a_second(&mut robot);
        assert!(!waits(&mut robot));
        player.report_error(PlayerError::Decoder("an unknown codec".into()));
        pass_half_a_second(&mut robot);
        robot
            .find_by_text("This item does not play here")
            .assert_exists();

        let escape = KeyEvent::key_down(Key::Escape, "");
        assert!(robot.shell_mut().on_key_event(&escape));
        pass_half_a_second(&mut robot);
        assert!(!robot.find_by_tag("video-player-modal").exists());
        drop(player);
        assert!(queue.borrow_mut().idle_download_dcs().is_empty());
    }

    // The message `FILM` while 42 percent of its file are on the disk.
    fn loading(attachment: MessageAttachment) -> AppSnapshot {
        let mut snapshot = snapshot_with_message(message_with_attachment(FILM, attachment), 1.0);
        let chat = snapshot.active_chat.expect("an open chat");
        snapshot.downloads = Arc::from([FileProgress {
            document_id: 12,
            name: Arc::from("Film"),
            status: crangram_client::model::DownloadStatus::Loading,
            chat,
            message_id: FILM,
            percent: 42,
        }]);
        snapshot
    }

    #[test]
    fn cached_video_autoplay_stays_muted_and_manual_play_uses_the_regular_player() {
        install_players();
        let size = FILM_BYTES + 137;
        let mut video = film(false);
        if let MessageAttachment::Video {
            downloaded,
            size_bytes,
            ..
        } = &mut video
        {
            *downloaded = true;
            *size_bytes = size;
        }
        let mut snap = snapshot_with_message(message_with_attachment(FILM, video), 1.0);
        let server = coroflow::MutableStateFlow::new(snap.clone());
        let commands = Rc::new(RefCell::new(Vec::new()));
        let sink = Rc::clone(&commands);
        let mut robot = support::render_commands(
            snap.clone(),
            PreviewCommands::new(move |cmd| sink.borrow_mut().push(cmd))
                .with_snapshots(server.as_state_flow()),
            None,
        );
        assert!(stream_player(size).is_none());
        snap.data_usage.autoplay.videos = true;
        server.set(snap);
        robot.wait_for_idle();
        let (preview, role) = stream_player(size).expect("local preview");
        assert_eq!(role, AudioRole::Muted);
        assert!(
            commands
                .borrow()
                .iter()
                .any(|cmd| matches!(cmd, ClientCommand::PreviewCachedVideo(_)))
        );
        assert!(
            !commands
                .borrow()
                .iter()
                .any(|cmd| matches!(cmd, ClientCommand::StreamMedia(_)))
        );
        preview.set_playback_state(PlayerState::Ready);
        preview.notify_rendered_first_frame();
        robot.wait_for_idle();
        assert!(robot.find_by_tag("video-card-45").click());
        robot.wait_for_idle();
        let (_, role) = stream_player(size).expect("regular viewer");
        assert_eq!(role, AudioRole::Primary);
        assert!(!robot.find_by_tag("video-preview-45").exists());
    }

    #[test]
    fn a_film_plays_and_stops_loading_while_it_loads() {
        install_players();
        let commands = Rc::new(RefCell::new(Vec::new()));
        let sink = Rc::clone(&commands);
        let mut film = film(false);
        if let MessageAttachment::Video {
            downloading,
            size_bytes,
            ..
        } = &mut film
        {
            *downloading = true;
            // The players of all tests are in one list, which finds them by size.
            *size_bytes = FILM_BYTES + 2;
        }
        let mut robot = render(loading(film), move |cmd| sink.borrow_mut().push(cmd));

        assert!(robot.find_by_tag("video-stop-45").click());
        pass_half_a_second(&mut robot);
        assert!(!robot.find_by_tag("video-player-modal").exists());
        let stopped = |command: &ClientCommand| {
            matches!(
                command,
                ClientCommand::PauseDownload {
                    message_id: FILM,
                    ..
                }
            )
        };
        assert!(commands.borrow().iter().any(stopped));

        assert!(robot.find_by_tag("video-card-45").click());
        pass_half_a_second(&mut robot);
        robot.find_by_tag("video-player-modal").assert_exists();
    }

    #[test]
    fn a_document_shows_how_much_is_here_and_a_tap_stops_it() {
        let stopped = Rc::new(Cell::new(false));
        let sink = Rc::clone(&stopped);
        let book = MessageAttachment::Document {
            file_name: "book.pdf".into(),
            mime_type: "application/pdf".into(),
            size_bytes: FILM_BYTES,
            downloaded: false,
            downloading: true,
        };
        let mut robot = render(loading(book), move |cmd| {
            sink.set(sink.get() || matches!(cmd, ClientCommand::PauseDownload { .. }));
        });

        let metadata = robot
            .find_by_text("3.00 GB · application/pdf")
            .bounds()
            .expect("file details");
        let progress = robot
            .find_by_text("42 %")
            .bounds()
            .expect("download progress");
        assert!(metadata.y + metadata.height <= progress.y);
        let card = robot
            .find_by_tag("document-card-45")
            .bounds()
            .expect("document");
        assert!(progress.x >= card.x && progress.x + progress.width <= card.x + card.width);
        assert!(progress.y + progress.height <= card.y + card.height);
        assert!(robot.find_by_tag("document-card-45").click());

        assert!(stopped.get());
    }

    #[test]
    fn a_call_disposes_music_and_offers_manual_resume_at_the_heard_position() {
        install_players();
        let size = FILM_BYTES + 1635;
        let track = MessageAttachment::Audio {
            title: "Test track".into(),
            performer: None,
            mime_type: "audio/mpeg".into(),
            duration_secs: 120,
            size_bytes: size,
            downloaded: true,
            downloading: false,
        };
        let initial = snapshot_with_message(message_with_attachment(TRACK, track), 1.0);
        let server = coroflow::MutableStateFlow::new(initial.clone());
        let mut robot = support::render_commands(
            initial.clone(),
            PreviewCommands::new(|_| {}).with_snapshots(server.as_state_flow()),
            None,
        );
        assert!(robot.find_by_tag("audio-card-46").click());
        robot.wait_for_idle();
        let original = player_of(size).expect("initial player");
        original.set_playback_state(PlayerState::Ready);
        let heard = Duration::from_millis(23500);
        original.set_progress(heard, Duration::from_secs(120));
        robot.wait_for_idle();
        let mut ringing = initial.clone();
        ringing.active_call = Some(super::call::incoming());
        server.set(ringing);
        robot.wait_for_idle();
        assert!(!robot.find_by_tag("global-audio-bar").exists());
        server.set(initial);
        robot.wait_for_idle();
        assert!(take_stream(size).is_none());
        assert!(robot.find_by_tag("resume-interrupted-audio").click());
        robot.wait_for_idle();
        assert_eq!(take_stream(size).expect("manual resume").start, heard);
    }

    #[test]
    fn a_track_plays_before_it_is_here() {
        install_players();
        let track = MessageAttachment::Audio {
            title: "Long mix".into(),
            performer: None,
            mime_type: "audio/mpeg".into(),
            duration_secs: 7200,
            size_bytes: FILM_BYTES + 1,
            downloaded: false,
            downloading: false,
        };
        let message = message_with_attachment(TRACK, track);
        let mut robot = render(snapshot_with_message(message, 1.0), |_| {});

        assert!(robot.find_by_tag("audio-card-46").click());
        pass_half_a_second(&mut robot);

        robot.find_by_tag("global-audio-bar").assert_exists();
        assert!(waits(&mut robot));
        let track = player_of(FILM_BYTES + 1).expect("compact player");
        track.set_playback_state(PlayerState::Ready);
        robot.wait_for_idle();
        assert!(!waits(&mut robot));
        assert!(
            player_of(FILM_BYTES + 1).is_none(),
            "a redraw reopened the track"
        );
        track.set_progress(Duration::from_secs(842), Duration::from_secs(856));
        track.report_error(PlayerError::Network("connection lost".into()));
        robot.wait_for_idle();
        assert!(robot.find_by_tag("audio-retry").click());
        robot.wait_for_idle();
        let retry = take_stream(FILM_BYTES + 1).expect("new track reader");
        assert_eq!(retry.start.as_secs(), 842);
        assert!(take_stream(FILM_BYTES + 1).is_none());
        retry.screen.sink.set_playback_state(PlayerState::Ready);
        retry
            .screen
            .sink
            .set_progress(Duration::from_secs(901), Duration::from_secs(902));
        retry
            .screen
            .sink
            .report_error(PlayerError::Source("missing range".into()));
        robot.wait_for_idle();
        assert!(robot.find_by_tag("audio-card-46").click());
        robot.wait_for_idle();
        let second = take_stream(FILM_BYTES + 1).expect("retry from the message");
        assert_eq!(second.start.as_secs(), 901);
        assert!(!robot.find_by_tag("audio-retry").exists());
    }

    fn loading_gif(size: i64) -> MessageAttachment {
        let mut clip = film(true);
        if let MessageAttachment::Video {
            downloading,
            size_bytes,
            ..
        } = &mut clip
        {
            *downloading = true;
            *size_bytes = size;
        }
        clip
    }

    #[test]
    fn retry_after_an_interrupted_gif_restores_the_stream_inside_the_bubble() {
        install_players();
        let size = FILM_BYTES + 25;
        let folder = tempfile::TempDir::new().expect("a folder");
        let cache = MediaCache::open(folder.path(), 1 << 20).expect("a cache");
        let demand = Rc::new(RefCell::new(None));
        let pending = Rc::clone(&demand);
        let mut robot = render(loading(loading_gif(size)), move |cmd| match cmd {
            ClientCommand::StreamMedia(stream) => {
                assert!(stream.is_of(CHAT, FILM));
                let media = cache.open_media("clip", stream.size(), DOWNLOAD_PART_BYTES as u64);
                if let Some(owner) = media.take_demand() {
                    *pending.borrow_mut() = Some(owner);
                }
                stream.play_parts(media);
            }
            ClientCommand::DownloadDocument { .. } => panic!("unexpected full download"),
            _ => {}
        });
        let first = take_stream(size).expect("inline source");
        let loading = demand.borrow_mut().take().expect("first demand");
        let part = DOWNLOAD_PART_BYTES as usize;
        loading.deliver(0, vec![1; part]).expect("prefix");
        first.screen.sink.set_playback_state(PlayerState::Ready);
        first.screen.sink.notify_rendered_first_frame();
        robot.wait_for_idle();
        assert!(!robot.find_by_text("Opening GIF…").exists());
        loading.fail("interrupted");
        drop(loading);
        let failure = first
            .source
            .read_at(part as u64, &mut [0], Duration::ZERO)
            .expect_err("failed read");
        first
            .screen
            .sink
            .report_error(PlayerError::Source(failure.to_string()));
        robot.wait_for_idle();
        assert!(demand.borrow().is_none());
        assert!(robot.find_by_tag("gif-retry-45").click());
        robot.wait_for_idle();
        let resumed = demand
            .borrow_mut()
            .take()
            .expect("Retry must resume demand");
        resumed.deliver(1, vec![7; part]).expect("missing part");
        let next = take_stream(size).expect("new source");
        assert_eq!(next.screen.role, AudioRole::Muted);
        let mut byte = [0];
        assert_eq!(
            next.source
                .read_at(part as u64, &mut byte, Duration::ZERO)
                .expect("read"),
            1
        );
        assert_eq!(byte, [7]);
        next.screen.sink.set_playback_state(PlayerState::Ready);
        next.screen.sink.notify_rendered_first_frame();
        robot.wait_for_idle();
        assert!(!robot.find_by_text("Retry GIF").exists());
        assert!(!robot.find_by_text("Opening GIF…").exists());
        assert!(!robot.find_by_tag("video-player-modal").exists());
        assert!(take_stream(size).is_none(), "duplicate player");
    }

    #[test]
    fn a_gif_keeps_its_first_frame_when_the_download_finishes() {
        install_players();
        let size = FILM_BYTES + 24;
        let mut clip = loading_gif(size);
        let first = loading(clip.clone());
        let server = coroflow::MutableStateFlow::new(first.clone());
        let mut robot = support::render_commands(
            first,
            PreviewCommands::new(|_| {}).with_snapshots(server.as_state_flow()),
            None,
        );
        let player = player_of(size).expect("progressive GIF player");
        player.set_playback_state(PlayerState::Ready);
        player.notify_rendered_first_frame();
        robot.wait_for_idle();
        assert!(!robot.find_by_text("Opening GIF…").exists());
        // The queue update can reach the card before the timeline update.
        let mut completing = server.value();
        completing.downloads = Arc::default();
        server.set(completing);
        robot.wait_for_idle();
        assert!(!robot.find_by_text("Opening GIF…").exists());
        if let MessageAttachment::Video {
            downloading,
            downloaded,
            ..
        } = &mut clip
        {
            *downloading = false;
            *downloaded = true;
        }
        server.set(snapshot_with_message(
            message_with_attachment(FILM, clip),
            1.0,
        ));
        robot.wait_for_idle();
        assert!(!robot.find_by_tag("video-stop-45").exists());
        assert!(!robot.find_by_text("Opening GIF…").exists());
        robot.find_by_tag("video-card-45").assert_exists();
        assert!(player_of(size).is_none(), "the player reopened the stream");
    }

    #[test]
    fn a_loading_gif_plays_inline_without_claiming_audio_or_requesting_the_whole_file_again() {
        install_players();
        let size = FILM_BYTES + 23;
        let mut clip = loading_gif(size);
        if let MessageAttachment::Video { spoiler, .. } = &mut clip {
            *spoiler = true;
        }
        let commands = Rc::new(RefCell::new(Vec::new()));
        let recorded = Rc::clone(&commands);
        let mut robot = render(loading(clip), move |cmd| recorded.borrow_mut().push(cmd));
        assert!(stream_player(size).is_none());
        assert!(robot.find_by_tag("media-spoiler-veil-45").click());
        robot.wait_for_idle();
        let (player, role) = stream_player(size).expect("inline progressive source at 42 percent");
        assert_eq!(role, AudioRole::Muted);
        assert!(!robot.find_by_tag("video-player-modal").exists());
        robot.find_by_text("Opening GIF…").assert_exists();
        player.set_playback_state(PlayerState::Ready);
        player.notify_rendered_first_frame();
        robot.wait_for_idle();
        assert!(!robot.find_by_text("Opening GIF…").exists());
        assert!(robot.find_by_tag("video-stop-45").click());
        robot.wait_for_idle();
        let commands = commands.borrow();
        let streams = commands.iter().filter(
            |cmd| matches!(cmd, ClientCommand::StreamMedia(source) if source.is_of(CHAT, FILM)),
        );
        assert_eq!(streams.count(), 1);
        assert!(
            !commands
                .iter()
                .any(|cmd| matches!(cmd, ClientCommand::DownloadDocument { .. }))
        );
        assert!(commands.iter().any(|cmd| matches!(
            cmd,
            ClientCommand::PauseDownload {
                message_id: FILM,
                ..
            }
        )));
    }

    #[test]
    fn opening_a_progressive_gif_keeps_the_song_and_reuses_the_range_reader() {
        install_players();
        let gif_size = FILM_BYTES + 72;
        let track_size = FILM_BYTES + 73;
        let mut snapshot = loading(loading_gif(gif_size));
        snapshot.active_messages.push(message_with_attachment(
            TRACK,
            MessageAttachment::Audio {
                title: "Current song".into(),
                performer: None,
                mime_type: "audio/mpeg".into(),
                duration_secs: 120,
                size_bytes: track_size,
                downloaded: false,
                downloading: false,
            },
        ));
        let commands = Rc::new(RefCell::new(Vec::new()));
        let seen = Rc::clone(&commands);
        let mut robot = render(snapshot, move |command| seen.borrow_mut().push(command));
        let (inline, role) = stream_player(gif_size).expect("inline player");
        assert_eq!(role, AudioRole::Muted);
        inline.set_playback_state(PlayerState::Ready);
        inline.notify_rendered_first_frame();
        robot.wait_for_idle();
        assert!(robot.find_by_tag("audio-card-46").click());
        robot.wait_for_idle();
        let (song, role) = stream_player(track_size).expect("music player");
        assert_eq!(role, AudioRole::Primary);
        song.set_playback_state(PlayerState::Ready);
        robot.wait_for_idle();
        assert!(robot.find_by_tag("video-card-45").click());
        robot.wait_for_idle();
        robot.find_by_tag("video-player-modal").assert_exists();
        let (viewer, role) = stream_player(gif_size).expect("full-screen player");
        assert_eq!(role, AudioRole::Muted);
        viewer.set_playback_state(PlayerState::Ready);
        viewer.notify_rendered_first_frame();
        robot.wait_for_idle();
        assert!(
            robot
                .shell_mut()
                .on_key_event(&KeyEvent::key_down(Key::Escape, ""))
        );
        robot.wait_for_idle();
        robot.find_by_tag("global-audio-bar").assert_exists();
        assert!(player_of(track_size).is_none(), "song restarted");
        let sent = commands.borrow();
        assert_eq!(
            sent.iter()
                .filter(|cmd| matches!(cmd,
                    ClientCommand::StreamMedia(stream) if stream.is_of(CHAT, FILM)
                ))
                .count(),
            1
        );
        assert!(
            !sent
                .iter()
                .any(|cmd| matches!(cmd, ClientCommand::DownloadDocument { .. }))
        );
    }

    #[test]
    fn a_tap_on_a_gif_brings_its_file_to_the_message() {
        install_players();
        let asked = Rc::new(Cell::new(false));
        let sink = Rc::clone(&asked);
        let message = message_with_attachment(FILM, film(true));
        let mut robot = render(snapshot_with_message(message, 1.0), move |cmd| {
            let gif = matches!(
                cmd,
                ClientCommand::DownloadDocument {
                    message_id: FILM,
                    ..
                }
            );
            sink.set(sink.get() || gif);
        });

        assert!(robot.find_by_tag("video-card-45").click());
        robot.wait_for_motion();

        assert!(asked.get());
        assert!(!robot.find_by_tag("video-player-modal").exists());
    }

    #[test]
    fn a_gif_of_a_chat_plays_from_a_file_that_another_thread_reads() {
        install_players();
        let clip = b"\x00\x00\x00\x18ftypisom\x00\x00\x02\x00wave";
        let take_clip = || {
            let mut clips = CLIPS.lock().expect("clips");
            let index = clips.iter().position(|item| item.bytes[..] == clip[..])?;
            Some(clips.swap_remove(index))
        };
        save_media(&message_media_cache_key(CHAT, GIF), clip).expect("a cached clip");
        let gif = MessageAttachment::Video {
            // The file is MP4 even though the sender labelled it as a GIF image.
            file_name: "wave.gif".into(),
            mime_type: "image/gif".into(),
            duration_secs: 2,
            width: 320,
            height: 240,
            is_gif: true,
            is_round: false,
            size_bytes: 20,
            thumb_bytes: None,
            downloaded: true,
            downloading: false,
            spoiler: false,
        };
        let mut robot = render(
            snapshot_with_message(message_with_attachment(GIF, gif), 1.0),
            |_| {},
        );

        // Cached media loads on the IO dispatcher. Drive composition only on a frame request.
        let (wake, frames) = std::sync::mpsc::sync_channel(1);
        robot.shell_mut().set_frame_waker(move || {
            let _ = wake.try_send(());
        });
        robot.wait_for_idle();
        let opened = loop {
            if let Some(loaded) = take_clip() {
                break loaded;
            }
            frames
                .recv_timeout(Duration::from_secs(5))
                .expect("cached GIF frame request");
            robot.wait_for_idle();
        };
        robot.shell_mut().clear_frame_waker();
        assert_eq!(
            opened.role,
            AudioRole::Muted,
            "a looping GIF must not own lock-screen controls"
        );
        robot.find_by_text("Opening GIF…").assert_exists();
        assert!(take_clip().is_none(), "the same animation opened twice");
        opened
            .sink
            .report_error(PlayerError::Decoder("failed to decode".into()));
        robot.wait_for_idle();
        robot.find_by_text("Retry GIF").assert_exists();
        assert!(robot.find_by_tag(&format!("gif-retry-{GIF}")).click());
        robot.wait_for_idle();
        let retried = take_clip().expect("retry reopens the downloaded clip");
        retried.sink.set_playback_state(PlayerState::Ready);
        retried.sink.notify_rendered_first_frame();
        robot.wait_for_idle();
        assert!(!robot.find_by_text("Opening GIF…").exists());
        assert!(!robot.find_by_text("Retry GIF").exists());
        let reader = GIF_READER.lock().expect("reader").expect("a read");
        assert_ne!(
            reader,
            thread::current().id(),
            "the UI thread read the file"
        );
        assert!(robot.find_by_tag(&format!("video-card-{GIF}")).click());
        robot.wait_for_idle();
        robot.find_by_tag("video-player-modal").assert_exists();
        let expanded = take_stream(clip.len() as i64).expect("expanded animation");
        assert_eq!(expanded.screen.role, AudioRole::Muted);
        let mut displayed = vec![0; clip.len()];
        assert_eq!(
            expanded
                .source
                .read_at(0, &mut displayed, Duration::ZERO)
                .expect("retained bytes"),
            clip.len()
        );
        assert_eq!(displayed.as_slice(), clip);
    }
}

#[test]
fn a_cross_chat_quote_opens_the_original_instead_of_seeking_a_local_note() {
    let mut snapshot = reply_to_note();
    let reply = &mut snapshot.active_messages[1];
    reply.reply_to_id = None;
    reply.reply_preview = Some(crangram_client::ReplyExcerpt {
        text: "Original excerpt".into(),
        source: Some(
            crangram_client::QuoteSource {
                chat: crangram_client::ChatId::Channel(802),
                message_id: Some(391),
                author: "Travel journal".into(),
            }
            .into(),
        ),
        todo_item_id: None,
    });
    let log = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&log);
    let mut robot = render(snapshot, move |command| sink.borrow_mut().push(command));
    robot.set_viewport(320, 568);
    robot.wait_for_motion();
    robot.shell_mut().set_semantics_enabled(true);
    robot.wait_for_motion();
    let tree = robot.shell_mut().semantics_tree().expect("quote semantics");
    assert!(cranpose_testing::robot_assertions::semantics_contain_text(
        tree.root(),
        "Open original from Travel journal"
    ));
    robot.find_by_text("Travel journal").assert_exists();
    robot.find_by_text("Original excerpt").assert_exists();
    assert!(robot.find_by_tag("quoted-source-392").click());
    robot.wait_for_idle();
    assert!(log.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::OpenQuotedMessage {
            chat: CHAT,
            message_id: 392
        }
    )));
    assert!(!log.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::JumpToMessage { .. }
            | ClientCommand::PlayVoiceAt { .. }
            | ClientCommand::DownloadDocument { .. }
    )));
}
