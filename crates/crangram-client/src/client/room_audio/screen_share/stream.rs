//! The presentation connection and the encoder are independent of room audio.
use std::time::Duration;

use coroflow::Sender;
use crangram_voip::tgcalls::{GroupAnswer, GroupCallOffer, GroupPrivacy, GroupTransport};

use super::super::{route::Route, video};
use crate::client::screen_stream::ScreenStream;

pub(super) struct Stream {
    route: Route,
    media: GroupTransport,
    capture: Option<ScreenStream>,
    video: video::Sender,
    pub(super) sent: bool,
}

impl Stream {
    pub(super) fn open(
        offer: GroupCallOffer,
        answer: GroupAnswer,
        wake: &Sender<()>,
    ) -> Result<Self, String> {
        let (route, media) = Route::open(offer, answer, wake)?;
        if !media.camera_supported() {
            return Err("Telegram did not offer a compatible H.264 presentation.".into());
        }
        Ok(Self {
            route,
            media,
            capture: None,
            video: video::Sender::new(),
            sent: false,
        })
    }

    pub(super) fn capturing(&self) -> bool {
        self.capture.is_some()
    }

    pub(super) fn remaining(&mut self, now: u64) -> Option<Duration> {
        self.media.remaining(now)
    }

    pub(super) fn advance(
        &mut self,
        wake: &Sender<()>,
        privacy: GroupPrivacy<'_>,
        now: u64,
    ) -> Result<(), String> {
        self.media.advance(now).map_err(|e| e.to_string())?;
        while let Some((remote, bytes)) = self.route.read()? {
            self.media
                .receive(remote, bytes, now)
                .map_err(|e| e.to_string())?;
        }
        let mut queued = false;
        if self.media.ready() {
            if self.capture.is_none() {
                self.capture = Some(ScreenStream::start(wake)?);
            }
            let ms = now / 1_000_000;
            if self.sent {
                self.media.recover_camera(ms).map_err(|e| e.to_string())?;
            }
            if let Some(frame) = self.capture.as_mut().and_then(ScreenStream::next) {
                queued = self.video.encode(&mut self.media, privacy, &frame, ms)?;
            }
        } else if self.capture.is_some() {
            return Err("The screen share connection closed.".into());
        }
        if self.route.flush(&mut self.media)? && queued {
            self.sent = true;
        }
        Ok(())
    }
}
