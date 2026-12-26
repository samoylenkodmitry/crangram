//! RFC 6184 H.264 / RFC 9628 VP9 RTP packetization, depacketization, and RTCP PLI for WebRTC video calls.

use super::RtpMarker;

const ANNEX_B_START_CODE: [u8; 4] = [0x00, 0x00, 0x00, 0x01];
const MAX_FU_A_PAYLOAD: usize = 1_160;
const MAX_ACCESS_UNIT_BYTES: usize = 512 * 1024;
const NAL_TYPE_STAP_A: u8 = 24;
const NAL_TYPE_FU_A: u8 = 28;
const NAL_TYPE_IDR: u8 = 5;
const NAL_TYPE_SPS: u8 = 7;
const NAL_TYPE_PPS: u8 = 8;

/// Video codec carried inside a reassembled [`VideoAccessUnit`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VideoRxCodec {
    /// H.264 (AVC) Annex-B byte stream (`00 00 00 01 <NAL> ...`).
    H264,
    /// VP9 raw coded frame or superframe.
    Vp9,
}

/// Reassembled video access unit received over RTP (`H.264` Annex-B or `VP9` frame).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VideoAccessUnit {
    /// Video codec of `data`.
    pub codec: VideoRxCodec,
    /// 90 kHz RTP presentation timestamp.
    pub rtp_timestamp: u32,
    /// `true` when this access unit carries a random-access keyframe.
    pub is_keyframe: bool,
    /// Encoded frame bytes (`00 00 00 01 <NAL> ...` for H.264, raw VP9 frame for VP9).
    pub data: Vec<u8>,
}

/// Reassembles RFC 6184 H.264 RTP payloads (`Single NAL`, `STAP-A`, `FU-A`) into Annex-B frames.
#[derive(Debug, Default)]
pub struct H264Depacketizer {
    current_ts: Option<u32>,
    last_seq: Option<u16>,
    au_buf: Vec<u8>,
    au_keyframe: bool,
    fu_buf: Vec<u8>,
    fu_active: bool,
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
        payload: &[u8],
    ) -> Option<VideoAccessUnit> {
        if payload.is_empty() {
            return None;
        }
        let mut completed = None;
        if let Some(prev_seq) = self.last_seq
            && seq != prev_seq.wrapping_add(1)
        {
            self.packet_loss_seen = true;
            self.fu_active = false;
            self.fu_buf.clear();
        }
        self.last_seq = Some(seq);

        if let Some(cur_ts) = self.current_ts
            && cur_ts != timestamp
        {
            completed = self.flush_access_unit(cur_ts);
        }
        self.current_ts = Some(timestamp);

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
                        self.packet_loss_seen = true;
                    }
                } else {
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
        self.fu_active = false;
        self.fu_buf.clear();
        if self.au_buf.is_empty() {
            self.au_keyframe = false;
            return None;
        }
        let data = core::mem::take(&mut self.au_buf);
        let is_keyframe = core::mem::take(&mut self.au_keyframe);
        Some(VideoAccessUnit {
            codec: VideoRxCodec::H264,
            rtp_timestamp: ts,
            is_keyframe,
            data,
        })
    }
}

/// Reassembles RFC 9628 VP9 RTP payloads into complete VP9 frames.
#[derive(Debug, Default)]
pub struct Vp9Depacketizer {
    last_seq: Option<u16>,
    active_ts: Option<u32>,
    frame_buf: Vec<u8>,
    frame_keyframe: bool,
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
        payload: &[u8],
    ) -> Option<VideoAccessUnit> {
        let (header_len, is_start, is_end, is_keyframe) = parse_vp9_descriptor(payload)?;
        let frag = &payload[header_len..];
        if let Some(prev_seq) = self.last_seq
            && seq != prev_seq.wrapping_add(1)
        {
            self.packet_loss_seen = true;
            if !is_start {
                self.reset_frame();
            }
        }
        self.last_seq = Some(seq);

        if is_start {
            self.reset_frame();
            self.active_ts = Some(timestamp);
            self.frame_keyframe = is_keyframe;
        } else if self.active_ts != Some(timestamp) {
            self.packet_loss_seen = true;
            self.reset_frame();
            return None;
        }

        if self.frame_buf.len() + frag.len() > MAX_ACCESS_UNIT_BYTES {
            self.packet_loss_seen = true;
            self.reset_frame();
            return None;
        }
        self.frame_buf.extend_from_slice(frag);

        if (is_end || marker == RtpMarker::Set) && !self.frame_buf.is_empty() {
            let data = core::mem::take(&mut self.frame_buf);
            let keyframe = core::mem::take(&mut self.frame_keyframe);
            self.active_ts = None;
            return Some(VideoAccessUnit {
                codec: VideoRxCodec::Vp9,
                rtp_timestamp: timestamp,
                is_keyframe: keyframe,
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
    pkt[2..4].copy_from_slice(&2u16.to_be_bytes()); // length in 32-bit words minus 1
    pkt[4..8].copy_from_slice(&sender_ssrc.to_be_bytes());
    pkt[8..12].copy_from_slice(&media_ssrc.to_be_bytes());
    pkt
}

fn split_annex_b_nals(data: &[u8]) -> Vec<&[u8]> {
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
