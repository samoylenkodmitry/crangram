//! RFC 4585 Generic NACK and RFC 4588 retransmission for a single negotiated
//! camera layer. The cache contains only packetized conference ciphertext.
use std::collections::VecDeque;

use super::{RtpMarker, SrtpContext, TgCallsError, video_rtp::MAX_PICTURE_PACKETS};

/// Retransmission format associated with the selected H.264 payload.
#[derive(Clone, Copy, Debug)]
pub struct GroupRtx {
    /// Dynamic RTX payload type from the video answer.
    pub payload_type: u8,
    /// Optional RFC 4588 rtx-time bound in milliseconds.
    pub retention_ms: Option<u32>,
}

struct Sent {
    seq: u16,
    timestamp: u32,
    marker: RtpMarker,
    sent_ms: u64,
    payload: Vec<u8>,
    requested: bool,
}

pub(super) struct History {
    primary: u32,
    repair: u32,
    format: GroupRtx,
    packets: VecDeque<Sent>,
    pending: bool,
}

impl History {
    pub(super) fn new([primary, repair]: [i32; 2], format: GroupRtx) -> Self {
        Self {
            primary: primary.cast_unsigned(),
            repair: repair.cast_unsigned(),
            format,
            packets: VecDeque::new(),
            pending: false,
        }
    }

    pub(super) fn clear(&mut self) {
        self.packets.clear();
        self.pending = false;
    }

    pub(super) fn retain(
        &mut self,
        packet: &[u8],
        timestamp: u32,
        marker: RtpMarker,
        sent_ms: u64,
        payload: Vec<u8>,
    ) {
        // Read the actual sequence assigned by SRTP for the primary SSRC.
        let seq = u16::from_be_bytes([packet[2], packet[3]]);
        if self.packets.len() == MAX_PICTURE_PACKETS {
            self.packets.pop_front();
        }
        self.packets.push_back(Sent {
            seq,
            timestamp,
            marker,
            sent_ms,
            payload,
            requested: false,
        });
    }

    pub(super) fn request(&mut self, media: u32, pid: u16, mask: u16) {
        if media != self.primary {
            return;
        }
        let Some(first) = self.packets.front().map(|p| p.seq) else {
            return;
        };
        let mut bits = (u32::from(mask) << 1) | 1;
        while bits != 0 {
            let seq = pid.wrapping_add(bits.trailing_zeros() as u16);
            bits &= bits - 1;
            let index = usize::from(seq.wrapping_sub(first));
            if let Some(sent) = self.packets.get_mut(index)
                && sent.seq == seq
                && !sent.payload.is_empty()
            {
                sent.requested = true;
                self.pending = true;
            }
        }
    }

    pub(super) fn flush(
        &mut self,
        keys: &mut SrtpContext,
        now_ms: u64,
        mut queue: impl FnMut(Vec<u8>),
    ) -> Result<(), TgCallsError> {
        if !std::mem::take(&mut self.pending) {
            return Ok(());
        }
        for sent in &mut self.packets {
            if !std::mem::take(&mut sent.requested) {
                continue;
            }
            // Consume each retained packet at most once. Duplicate NACKs cannot
            // indefinitely amplify the same request or replay a previous visit.
            let original = std::mem::take(&mut sent.payload);
            if self
                .format
                .retention_ms
                .is_some_and(|ttl| now_ms.saturating_sub(sent.sent_ms) > u64::from(ttl))
            {
                continue;
            }
            let mut bytes = Vec::with_capacity(2 + original.len());
            bytes.extend_from_slice(&sent.seq.to_be_bytes());
            bytes.extend_from_slice(&original);
            queue(keys.protect_rtp(
                self.repair,
                self.format.payload_type,
                sent.timestamp,
                sent.marker,
                &bytes,
            )?);
        }
        Ok(())
    }
}
