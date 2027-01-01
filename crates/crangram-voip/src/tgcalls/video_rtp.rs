//! RFC 6184 H.264 / RFC 9628 VP9 RTP packetization, reordering, depacketization, and RTCP feedback
//! (PLI, Receiver Reports, REMB, NACK) for WebRTC video calls.

use super::RtpMarker;

const ANNEX_B_START_CODE: [u8; 4] = [0x00, 0x00, 0x00, 0x01];
const MAX_FU_A_PAYLOAD: usize = 1_160;
pub(super) const MAX_ACCESS_UNIT_BYTES: usize = 512 * 1024;
pub(super) const MAX_PICTURE_PACKETS: usize = MAX_ACCESS_UNIT_BYTES.div_ceil(MAX_FU_A_PAYLOAD);
const NAL_TYPE_STAP_A: u8 = 24;
const NAL_TYPE_FU_A: u8 = 28;
const NAL_TYPE_IDR: u8 = 5;
const NAL_TYPE_SPS: u8 = 7;
const NAL_TYPE_PPS: u8 = 8;

const REORDER_RING_LEN: usize = 64;
const REORDER_MAX_GAP_PACKETS: u16 = 12;
const REORDER_MAX_WAIT_MS: u64 = 45;
const NACK_MIN_INTERVAL_MS: u64 = 40;
const REMB_INITIAL_BPS: u32 = 1_800_000;
const REMB_MIN_BPS: u32 = 350_000;
const REMB_MAX_BPS: u32 = 2_400_000;

/// Video codec carried inside a reassembled [`VideoAccessUnit`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VideoRxCodec {
    /// H.264 (AVC) Annex-B byte stream (`00 00 00 01 <NAL> ...`).
    H264,
    /// VP8 raw coded frame after RFC 7741 payload descriptor removal.
    Vp8,
    /// VP9 raw coded frame or superframe.
    Vp9,
}

/// Reassembled video access unit received over RTP (H.264 Annex-B or a VP8 or VP9 frame).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VideoAccessUnit {
    /// Video codec of `data`.
    pub codec: VideoRxCodec,
    /// 90 kHz RTP presentation timestamp.
    pub rtp_timestamp: u32,
    /// `true` when this access unit carries a random-access keyframe.
    pub is_keyframe: bool,
    /// Clockwise rotation in degrees (`0`, `90`, `180`, `270`) signaled via RTP CVO or `MediaState`.
    pub rotation_deg: i32,
    /// Encoded frame bytes (`00 00 00 01 <NAL> ...` for H.264, raw frame for VP8 or VP9).
    pub data: Vec<u8>,
}

/// One sequence-ordered incoming video RTP packet released by [`VideoRtpReorderer`].
#[derive(Debug, Clone)]
pub struct OrderedVideoPacket {
    /// Video codec of `payload`.
    pub codec: VideoRxCodec,
    /// Original 16-bit RTP sequence number.
    pub seq: u16,
    /// 90 kHz RTP presentation timestamp.
    pub timestamp: u32,
    /// RTP marker bit indicating the final packet of a picture.
    pub marker: RtpMarker,
    /// Clockwise rotation in degrees observed on or before this packet.
    pub rotation_deg: i32,
    /// Raw RTP media payload (RTX header already stripped when recovered via RTX).
    pub payload: Vec<u8>,
}

/// Incoming video packet metadata passed into [`VideoRtpReorderer::push`].
#[derive(Debug, Clone, Copy)]
pub struct IncomingVideoRtp<'a> {
    /// Video codec carried by `payload`.
    pub codec: VideoRxCodec,
    /// 16-bit RTP sequence number (original sequence number if unwrapped from RTX).
    pub seq: u16,
    /// 90 kHz RTP timestamp.
    pub timestamp: u32,
    /// RTP marker bit.
    pub marker: RtpMarker,
    /// Current peer clockwise rotation in degrees.
    pub rotation_deg: i32,
    /// Monotonic local clock reading in milliseconds.
    pub now_ms: u64,
    /// Decrypted RTP media payload bytes.
    pub payload: &'a [u8],
}

/// Snapshot of RFC 3550 Receiver Report statistics for the incoming video stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VideoRxReport {
    /// Fraction of packets lost since the previous report (`0..=255`, where `256` = 100%).
    pub fraction_lost: u8,
    /// Cumulative number of packets lost (24-bit clamped).
    pub cumulative_lost: u32,
    /// Extended highest sequence number received (`(cycles << 16) | max_seq`).
    pub extended_highest_seq: u32,
    /// Estimated interarrival jitter in 90 kHz RTP timestamp units.
    pub jitter: u32,
    /// Adaptive target receive bitrate in bits per second for RTCP REMB.
    pub remb_bitrate_bps: u32,
}

/// Sequence-ordered video RTP jitter/reorder buffer with RTX recovery, NACK emission, and RR/REMB stats.
#[derive(Debug)]
pub struct VideoRtpReorderer {
    initialized: bool,
    next_seq: u16,
    highest_seq: u16,
    seq_cycles: u32,
    base_seq: u32,
    received_total: u64,
    last_rr_received: u64,
    last_rr_expected: u64,
    last_transit: Option<i64>,
    jitter_90k: f64,
    remb_bitrate_bps: u32,
    gap_started_ms: Option<u64>,
    last_nack_ms: u64,
    pending_nacks: Vec<u16>,
    slots: Vec<Option<OrderedVideoPacket>>,
}

impl Default for VideoRtpReorderer {
    fn default() -> Self {
        Self::new()
    }
}

impl VideoRtpReorderer {
    /// Creates an empty video RTP reorderer and RTCP statistics tracker.
    #[must_use]
    pub fn new() -> Self {
        Self {
            initialized: false,
            next_seq: 0,
            highest_seq: 0,
            seq_cycles: 0,
            base_seq: 0,
            received_total: 0,
            last_rr_received: 0,
            last_rr_expected: 0,
            last_transit: None,
            jitter_90k: 0.0,
            remb_bitrate_bps: REMB_INITIAL_BPS,
            gap_started_ms: None,
            last_nack_ms: 0,
            pending_nacks: Vec::new(),
            slots: vec![None; REORDER_RING_LEN],
        }
    }

    /// Inserts one incoming or RTX-recovered video RTP packet and drains all packets now in order.
    pub fn push(&mut self, incoming: IncomingVideoRtp<'_>) -> Vec<OrderedVideoPacket> {
        let mut ready = Vec::new();
        if incoming.payload.is_empty() {
            return ready;
        }
        self.update_stats(incoming.seq, incoming.timestamp, incoming.now_ms);

        if !self.initialized {
            self.initialized = true;
            self.next_seq = incoming.seq.wrapping_add(1);
            self.highest_seq = incoming.seq;
            self.base_seq = u32::from(incoming.seq);
            ready.push(OrderedVideoPacket {
                codec: incoming.codec,
                seq: incoming.seq,
                timestamp: incoming.timestamp,
                marker: incoming.marker,
                rotation_deg: incoming.rotation_deg,
                payload: incoming.payload.to_vec(),
            });
            return ready;
        }

        let delta = incoming.seq.wrapping_sub(self.next_seq) as i16;
        if delta < 0 {
            // Duplicate or too-late packet already passed.
            return ready;
        }
        if delta >= REORDER_RING_LEN as i16 {
            // Large jump (e.g. stream restart or severe stall): flush buffered packets and resync.
            self.flush_all(&mut ready);
            self.next_seq = incoming.seq.wrapping_add(1);
            self.gap_started_ms = None;
            ready.push(OrderedVideoPacket {
                codec: incoming.codec,
                seq: incoming.seq,
                timestamp: incoming.timestamp,
                marker: incoming.marker,
                rotation_deg: incoming.rotation_deg,
                payload: incoming.payload.to_vec(),
            });
            return ready;
        }

        let slot_idx = usize::from(incoming.seq) & (REORDER_RING_LEN - 1);
        if self.slots[slot_idx]
            .as_ref()
            .is_none_or(|p| p.seq != incoming.seq)
        {
            self.slots[slot_idx] = Some(OrderedVideoPacket {
                codec: incoming.codec,
                seq: incoming.seq,
                timestamp: incoming.timestamp,
                marker: incoming.marker,
                rotation_deg: incoming.rotation_deg,
                payload: incoming.payload.to_vec(),
            });
        }

        if delta > 0 && self.gap_started_ms.is_none() {
            self.gap_started_ms = Some(incoming.now_ms);
        }

        self.drain_ready(incoming.now_ms, &mut ready);
        self.collect_nacks(incoming.now_ms);
        ready
    }

    pub(super) fn gap_deadline(&self) -> Option<u64> {
        self.gap_started_ms
            .map(|start| start.saturating_add(REORDER_MAX_WAIT_MS))
    }

    /// Release a stalled gap on its reorder deadline.
    pub fn poll(&mut self, now_ms: u64) -> Vec<OrderedVideoPacket> {
        let mut ready = Vec::new();
        if !self.initialized {
            return ready;
        }
        self.drain_ready(now_ms, &mut ready);
        ready
    }

    /// Takes any newly detected missing video sequence numbers that should be requested via RTCP NACK.
    pub fn take_nacks(&mut self) -> Vec<u16> {
        core::mem::take(&mut self.pending_nacks)
    }

    /// Computes an RFC 3550 Receiver Report and adaptive REMB bitrate estimate for the period
    /// since the previous call.
    pub fn take_report(&mut self) -> Option<VideoRxReport> {
        if !self.initialized || self.received_total == 0 {
            return None;
        }
        let ext_highest = (self.seq_cycles << 16) | u32::from(self.highest_seq);
        let expected_total = u64::from(ext_highest.wrapping_sub(self.base_seq)) + 1;
        let expected_interval = expected_total.saturating_sub(self.last_rr_expected);
        let received_interval = self.received_total.saturating_sub(self.last_rr_received);
        let lost_interval = expected_interval.saturating_sub(received_interval);
        let fraction_lost = if expected_interval == 0 || lost_interval == 0 {
            0u8
        } else {
            ((lost_interval.saturating_mul(256)) / expected_interval).min(255) as u8
        };
        let cumulative_lost = expected_total
            .saturating_sub(self.received_total)
            .min(0x00FF_FFFF) as u32;

        self.last_rr_expected = expected_total;
        self.last_rr_received = self.received_total;

        // Adapt REMB gently: ramp toward 2.4 Mbps on clean links, back off smoothly on >3% loss.
        if fraction_lost <= 2 {
            let step = (self.remb_bitrate_bps / 10).max(120_000);
            self.remb_bitrate_bps = self.remb_bitrate_bps.saturating_add(step).min(REMB_MAX_BPS);
        } else if fraction_lost >= 8 {
            let reduced = (u64::from(self.remb_bitrate_bps) * 85) / 100;
            self.remb_bitrate_bps = (reduced as u32).max(REMB_MIN_BPS);
        }

        Some(VideoRxReport {
            fraction_lost,
            cumulative_lost,
            extended_highest_seq: ext_highest,
            jitter: self.jitter_90k.round().clamp(0.0, u32::MAX as f64) as u32,
            remb_bitrate_bps: self.remb_bitrate_bps,
        })
    }

    fn update_stats(&mut self, seq: u16, rtp_ts: u32, now_ms: u64) {
        self.received_total = self.received_total.saturating_add(1);
        if self.initialized {
            let advance = seq.wrapping_sub(self.highest_seq) as i16;
            if advance > 0 {
                if seq < self.highest_seq {
                    self.seq_cycles = self.seq_cycles.wrapping_add(1);
                }
                self.highest_seq = seq;
            }
        }
        let arrival_90k = i64::try_from(now_ms.saturating_mul(90)).unwrap_or(i64::MAX);
        let transit = arrival_90k.wrapping_sub(i64::from(rtp_ts));
        if let Some(prev) = self.last_transit {
            let diff = transit.wrapping_sub(prev).unsigned_abs() as f64;
            self.jitter_90k += (diff - self.jitter_90k) / 16.0;
        }
        self.last_transit = Some(transit);
    }

    fn drain_ready(&mut self, now_ms: u64, ready: &mut Vec<OrderedVideoPacket>) {
        loop {
            let idx = usize::from(self.next_seq) & (REORDER_RING_LEN - 1);
            if self.slots[idx]
                .as_ref()
                .is_some_and(|p| p.seq == self.next_seq)
            {
                if let Some(pkt) = self.slots[idx].take() {
                    ready.push(pkt);
                }
                self.next_seq = self.next_seq.wrapping_add(1);
                continue;
            }

            // Check if a gap has exceeded our low-latency reorder horizon or max packet span.
            let ahead = self.highest_seq.wrapping_sub(self.next_seq);
            let gap_too_wide = (ahead as i16) >= REORDER_MAX_GAP_PACKETS as i16;
            let gap_timed_out = self
                .gap_started_ms
                .is_some_and(|start| now_ms.saturating_sub(start) >= REORDER_MAX_WAIT_MS);
            if (gap_too_wide || gap_timed_out) && self.advance_to_next_buffered(now_ms) {
                continue;
            }
            if self.has_any_buffered() {
                self.gap_started_ms.get_or_insert(now_ms);
            } else {
                self.gap_started_ms = None;
            }
            break;
        }
    }

    fn advance_to_next_buffered(&mut self, now_ms: u64) -> bool {
        for step in 1..REORDER_RING_LEN as u16 {
            let candidate = self.next_seq.wrapping_add(step);
            let idx = usize::from(candidate) & (REORDER_RING_LEN - 1);
            if let Some(pkt) = &self.slots[idx]
                && pkt.seq == candidate
            {
                self.next_seq = candidate;
                self.gap_started_ms = Some(now_ms);
                return true;
            }
        }
        false
    }

    fn has_any_buffered(&self) -> bool {
        self.slots.iter().any(Option::is_some)
    }

    fn flush_all(&mut self, ready: &mut Vec<OrderedVideoPacket>) {
        let mut items: Vec<(u16, OrderedVideoPacket)> = self
            .slots
            .iter_mut()
            .filter_map(Option::take)
            .map(|p| (p.seq.wrapping_sub(self.next_seq), p))
            .collect();
        items.sort_by_key(|(rel, _)| *rel);
        ready.extend(items.into_iter().map(|(_, p)| p));
    }

    fn collect_nacks(&mut self, now_ms: u64) {
        if self.gap_started_ms.is_none()
            || now_ms.saturating_sub(self.last_nack_ms) < NACK_MIN_INTERVAL_MS
        {
            return;
        }
        let span = (self.highest_seq.wrapping_sub(self.next_seq) as i16)
            .clamp(0, REORDER_RING_LEN as i16) as u16;
        if span == 0 {
            return;
        }
        let mut missing = Vec::new();
        for offset in 0..span.min(REORDER_MAX_GAP_PACKETS) {
            let seq = self.next_seq.wrapping_add(offset);
            let idx = usize::from(seq) & (REORDER_RING_LEN - 1);
            let present = self.slots[idx].as_ref().is_some_and(|p| p.seq == seq);
            if !present {
                missing.push(seq);
            }
        }
        if !missing.is_empty() {
            self.last_nack_ms = now_ms;
            self.pending_nacks = missing;
        }
    }
}

/// Reassembles RFC 6184 H.264 RTP payloads (`Single NAL`, `STAP-A`, `FU-A`) into clean Annex-B
/// frames while dropping corrupted frames and gating recovery until the next IDR keyframe.
#[derive(Debug, Default)]
pub struct H264Depacketizer {
    current_ts: Option<u32>,
    last_seq: Option<u16>,
    au_buf: Vec<u8>,
    au_keyframe: bool,
    au_corrupted: bool,
    au_rotation_deg: i32,
    fu_buf: Vec<u8>,
    fu_active: bool,
    awaiting_keyframe: bool,
    packet_loss_seen: bool,
}

impl H264Depacketizer {
    /// Creates an empty H.264 depacketizer.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns `true` and clears the flag when a sequence gap or broken FU-A suggests requesting PLI.
    pub fn take_needs_keyframe(&mut self) -> bool {
        core::mem::take(&mut self.packet_loss_seen)
    }

    /// Feeds one decrypted H.264 RTP packet and returns a completed [`VideoAccessUnit`] when ready.
    pub fn push_rtp(
        &mut self,
        seq: u16,
        timestamp: u32,
        marker: RtpMarker,
        rotation_deg: i32,
        payload: &[u8],
    ) -> Option<VideoAccessUnit> {
        if payload.is_empty() {
            return None;
        }
        let mut completed = None;
        let seq_gap = self
            .last_seq
            .is_some_and(|prev| seq != prev.wrapping_add(1));
        self.last_seq = Some(seq);

        if let Some(cur_ts) = self.current_ts
            && cur_ts != timestamp
        {
            if seq_gap {
                // Gap may have dropped the tail of the previous frame.
                self.au_corrupted = true;
            }
            completed = self.flush_access_unit(cur_ts);
        }
        if seq_gap {
            self.packet_loss_seen = true;
            self.fu_active = false;
            self.fu_buf.clear();
            if self.current_ts == Some(timestamp) {
                self.au_corrupted = true;
            } else {
                // A whole frame may have been lost between timestamps; gate until next IDR.
                self.awaiting_keyframe = true;
            }
        }
        self.current_ts = Some(timestamp);
        self.au_rotation_deg = rotation_deg;

        let nal_type = payload[0] & 0x1F;
        match nal_type {
            1..=23 => {
                self.fu_active = false;
                self.fu_buf.clear();
                self.append_nal(payload);
            }
            NAL_TYPE_STAP_A => {
                self.fu_active = false;
                self.fu_buf.clear();
                let mut pos = 1usize;
                while pos + 2 <= payload.len() {
                    let nal_len = usize::from(u16::from_be_bytes([payload[pos], payload[pos + 1]]));
                    pos += 2;
                    if nal_len == 0 || pos + nal_len > payload.len() {
                        self.au_corrupted = true;
                        break;
                    }
                    self.append_nal(&payload[pos..pos + nal_len]);
                    pos += nal_len;
                }
            }
            NAL_TYPE_FU_A if payload.len() >= 2 => {
                let fu_indicator = payload[0];
                let fu_header = payload[1];
                let start = (fu_header & 0x80) != 0;
                let end = (fu_header & 0x40) != 0;
                let reconstructed_hdr = (fu_indicator & 0xE0) | (fu_header & 0x1F);
                let frag = &payload[2..];
                if start {
                    self.fu_buf.clear();
                    self.fu_buf.push(reconstructed_hdr);
                    self.fu_buf.extend_from_slice(frag);
                    self.fu_active = true;
                } else if self.fu_active {
                    if self.fu_buf.len() + frag.len() <= MAX_ACCESS_UNIT_BYTES {
                        self.fu_buf.extend_from_slice(frag);
                    } else {
                        self.fu_active = false;
                        self.fu_buf.clear();
                        self.au_corrupted = true;
                        self.packet_loss_seen = true;
                    }
                } else {
                    self.au_corrupted = true;
                    self.packet_loss_seen = true;
                }
                if end && self.fu_active {
                    let nal = core::mem::take(&mut self.fu_buf);
                    self.fu_active = false;
                    self.append_nal(&nal);
                }
            }
            _ => {}
        }

        if marker == RtpMarker::Set {
            if let Some(au) = self.flush_access_unit(timestamp) {
                completed = Some(au);
            }
            self.current_ts = None;
        }
        completed
    }

    fn append_nal(&mut self, nal: &[u8]) {
        let Some(&hdr) = nal.first() else {
            return;
        };
        if self.au_buf.len() + 4 + nal.len() > MAX_ACCESS_UNIT_BYTES {
            self.au_buf.clear();
            self.au_keyframe = false;
            self.au_corrupted = true;
            self.packet_loss_seen = true;
            return;
        }
        let nal_type = hdr & 0x1F;
        if matches!(nal_type, NAL_TYPE_IDR | NAL_TYPE_SPS | NAL_TYPE_PPS) {
            self.au_keyframe = true;
        }
        self.au_buf.extend_from_slice(&ANNEX_B_START_CODE);
        self.au_buf.extend_from_slice(nal);
    }

    fn flush_access_unit(&mut self, ts: u32) -> Option<VideoAccessUnit> {
        let incomplete_fu = self.fu_active;
        self.fu_active = false;
        self.fu_buf.clear();
        let data = core::mem::take(&mut self.au_buf);
        let is_keyframe = core::mem::take(&mut self.au_keyframe);
        let corrupted = core::mem::take(&mut self.au_corrupted) || incomplete_fu;
        let rotation_deg = self.au_rotation_deg;
        if data.is_empty() {
            return None;
        }
        if corrupted {
            self.awaiting_keyframe = true;
            self.packet_loss_seen = true;
            return None;
        }
        if self.awaiting_keyframe {
            if !is_keyframe {
                self.packet_loss_seen = true;
                return None;
            }
            self.awaiting_keyframe = false;
        }
        Some(VideoAccessUnit {
            codec: VideoRxCodec::H264,
            rtp_timestamp: ts,
            is_keyframe,
            rotation_deg,
            data,
        })
    }
}

/// Reassembles RFC 9628 VP9 RTP payloads into complete VP9 frames with corrupt-frame gating.
#[derive(Debug, Default)]
pub struct Vp9Depacketizer {
    last_seq: Option<u16>,
    active_ts: Option<u32>,
    frame_buf: Vec<u8>,
    frame_keyframe: bool,
    frame_rotation_deg: i32,
    awaiting_keyframe: bool,
    packet_loss_seen: bool,
}

impl Vp9Depacketizer {
    /// Creates an empty VP9 RTP depacketizer.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns `true` and clears the flag when packet loss suggests requesting PLI.
    pub fn take_needs_keyframe(&mut self) -> bool {
        core::mem::take(&mut self.packet_loss_seen)
    }

    /// Feeds one decrypted VP9 RTP packet and returns a completed [`VideoAccessUnit`] on frame end.
    pub fn push_rtp(
        &mut self,
        seq: u16,
        timestamp: u32,
        marker: RtpMarker,
        rotation_deg: i32,
        payload: &[u8],
    ) -> Option<VideoAccessUnit> {
        let (header_len, is_start, is_end, is_keyframe) = parse_vp9_descriptor(payload)?;
        let frag = &payload[header_len..];
        if let Some(prev_seq) = self.last_seq
            && seq != prev_seq.wrapping_add(1)
        {
            self.packet_loss_seen = true;
            self.awaiting_keyframe = true;
            if !is_start {
                self.reset_frame();
            }
        }
        self.last_seq = Some(seq);

        if is_start {
            self.reset_frame();
            self.active_ts = Some(timestamp);
            self.frame_keyframe = is_keyframe;
            self.frame_rotation_deg = rotation_deg;
        } else if self.active_ts != Some(timestamp) {
            self.packet_loss_seen = true;
            self.awaiting_keyframe = true;
            self.reset_frame();
            return None;
        } else {
            self.frame_rotation_deg = rotation_deg;
        }

        if self.frame_buf.len() + frag.len() > MAX_ACCESS_UNIT_BYTES {
            self.packet_loss_seen = true;
            self.awaiting_keyframe = true;
            self.reset_frame();
            return None;
        }
        self.frame_buf.extend_from_slice(frag);

        if (is_end || marker == RtpMarker::Set) && !self.frame_buf.is_empty() {
            let data = core::mem::take(&mut self.frame_buf);
            let keyframe = core::mem::take(&mut self.frame_keyframe);
            let rot = self.frame_rotation_deg;
            self.active_ts = None;
            if self.awaiting_keyframe {
                if !keyframe {
                    self.packet_loss_seen = true;
                    return None;
                }
                self.awaiting_keyframe = false;
            }
            return Some(VideoAccessUnit {
                codec: VideoRxCodec::Vp9,
                rtp_timestamp: timestamp,
                is_keyframe: keyframe,
                rotation_deg: rot,
                data,
            });
        }
        None
    }

    fn reset_frame(&mut self) {
        self.active_ts = None;
        self.frame_buf.clear();
        self.frame_keyframe = false;
    }
}

fn parse_vp9_descriptor(payload: &[u8]) -> Option<(usize, bool, bool, bool)> {
    let first = *payload.first()?;
    let has_i = (first & 0x80) != 0;
    let is_inter = (first & 0x40) != 0;
    let has_l = (first & 0x20) != 0;
    let is_flexible = (first & 0x10) != 0;
    let is_start = (first & 0x08) != 0;
    let is_end = (first & 0x04) != 0;
    let has_v = (first & 0x02) != 0;
    let mut pos = 1usize;

    if has_i {
        let pid = *payload.get(pos)?;
        pos += if (pid & 0x80) != 0 { 2 } else { 1 };
    }
    if has_l {
        pos += 1;
        if !is_flexible {
            pos += 1;
        }
    }
    if is_flexible && is_inter {
        loop {
            let p_diff = *payload.get(pos)?;
            pos += 1;
            if (p_diff & 0x01) == 0 {
                break;
            }
        }
    }
    if has_v {
        let ss = *payload.get(pos)?;
        pos += 1;
        let num_spatial = usize::from((ss >> 5) & 0x07) + 1;
        if (ss & 0x10) != 0 {
            pos = pos.checked_add(num_spatial * 4)?;
        }
        if (ss & 0x08) != 0 {
            let n_g = usize::from(*payload.get(pos)?);
            pos += 1;
            for _ in 0..n_g {
                let g = *payload.get(pos)?;
                pos += 1;
                let r = usize::from((g >> 2) & 0x03);
                pos = pos.checked_add(r)?;
            }
        }
    }
    if pos > payload.len() {
        return None;
    }
    Some((pos, is_start, is_end, is_start && !is_inter))
}

/// Splits an Annex-B H.264 access unit into RFC 6184 RTP payloads (`Single NAL` / `FU-A`).
///
/// Returns `(payload_bytes, marker_bit)` pairs where `marker_bit` is `true` on the final packet.
#[must_use]
pub fn packetize_h264_annex_b(annex_b: &[u8]) -> Vec<(Vec<u8>, bool)> {
    let nals = split_annex_b_nals(annex_b);
    let mut packets = Vec::new();
    for nal in nals {
        if nal.is_empty() {
            continue;
        }
        if nal.len() <= MAX_FU_A_PAYLOAD {
            packets.push((nal.to_vec(), false));
        } else {
            let hdr = nal[0];
            let fu_indicator = (hdr & 0xE0) | NAL_TYPE_FU_A;
            let nal_type = hdr & 0x1F;
            let body = &nal[1..];
            let chunk_count = body.len().div_ceil(MAX_FU_A_PAYLOAD);
            for (idx, chunk) in body.chunks(MAX_FU_A_PAYLOAD).enumerate() {
                let mut fu_header = nal_type;
                if idx == 0 {
                    fu_header |= 0x80;
                }
                if idx + 1 == chunk_count {
                    fu_header |= 0x40;
                }
                let mut pkt = Vec::with_capacity(2 + chunk.len());
                pkt.push(fu_indicator);
                pkt.push(fu_header);
                pkt.extend_from_slice(chunk);
                packets.push((pkt, false));
            }
        }
    }
    if let Some(last) = packets.last_mut() {
        last.1 = true;
    }
    packets
}

/// Builds an RFC 4585 RTCP Picture Loss Indication (PLI, `PT=206`, `FMT=1`) packet.
#[must_use]
pub fn build_rtcp_pli(sender_ssrc: u32, media_ssrc: u32) -> [u8; 12] {
    let mut pkt = [0u8; 12];
    pkt[0] = 0x81; // V=2, P=0, FMT=1 (PLI)
    pkt[1] = 206; // Payload-Specific Feedback (PSFB)
    pkt[2..4].copy_from_slice(&2u16.to_be_bytes());
    pkt[4..8].copy_from_slice(&sender_ssrc.to_be_bytes());
    pkt[8..12].copy_from_slice(&media_ssrc.to_be_bytes());
    pkt
}

/// Builds an RFC 3550 RTCP Receiver Report (`PT=201`, `RC=1`) packet for `media_ssrc`.
#[must_use]
pub fn build_rtcp_rr(sender_ssrc: u32, media_ssrc: u32, report: VideoRxReport) -> [u8; 32] {
    let mut pkt = [0u8; 32];
    pkt[0] = 0x81; // V=2, P=0, RC=1
    pkt[1] = 201; // Receiver Report (RR)
    pkt[2..4].copy_from_slice(&7u16.to_be_bytes()); // 8 32-bit words - 1
    pkt[4..8].copy_from_slice(&sender_ssrc.to_be_bytes());
    pkt[8..12].copy_from_slice(&media_ssrc.to_be_bytes());
    let cum = report.cumulative_lost & 0x00FF_FFFF;
    let lost_word = (u32::from(report.fraction_lost) << 24) | cum;
    pkt[12..16].copy_from_slice(&lost_word.to_be_bytes());
    pkt[16..20].copy_from_slice(&report.extended_highest_seq.to_be_bytes());
    pkt[20..24].copy_from_slice(&report.jitter.to_be_bytes());
    // LSR and DLSR stay 0 when no SR timestamp has been matched.
    pkt
}

/// Builds a `draft-alvestrand-rmcat-remb` RTCP REMB (`PT=206`, `FMT=15`) packet advertising
/// `bitrate_bps` available receive bandwidth for `media_ssrc`.
#[must_use]
pub fn build_rtcp_remb(sender_ssrc: u32, media_ssrc: u32, bitrate_bps: u32) -> [u8; 24] {
    let mut mantissa = u64::from(bitrate_bps);
    let mut exp = 0u8;
    while mantissa > 0x3_FFFF && exp < 63 {
        mantissa >>= 1;
        exp += 1;
    }
    let m = mantissa as u32;
    let mut pkt = [0u8; 24];
    pkt[0] = 0x8F; // V=2, P=0, FMT=15 (AFB / REMB)
    pkt[1] = 206; // PSFB
    pkt[2..4].copy_from_slice(&5u16.to_be_bytes()); // 6 32-bit words - 1
    pkt[4..8].copy_from_slice(&sender_ssrc.to_be_bytes());
    // Media SSRC is always 0 for REMB; SSRC list carries `media_ssrc`.
    pkt[12..16].copy_from_slice(b"REMB");
    pkt[16] = 1; // Num SSRCs = 1
    pkt[17] = (exp << 2) | ((m >> 16) as u8 & 0x03);
    pkt[18] = ((m >> 8) & 0xFF) as u8;
    pkt[19] = (m & 0xFF) as u8;
    pkt[20..24].copy_from_slice(&media_ssrc.to_be_bytes());
    pkt
}

/// Builds an RFC 4585 RTCP Generic NACK (`PT=205`, `FMT=1`) packet requesting retransmission of
/// `missing_seqs` for `media_ssrc`.
#[must_use]
pub fn build_rtcp_nack(sender_ssrc: u32, media_ssrc: u32, missing_seqs: &[u16]) -> Vec<u8> {
    if missing_seqs.is_empty() {
        return Vec::new();
    }
    let mut fcis: Vec<(u16, u16)> = Vec::new();
    for &seq in missing_seqs {
        if let Some(&mut (pid, ref mut blp)) = fcis.last_mut() {
            let diff = seq.wrapping_sub(pid);
            if (1..=16).contains(&diff) {
                *blp |= 1u16 << (diff - 1);
                continue;
            }
        }
        fcis.push((seq, 0));
    }
    let word_len = (2 + fcis.len()) as u16;
    let mut pkt = Vec::with_capacity(12 + fcis.len() * 4);
    pkt.push(0x81); // V=2, P=0, FMT=1 (Generic NACK)
    pkt.push(205); // Transport-Layer Feedback (RTPFB)
    pkt.extend_from_slice(&word_len.to_be_bytes());
    pkt.extend_from_slice(&sender_ssrc.to_be_bytes());
    pkt.extend_from_slice(&media_ssrc.to_be_bytes());
    for (pid, blp) in fcis {
        pkt.extend_from_slice(&pid.to_be_bytes());
        pkt.extend_from_slice(&blp.to_be_bytes());
    }
    pkt
}

/// Decoded RTCP feedback event received from the remote peer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RtcpFeedbackEvent {
    /// Peer requested an immediate IDR keyframe via PLI (`PT=206, FMT=1`) or FIR (`PT=206, FMT=4`).
    KeyframeRequest,
    /// Peer advertised an estimated maximum receive bitrate in bits per second via REMB.
    RembBitrate(u32),
}

/// Parses an unencrypted compound RTCP packet and extracts peer feedback events (PLI, FIR, REMB).
#[must_use]
pub fn parse_rtcp_feedback(compound: &[u8]) -> Vec<RtcpFeedbackEvent> {
    feedback_with_nacks(compound, |_, _, _| {})
}

pub(super) fn feedback_with_nacks(
    compound: &[u8],
    mut nack: impl FnMut(u32, u16, u16),
) -> Vec<RtcpFeedbackEvent> {
    let mut events = Vec::new();
    let mut pos = 0usize;
    while pos + 4 <= compound.len() {
        let first = compound[pos];
        if (first >> 6) != 2 {
            break;
        }
        let fmt = first & 0x1F;
        let pt = compound[pos + 1];
        let words_minus_one =
            usize::from(u16::from_be_bytes([compound[pos + 2], compound[pos + 3]]));
        let pkt_len = (words_minus_one + 1) * 4;
        if pos + pkt_len > compound.len() {
            break;
        }
        let chunk = &compound[pos..pos + pkt_len];
        let padding = if first & 0x20 != 0 {
            let len = usize::from(chunk[pkt_len - 1]);
            if len == 0 || len > pkt_len - 4 || pos + pkt_len != compound.len() {
                break;
            }
            len
        } else {
            0
        };
        let chunk = &chunk[..pkt_len - padding];
        if pt == 205 && fmt == 1 && chunk.len() >= 16 && chunk.len().is_multiple_of(4) {
            let media = u32::from_be_bytes([chunk[8], chunk[9], chunk[10], chunk[11]]);
            for &[a, b, c, d] in chunk[12..].as_chunks::<4>().0 {
                nack(
                    media,
                    u16::from_be_bytes([a, b]),
                    u16::from_be_bytes([c, d]),
                );
            }
        }
        if pt == 206 {
            match fmt {
                1 | 4 => events.push(RtcpFeedbackEvent::KeyframeRequest),
                15 if chunk.len() >= 20 && &chunk[12..16] == b"REMB" => {
                    let exp = u32::from(chunk[17] >> 2);
                    let mantissa = (u32::from(chunk[17] & 0x03) << 16)
                        | (u32::from(chunk[18]) << 8)
                        | u32::from(chunk[19]);
                    let bps = u64::from(mantissa).checked_shl(exp).unwrap_or(u64::MAX);
                    events.push(RtcpFeedbackEvent::RembBitrate(
                        bps.min(u64::from(u32::MAX)) as u32
                    ));
                }
                _ => {}
            }
        }
        pos += pkt_len;
    }
    events
}

pub(super) fn split_annex_b_nals(data: &[u8]) -> Vec<&[u8]> {
    let mut starts = Vec::new();
    let mut i = 0usize;
    while i + 3 <= data.len() {
        if i + 4 <= data.len()
            && data[i] == 0
            && data[i + 1] == 0
            && data[i + 2] == 0
            && data[i + 3] == 1
        {
            starts.push((i, i + 4));
            i += 4;
        } else if data[i] == 0 && data[i + 1] == 0 && data[i + 2] == 1 {
            starts.push((i, i + 3));
            i += 3;
        } else {
            i += 1;
        }
    }
    let mut out = Vec::with_capacity(starts.len());
    for (idx, &(_, body_start)) in starts.iter().enumerate() {
        let body_end = starts
            .get(idx + 1)
            .map_or(data.len(), |&(next_sc, _)| next_sc);
        if body_start < body_end {
            out.push(&data[body_start..body_end]);
        }
    }
    out
}
