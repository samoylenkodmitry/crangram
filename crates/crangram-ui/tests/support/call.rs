use crangram_client::{CallAudioRoute, CallNetworkHandoffState, VoipCallView};
use crangram_voip::protocol::{CallId, CallMedia, CallState};

pub(super) fn incoming() -> VoipCallView {
    VoipCallView {
        visit: 1,
        held: false,
        call_id: Some(CallId(1)),
        peer_name: "Caller".into(),
        peer_user_id: 1,
        state: CallState::IncomingRinging,
        media: CallMedia::Audio,
        duration_secs: 0,
        rtt_ms: 0.0,
        loss_rate: 0.0,
        jitter_ms: 0.0,
        bitrate_bps: 0,
        mic_level: 0.0,
        muted: false,
        speaker: false,
        peer_muted: false,
        local_video_active: false,
        local_screen_share_active: false,
        peer_video_active: false,
        peer_video_rotation_deg: 0,
        remote_video: None,
        emojis: None,
        active_endpoint: None,
        audio_route: CallAudioRoute::Earpiece,
        handoff_state: CallNetworkHandoffState::Stable,
        handoff_count: 0,
        end_reason: None,
    }
}
