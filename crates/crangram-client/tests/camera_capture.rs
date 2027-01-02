//! Integration tests for live round video H.264 MP4 muxing (`README.md:642`)
//! and dual-camera story PNG/MP4 compositing (`README.md:928`).

use std::io::Cursor;

use crangram_client::{
    CameraCaptureError, CapturedRgbaFrame, DualCameraPipCorner, ROUND_VIDEO_EDGE_PX,
    composite_dual_camera_png, decode_png, encode_round_video_mp4, encode_story_video_mp4,
};
use mp4_track::{Codec, Mp4Reader, TrackKind};

fn solid_frame(w: u32, h: u32, rgba: [u8; 4], ts_ms: u64) -> CapturedRgbaFrame {
    let mut buf = Vec::with_capacity((w * h * 4) as usize);
    for _ in 0..(w * h) {
        buf.extend_from_slice(&rgba);
    }
    CapturedRgbaFrame::new(w, h, buf, ts_ms).expect("valid frame")
}

#[test]
fn round_video_encodes_playable_square_h264_mp4_with_avcc_config() {
    let frames = vec![
        solid_frame(160, 120, [220, 40, 40, 255], 0),
        solid_frame(160, 120, [40, 210, 60, 255], 400),
        solid_frame(160, 120, [40, 80, 230, 255], 900),
    ];

    let encoded =
        encode_round_video_mp4(&frames, ROUND_VIDEO_EDGE_PX).expect("encode round video mp4");
    assert_eq!(encoded.width, ROUND_VIDEO_EDGE_PX);
    assert_eq!(encoded.height, ROUND_VIDEO_EDGE_PX);
    assert!(encoded.duration_secs >= 1);

    let reader = Mp4Reader::open(Cursor::new(encoded.bytes.as_slice()))
        .expect("output must be a valid MP4 container");
    assert_eq!(reader.tracks().len(), 1);
    let track = &reader.tracks()[0];
    assert_eq!(track.kind, TrackKind::Video);
    assert_eq!(track.sample_count, 3);
    assert_eq!(track.width as u32, ROUND_VIDEO_EDGE_PX);
    assert_eq!(track.height as u32, ROUND_VIDEO_EDGE_PX);
    match &track.codec {
        Codec::H264 { config, .. } => {
            assert!(!config.sps.is_empty(), "SPS must be present in avcC");
            assert!(!config.pps.is_empty(), "PPS must be present in avcC");
            assert_eq!(config.nal_length_size, 4);
        }
        other => panic!("expected H.264 track, got {other:?}"),
    }
}

#[test]
fn round_video_keeps_a_decodable_microphone_track_for_exactly_the_picture_duration() {
    use crangram_client::camera_capture::encode_round_video_with_audio;
    use crangram_voip::audio::{FRAME_SAMPLES_20MS, OPUS_SAMPLE_RATE, VoiceDecoder};

    let frames = [
        solid_frame(64, 64, [127, 128, 130, 255], 0),
        solid_frame(64, 64, [128, 128, 130, 255], 100),
    ];
    let samples: Vec<f32> = (0..OPUS_SAMPLE_RATE / 10)
        .map(|i| (i as f32 * 0.05).sin() * 0.4)
        .collect();
    let encoded = encode_round_video_with_audio(&frames, 64, &samples).expect("camera and mic");
    let mut reader = Mp4Reader::open(Cursor::new(encoded.bytes)).expect("note container");
    let audio = reader
        .tracks()
        .iter()
        .find(|track| track.kind == TrackKind::Audio)
        .expect("round notes with sound need a second track");
    assert_eq!(audio.timescale, OPUS_SAMPLE_RATE);
    let Codec::Opus { config } = &audio.codec else {
        panic!("missing Opus configuration");
    };
    assert_eq!(config.channels, 1);
    assert_eq!(
        audio.edit_list[0].media_time,
        Some(u64::from(config.pre_skip))
    );
    let video = reader
        .tracks()
        .iter()
        .find(|track| track.kind == TrackKind::Video)
        .expect("picture track");
    assert_eq!(
        audio.edit_list[0].segment_duration,
        u64::from(video.timescale) / 5
    );
    let (id, count) = (audio.id, audio.sample_count);
    let mut decoder = VoiceDecoder::new().expect("decoder");
    let mut pcm = [0.0; FRAME_SAMPLES_20MS];
    let mut audible = false;
    for index in 0..count {
        let packet = reader.read_sample(id, index).expect("audio sample");
        let n = decoder
            .decode_frame(&packet.data, &mut pcm)
            .expect("voice packet");
        audible |= pcm[..n].iter().any(|sample| sample.abs() > 0.01);
    }
    assert!(audible, "a microphone recording must not decode to silence");
}

#[test]
fn trimming_a_note_uses_the_first_omitted_frame_for_both_tracks() {
    use crangram_client::camera_capture::encode_round_video_selection;
    use crangram_voip::audio::{FRAME_SAMPLES_20MS, OPUS_SAMPLE_RATE, VoiceDecoder};

    let frames = [0, 100, 450, 800].map(|t| solid_frame(64, 64, [80, 60, 40, 255], t));
    let rate = OPUS_SAMPLE_RATE as usize;
    let mut mic: Vec<f32> = (0..rate).map(|i| (i as f32 * 0.05).sin() * 0.4).collect();
    // Speech on either side of the one selected frame must stay out of the file.
    mic[rate / 10..rate * 45 / 100].fill(0.0);
    let note = encode_round_video_selection(&frames, 64, &mic, 1..2).expect("one selected frame");
    let mut reader = Mp4Reader::open(Cursor::new(note.bytes)).expect("trimmed note");
    let video = reader
        .tracks()
        .iter()
        .find(|track| track.kind == TrackKind::Video)
        .expect("picture");
    assert_eq!(video.sample_count, 1);
    let audio = reader
        .tracks()
        .iter()
        .find(|track| track.kind == TrackKind::Audio)
        .expect("audio");
    assert_eq!(
        audio.edit_list[0].segment_duration,
        u64::from(video.timescale) * 350 / 1000
    );
    let (id, count) = (audio.id, audio.sample_count);
    let mut decoder = VoiceDecoder::new().expect("decoder");
    let mut pcm = [0.0; FRAME_SAMPLES_20MS];
    for index in 0..count {
        let packet = reader.read_sample(id, index).expect("audio sample");
        let n = decoder
            .decode_frame(&packet.data, &mut pcm)
            .expect("voice packet");
        assert!(pcm[..n].iter().all(|sample| sample.abs() < 0.01));
    }
    assert!(encode_round_video_selection(&frames, 64, &mic, 2..2).is_err());
    assert!(encode_round_video_selection(&frames, 64, &mic, 0..5).is_err());
}

#[test]
fn one_minute_video_survives_the_old_thirty_second_cutoff_and_a_long_pause() {
    use std::time::Duration;

    use crangram_client::{MAX_CAPTURED_VIDEO_FRAMES, camera_capture::RoundVideoCapture};
    use cranpose_services::{CameraFrame, FrameFormat};

    let mut note = RoundVideoCapture::default();
    let frame = CameraFrame::new(8, 4, FrameFormat::Rgba8, 90, 1, vec![255; 8 * 4 * 4])
        .expect("landscape camera frame");
    let step = Duration::from_millis(100);
    let pause = Duration::from_secs(90);
    let mut now = Duration::ZERO;
    note.record(&frame, now).expect("first frame");
    for sample in 1..=600 {
        if sample == 300 {
            let snapshot = note.snapshot();
            let before = note.elapsed();
            now += pause;
            note.record(&frame, now).expect("camera during encode");
            assert_eq!(note.elapsed(), before);
            drop(snapshot);
            note.resume();
            note.record(&frame, now).expect("resume");
            assert_eq!(note.elapsed(), before);
        }
        now += step;
        note.record(&frame, now).expect("camera publication");
    }
    let frames = note.snapshot();
    assert_eq!(note.elapsed(), RoundVideoCapture::LIMIT);
    assert!(frames.len() <= MAX_CAPTURED_VIDEO_FRAMES);
    assert!(
        frames
            .iter()
            .all(|frame| (frame.width, frame.height) == (4, 4))
    );
    assert!(
        frames
            .windows(2)
            .all(|pair| pair[0].timestamp_ms < pair[1].timestamp_ms)
    );
    assert!(frames.last().is_some_and(|last| last.timestamp_ms > 59_000));
}

#[test]
fn dual_camera_compositor_renders_pip_inset_border_and_story_video() {
    let primary = solid_frame(160, 120, [20, 60, 220, 255], 0);
    let pip = solid_frame(80, 80, [230, 30, 30, 255], 0);

    let png = composite_dual_camera_png(&primary, Some(&pip), DualCameraPipCorner::TopRight)
        .expect("dual-camera PNG must encode");
    let decoded = decode_png(&png).expect("composited PNG must decode");
    assert_eq!(decoded.width, 160);
    assert_eq!(decoded.height, 120);

    // Bottom-left stays blue primary camera background.
    let bg = decoded.pixel(10, 110);
    assert_eq!(bg, [20, 60, 220, 255]);

    // Top-right inset center displays red secondary PiP lens.
    let pip_center = decoded.pixel(130, 26);
    assert_eq!(pip_center, [230, 30, 30, 255]);

    // Story video MP4 encoding preserves portrait geometry.
    let video = encode_story_video_mp4(&[primary, pip], 192, 256).expect("story MP4");
    assert_eq!(video.width, 192);
    assert_eq!(video.height, 256);
    let reader = Mp4Reader::open(Cursor::new(video.bytes.as_slice())).expect("valid story MP4");
    assert_eq!(reader.tracks()[0].sample_count, 2);

    assert_eq!(
        encode_round_video_mp4(&[], ROUND_VIDEO_EDGE_PX),
        Err(CameraCaptureError::NoFrames)
    );
}
