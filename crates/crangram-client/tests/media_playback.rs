//! Integration tests for media MIME sniffing and voice playback speed normalization.

use crangram_client::{
    media::normalize_voice_speed,
    model::ChatId,
    storage::{message_media_cache_key, sniff_media_mime},
};

#[test]
fn sniff_media_mime_identifies_containers_from_magic_bytes() {
    assert_eq!(
        sniff_media_mime(b"\x00\x00\x00\x18ftypmp42\x00\x00\x00\x00", "clip.bin"),
        "video/mp4"
    );
    assert_eq!(
        sniff_media_mime(b"\x00\x00\x00\x18ftypM4A \x00\x00\x00\x00", "track.bin"),
        "audio/mp4"
    );
    assert_eq!(
        sniff_media_mime(&[0x1a, 0x45, 0xdf, 0xa3, 0x9f], "anim.bin"),
        "video/webm"
    );
    assert_eq!(sniff_media_mime(b"OggS\x00\x02", "note.bin"), "audio/ogg");
    assert_eq!(sniff_media_mime(b"fLaC\x00\x00", "lossless"), "audio/flac");
    assert_eq!(
        sniff_media_mime(b"RIFF\x24\x00\x00\x00WAVE", "clip"),
        "audio/wav"
    );
    assert_eq!(sniff_media_mime(b"ID3\x04\x00\x00", "song"), "audio/mpeg");
    assert_eq!(sniff_media_mime(b"GIF89a\x01\x00", "anim"), "image/gif");
    assert_eq!(sniff_media_mime(b"unknown", "podcast.mp3"), "audio/mpeg");
    assert_eq!(sniff_media_mime(b"unknown", "voice.opus"), "audio/ogg");
}

#[test]
fn voice_speed_normalizes_to_supported_steps() {
    assert_eq!(normalize_voice_speed(0.5), 1.0);
    assert_eq!(normalize_voice_speed(1.0), 1.0);
    assert_eq!(normalize_voice_speed(1.5), 1.5);
    assert_eq!(normalize_voice_speed(2.0), 2.0);
    assert_eq!(normalize_voice_speed(3.5), 2.0);
    assert_eq!(normalize_voice_speed(f32::NAN), 1.0);
}

#[test]
fn message_media_cache_keys_distinguish_cloud_and_secret_chats() {
    assert_eq!(message_media_cache_key(ChatId::Secret(7), 99), "sec_7_99");
    let cloud = message_media_cache_key(ChatId::Channel(12345), 99);
    assert!(cloud.starts_with("cloud_"));
    assert!(cloud.ends_with("_99"));
}
