//! The platform prompt and every captured frame belong to this one link.
use std::{sync::Arc, time::Duration};

use coroflow::{Capacity, Receiver, Sender, channel};
use crangram_voip::tgcalls::{GroupAnswer, GroupCallOffer, GroupPrivacy, GroupTransport};
use cranpose_services::{
    ScreenCaptureConfig, ScreenCaptureState, ScreenFrame, ScreenFrameObserver,
    observe_screen_frames, screen_capture_state, start_screen_capture_stream,
    stop_screen_capture_stream,
};

use super::super::{route::Route, video};
use crate::client::voip::{format_screen_capture_error, screen_input};

struct Capture {
    frames: Receiver<Arc<ScreenFrame>>,
    _observer: ScreenFrameObserver,
    video: video::Sender,
}

impl Capture {
    fn start(wake: &Sender<()>) -> Result<Self, String> {
        if screen_capture_state() != ScreenCaptureState::Idle {
            return Err("Another screen capture is in use.".into());
        }
        let (tx, frames) = channel(Capacity::Conflated);
        let signal = wake.clone();
        let observer = observe_screen_frames(move |frame| {
            if tx.try_send(frame).is_ok() {
                let _ = signal.try_send(());
            }
        });
        start_screen_capture_stream(ScreenCaptureConfig {
            capture_audio: false,
            ..ScreenCaptureConfig::default()
        })
        .map_err(|error| format_screen_capture_error(&error))?;
        Ok(Self {
            frames,
            _observer: observer,
            video: video::Sender::new(),
        })
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        if matches!(
            screen_capture_state(),
            ScreenCaptureState::Streaming | ScreenCaptureState::RequestingPermission
        ) {
            let _ = stop_screen_capture_stream();
        }
    }
}

pub(super) struct Stream {
    route: Route,
    media: GroupTransport,
    capture: Option<Capture>,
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
                self.capture = Some(Capture::start(wake)?);
            }
            let ms = now / 1_000_000;
            if self.sent {
                self.media.recover_camera(ms).map_err(|e| e.to_string())?;
            }
            if let Some(capture) = &mut self.capture
                && let Ok(frame) = capture.frames.try_recv()
                && screen_capture_state() == ScreenCaptureState::Streaming
            {
                queued =
                    capture
                        .video
                        .encode(&mut self.media, privacy, &screen_input(frame), ms)?;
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
