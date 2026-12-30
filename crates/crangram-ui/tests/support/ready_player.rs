//! A backend that signals readiness through Cranpose when the media opens.
use std::{sync::Arc, time::Duration};

use cranpose_services::{
    AudioRole, LoadControl, MediaItem, PlaybackParameters, PlayerBackend, PlayerBackendFactory,
    PlayerError, PlayerSink, PlayerState, TrackSelectionParameters, set_platform_player_factory,
};
struct Factory;
struct Output(PlayerSink);

impl PlayerBackendFactory for Factory {
    fn create(
        &self,
        sink: PlayerSink,
        _: LoadControl,
        _: AudioRole,
    ) -> Result<Arc<dyn PlayerBackend>, PlayerError> {
        Ok(Arc::new(Output(sink)))
    }
}

impl PlayerBackend for Output {
    fn open(&self, _: &MediaItem, _: Duration) {
        self.0.set_playback_state(PlayerState::Ready);
    }
    fn play(&self) {}
    fn pause(&self) {}
    fn stop(&self) {}
    fn seek_to(&self, position: Duration) {
        self.0.set_progress(position, position);
    }
    fn set_volume(&self, _: f32) {}
    fn set_playback_parameters(&self, _: PlaybackParameters) {}
    fn set_track_selection(&self, _: &TrackSelectionParameters) {}
    fn release(&self) {}
}

pub(super) fn install() {
    set_platform_player_factory(Arc::new(Factory));
}
