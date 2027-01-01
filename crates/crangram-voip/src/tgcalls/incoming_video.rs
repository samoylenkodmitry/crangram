//! Reassemble only one negotiated codec at a time per source.
use super::{
    H264Depacketizer, OrderedVideoPacket, VideoAccessUnit, VideoRxCodec, Vp9Depacketizer, vp8::Vp8,
};

#[derive(Default)]
pub(super) struct Pictures {
    codec: Option<VideoRxCodec>,
    h264: H264Depacketizer,
    vp8: Vp8,
    vp9: Vp9Depacketizer,
    waiting: bool,
    request: bool,
}

impl Pictures {
    pub(super) fn push(&mut self, pkt: &OrderedVideoPacket) -> Option<VideoAccessUnit> {
        if self.codec != Some(pkt.codec) {
            *self = Self {
                codec: Some(pkt.codec),
                waiting: true,
                ..Self::default()
            };
        }
        let unit = match pkt.codec {
            VideoRxCodec::H264 => self.h264.push_rtp(
                pkt.seq,
                pkt.timestamp,
                pkt.marker,
                pkt.rotation_deg,
                &pkt.payload,
            ),
            VideoRxCodec::Vp8 => self.vp8.push(pkt),
            VideoRxCodec::Vp9 => self.vp9.push_rtp(
                pkt.seq,
                pkt.timestamp,
                pkt.marker,
                pkt.rotation_deg,
                &pkt.payload,
            ),
        };
        let lost = match pkt.codec {
            VideoRxCodec::H264 => self.h264.take_needs_keyframe(),
            VideoRxCodec::Vp8 => self.vp8.take_request(),
            VideoRxCodec::Vp9 => self.vp9.take_needs_keyframe(),
        };
        if lost {
            self.waiting = true;
            self.request = true;
        }
        let frame = unit?;
        if self.waiting && !frame.is_keyframe {
            self.request = true;
            return None;
        }
        self.waiting = false;
        self.request = false;
        Some(frame)
    }

    pub(super) fn take_request(&mut self) -> bool {
        std::mem::take(&mut self.request)
    }
}
