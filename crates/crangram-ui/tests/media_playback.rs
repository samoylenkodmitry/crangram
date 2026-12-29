//! Exercises video, audio, and voice-note playback UI interactions through the production tree.

#![cfg(feature = "preview")]

use std::{
    cell::RefCell,
    collections::BTreeMap,
    rc::Rc,
    sync::{Arc, Mutex, OnceLock},
    thread::{self, ThreadId},
};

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
use cranpose_testing::{create_headless_robot_test, placed_semantics_from_shell};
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

    let snap = snapshot_with_message(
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
            },
        ),
        1.0,
    );
    let mut robot = render(snap, |_| {});

    assert!(robot.find_by_tag("video-card-42").click());
    pass_half_a_second(&mut robot);
    robot.find_by_tag("video-player-modal").assert_exists();
    robot.find_by_text("demo.mp4").assert_exists();

    assert!(
        robot
            .shell_mut()
            .on_key_event(&KeyEvent::key_down(Key::Escape, ""))
    );
    pass_half_a_second(&mut robot);
    assert!(!robot.find_by_tag("video-player-modal").exists());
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

#[cfg(feature = "video")]
mod players {
    use std::{
        cell::Cell,
        time::{Duration, Instant},
    };

    use crangram_client::{
        MediaStream,
        media::{CloudDocKind, DOWNLOAD_PART_BYTES, DownloadTarget, MediaQueue, PartsFor},
        model::FileProgress,
    };
    use cranpose_services::{
        AudioRole, LoadControl, MediaCache, MediaItem, PlaybackParameters, PlayerBackend,
        PlayerBackendFactory, PlayerError, PlayerSink, PlayerState, TrackSelectionParameters,
        set_platform_player_factory,
    };

    use super::*;

    const FILM: i64 = 45;
    const TRACK: i64 = 46;
    const FILM_BYTES: i64 = 3 << 30;

    // What the players of all tests opened: the bytes of a clip or the size of a stream.
    static CLIPS: Mutex<Vec<Arc<[u8]>>> = Mutex::new(Vec::new());
    static STREAMS: Mutex<Vec<(u64, PlayerSink)>> = Mutex::new(Vec::new());

    struct Players;

    struct Screen(PlayerSink);

    impl PlayerBackendFactory for Players {
        fn create(
            &self,
            sink: PlayerSink,
            _: LoadControl,
            _: AudioRole,
        ) -> Result<Arc<dyn PlayerBackend>, PlayerError> {
            Ok(Arc::new(Screen(sink)))
        }
    }

    impl PlayerBackend for Screen {
        fn open(&self, item: &MediaItem, _: Duration) {
            if let Some(bytes) = &item.bytes {
                CLIPS.lock().expect("clips").push(Arc::clone(bytes));
            }
            if let Some(source) = &item.source {
                let mut streams = STREAMS.lock().expect("streams");
                streams.push((source.size(), self.0.clone()));
            }
            self.0.set_playback_state(PlayerState::Buffering);
        }
        fn play(&self) {}
        fn pause(&self) {}
        fn stop(&self) {}
        fn seek_to(&self, _: Duration) {}
        fn set_volume(&self, _: f32) {}
        fn set_playback_parameters(&self, _: PlaybackParameters) {}
        fn set_track_selection(&self, _: &TrackSelectionParameters) {}
        fn release(&self) {}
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
        let mut streams = STREAMS.lock().expect("streams");
        let at = streams
            .iter()
            .position(|(bytes, _)| *bytes == size as u64)?;
        Some(streams.swap_remove(at).1)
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
        }
    }

    // Asks for the first part of each stream, like the client does for a player that reads.
    fn download(queue: &mut MediaQueue, cache: &MediaCache, stream: &MediaStream) {
        let media = cache.open_media("film", stream.size(), DOWNLOAD_PART_BYTES as u64);
        stream.play_parts(media.clone());
        stream
            .read_at(0, &mut [0; 1], Duration::ZERO)
            .expect_err("a part that is not here");
        let target = DownloadTarget::CloudDocument {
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
            chat,
            message_id: FILM,
            percent: 42,
        }]);
        snapshot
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
        assert!(player_of(FILM_BYTES + 1).is_some());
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
        let plays = || {
            let clips = CLIPS.lock().expect("clips");
            clips.iter().any(|bytes| bytes[..] == clip[..])
        };
        save_media(&message_media_cache_key(CHAT, GIF), clip).expect("a cached clip");
        let gif = MessageAttachment::Video {
            file_name: "wave.mp4".into(),
            mime_type: "video/mp4".into(),
            duration_secs: 2,
            width: 320,
            height: 240,
            is_gif: true,
            is_round: false,
            size_bytes: 20,
            thumb_bytes: None,
            downloaded: true,
            downloading: false,
        };
        let mut robot = render(
            snapshot_with_message(message_with_attachment(GIF, gif), 1.0),
            |_| {},
        );

        let start = Instant::now();
        while !plays() && start.elapsed().as_secs() < 5 {
            thread::yield_now();
            robot.wait_for_motion();
        }

        assert!(plays(), "the player got no clip");
        let reader = GIF_READER.lock().expect("reader").expect("a read");
        assert_ne!(
            reader,
            thread::current().id(),
            "the UI thread read the file"
        );
    }
}
