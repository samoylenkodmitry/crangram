//! Public contracts for media timestamps in chat text.
use std::time::Duration;

use crangram_client::{
    MediaTime,
    SpoilerVisibility::{Hidden, Revealed},
    TextSpan, TextStyleKind,
};

#[test]
fn positions_and_ranges_match_original_unicode_text() {
    let text = "🎬 Старт 0:00, дальше (1:05) 1:01:02 • 62:00";
    let links = MediaTime::in_text(text, &[], Duration::from_secs(4000), Hidden)
        .map(|cue| (&text[cue.range], cue.position.as_secs()))
        .collect::<Vec<_>>();
    assert_eq!(
        links,
        [
            ("0:00", 0),
            ("1:05", 65),
            ("1:01:02", 3662),
            ("62:00", 3720)
        ]
    );
}

#[test]
fn malformed_labels_identifiers_and_past_the_end_do_not_seek() {
    let text = "1: 01:2 1:60 2:00 0:1:02 0:60:00 :35 1:20:05:02 18446744073709551615:01 4:999 abc0:01 1:02x https://example.org/0:44";
    assert_eq!(
        MediaTime::in_text(text, &[], Duration::from_secs(120), Hidden).count(),
        0
    );
}

#[test]
fn entities_take_priority_and_spoilers_require_reveal() {
    let text = "1:10 1:20 1:30 1:40";
    let spans = [
        TextStyleKind::Link("https://example.org".into()),
        TextStyleKind::Code,
        TextStyleKind::Spoiler,
        TextStyleKind::Bold,
    ]
    .into_iter()
    .enumerate()
    .map(|(i, kind)| TextSpan {
        start: i * 5,
        end: i * 5 + 4,
        kind,
    })
    .collect::<Vec<_>>();
    let labels = |shown| {
        MediaTime::in_text(text, &spans, Duration::from_secs(101), shown)
            .map(|cue| &text[cue.range])
            .collect::<Vec<_>>()
    };
    assert_eq!(labels(Hidden), ["1:40"]);
    assert_eq!(labels(Revealed), ["1:30", "1:40"]);
}

#[test]
fn absolute_voice_positions_reuse_the_sink_and_respect_decoded_length() {
    use std::sync::Arc;

    use crangram_client::{
        ChatId,
        audio_bridge::CallAudioBridge,
        media::{VoicePlayer, encode_ogg_voice},
    };
    use crangram_voip::audio::OPUS_SAMPLE_RATE;
    use cranpose_audio::backend::{self, AudioOutputBackend, AudioSink, Renderer};
    use cranpose_services::{AudioError, AudioFocus};

    #[derive(Default)]
    struct Output(std::sync::atomic::AtomicUsize);
    struct Sink;
    impl AudioSink for Sink {}
    impl AudioOutputBackend for Output {
        fn open(&self, _: Box<dyn Renderer>) -> Result<Box<dyn AudioSink>, AudioError> {
            self.0.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            Ok(Box::new(Sink))
        }
    }

    let output = Arc::new(Output::default());
    backend::set_platform_output(Arc::<Output>::clone(&output));
    let silent = vec![0.0; 4 * OPUS_SAMPLE_RATE as usize];
    let clip = encode_ogg_voice(&silent, OPUS_SAMPLE_RATE as f32).expect("voice clip");
    let mut bridge = CallAudioBridge::new();
    let mut player = VoicePlayer::default();
    let chat = ChatId::User(3);
    let seek = |player: &mut VoicePlayer, bridge: &mut CallAudioBridge, at| {
        player
            .play_from(chat, 44, &clip.ogg_bytes, Duration::from_secs(at), bridge)
            .expect("seek within a voice clip");
    };
    seek(&mut player, &mut bridge, 5);
    assert_eq!(player.state(), None);
    assert_eq!(output.0.load(std::sync::atomic::Ordering::Relaxed), 0);
    for (at, expected) in [(2, 0.5), (1, 0.25), (0, 0.0)] {
        seek(&mut player, &mut bridge, at);
        let (peer, id, progress) = player.state().expect("playing");
        assert_eq!((peer, id), (chat, 44));
        assert!((progress - expected).abs() < 0.01, "progress {progress}");
        assert!(bridge.playback_queued() > 0);
    }
    assert_eq!(output.0.load(std::sync::atomic::Ordering::Relaxed), 1);
    seek(&mut player, &mut bridge, 2);
    let before = player.state();
    let toggle = |player: &mut VoicePlayer, bridge: &mut CallAudioBridge| {
        player
            .toggle(chat, 44, &clip.ogg_bytes, bridge)
            .expect("toggle voice note")
    };
    assert!(!toggle(&mut player, &mut bridge));
    assert_eq!(
        player.state(),
        before,
        "pause must discard buffered but unheard samples"
    );
    assert_eq!(bridge.playback_queued(), 0);
    assert!(player.set_speed(1.5, &mut bridge));
    assert!(player.seek(chat, 44, 0.25, &mut bridge));
    let focus = |player: &mut VoicePlayer, bridge: &mut CallAudioBridge, event| {
        player
            .on_audio_focus(event, bridge)
            .expect("platform focus");
    };
    focus(&mut player, &mut bridge, AudioFocus::LostTransient);
    focus(&mut player, &mut bridge, AudioFocus::Gained);
    assert!(
        !player.is_playing(),
        "a manual pause must survive an interruption"
    );
    assert!(!player.pump(&mut bridge));
    assert_eq!(bridge.playback_queued(), 0);
    assert!(toggle(&mut player, &mut bridge));
    let resumed = player.state().expect("resumed note");
    assert!((resumed.2 - 0.25).abs() < 0.01);
    focus(&mut player, &mut bridge, AudioFocus::LostTransient);
    assert!(!player.is_playing());
    assert_eq!(bridge.playback_queued(), 0);
    focus(&mut player, &mut bridge, AudioFocus::Gained);
    assert!(player.is_playing());
    assert_eq!(player.state(), Some(resumed));
    assert!(bridge.playback_queued() > 0);
    focus(&mut player, &mut bridge, AudioFocus::Lost);
    focus(&mut player, &mut bridge, AudioFocus::Gained);
    assert_eq!(player.state(), None);
    assert!(!bridge.is_playing());

    // A call can acquire the same output while the note remains paused.
    seek(&mut player, &mut bridge, 1);
    assert!(!toggle(&mut player, &mut bridge));
    bridge.start_playback().expect("call output");
    let queued = bridge.push_playback(&[0.25; 960]);
    assert!(queued > 0);
    focus(&mut player, &mut bridge, AudioFocus::Lost);
    focus(&mut player, &mut bridge, AudioFocus::Gained);
    assert!(!player.is_playing());
    player.stop(&mut bridge);
    assert!(bridge.is_playing());
    assert_eq!(bridge.playback_queued(), queued);
    bridge.stop_playback();
    backend::clear_platform_output();
}
