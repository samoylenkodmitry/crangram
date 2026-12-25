use crate::{audio::MAX_OPUS_PACKET, protocol::CallError};

const PACKET_VERSION: u8 = 1;
const HEADER_LEN: usize = 14;
const MAX_SIGNALING_BYTES: usize = 64 * 1024;
const MAX_VIDEO_FRAME_BYTES: usize = 512 * 1024;

const TAG_AUDIO_OPUS: u8 = 1;
const TAG_PING: u8 = 2;
const TAG_PONG: u8 = 3;
const TAG_ACK: u8 = 4;
const TAG_MUTE_STATE: u8 = 5;
const TAG_BITRATE_HINT: u8 = 6;
const TAG_HANGUP: u8 = 7;
const TAG_SIGNALING_JSON: u8 = 8;
const TAG_VIDEO_FRAME: u8 = 9;

/// Payload carried inside an encrypted [`CallPacket`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CallPacketKind {
    /// One 20 ms mono Opus audio frame.
    AudioOpus {
        /// Wrapping audio frame sequence number.
        seq: u32,
        /// Media timestamp in milliseconds.
        timestamp_ms: u32,
        /// Raw Opus frame payload bytes.
        opus_frame: Vec<u8>,
    },
    /// Keepalive and RTT probe packet.
    Ping {
        /// Probe sequence number.
        seq: u32,
        /// Sender monotonic timestamp in milliseconds.
        sent_ms: u64,
    },
    /// Response echoing a received [`CallPacketKind::Ping`].
    Pong {
        /// Echoed probe sequence number.
        ping_seq: u32,
        /// Echoed sender timestamp in milliseconds.
        echo_ms: u64,
    },
    /// Standalone acknowledgment bitmap.
    Ack {
        /// Highest received packet sequence number.
        ack_seq: u32,
        /// Bitmask covering the 32 sequence numbers prior to `ack_seq`.
        ack_mask: u32,
    },
    /// Notification that the sender muted or unmuted their microphone.
    MuteState {
        /// `true` when sender microphone capture is muted.
        muted: bool,
    },
    /// Hint requesting the peer cap its audio encoder bitrate.
    BitrateHint {
        /// Suggested bitrate in bits per second.
        bps: i32,
    },
    /// In-band hangup notification for fast tear-down.
    Hangup,
    /// Opaque JSON signaling payload for extended negotiation.
    SignalingJson(Vec<u8>),
    /// Encoded video frame payload hook for future video calls.
    VideoFrame {
        /// Wrapping video frame sequence number.
        seq: u32,
        /// `true` when this packet holds an intra/key frame.
        keyframe: bool,
        /// Encoded video frame bytes.
        data: Vec<u8>,
    },
}

/// Decoded body of an encrypted VoIP control or media packet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallPacket {
    /// Sender wrapping packet sequence number.
    pub seq: u32,
    /// Highest peer packet sequence number received by the sender.
    pub ack: u32,
    /// Bitmask covering the 32 sequence numbers prior to `ack`.
    pub ack_mask: u32,
    /// Packet payload variant.
    pub kind: CallPacketKind,
}

impl CallPacket {
    /// Encodes this packet into a compact little-endian binary body.
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.encoded_capacity());
        self.encode_into(&mut out);
        out
    }

    /// Decodes and validates a binary packet body with strict bounds checking.
    pub fn decode(bytes: &[u8]) -> Result<Self, CallError> {
        let mut cursor = PacketCursor::new(bytes);
        let version = cursor.read_u8()?;
        if version != PACKET_VERSION {
            return Err(CallError::InvalidPacket("unsupported packet version"));
        }
        let tag = cursor.read_u8()?;
        let seq = cursor.read_u32()?;
        let ack = cursor.read_u32()?;
        let ack_mask = cursor.read_u32()?;
        let kind = decode_kind(tag, &mut cursor)?;
        if !cursor.is_empty() {
            return Err(CallError::InvalidPacket("trailing bytes in packet"));
        }
        Ok(Self {
            seq,
            ack,
            ack_mask,
            kind,
        })
    }

    fn encode_into(&self, out: &mut Vec<u8>) {
        write_header(out, self.kind.tag(), self.seq, self.ack, self.ack_mask);
        match &self.kind {
            CallPacketKind::AudioOpus {
                seq,
                timestamp_ms,
                opus_frame,
            } => {
                out.extend_from_slice(&seq.to_le_bytes());
                out.extend_from_slice(&timestamp_ms.to_le_bytes());
                write_bytes(out, opus_frame);
            }
            CallPacketKind::Ping { seq, sent_ms } => {
                out.extend_from_slice(&seq.to_le_bytes());
                out.extend_from_slice(&sent_ms.to_le_bytes());
            }
            CallPacketKind::Pong { ping_seq, echo_ms } => {
                out.extend_from_slice(&ping_seq.to_le_bytes());
                out.extend_from_slice(&echo_ms.to_le_bytes());
            }
            CallPacketKind::Ack { ack_seq, ack_mask } => {
                out.extend_from_slice(&ack_seq.to_le_bytes());
                out.extend_from_slice(&ack_mask.to_le_bytes());
            }
            CallPacketKind::MuteState { muted } => out.push(u8::from(*muted)),
            CallPacketKind::BitrateHint { bps } => out.extend_from_slice(&bps.to_le_bytes()),
            CallPacketKind::Hangup => {}
            CallPacketKind::SignalingJson(data) => write_bytes(out, data),
            CallPacketKind::VideoFrame {
                seq,
                keyframe,
                data,
            } => {
                out.extend_from_slice(&seq.to_le_bytes());
                out.push(u8::from(*keyframe));
                write_bytes(out, data);
            }
        }
    }

    fn encoded_capacity(&self) -> usize {
        HEADER_LEN
            + match &self.kind {
                CallPacketKind::AudioOpus { opus_frame, .. } => 12 + opus_frame.len(),
                CallPacketKind::Ping { .. } | CallPacketKind::Pong { .. } => 12,
                CallPacketKind::Ack { .. } => 8,
                CallPacketKind::MuteState { .. } => 1,
                CallPacketKind::BitrateHint { .. } => 4,
                CallPacketKind::Hangup => 0,
                CallPacketKind::SignalingJson(data) => 4 + data.len(),
                CallPacketKind::VideoFrame { data, .. } => 9 + data.len(),
            }
    }
}

impl CallPacketKind {
    const fn tag(&self) -> u8 {
        match self {
            Self::AudioOpus { .. } => TAG_AUDIO_OPUS,
            Self::Ping { .. } => TAG_PING,
            Self::Pong { .. } => TAG_PONG,
            Self::Ack { .. } => TAG_ACK,
            Self::MuteState { .. } => TAG_MUTE_STATE,
            Self::BitrateHint { .. } => TAG_BITRATE_HINT,
            Self::Hangup => TAG_HANGUP,
            Self::SignalingJson(_) => TAG_SIGNALING_JSON,
            Self::VideoFrame { .. } => TAG_VIDEO_FRAME,
        }
    }
}

pub(crate) struct AudioFrameHeader {
    pub(crate) seq: u32,
    pub(crate) ack: u32,
    pub(crate) ack_mask: u32,
    pub(crate) audio_seq: u32,
    pub(crate) timestamp_ms: u32,
}

// Writes the identical wire layout as CallPacket::encode without allocating a temporary Vec.
pub(crate) fn encode_audio_into(out: &mut Vec<u8>, header: AudioFrameHeader, opus_frame: &[u8]) {
    out.clear();
    out.reserve(HEADER_LEN + 12 + opus_frame.len());
    write_header(out, TAG_AUDIO_OPUS, header.seq, header.ack, header.ack_mask);
    out.extend_from_slice(&header.audio_seq.to_le_bytes());
    out.extend_from_slice(&header.timestamp_ms.to_le_bytes());
    write_bytes(out, opus_frame);
}

fn write_header(out: &mut Vec<u8>, tag: u8, seq: u32, ack: u32, ack_mask: u32) {
    out.push(PACKET_VERSION);
    out.push(tag);
    out.extend_from_slice(&seq.to_le_bytes());
    out.extend_from_slice(&ack.to_le_bytes());
    out.extend_from_slice(&ack_mask.to_le_bytes());
}

fn write_bytes(out: &mut Vec<u8>, bytes: &[u8]) {
    let len = bytes.len().min(u32::MAX as usize);
    out.extend_from_slice(&(len as u32).to_le_bytes());
    out.extend_from_slice(&bytes[..len]);
}

fn decode_kind(tag: u8, cursor: &mut PacketCursor<'_>) -> Result<CallPacketKind, CallError> {
    match tag {
        TAG_AUDIO_OPUS => Ok(CallPacketKind::AudioOpus {
            seq: cursor.read_u32()?,
            timestamp_ms: cursor.read_u32()?,
            opus_frame: cursor.read_length_prefixed(MAX_OPUS_PACKET)?,
        }),
        TAG_PING => Ok(CallPacketKind::Ping {
            seq: cursor.read_u32()?,
            sent_ms: cursor.read_u64()?,
        }),
        TAG_PONG => Ok(CallPacketKind::Pong {
            ping_seq: cursor.read_u32()?,
            echo_ms: cursor.read_u64()?,
        }),
        TAG_ACK => Ok(CallPacketKind::Ack {
            ack_seq: cursor.read_u32()?,
            ack_mask: cursor.read_u32()?,
        }),
        TAG_MUTE_STATE => Ok(CallPacketKind::MuteState {
            muted: cursor.read_bool()?,
        }),
        TAG_BITRATE_HINT => Ok(CallPacketKind::BitrateHint {
            bps: cursor.read_i32()?,
        }),
        TAG_HANGUP => Ok(CallPacketKind::Hangup),
        TAG_SIGNALING_JSON => Ok(CallPacketKind::SignalingJson(
            cursor.read_length_prefixed(MAX_SIGNALING_BYTES)?,
        )),
        TAG_VIDEO_FRAME => Ok(CallPacketKind::VideoFrame {
            seq: cursor.read_u32()?,
            keyframe: cursor.read_bool()?,
            data: cursor.read_length_prefixed(MAX_VIDEO_FRAME_BYTES)?,
        }),
        _ => Err(CallError::InvalidPacket("unknown packet kind")),
    }
}

struct PacketCursor<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> PacketCursor<'a> {
    const fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, pos: 0 }
    }

    const fn is_empty(&self) -> bool {
        self.pos >= self.bytes.len()
    }

    fn take(&mut self, len: usize) -> Result<&'a [u8], CallError> {
        let end = self
            .pos
            .checked_add(len)
            .ok_or(CallError::InvalidPacket("packet offset overflow"))?;
        if end > self.bytes.len() {
            return Err(CallError::InvalidPacket("truncated packet"));
        }
        let slice = &self.bytes[self.pos..end];
        self.pos = end;
        Ok(slice)
    }

    fn read_u8(&mut self) -> Result<u8, CallError> {
        Ok(self.take(1)?[0])
    }

    fn read_bool(&mut self) -> Result<bool, CallError> {
        match self.read_u8()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(CallError::InvalidPacket("invalid boolean byte")),
        }
    }

    fn read_u32(&mut self) -> Result<u32, CallError> {
        let mut buf = [0u8; 4];
        buf.copy_from_slice(self.take(4)?);
        Ok(u32::from_le_bytes(buf))
    }

    fn read_i32(&mut self) -> Result<i32, CallError> {
        Ok(self.read_u32()?.cast_signed())
    }

    fn read_u64(&mut self) -> Result<u64, CallError> {
        let mut buf = [0u8; 8];
        buf.copy_from_slice(self.take(8)?);
        Ok(u64::from_le_bytes(buf))
    }

    fn read_length_prefixed(&mut self, max_len: usize) -> Result<Vec<u8>, CallError> {
        let len = self.read_u32()? as usize;
        if len > max_len {
            return Err(CallError::InvalidPacket("field length exceeds limit"));
        }
        Ok(self.take(len)?.to_vec())
    }
}
