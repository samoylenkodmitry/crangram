//! One selected conference endpoint. Each advertised simulcast source has its
//! own sequence space. Only complete, authenticated pictures reach the caller.

use super::{
    GroupRtx, IncomingVideoRtp, OrderedVideoPacket, RtpMarker, RtpPacket, TgCallsError,
    VideoAccessUnit, VideoRtpReorderer, VideoRxCodec, build_rtcp_nack, build_rtcp_pli,
    build_rtcp_remb, build_rtcp_rr,
    group_voice::MEDIA_CHANNEL,
    incoming_video::Pictures,
    session::{PLI_MIN_INTERVAL_MS, RR_REMB_INTERVAL_MS},
};
use crate::conference::Conference;

/// Supported conference video formats from a single join answer.
#[derive(Clone, Default)]
pub struct GroupVideoFormats {
    /// Primary video and associated recovery formats.
    pub payloads: Vec<GroupVideoPayload>,
    /// Negotiated RFC 5285 video orientation extension, if present.
    pub orientation: Option<u8>,
}

/// A negotiated primary video payload and its optional RTX mapping.
#[derive(Clone, Copy)]
pub struct GroupVideoPayload {
    /// Codec of the primary stream and its RTX packets.
    pub codec: VideoRxCodec,
    /// Dynamic RTP payload type.
    pub primary: u8,
    /// RFC 4588 repair payload associated with this primary type.
    pub repair: Option<GroupRtx>,
}

impl GroupVideoFormats {
    pub(super) fn accepts(&self, pt: u8) -> bool {
        self.payloads
            .iter()
            .any(|p| p.primary == pt || p.repair.is_some_and(|r| r.payload_type == pt))
    }
}

/// SSRC assignment from Telegram's participant video source groups.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GroupVideoSource {
    /// SSRC of one camera or presentation layer.
    pub primary: u32,
    /// Paired repair SSRC from the FID group.
    pub repair: Option<u32>,
}

#[derive(Default)]
struct Track {
    order: VideoRtpReorderer,
    pictures: Pictures,
    waiting: bool,
    last_request: Option<u64>,
    last_report: Option<u64>,
    updated: bool,
    nack: bool,
}

struct Layer {
    source: GroupVideoSource,
    track: Option<Box<Track>>,
}

/// Video reception state scoped to a single sender in one verified conference.
pub struct GroupVideoReceiver {
    user: i64,
    formats: GroupVideoFormats,
    layers: Vec<Layer>,
    active: Option<u32>,
}

impl GroupVideoReceiver {
    pub(super) fn new(
        user: i64,
        sources: Vec<GroupVideoSource>,
        formats: GroupVideoFormats,
    ) -> Option<Self> {
        let mut ids = std::collections::BTreeSet::new();
        if user <= 0
            || formats.payloads.is_empty()
            || sources.is_empty()
            || sources.iter().any(|s| {
                s.primary == 0
                    || !ids.insert(s.primary)
                    || s.repair.is_some_and(|id| id == 0 || !ids.insert(id))
            })
        {
            return None;
        }
        Some(Self {
            user,
            formats,
            layers: sources
                .into_iter()
                .map(|source| Layer {
                    source,
                    track: None,
                })
                .collect(),
            active: None,
        })
    }

    /// True for primary or repair sources announced for this endpoint.
    #[must_use]
    pub fn owns_source(&self, ssrc: u32) -> bool {
        self.layers
            .iter()
            .any(|layer| layer.source.primary == ssrc || layer.source.repair == Some(ssrc))
    }

    /// Returns the codecs available on this negotiated endpoint.
    pub fn codecs(&self) -> impl Iterator<Item = VideoRxCodec> + '_ {
        self.formats.payloads.iter().map(|p| p.codec)
    }

    /// Queue a packet from the SRTP transport. A paired RTX packet carries the
    /// original sequence number in its first two payload bytes.
    pub fn receive(
        &mut self,
        crypto: &mut Conference,
        packet: RtpPacket<'_>,
        now_ms: u64,
        mut deliver: impl FnMut(&VideoAccessUnit) -> bool,
    ) {
        let Some(layer) = self
            .layers
            .iter_mut()
            .find(|l| l.source.primary == packet.ssrc || l.source.repair == Some(packet.ssrc))
        else {
            return;
        };
        let repair = layer.source.repair == Some(packet.ssrc);
        let Some(format) = self.formats.payloads.iter().find(|p| {
            if repair {
                p.repair
                    .is_some_and(|r| r.payload_type == packet.payload_type)
            } else {
                p.primary == packet.payload_type
            }
        }) else {
            return;
        };
        let (seq, payload) = if repair {
            let [hi, lo, rest @ ..] = packet.payload else {
                return;
            };
            (u16::from_be_bytes([*hi, *lo]), rest)
        } else {
            (packet.seq, packet.payload)
        };
        let track = layer.track.get_or_insert_with(|| {
            Box::new(Track {
                waiting: true,
                ..Track::default()
            })
        });
        track.updated = true;
        track.nack = format.repair.is_some() && layer.source.repair.is_some();
        let packets = track.order.push(IncomingVideoRtp {
            codec: format.codec,
            seq,
            timestamp: packet.timestamp,
            marker: if packet.marker {
                RtpMarker::Set
            } else {
                RtpMarker::Clear
            },
            rotation_deg: self
                .formats
                .orientation
                .and_then(|id| packet.cvo_rotation_deg(id))
                .unwrap_or_default(),
            now_ms,
            payload,
        });
        for packet in packets {
            if let Some(unit) = track.picture(crypto, self.user, packet, now_ms) {
                track.present(layer.source.primary, &mut self.active, unit, &mut deliver);
            }
        }
    }

    /// Earliest pending packet gap. No deadline exists on a continuous stream.
    #[must_use]
    pub fn gap_deadline(&self) -> Option<u64> {
        self.layers
            .iter()
            .filter_map(|l| l.track.as_ref()?.order.gap_deadline())
            .min()
    }

    /// Release packets after a missing fragment's reorder window ends.
    pub fn advance(
        &mut self,
        crypto: &mut Conference,
        now_ms: u64,
        mut deliver: impl FnMut(&VideoAccessUnit) -> bool,
    ) {
        for layer in &mut self.layers {
            let Some(track) = &mut layer.track else {
                continue;
            };
            if track.order.gap_deadline().is_some_and(|at| at <= now_ms) {
                track.updated = true;
                for packet in track.order.poll(now_ms) {
                    if let Some(unit) = track.picture(crypto, self.user, packet, now_ms) {
                        track.present(layer.source.primary, &mut self.active, unit, &mut deliver);
                    }
                }
            }
        }
    }

    pub(super) fn feedback(
        &mut self,
        local: u32,
        now_ms: u64,
        mut send: impl FnMut(&[u8]) -> Result<(), TgCallsError>,
    ) -> Result<(), TgCallsError> {
        for layer in &mut self.layers {
            let Some(track) = &mut layer.track else {
                continue;
            };
            if !std::mem::take(&mut track.updated) {
                continue;
            }
            let source = layer.source.primary;
            let missing = track.order.take_nacks();
            if track.nack && !missing.is_empty() {
                send(&build_rtcp_nack(local, source, &missing))?;
            }
            if track.waiting
                && track
                    .last_request
                    .is_none_or(|at| now_ms.saturating_sub(at) >= PLI_MIN_INTERVAL_MS)
            {
                send(&build_rtcp_pli(local, source))?;
                track.last_request = Some(now_ms);
            }
            if track
                .last_report
                .is_none_or(|at| now_ms.saturating_sub(at) >= RR_REMB_INTERVAL_MS)
                && let Some(report) = track.order.take_report()
            {
                send(&build_rtcp_rr(local, source, report))?;
                send(&build_rtcp_remb(local, source, report.remb_bitrate_bps))?;
                track.last_report = Some(now_ms);
            }
        }
        Ok(())
    }
}

impl Track {
    fn picture(
        &mut self,
        crypto: &mut Conference,
        user: i64,
        packet: OrderedVideoPacket,
        now_ms: u64,
    ) -> Option<VideoAccessUnit> {
        let unit = self.pictures.push(&packet);
        if self.pictures.take_request() {
            self.waiting = true;
        }
        let mut unit = unit?;
        let Ok((clear, prefix)) = crypto.open(user, MEDIA_CHANNEL, &unit.data, now_ms) else {
            self.waiting = true;
            return None;
        };
        let valid = match unit.codec {
            VideoRxCodec::H264 => prefix > 0 && clear.starts_with(&[0, 0, 0, 1]),
            VideoRxCodec::Vp8 => {
                prefix == (if unit.is_keyframe { 10 } else { 1 })
                    && super::vp8::keyframe(&clear) == Some(unit.is_keyframe)
            }
            VideoRxCodec::Vp9 => false,
        };
        if !valid || prefix >= clear.len() {
            self.waiting = true;
            return None;
        }
        unit.data = clear;
        Some(unit)
    }

    fn present(
        &mut self,
        source: u32,
        active: &mut Option<u32>,
        unit: VideoAccessUnit,
        deliver: &mut impl FnMut(&VideoAccessUnit) -> bool,
    ) {
        if (self.waiting || *active != Some(source)) && !unit.is_keyframe {
            self.waiting = true;
            return;
        }
        *active = Some(source);
        self.waiting = !deliver(&unit);
    }
}
