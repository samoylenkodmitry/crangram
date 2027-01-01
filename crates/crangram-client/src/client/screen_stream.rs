//! A visit subscribes before it opens the OS prompt. A later visit cannot
//! accidentally read a cached frame, even if the stream restarts at sequence zero.
use std::sync::Arc;

use coroflow::{Capacity, Receiver, Sender, channel};
use cranpose_services::{
    ScreenCaptureConfig, ScreenCaptureState, ScreenFrame, ScreenFrameObserver,
    observe_screen_frames, screen_capture_state, start_screen_capture_stream,
    stop_screen_capture_stream,
};

use crate::client::voip::{format_screen_capture_error, screen_input};

pub(super) struct ScreenStream {
    frames: Receiver<Arc<ScreenFrame>>,
    _observer: ScreenFrameObserver,
    pending: Option<Arc<ScreenFrame>>,
}

impl ScreenStream {
    pub(super) fn start(wake: &Sender<()>) -> Result<Self, String> {
        if cranpose_services::is_screen_capture_protected() {
            return Err("Close protected content before sharing the screen.".into());
        }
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
            fps: super::voip::VIDEO_TX_FPS,
            capture_audio: false,
            ..ScreenCaptureConfig::default()
        })
        .map_err(|error| format_screen_capture_error(&error))?;
        Ok(Self {
            frames,
            _observer: observer,
            pending: None,
        })
    }

    pub(super) fn has_frame(&mut self) -> bool {
        if let Ok(frame) = self.frames.try_recv() {
            self.pending = Some(frame);
        }
        self.pending.is_some()
    }

    pub(super) fn next(&mut self) -> Option<cranpose_services::CameraFrame> {
        if !self.has_frame() {
            return None;
        }
        let frame = self.pending.take()?;
        (screen_capture_state() == ScreenCaptureState::Streaming
            && !cranpose_services::is_screen_capture_protected())
        .then(|| screen_input(frame))
    }
}

impl Drop for ScreenStream {
    fn drop(&mut self) {
        if matches!(
            screen_capture_state(),
            ScreenCaptureState::Streaming | ScreenCaptureState::RequestingPermission
        ) {
            let _ = stop_screen_capture_stream();
        }
    }
}
