//! A camera and a screen each have their own encoder and RTP clock.
use crangram_voip::tgcalls::{GroupPrivacy, GroupTransport, H264_CLOCK_RATE};
use cranpose_services::{CameraFrame, KeyframeRequest};

use crate::client::voip::CallVideoPipeline;

pub(super) struct Sender {
    encoder: CallVideoPipeline,
    origin: Option<u32>,
}

impl Sender {
    pub(super) fn new() -> Self {
        Self {
            encoder: CallVideoPipeline::new(),
            origin: None,
        }
    }

    pub(super) fn encode(
        &mut self,
        transport: &mut GroupTransport,
        mut privacy: GroupPrivacy<'_>,
        frame: &CameraFrame,
        now_ms: u64,
    ) -> Result<bool, String> {
        let (force, bitrate) = transport.camera_feedback();
        let keyframe = if force || self.origin.is_none() {
            KeyframeRequest::Force
        } else {
            KeyframeRequest::Auto
        };
        let origin = *self
            .origin
            .get_or_insert_with(|| (now_ms.wrapping_mul(u64::from(H264_CLOCK_RATE) / 1000)) as u32);
        let mut result = Ok(false);
        self.encoder
            .encode_tx(frame, now_ms, keyframe, bitrate, |bytes, stamp| {
                if let Ok(sent) = &mut result {
                    let mode = match &mut privacy {
                        GroupPrivacy::Room => GroupPrivacy::Room,
                        GroupPrivacy::Conference(keys) => GroupPrivacy::Conference(keys),
                    };
                    match transport.send_video(mode, bytes, origin.wrapping_add(stamp), now_ms) {
                        Ok(queued) => *sent |= queued,
                        Err(error) => result = Err(error.to_string()),
                    }
                }
            });
        result
    }
}
