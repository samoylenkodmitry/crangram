//! RFC 7741 section 4.2. A descriptor precedes each RTP fragment. It is
//! transport metadata and must stay outside the authenticated frame bytes.

use super::{
    OrderedVideoPacket, RtpMarker, VideoAccessUnit, VideoRxCodec, video_rtp::MAX_ACCESS_UNIT_BYTES,
};

struct Fragment<'a> {
    start: bool,
    picture: Option<u16>,
    data: &'a [u8],
}

fn parse(data: &[u8]) -> Option<Fragment<'_>> {
    let mut bytes = data.iter().copied();
    let first = bytes.next()?;
    let mut picture = None;
    if first & 0x80 != 0 {
        let flags = bytes.next()?;
        if flags & 0x80 != 0 {
            let id = bytes.next()?;
            picture = Some(if id & 0x80 == 0 {
                u16::from(id)
            } else {
                u16::from_be_bytes([id & 0x7f, bytes.next()?])
            });
        }
        if flags & 0x40 != 0 {
            bytes.next()?; // TL0PICIDX
        }
        if flags & 0x30 != 0 {
            bytes.next()?; // TID and KEYIDX share one byte.
        }
    }
    let data = &data[data.len() - bytes.len()..];
    (!data.is_empty()).then_some(Fragment {
        start: first & 0x17 == 0x10,
        picture,
        data,
    })
}

#[derive(Default)]
pub(super) struct Vp8 {
    next: Option<u16>,
    current: Option<(u32, Option<u16>)>,
    frame: Vec<u8>,
    needs_key: bool,
    request: bool,
}

impl Vp8 {
    fn discard(&mut self) {
        self.current = None;
        self.frame.clear();
        self.needs_key = true;
        self.request = true;
    }

    pub(super) fn take_request(&mut self) -> bool {
        std::mem::take(&mut self.request)
    }

    pub(super) fn push(&mut self, packet: &OrderedVideoPacket) -> Option<VideoAccessUnit> {
        if self
            .next
            .replace(packet.seq.wrapping_add(1))
            .is_some_and(|next| next != packet.seq)
        {
            self.discard();
        }
        let Some(part) = parse(&packet.payload) else {
            self.discard();
            return None;
        };
        if part.start {
            if self.current.is_some() {
                self.discard();
            }
            self.current = Some((packet.timestamp, part.picture));
        }
        if self.current != Some((packet.timestamp, part.picture))
            || part.data.len() > MAX_ACCESS_UNIT_BYTES.saturating_sub(self.frame.len())
        {
            self.discard();
            return None;
        }
        self.frame.extend_from_slice(part.data);
        if packet.marker != RtpMarker::Set {
            return None;
        }
        self.current = None;
        let Some(key) = keyframe(&self.frame) else {
            self.discard();
            return None;
        };
        if self.needs_key && !key {
            self.discard();
            return None;
        }
        self.needs_key = false;
        self.request = false;
        Some(VideoAccessUnit {
            codec: VideoRxCodec::Vp8,
            rtp_timestamp: packet.timestamp,
            is_keyframe: key,
            rotation_deg: packet.rotation_deg,
            data: std::mem::take(&mut self.frame),
        })
    }
}

// RFC 6386 section 9.1. Telegram preserves the first ten bytes of a keyframe
// and the first byte of an interframe before authenticating the full picture.
pub(super) fn keyframe(frame: &[u8]) -> Option<bool> {
    if frame.first()? & 1 != 0 {
        return (frame.len() >= 3).then_some(false);
    }
    let [_, _, _, 0x9d, 0x01, 0x2a, w0, w1, h0, h1, ..] = frame else {
        return None;
    };
    (u16::from_le_bytes([*w0, *w1]) & 0x3fff != 0 && u16::from_le_bytes([*h0, *h1]) & 0x3fff != 0)
        .then_some(true)
}
