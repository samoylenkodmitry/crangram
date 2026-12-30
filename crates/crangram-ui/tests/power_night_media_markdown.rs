//! End-to-end UI tests for:
//! - System media controls album art (embedded MP3 ID3v2 APIC + neutral PNG fallback) (`L609`)
//! - Power Saving Mode driven by Cranpose `PowerMonitor` battery threshold + separate toggles (`L1036`)
//! - Auto Day/Night switching driven by Cranpose `SystemTheme` and schedule (`L1038`)
//! - Formatted Markdown document reader with headings, code blocks, and clickable links (`L722`)

#![cfg(feature = "preview")]

#[cfg(feature = "video")]
#[path = "support/ready_player.rs"]
mod ready_player;
#[path = "support/scroll.rs"]
mod scroll;
mod support;

#[cfg(feature = "video")]
use std::time::Duration;
use std::{
    cell::RefCell,
    collections::BTreeMap,
    rc::Rc,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicU64, Ordering},
    },
};

use crangram_client::{
    ChatMessage, DeliveryState, MessageAttachment,
    storage::{message_media_cache_key, save_media},
};
use cranpose_services::{
    BatteryStatus, BlobStore, BlobStoreError, ClockProvider, PowerCapabilities, PowerMonitor,
    PowerReading, PowerState, SystemTheme, ThermalState, UriHandler, UriHandlerError,
    clear_platform_clock, clear_platform_power_monitor, clear_platform_system_theme,
    clear_platform_uri_handler, publish_power_state, set_platform_blob_store, set_platform_clock,
    set_platform_power_monitor, set_platform_system_theme, set_platform_uri_handler,
};
#[cfg(feature = "video")]
use cranpose_services::{MediaMetadata, observe_media_metadata};
use scroll::scroll_to;
use support::{CHAT, conversation, render};

#[derive(Default)]
struct MemoryBlobStore {
    entries: Mutex<BTreeMap<(String, String), Vec<u8>>>,
}

impl BlobStore for MemoryBlobStore {
    fn read(&self, namespace: &str, name: &str) -> Result<Option<Vec<u8>>, BlobStoreError> {
        Ok(self
            .entries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&(namespace.to_owned(), name.to_owned()))
            .cloned())
    }

    fn write(&self, namespace: &str, name: &str, data: &[u8]) -> Result<(), BlobStoreError> {
        self.entries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert((namespace.to_owned(), name.to_owned()), data.to_vec());
        Ok(())
    }

    fn remove(&self, namespace: &str, name: &str) -> Result<(), BlobStoreError> {
        self.entries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&(namespace.to_owned(), name.to_owned()));
        Ok(())
    }

    fn list_keys(&self, namespace: &str) -> Result<Vec<String>, BlobStoreError> {
        Ok(self
            .entries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .keys()
            .filter(|(ns, _)| ns == namespace)
            .map(|(_, name)| name.clone())
            .collect())
    }
}

fn ensure_memory_store() {
    static INIT: OnceLock<()> = OnceLock::new();
    INIT.get_or_init(|| {
        set_platform_blob_store(Arc::new(MemoryBlobStore::default()));
    });
}

#[cfg(feature = "video")]
fn synthetic_cover_png() -> Vec<u8> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, 4, 4);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().expect("png header");
    let pixels = [0xD4, 0x38, 0x6C, 0xFF].repeat(16);
    writer.write_image_data(&pixels).expect("png pixels");
    drop(writer);
    out
}

#[cfg(feature = "video")]
fn mp3_with_id3v23_png_cover(png_bytes: &[u8]) -> Vec<u8> {
    let mut apic = Vec::new();
    apic.push(0x00); // ISO-8859-1 encoding
    apic.extend_from_slice(b"image/png\0");
    apic.push(0x03); // front cover
    apic.push(0x00); // empty description NUL
    apic.extend_from_slice(png_bytes);

    let frame_len = u32::try_from(apic.len()).expect("frame len");
    let mut frame = Vec::new();
    frame.extend_from_slice(b"APIC");
    frame.extend_from_slice(&frame_len.to_be_bytes());
    frame.extend_from_slice(&[0x00, 0x00]); // flags
    frame.extend_from_slice(&apic);

    let tag_len = u32::try_from(frame.len()).expect("tag len");
    let syncsafe = [
        ((tag_len >> 21) & 0x7F) as u8,
        ((tag_len >> 14) & 0x7F) as u8,
        ((tag_len >> 7) & 0x7F) as u8,
        (tag_len & 0x7F) as u8,
    ];
    let mut mp3 = Vec::new();
    mp3.extend_from_slice(b"ID3");
    mp3.extend_from_slice(&[3, 0, 0]);
    mp3.extend_from_slice(&syncsafe);
    mp3.extend_from_slice(&frame);
    mp3.extend_from_slice(&[0xFF, 0xFB, 0x90, 0x00]);
    mp3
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
        date: (100 + id) as i32,
        time_label: "12:05".into(),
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

#[cfg(feature = "video")]
#[test]
fn system_media_controls_receive_embedded_album_art_and_neutral_fallback() {
    ensure_memory_store();
    ready_player::install();
    let cover = synthetic_cover_png();
    let with_art = mp3_with_id3v23_png_cover(&cover);
    save_media(&message_media_cache_key(CHAT, 901), &with_art).expect("cache track with art");
    save_media(
        &message_media_cache_key(CHAT, 902),
        b"ID3\x03\x00\x00\x00\x00\x00\x00\xFF\xFB\x90\x00",
    )
    .expect("cache coverless track");

    let seen = Arc::new(Mutex::new(Vec::<MediaMetadata>::new()));
    let seen_sink = Arc::clone(&seen);
    let _observer = observe_media_metadata(move |metadata| {
        seen_sink
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(metadata.clone());
    });

    let mut snap = conversation();
    snap.active_messages = vec![
        message_with_attachment(
            901,
            MessageAttachment::Audio {
                title: "Album Track".into(),
                performer: Some("Cover Band".into()),
                mime_type: "audio/mpeg".into(),
                duration_secs: 210,
                size_bytes: with_art.len() as i64,
                downloaded: true,
                downloading: false,
            },
        ),
        message_with_attachment(
            902,
            MessageAttachment::Audio {
                title: "Bare Demo".into(),
                performer: None,
                mime_type: "audio/mpeg".into(),
                duration_secs: 45,
                size_bytes: 14,
                downloaded: true,
                downloading: false,
            },
        ),
    ];

    let mut robot = render(snap, |_| {});

    // 1. Track with embedded ID3v2 APIC cover publishes exact embedded cover bytes.
    assert!(robot.find_by_tag("audio-card-901").click());
    robot.wait_until(Duration::from_secs(5), |_| {
        seen.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter()
            .any(|m| {
                m.title == "Album Track"
                    && m.artwork.as_ref().is_some_and(|art| {
                        art.mime == "image/png" && art.bytes.as_ref() == cover.as_slice()
                    })
            })
    });

    // 2. Track without cover metadata still publishes a valid neutral PNG fallback cover.
    assert!(robot.find_by_tag("audio-card-902").click());
    robot.wait_until(Duration::from_secs(5), |_| {
        seen.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter()
            .any(|m| {
                m.title == "Bare Demo"
                    && m.artwork.as_ref().is_some_and(|art| {
                        art.mime == "image/png"
                            && art.bytes.starts_with(b"\x89PNG\r\n\x1a\n")
                            && art.bytes.as_ref() != cover.as_slice()
                    })
            })
    });
}

struct StubPowerMonitor {
    state: Mutex<PowerState>,
}

impl StubPowerMonitor {
    fn new(state: PowerState) -> Self {
        Self {
            state: Mutex::new(state),
        }
    }

    fn update(&self, next: PowerState) {
        *self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = next;
        publish_power_state(next);
    }
}

impl PowerMonitor for StubPowerMonitor {
    fn capabilities(&self) -> PowerCapabilities {
        PowerCapabilities {
            thermal: true,
            battery: true,
            background_restriction: false,
        }
    }

    fn thermal_state(&self) -> PowerReading<ThermalState> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .thermal
    }

    fn battery_status(&self) -> PowerReading<BatteryStatus> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .battery
    }
}

struct PowerGuard;
impl Drop for PowerGuard {
    fn drop(&mut self) {
        clear_platform_power_monitor();
    }
}

static POWER_NIGHT_TEST: Mutex<()> = Mutex::new(());

#[test]
fn power_saving_mode_observes_battery_threshold_and_separate_autoplay_toggles() {
    let _serial = POWER_NIGHT_TEST
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let monitor = Arc::new(StubPowerMonitor::new(PowerState {
        thermal: PowerReading::Known(ThermalState::Normal),
        battery: PowerReading::Known(BatteryStatus {
            percent: 15,
            charging: false,
        }),
        unrestricted_background_work: PowerReading::Unsupported,
    }));
    set_platform_power_monitor(Arc::clone(&monitor) as _);
    let _guard = PowerGuard;

    let mut snap = conversation();
    snap.active_chat = None;
    let mut robot = render(snap, |_| {});

    assert!(robot.find_by_tag("open-settings-btn").click());
    robot.wait_for_motion();
    scroll_to(&mut robot, "settings-appearance-prefs", 600.0);
    assert!(robot.find_by_tag("settings-appearance-prefs").click());
    robot.wait_for_motion();

    let dialog = robot
        .find_by_tag("appearance-prefs-dialog")
        .bounds()
        .expect("dialog bounds");
    let limit = dialog.y + dialog.height - 16.0;

    // Default threshold is Off -> Standby even at 15% battery.
    scroll_to(&mut robot, "power-saving-status", limit);
    robot.find_by_text("Standby · 15%").assert_exists();

    // Selecting 20% engages Power Saving Mode immediately because battery is 15% unplugged.
    scroll_to(&mut robot, "power-threshold-20", limit);
    assert!(robot.find_by_tag("power-threshold-20").click());
    robot.wait_for_motion();
    robot.find_by_text("Active · 15%").assert_exists();

    // Separate animation & autoplay controls toggle independently.
    scroll_to(&mut robot, "power-toggle-autoplay-gifs", limit);
    assert!(robot.find_by_tag("power-toggle-autoplay-gifs").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("power-toggle-animations").exists());
    assert!(robot.find_by_tag("power-toggle-autoplay-videos").exists());

    // Plugging into charger lifts battery-threshold Power Saving back to Standby.
    monitor.update(PowerState {
        thermal: PowerReading::Known(ThermalState::Normal),
        battery: PowerReading::Known(BatteryStatus {
            percent: 82,
            charging: true,
        }),
        unrestricted_background_work: PowerReading::Unsupported,
    });
    robot.wait_for_motion();
    robot.find_by_text("Standby · 82% charging").assert_exists();
}

struct FixedClock {
    unix_ms: AtomicU64,
}

impl ClockProvider for FixedClock {
    fn unix_time_ms(&self) -> u64 {
        self.unix_ms.load(Ordering::Acquire)
    }

    fn monotonic_nanos(&self) -> u64 {
        self.unix_ms
            .load(Ordering::Acquire)
            .saturating_mul(1_000_000)
    }
}

struct ClockAndThemeGuard;
impl Drop for ClockAndThemeGuard {
    fn drop(&mut self) {
        clear_platform_clock();
        clear_platform_system_theme();
    }
}

#[test]
fn auto_night_mode_switches_between_day_and_night_by_system_theme_and_schedule() {
    let _serial = POWER_NIGHT_TEST
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    // 2026-12-30 14:00:00 UTC -> daytime (outside default 22:00..07:00 schedule).
    let day_ms = 1_798_639_200_000u64;
    let clock = Arc::new(FixedClock {
        unix_ms: AtomicU64::new(day_ms),
    });
    set_platform_clock(Arc::clone(&clock) as _);
    set_platform_system_theme(SystemTheme::Dark);
    let _guard = ClockAndThemeGuard;

    let mut snap = conversation();
    snap.active_chat = None;
    let mut robot = render(snap, |_| {});

    assert!(robot.find_by_tag("open-settings-btn").click());
    robot.wait_for_motion();
    scroll_to(&mut robot, "settings-appearance-prefs", 600.0);
    assert!(robot.find_by_tag("settings-appearance-prefs").click());
    robot.wait_for_motion();

    let dialog = robot
        .find_by_tag("appearance-prefs-dialog")
        .bounds()
        .expect("dialog bounds");
    let limit = dialog.y + dialog.height - 16.0;

    // Default System mode follows Cranpose's SystemTheme::Dark.
    scroll_to(&mut robot, "auto-night-active-label", limit);
    robot.find_by_text("Active: Night palette").assert_exists();

    // Switching to Scheduled at 14:00 UTC (schedule 22:00..07:00) switches to Day palette.
    scroll_to(&mut robot, "night-mode-scheduled", limit);
    assert!(robot.find_by_tag("night-mode-scheduled").click());
    robot.wait_for_motion();
    robot.find_by_tag("night-schedule-row").assert_exists();
    robot.find_by_text("Active: Day palette").assert_exists();

    // Advance virtual clock to 23:00 UTC (+9h) and step schedule end -> Night palette engages.
    clock
        .unix_ms
        .store(day_ms + 9 * 3_600 * 1_000, Ordering::Release);
    scroll_to(&mut robot, "night-end-plus", limit);
    assert!(robot.find_by_tag("night-end-plus").click());
    robot.wait_for_motion();
    robot.find_by_text("Active: Night palette").assert_exists();
}

struct RecordingUriHandler {
    opened: Rc<RefCell<Vec<String>>>,
}

impl UriHandler for RecordingUriHandler {
    fn open_uri(&self, uri: &str) -> Result<(), UriHandlerError> {
        self.opened.borrow_mut().push(uri.to_owned());
        Ok(())
    }
}

struct UriGuard;
impl Drop for UriGuard {
    fn drop(&mut self) {
        clear_platform_uri_handler();
    }
}

#[test]
fn downloaded_markdown_document_opens_formatted_reader_with_headings_code_and_links() {
    ensure_memory_store();
    let doc = "# CranGram Notes\n\n\
        Read the [Official Docs](https://example.org/crangram) and check `inline()`.\n\n\
        - Fast **Liquid Glass** UI\n\n\
        ```rust\nfn main() { println!(\"ok\"); }\n```\n";
    save_media(&message_media_cache_key(CHAT, 950), doc.as_bytes()).expect("cache markdown");

    let opened = Rc::new(RefCell::new(Vec::<String>::new()));
    set_platform_uri_handler(Rc::new(RecordingUriHandler {
        opened: Rc::clone(&opened),
    }));
    let _uri_guard = UriGuard;

    let mut snap = conversation();
    snap.active_messages = vec![message_with_attachment(
        950,
        MessageAttachment::Document {
            file_name: "release-notes.md".into(),
            mime_type: "text/markdown".into(),
            size_bytes: doc.len() as i64,
            downloaded: true,
            downloading: false,
        },
    )];

    let mut robot = render(snap, |_| {});
    assert!(robot.find_by_tag("document-read-md-950").click());
    robot.wait_for_motion();

    robot.find_by_tag("markdown-reader-dialog").assert_exists();
    robot.find_by_text("release-notes.md").assert_exists();
    robot.find_by_tag("markdown-heading-0").assert_exists();
    robot.find_by_text("CranGram Notes").assert_exists();
    robot.find_by_tag("markdown-code-3").assert_exists();
    assert!(robot.find_by_tag("markdown-code-copy-3").click());
    robot.wait_for_motion();
    robot.find_by_text("Copied").assert_exists();

    assert!(robot.find_by_tag("markdown-link-1-0").click());
    robot.wait_for_motion();
    assert_eq!(
        opened.borrow().as_slice(),
        &["https://example.org/crangram".to_owned()]
    );

    assert!(robot.find_by_tag("markdown-reader-close").click());
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("markdown-reader-dialog").exists());
}

#[test]
fn markdown_reader_rechecks_copy_access_while_the_document_is_open() {
    ensure_memory_store();
    let document = "```text\nfield notes\n```";
    save_media(&message_media_cache_key(CHAT, 951), document.as_bytes()).expect("cache file");
    let mut snap = conversation();
    snap.active_messages = vec![message_with_attachment(
        951,
        MessageAttachment::Document {
            file_name: "notes.md".into(),
            mime_type: "text/markdown".into(),
            size_bytes: document.len() as i64,
            downloaded: true,
            downloading: false,
        },
    )];
    snap.active_messages[0].protected = true;
    let updates = coroflow::MutableStateFlow::new(snap.clone());
    let observer =
        crangram_ui::PreviewCommands::new(|_| {}).with_snapshots(updates.as_state_flow());
    let mut robot = support::render_commands(snap, observer, None);
    assert!(robot.find_by_tag("document-read-md-951").click());
    robot.wait_for_motion();
    robot.find_by_tag("markdown-code-0").assert_exists();
    assert!(!robot.find_by_tag("markdown-code-copy-0").exists());

    for (protected, ttl, can_copy) in [(false, 0, true), (true, 0, false), (false, 30, false)] {
        let mut updated = updates.value();
        updated.active_messages[0].protected = protected;
        updated.active_messages[0].ttl_seconds = ttl;
        updates.set(updated);
        robot.wait_for_motion();
        robot.find_by_tag("markdown-code-0").assert_exists();
        assert_eq!(robot.find_by_tag("markdown-code-copy-0").exists(), can_copy);
    }
}
