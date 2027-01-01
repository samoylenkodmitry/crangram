use std::collections::BTreeMap;

use zeroize::Zeroizing;

use super::{GroupTransport, RtpPacket, TgCallsError};
use crate::{
    audio::{
        FRAME_SAMPLES_20MS, JitterBuffer, MAX_OPUS_PACKET, OPUS_SAMPLE_RATE, PopResult,
        VoiceDecoder, VoiceDsp, VoiceEncoder,
    },
    conference::Conference,
};

// Opus permits up to 120 ms in one packet.
const MAX_SAMPLES: usize = OPUS_SAMPLE_RATE as usize * 120 / 1000;
const AUDIO_LEVEL_FLAG: u8 = 1;
const VOICE_FLAG: u8 = 0x80;
// Telegram uses the same replay channel for all real-time call media.
pub(super) const MEDIA_CHANNEL: u32 = 0;

/// A conference requires its current authenticated membership on every packet.
pub enum GroupPrivacy<'a> {
    /// Server-routed chat voice with SRTP.
    Room,
    /// Additional frame encryption for a standalone conference.
    Conference(&'a mut Conference),
}

/// The participant that owns a remote RTP source.
#[derive(PartialEq, Eq, Clone, Copy)]
pub struct Speaker {
    /// Telegram user identifier. Channels in ordinary voice chats have no user ID.
    pub user: Option<i64>,
    /// Playback volume in percent.
    pub volume: i32,
}

struct Track {
    user: Option<i64>,
    jitter: JitterBuffer,
    decoder: VoiceDecoder,
    block: Vec<f32>,
    cursor: usize,
    end: usize,
    highest: u32,
}

impl Track {
    fn new(user: Option<i64>, seq: u16) -> Result<Self, TgCallsError> {
        Ok(Self {
            user,
            jitter: JitterBuffer::with_default_capacity(),
            decoder: VoiceDecoder::new()?,
            block: vec![0.0; MAX_SAMPLES],
            cursor: 0,
            end: 0,
            highest: u32::from(seq),
        })
    }

    fn insert(&mut self, seq: u16, bytes: &[u8], now_ms: u64) {
        let delta = seq.wrapping_sub(self.highest as u16).cast_signed();
        let index = self.highest.wrapping_add_signed(i32::from(delta));
        if self
            .jitter
            .push(index, bytes, now_ms as f64)
            .is_ok_and(|stored| stored)
            && delta > 0
        {
            self.highest = index;
        }
    }

    fn refill(&mut self) {
        self.cursor = 0;
        self.end = match self.jitter.pop() {
            PopResult::Packet(bytes) => self.decoder.decode_packet(bytes, &mut self.block).ok(),
            PopResult::Fec(bytes) => self.decoder.decode_fec(bytes, &mut self.block).ok(),
            PopResult::Lost => None,
            PopResult::Empty => {
                self.block[..FRAME_SAMPLES_20MS].fill(0.0);
                Some(FRAME_SAMPLES_20MS)
            }
        }
        .filter(|&n| n > 0)
        .unwrap_or_else(|| {
            self.decoder
                .conceal_loss(&mut self.block[..FRAME_SAMPLES_20MS]);
            FRAME_SAMPLES_20MS
        });
    }

    fn mix(&mut self, output: &mut [f32], gain: f32) {
        for sample in output {
            if self.cursor >= self.end {
                self.refill();
            }
            *sample += self.block[self.cursor] * gain;
            self.cursor += 1;
        }
    }
}

/// Mono Opus capture and independent jitter and decode state for each remote source.
pub struct GroupVoice {
    tracks: BTreeMap<i32, Track>,
    encoder: VoiceEncoder,
    dsp: VoiceDsp,
    encoded: [u8; MAX_OPUS_PACKET + 2],
}

impl GroupVoice {
    /// Initializes capture and echo processing at 48 kHz.
    pub fn new() -> Result<Self, TgCallsError> {
        Ok(Self {
            tracks: BTreeMap::new(),
            encoder: VoiceEncoder::new()?,
            dsp: VoiceDsp::new(OPUS_SAMPLE_RATE as f32)?,
            encoded: [0; MAX_OPUS_PACKET + 2],
        })
    }

    /// Queues an authenticated packet. Invalid encrypted frames never reach the codec.
    pub fn receive(
        &mut self,
        privacy: GroupPrivacy<'_>,
        speaker: Speaker,
        packet: RtpPacket<'_>,
        now_ms: u64,
    ) -> Result<(), TgCallsError> {
        let clear;
        let payload = match privacy {
            GroupPrivacy::Room => packet.payload,
            GroupPrivacy::Conference(crypto) => {
                let Some(user) = speaker.user else {
                    return Ok(());
                };
                let Ok((bytes, 0)) = crypto.open(user, MEDIA_CHANNEL, packet.payload, now_ms)
                else {
                    return Ok(());
                };
                clear = Zeroizing::new(bytes);
                // Telegram appends an authenticated flags byte and optionally the RFC 6464 level.
                let tail = if clear.len() >= 2 && clear[clear.len() - 2] & AUDIO_LEVEL_FLAG != 0 {
                    2
                } else {
                    1
                };
                &clear[..clear.len().saturating_sub(tail)]
            }
        };
        if payload.is_empty() || payload.len() > MAX_OPUS_PACKET {
            return Ok(());
        }
        let source = packet.ssrc.cast_signed();
        if self
            .tracks
            .get(&source)
            .is_none_or(|track| track.user != speaker.user)
        {
            self.tracks
                .insert(source, Track::new(speaker.user, packet.seq)?);
        }
        if let Some(track) = self.tracks.get_mut(&source) {
            track.insert(packet.seq, payload, now_ms);
        }
        Ok(())
    }

    /// Discards all pending audio when encrypted membership changes.
    pub fn clear_playback(&mut self) {
        self.tracks.clear();
        self.dsp.reset();
    }

    /// Mixes a playback frame and forgets departed, replaced or locally muted speakers.
    pub fn playback(
        &mut self,
        out: &mut [f32; FRAME_SAMPLES_20MS],
        speaker: impl Fn(i32) -> Option<Speaker>,
    ) {
        out.fill(0.0);
        self.tracks.retain(|&source, track| {
            let Some(owner) = speaker(source).filter(|s| s.user == track.user) else {
                return false;
            };
            track.mix(out, owner.volume.clamp(0, 200) as f32 / 100.0);
            true
        });
        for sample in out.iter_mut() {
            *sample = sample.clamp(-1.0, 1.0);
        }
        self.dsp.feed_playback_reference(out);
    }

    /// Encodes one microphone frame. Conference audio must pass the frame cipher before SRTP.
    pub fn capture(
        &mut self,
        transport: &mut GroupTransport,
        privacy: GroupPrivacy<'_>,
        pcm: &mut [f32; FRAME_SAMPLES_20MS],
        now_ms: u64,
    ) -> Result<(), TgCallsError> {
        if !transport.ready() {
            return Ok(());
        }
        let rms = self.dsp.process_capture(pcm);
        let db = (-20.0 * rms.log10()).round().clamp(0.0, 127.0) as u8;
        let level = if rms > 0.0 { db | VOICE_FLAG } else { db };
        let n = self
            .encoder
            .encode_frame(pcm, &mut self.encoded[..MAX_OPUS_PACKET])?;
        match privacy {
            GroupPrivacy::Room => transport.send(&self.encoded[..n], level),
            GroupPrivacy::Conference(crypto) => {
                self.encoded[n..n + 2].copy_from_slice(&[AUDIO_LEVEL_FLAG, level]);
                let sealed = crypto
                    .seal(MEDIA_CHANNEL, &self.encoded[..n + 2], &[], now_ms)
                    .map_err(|_| TgCallsError::Closed)?;
                transport.send(&sealed, level)
            }
        }
    }
}
