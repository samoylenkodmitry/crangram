//! Encrypted 1:1 VoIP signaling, media pumping, IPv6 fallback, and ended-state holdback.

use core::{
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    time::Duration,
};

use crangram_tl::{
    TlDeserialize,
    api::{enums, functions, types},
};
use crangram_voip::{
    audio::FRAME_SAMPLES_20MS,
    protocol::{
        CallAction, CallEndReason, CallEndpoint, CallMedia, CallRole, CallState, DhParams,
        EndpointKind, OutboundDatagram, VOIP_MAX_LAYER, VOIP_MIN_LAYER, VoipCallSession,
    },
    tgcalls::{
        BaselineH264Encoder, TgCallsConfig, TgCallsOutput, TgCallsSession, VideoAccessUnit,
        VideoRxCodec, WebRtcIceServer,
    },
};
use cranpose_services::{
    AccessUnit, CallMuteState, CallUiDescriptor, CallUiEndReason, CallUiEvent, CallUiMedia,
    CameraError, CameraFrame, CameraState, DecodeOrder, DecodedFrames, DecoderConfig,
    DecoderOutput, EncodeFrame, EncoderConfig, EncoderError, EncoderInputFormat, FrameFormat,
    KeyframeRequest, LensFacing, ScreenCaptureError, UdpSocketHandle, VideoCodec, VideoDecoder,
    VideoEncoder, VideoRotation, acquire_background_work, camera, camera_lenses, camera_state,
    fill_random, latest_camera_frame, report_call_connected, report_call_ended,
    report_incoming_call, report_outgoing_call, set_call_ui_muted, sockets, start_camera,
    stop_camera, unix_time_ms,
};
use zeroize::Zeroize;

use super::{ActiveCall, PendingRpc, TelegramClient, call_history, random_i32, secret, sync};
use crate::{
    CallAudioRoute, CallNetworkHandoffState, DirtySlices, PendingCallFeedback, ScreenShareAction,
    ScreenShareState,
    audio_bridge::AudioMode,
    model::ChatId,
    updates::{UserRecord, extract_call_endpoints, extract_discard_reason, extract_webrtc_servers},
};

const CALL_AUDIO_TARGET_BUFFER: usize = FRAME_SAMPLES_20MS * 5;
const MAX_UDP_READS_PER_TICK: usize = 256;
const CALL_ENDED_DISPLAY_MS: u64 = 2_500;
pub(super) const VIDEO_TX_FPS: u32 = 30;
const VIDEO_TX_INTERVAL_MS: u64 = 1000 / VIDEO_TX_FPS as u64;
const VIDEO_TX_MAX_EDGE: u32 = 720;
const VIDEO_TX_DEFAULT_BITRATE_BPS: u32 = 1_000_000;
const VIDEO_TX_BITRATE_STEP_BPS: u32 = 64_000;
const VIDEO_TX_FALLBACK_RTP_STEP_90KHZ: u32 = 3_000;

pub(crate) struct CallVideoPipeline {
    decoder: Option<VideoDecoder>,
    decoder_codec: Option<VideoCodec>,
    remote_frames: Option<DecodedFrames>,
    rx_pts_us: u64,
    last_rx_rtp_ts: Option<u32>,
    rx_submitted: u64,
    encoder: Option<(VideoEncoder, u32, u32)>,
    encoder_unavailable: bool,
    tx_nv12_buf: Vec<u8>,
    tx_bitrate_bps: u32,
    fallback_h264: BaselineH264Encoder,
    tx_start_ms: Option<u64>,
    tx_rtp_ts: u32,
}

pub(super) fn decoder_codec(codec: VideoRxCodec) -> VideoCodec {
    match codec {
        VideoRxCodec::H264 => VideoCodec::H264,
        VideoRxCodec::Vp8 => VideoCodec::Vp8,
        VideoRxCodec::Vp9 => VideoCodec::Vp9,
    }
}

impl CallVideoPipeline {
    pub(crate) fn new() -> Self {
        Self {
            decoder: None,
            decoder_codec: None,
            remote_frames: None,
            rx_pts_us: 0,
            last_rx_rtp_ts: None,
            rx_submitted: 0,
            encoder: None,
            encoder_unavailable: false,
            tx_nv12_buf: Vec::new(),
            tx_bitrate_bps: VIDEO_TX_DEFAULT_BITRATE_BPS,
            fallback_h264: BaselineH264Encoder::new(),
            tx_start_ms: None,
            tx_rtp_ts: 0,
        }
    }

    pub(crate) fn remote_frames(&self) -> Option<&DecodedFrames> {
        self.remote_frames.as_ref()
    }

    pub(crate) fn ensure_decoder(&mut self, codec: VideoCodec) {
        if self.decoder.is_none() {
            open_call_video_decoder(
                &mut self.decoder,
                &mut self.decoder_codec,
                &mut self.remote_frames,
                codec,
            );
        }
    }

    pub(crate) fn reset(&mut self) {
        self.decoder = None;
        self.decoder_codec = None;
        self.remote_frames = None;
        self.clear_source();
        self.tx_start_ms = None;
        self.last_rx_rtp_ts = None;
    }

    // Never forward a delayed frame from the old input on a source switch.
    fn clear_source(&mut self) {
        self.encoder = None;
        self.encoder_unavailable = false;
        self.tx_nv12_buf = Vec::new();
        self.fallback_h264 = BaselineH264Encoder::new();
    }

    pub(crate) fn submit_rx(
        &mut self,
        tg: &mut TgCallsSession,
        au: &VideoAccessUnit,
        now_ms: u64,
    ) -> bool {
        let (reopened, accepted) = self.decode_rx(au);
        if !accepted {
            tg.request_keyframe(now_ms);
        }
        reopened
    }

    // Report decoder replacement separately from the need for a new keyframe.
    pub(super) fn decode_rx(&mut self, au: &VideoAccessUnit) -> (bool, bool) {
        let target_codec = decoder_codec(au.codec);
        let mut reopened = false;
        if self.decoder_codec != Some(target_codec) {
            if !au.is_keyframe {
                return (false, false);
            }
            // A failed switch must never feed new bytes to the old decoder.
            self.decoder = None;
            self.decoder_codec = None;
            self.remote_frames = None;
            self.rx_submitted = 0;
            self.rx_pts_us = 0;
            self.last_rx_rtp_ts = None;
            open_call_video_decoder(
                &mut self.decoder,
                &mut self.decoder_codec,
                &mut self.remote_frames,
                target_codec,
            );
            reopened = true;
        }
        let Some(ref mut decoder) = self.decoder else {
            return (reopened, false);
        };
        let rot = VideoRotation::from_degrees(au.rotation_deg).unwrap_or(VideoRotation::Degrees0);
        decoder.set_rotation(rot);
        if self.rx_submitted == 0 && !au.is_keyframe {
            return (reopened, false);
        }
        let delta_90khz = match self.last_rx_rtp_ts {
            Some(prev) => {
                let diff = au.rtp_timestamp.wrapping_sub(prev);
                if diff == 0 || diff > 180_000 {
                    3_000
                } else {
                    diff
                }
            }
            None => 3_000,
        };
        self.last_rx_rtp_ts = Some(au.rtp_timestamp);
        self.rx_pts_us = self
            .rx_pts_us
            .saturating_add(u64::from(delta_90khz) * 1_000 / 90);
        let unit = AccessUnit {
            data: &au.data,
            timestamp: Duration::from_micros(self.rx_pts_us),
            metadata: u64::from(rot.degrees()),
        };
        match decoder.submit(unit) {
            Ok(()) => {
                self.rx_submitted += 1;
                if self.rx_submitted == 1 {
                    log::info!(
                        "call video decoder submitted first {:?} frame ({} bytes, keyframe={}, rot={})",
                        target_codec,
                        au.data.len(),
                        au.is_keyframe,
                        rot.degrees()
                    );
                }
            }
            Err(cranpose_services::DecoderError::NeedsKeyframe) => return (reopened, false),
            Err(err) => {
                log::debug!("call video decoder submit skipped: {err}");
                return (reopened, false);
            }
        }
        (reopened, true)
    }

    pub(crate) fn send_tx(
        &mut self,
        tg: &mut TgCallsSession,
        cam_frame: &CameraFrame,
        now_ms: u64,
    ) -> bool {
        let keyframe = if tg.take_tx_keyframe_requested() {
            KeyframeRequest::Force
        } else {
            KeyframeRequest::Auto
        };
        let bitrate = tg.tx_target_bitrate_bps();
        let mut sent = false;
        self.encode_tx(
            cam_frame,
            now_ms,
            keyframe,
            bitrate,
            |bytes, timestamp| match tg.push_video_annex_b(bytes, timestamp, now_ms) {
                Ok(queued) => sent |= queued,
                Err(err) => log::debug!("tgcalls video push failed: {err}"),
            },
        );
        sent
    }

    pub(super) fn encode_tx(
        &mut self,
        cam_frame: &CameraFrame,
        now_ms: u64,
        keyframe: KeyframeRequest,
        target_bps: u32,
        mut send: impl FnMut(&[u8], u32),
    ) {
        let start_ms = *self.tx_start_ms.get_or_insert(now_ms);
        let elapsed_ms = now_ms.saturating_sub(start_ms);

        if !self.encoder_unavailable
            && let Some((tw, th)) = prepare_tx_nv12(cam_frame, &mut self.tx_nv12_buf)
        {
            let needs_open = !matches!(self.encoder, Some((_, w, h)) if w == tw && h == th);
            if needs_open {
                self.tx_bitrate_bps = target_bps;
                let cfg = EncoderConfig::new(VideoCodec::H264, tw, th)
                    .with_fps(VIDEO_TX_FPS)
                    .with_bitrate_bps(target_bps)
                    .with_keyframe_interval(60);
                match VideoEncoder::new(cfg) {
                    Ok(enc) => {
                        log::info!(
                            "call hardware H.264 encoder opened ({tw}x{th} @ {target_bps} bps)"
                        );
                        self.encoder = Some((enc, tw, th));
                    }
                    Err(EncoderError::Unavailable) => {
                        log::info!("hardware H.264 encoder unavailable; using fallback encoder");
                        self.encoder_unavailable = true;
                        self.encoder = None;
                    }
                    Err(err) => {
                        log::warn!("call hardware H.264 encoder init failed: {err}");
                        self.encoder = None;
                    }
                }
            }
            if let Some((ref mut enc, _, _)) = self.encoder {
                if target_bps.abs_diff(self.tx_bitrate_bps) >= VIDEO_TX_BITRATE_STEP_BPS
                    && enc.set_bitrate(target_bps).is_ok()
                {
                    self.tx_bitrate_bps = target_bps;
                }
                let frame = EncodeFrame {
                    width: tw,
                    height: th,
                    format: EncoderInputFormat::Nv12,
                    data: &self.tx_nv12_buf,
                    timestamp: Duration::from_millis(elapsed_ms),
                    keyframe,
                };
                match enc.encode(frame) {
                    Ok(units) => {
                        for unit in units {
                            if unit.data.is_empty() {
                                continue;
                            }
                            let rtp_ts =
                                (unit.timestamp.as_millis() as u64).wrapping_mul(90) as u32;
                            self.tx_rtp_ts = rtp_ts;
                            send(&unit.data, rtp_ts);
                        }
                        return;
                    }
                    Err(err) => {
                        log::warn!("call hardware H.264 encode failed, reopening: {err}");
                        self.encoder = None;
                    }
                }
            }
        }

        let upright = cam_frame.upright_rgba8();
        let annex_b = self
            .fallback_h264
            .encode_rgba(&upright.rgba, upright.width, upright.height);
        if !annex_b.is_empty() {
            let rtp_ts = if elapsed_ms > 0 {
                elapsed_ms.wrapping_mul(90) as u32
            } else {
                self.tx_rtp_ts
                    .wrapping_add(VIDEO_TX_FALLBACK_RTP_STEP_90KHZ)
            };
            self.tx_rtp_ts = rtp_ts;
            send(&annex_b, rtp_ts);
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct CallUiState {
    duration_secs: u32,
    state: CallState,
    emojis: Option<[&'static str; 4]>,
    muted: bool,
    peer_muted: bool,
    local_video_active: bool,
    screen_share_active: bool,
    can_send_video: bool,
    peer_video_active: bool,
    peer_video_rotation: i32,
    active_endpoint: Option<EndpointKind>,
}

fn take_call_audio(c: &mut TelegramClient) {
    super::messaging::interrupt_for_call(c);
    if c.group_call.broadcast.is_some() {
        super::broadcast::cancel(c);
        c.mark_dirty_slices(DirtySlices::CALL);
    }
}

pub(crate) fn handle_start_call(
    c: &mut TelegramClient,
    user_id: i64,
    access_hash: i64,
    peer_name: String,
    media: CallMedia,
) {
    if c.active_call.is_some() && c.call_ended_at_ms.is_none() {
        return;
    }
    if c.call_ended_at_ms.is_some() {
        clear_call(c);
    }
    let resolved_hash = if access_hash != 0 {
        access_hash
    } else {
        c.users.get(&user_id).map_or(0, |u| u.access_hash)
    };
    take_call_audio(c);
    c.pending_call_request = Some((user_id, resolved_hash, peer_name, media));
    c.send_rpc_tracked(&functions::phone::GetCallConfig, PendingRpc::GetCallConfig);
    secret::request_dh_config(c);
}

pub(super) fn format_camera_error(err: &CameraError) -> String {
    match err {
        CameraError::PermissionDenied => {
            "Camera permission denied — allow camera access for CranGram in system settings."
                .to_string()
        }
        CameraError::Unsupported => "No compatible camera is available on this device.".to_string(),
        CameraError::NotRunning => "Camera is not running.".to_string(),
        CameraError::Failed(msg) => format!("Camera unavailable: {msg}"),
    }
}

fn ensure_call_camera_started(call: &mut ActiveCall) -> Option<String> {
    if call.camera_started {
        return None;
    }
    if let Some(cam) = camera()
        && cam.lens().is_none()
    {
        // Query platform lenses directly because camera_lenses() stays empty before start_camera().
        let lenses = cam.lenses();
        if let Some(front) = lenses.iter().find(|lens| lens.facing == LensFacing::Front) {
            let _ = cam.use_lens(&front.id);
        } else {
            let cached = camera_lenses();
            if cached.active.is_none()
                && let Some(front) = cached
                    .lenses
                    .iter()
                    .find(|lens| lens.facing == LensFacing::Front)
            {
                let _ = cam.use_lens(&front.id);
            }
        }
    }
    match start_camera() {
        Ok(()) => {
            call.camera_started = true;
            None
        }
        Err(err) => {
            log::warn!("call camera unavailable: {err}");
            call.local_video_active = false;
            call.camera_started = false;
            if let Some(ref mut tg) = call.tgcalls {
                tg.set_local_video_active(false);
            }
            Some(format_camera_error(&err))
        }
    }
}

pub(crate) fn handle_accept_call(c: &mut TelegramClient) {
    c.send_rpc_tracked(&functions::phone::GetCallConfig, PendingRpc::GetCallConfig);
    let action_res = c.active_call.as_mut().map(|call| call.session.accept());
    match action_res {
        Some(Ok(action)) => {
            c.posted_alerts.end_call();
            take_call_audio(c);
            if let Some(ref mut call) = c.active_call
                && call.local_video_active
                && let Some(banner) = ensure_call_camera_started(call)
            {
                c.status_banner = Some(banner);
            }
            dispatch_call_action(c, action);
            c.mark_dirty();
        }
        Some(Err(err)) => {
            end_call_with_reason(
                c,
                CallEndReason::Disconnect,
                CallUiEndReason::Failed,
                Some(err.to_string()),
            );
        }
        None => {}
    }
}

pub(crate) fn handle_hangup_call(c: &mut TelegramClient) {
    // Cancel pending call setup if GetDhConfig has not returned yet.
    if c.pending_call_request.take().is_some() || c.pending_incoming_call.take().is_some() {
        c.mark_dirty();
    }
    let now_ms = unix_time_ms();
    let discard_action = c
        .active_call
        .as_mut()
        .and_then(|call| call.session.hangup(now_ms));
    if let Some(action) = discard_action {
        dispatch_call_action(c, action);
    }
    if c.active_call.is_some() {
        end_call_with_reason(c, CallEndReason::Hangup, CallUiEndReason::LocalEnded, None);
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CallUiSync {
    NotifyOs,
    FromOs,
}

// Holding a call temporarily silences the input without changing the user's choice.
fn apply_microphone(c: &mut TelegramClient, sync: CallUiSync) {
    let Some(call) = c
        .active_call
        .as_mut()
        .filter(|call| call.end_reason.is_none())
    else {
        return;
    };
    let mut muted = call.held || call.requested_mute;
    let mut failed = false;
    // The call holds the media lease from start_call_media until teardown.
    if call.bg_lease.is_some() {
        if muted {
            c.audio.stop_capture();
        } else if !c.audio.is_capturing()
            && let Err(err) = c.audio.start_capture(AudioMode::Call)
        {
            log::warn!("failed to start call capture: {err}");
            c.status_banner = Some("Microphone unavailable. Tap Unmute to try again.".into());
            call.requested_mute = true;
            muted = true;
            failed = true;
        }
    }
    call.session.set_muted(muted);
    if let Some(tg) = &mut call.tgcalls {
        tg.set_muted(muted);
    }
    if (sync == CallUiSync::NotifyOs || failed) && call.call_ui_reported {
        let _ = set_call_ui_muted(call.call_ui_id, CallMuteState::from_muted(muted));
    }
    c.mark_dirty();
}

pub(crate) fn handle_call_mute(c: &mut TelegramClient, visit: u64, state: CallMuteState) {
    let muted = state.is_muted();
    let Some(call) = c
        .active_call
        .as_mut()
        .filter(|call| call.call_ui_id == visit && call.end_reason.is_none())
    else {
        return;
    };
    if !muted && (call.held || !c.app_lock.admits_content()) {
        return;
    }
    call.requested_mute = muted;
    apply_microphone(c, CallUiSync::NotifyOs);
}

pub(crate) fn handle_toggle_call_mute(c: &mut TelegramClient) {
    if let Some(call) = &c.active_call {
        let (visit, muted) = (call.call_ui_id, call.requested_mute);
        handle_call_mute(c, visit, CallMuteState::from_muted(!muted));
    }
}

pub(crate) fn handle_call_ui_event(c: &mut TelegramClient, event: CallUiEvent) {
    let event_call_id = match event {
        CallUiEvent::Answer(id)
        | CallUiEvent::Decline(id)
        | CallUiEvent::End(id)
        | CallUiEvent::SetMuted { call_id: id, .. }
        | CallUiEvent::SetHeld { call_id: id, .. } => id,
    };
    let matches_active = c
        .active_call
        .as_ref()
        .is_some_and(|call| call.call_ui_id == event_call_id && call.end_reason.is_none());
    if !matches_active {
        return;
    }
    match event {
        CallUiEvent::Answer(_) => handle_accept_call(c),
        CallUiEvent::Decline(_) | CallUiEvent::End(_) => handle_hangup_call(c),
        CallUiEvent::SetMuted { muted, .. } => {
            if let Some(call) = &mut c.active_call {
                call.requested_mute = muted;
            }
            apply_microphone(c, CallUiSync::FromOs);
        }
        CallUiEvent::SetHeld { held, .. } => {
            if let Some(ref mut call) = c.active_call {
                call.held = held;
            }
            if held {
                stop_screen(c);
            }
            apply_microphone(c, CallUiSync::FromOs);
        }
    }
}

pub(crate) fn handle_toggle_call_speaker(c: &mut TelegramClient) {
    let Some(call) = &c.active_call else {
        return;
    };
    let next = if call.session.metrics(unix_time_ms()).speaker {
        CallAudioRoute::Earpiece
    } else {
        CallAudioRoute::Speaker
    };
    handle_set_call_audio_route(c, next);
}

fn apply_output(c: &mut TelegramClient, route: CallAudioRoute) {
    if let Some(call) = &mut c.active_call
        && call.audio_route != route
    {
        call.audio_route = route;
        call.session.set_speaker(route == CallAudioRoute::Speaker);
        c.mark_dirty_slices(DirtySlices::CALL);
    }
}

pub(super) fn output_changed(c: &mut TelegramClient) {
    use cranpose_services::MediaRouteKind;
    match cranpose_services::media_route_state()
        .active
        .map(|r| r.kind)
    {
        Some(MediaRouteKind::Bluetooth) => apply_output(c, CallAudioRoute::Bluetooth),
        Some(MediaRouteKind::Headphones) => apply_output(c, CallAudioRoute::Headset),
        Some(MediaRouteKind::LocalSpeaker) => apply_output(c, CallAudioRoute::Speaker),
        _ => apply_output(c, CallAudioRoute::Earpiece),
    }
}

pub(crate) fn handle_set_call_audio_route(c: &mut TelegramClient, route: CallAudioRoute) {
    use cranpose_services::{
        MediaRouteKind, media_route_state, select_media_route, show_media_route_picker,
    };
    if c.active_call.is_none() {
        return;
    }
    let state = media_route_state();
    if state.routes.is_empty() && !state.picker_supported && state.active.is_none() {
        // Some hosts expose only a route preference, with no device feedback.
        apply_output(c, route);
        c.status_banner = Some("Choose the output in system sound settings.".into());
        c.mark_dirty_slices(DirtySlices::BANNER);
        return;
    }
    let mut candidates = state.routes.iter().filter(|item| {
        matches!(
            (route, item.kind),
            (CallAudioRoute::Speaker, MediaRouteKind::LocalSpeaker)
                | (CallAudioRoute::Headset, MediaRouteKind::Headphones)
                | (CallAudioRoute::Bluetooth, MediaRouteKind::Bluetooth)
        )
    });
    // Let the user resolve ambiguous devices or choose a receiver in the native picker.
    if let (Some(device), None) = (candidates.next(), candidates.next())
        && (device.active || select_media_route(&device.id).is_ok())
    {
        output_changed(c);
        return;
    }
    if !state.picker_supported || show_media_route_picker().is_err() {
        c.status_banner =
            Some("That call output is unavailable. Check system sound settings.".into());
        c.mark_dirty_slices(DirtySlices::BANNER);
    }
}

pub(crate) fn handle_trigger_network_handoff(c: &mut TelegramClient) {
    let now_ms = unix_time_ms();
    let mut out_signaling: Option<(i64, i64, Vec<Vec<u8>>)> = None;
    {
        let Some(ref mut call) = c.active_call else {
            return;
        };
        if call.end_reason.is_some() || matches!(call.session.state(), CallState::Ended(_)) {
            return;
        }
        call.handoff_count = call.handoff_count.saturating_add(1);
        call.handoff_state = CallNetworkHandoffState::Switching;
        let rebound = bind_call_udp(&c.wake, &call.endpoints, &call.webrtc_servers);
        if rebound.is_some() {
            call.udp = rebound;
        }
        if let Some(ref mut tg) = call.tgcalls {
            if let Some(local) = call.udp.as_ref().and_then(UdpSocketHandle::local_addr) {
                tg.add_local_candidate(local);
            }
            tg.start_initial_setup(now_ms);
            send_tgcalls_udp(&mut call.udp, &tg.drain_udp());
            let sig = tg.drain_signaling();
            if !sig.is_empty()
                && let (Some(id), Some(hash)) = (call.call_id, call.access_hash)
            {
                out_signaling = Some((id, hash, sig));
            }
        } else {
            let mut entropy = [0u8; 32];
            if fill_random(&mut entropy).is_ok() {
                let outbound = call.session.tick(now_ms, &entropy);
                send_udp_datagrams(&mut call.udp, &outbound);
            }
        }
    }
    if let Some((call_id, access_hash, payloads)) = out_signaling {
        dispatch_tgcalls_signaling(c, call_id, access_hash, payloads);
    }
    c.mark_dirty_slices(DirtySlices::CALL);
}

pub(crate) fn handle_toggle_call_video(c: &mut TelegramClient) {
    let banner = {
        let Some(ref mut call) = c.active_call else {
            return;
        };
        let next = !call.local_video_active || call.screen.is_some();
        if call.screen.take().is_some() {
            call.video.clear_source();
        }
        call.local_video_active = next;
        let mut error_banner = None;
        if next {
            error_banner = ensure_call_camera_started(call);
        } else if call.camera_started {
            stop_camera();
            call.camera_started = false;
        }
        if let Some(ref mut tg) = call.tgcalls {
            tg.set_local_video_active(call.local_video_active);
        }
        error_banner
    };
    if let Some(msg) = banner {
        c.status_banner = Some(msg);
    }
    c.mark_dirty();
}

pub(super) fn screen_input(frame: std::sync::Arc<cranpose_services::ScreenFrame>) -> CameraFrame {
    let frame = std::sync::Arc::unwrap_or_clone(frame);
    CameraFrame {
        sequence: frame.sequence,
        width: frame.width,
        height: frame.height,
        format: frame.format,
        rotation_degrees: 0,
        bytes: frame.bytes,
    }
}

pub(super) fn format_screen_capture_error(err: &ScreenCaptureError) -> String {
    match err {
        ScreenCaptureError::Unsupported => {
            "Live screen sharing is not available on this device.".to_owned()
        }
        ScreenCaptureError::Busy => "Another screen capture request is already active.".to_owned(),
        ScreenCaptureError::NotRecording | ScreenCaptureError::NotStreaming => {
            "Screen sharing is not active.".to_owned()
        }
        ScreenCaptureError::Failed(msg) => format!("Screen sharing unavailable: {msg}"),
    }
}

fn supports_screen(call: &ActiveCall) -> bool {
    !call.held
        && call.end_reason.is_none()
        && call
            .tgcalls
            .as_ref()
            .is_some_and(|tg| tg.is_connected() && tg.can_send_video())
}

pub(super) fn screen_state(call: &ActiveCall) -> Option<ScreenShareState> {
    if call.screen.is_some() {
        Some(if call.local_video_active {
            ScreenShareState::Sharing
        } else {
            ScreenShareState::Starting
        })
    } else {
        (supports_screen(call) && cranpose_services::screen_capture_stream_supported())
            .then_some(ScreenShareState::Off)
    }
}

pub(super) fn stop_screen(c: &mut TelegramClient) {
    let Some(call) = &mut c.active_call else {
        return;
    };
    if call.screen.take().is_none() {
        return;
    }
    call.video.clear_source();
    call.local_video_active = false;
    if let Some(tg) = &mut call.tgcalls {
        tg.set_local_screen_active(false);
    }
    c.mark_dirty_slices(DirtySlices::CALL);
}

pub(super) fn capture_ended(c: &mut TelegramClient, error: Option<&str>) -> bool {
    if !c
        .active_call
        .as_ref()
        .is_some_and(|call| call.screen.is_some())
        || cranpose_services::screen_capture_state() != cranpose_services::ScreenCaptureState::Idle
    {
        return false;
    }
    stop_screen(c);
    if let Some(reason) = error {
        c.status_banner = Some(reason.to_owned());
        c.mark_dirty_slices(DirtySlices::BANNER);
    }
    true
}

pub(super) fn change_screen(c: &mut TelegramClient, visit: u64, action: ScreenShareAction) {
    let Some(call) = c
        .active_call
        .as_mut()
        .filter(|call| call.call_ui_id == visit)
    else {
        return;
    };
    if action == ScreenShareAction::Stop {
        stop_screen(c);
        return;
    }
    if !c.app_lock.visible() || !supports_screen(call) || call.screen.is_some() {
        return;
    }
    match super::screen_stream::ScreenStream::start(&c.wake) {
        Ok(stream) => {
            if call.camera_started {
                stop_camera();
                call.camera_started = false;
            }
            call.video_events = None;
            call.video.clear_source();
            call.screen = Some(stream);
            call.local_video_active = false;
            if let Some(tg) = &mut call.tgcalls {
                tg.set_local_video_active(false);
            }
            c.mark_dirty_slices(DirtySlices::CALL);
        }
        Err(error) => {
            c.status_banner = Some(error);
            c.mark_dirty_slices(DirtySlices::BANNER);
        }
    }
}

pub(crate) fn on_call_config(c: &mut TelegramClient, body: &[u8]) {
    if let Ok(cfg) = types::DataJson::from_bytes(body) {
        c.call_config_json = Some(cfg.data);
    }
}

pub(crate) fn on_call_rpc_error(c: &mut TelegramClient, message: String) {
    if c.active_call.is_some() || c.pending_call_request.is_some() {
        c.pending_call_request = None;
        end_call_with_reason(
            c,
            CallEndReason::Disconnect,
            CallUiEndReason::Failed,
            Some(message),
        );
    } else {
        c.status_banner = Some(message);
        c.mark_dirty();
    }
}

fn alloc_call_ui_id(c: &mut TelegramClient, server_id: Option<i64>) -> u64 {
    if let Some(id) = server_id.and_then(|raw| u64::try_from(raw).ok())
        && id != 0
    {
        return id;
    }
    let id = c.next_call_ui_id.max(1);
    c.next_call_ui_id = id.wrapping_add(1).max(1);
    id
}

fn resolve_call_handle(c: &TelegramClient, user_id: i64, fallback: &str) -> String {
    if let Some(user) = c.users.get(&user_id) {
        if let Some(username) = user.username.as_deref()
            && !username.trim().is_empty()
        {
            return format!("@{username}");
        }
        if let Some(phone) = user.phone.as_deref()
            && !phone.trim().is_empty()
        {
            return phone.to_owned();
        }
    }
    fallback.to_owned()
}

fn build_call_ui_descriptor(
    call_ui_id: u64,
    peer_name: &str,
    handle: &str,
    media: CallMedia,
) -> CallUiDescriptor {
    let display_name = if peer_name.trim().is_empty() {
        "Telegram Call"
    } else {
        peer_name
    };
    CallUiDescriptor {
        call_id: call_ui_id,
        display_name: display_name.to_owned(),
        handle: handle.to_owned(),
        media: if media.is_video() {
            CallUiMedia::Video
        } else {
            CallUiMedia::Audio
        },
    }
}

const fn map_remote_end_reason(reason: CallEndReason) -> CallUiEndReason {
    match reason {
        CallEndReason::Hangup => CallUiEndReason::RemoteEnded,
        CallEndReason::Missed => CallUiEndReason::Unanswered,
        CallEndReason::Busy => CallUiEndReason::DeclinedElsewhere,
        CallEndReason::Disconnect => CallUiEndReason::Failed,
    }
}

pub(crate) fn on_dh_config_ready(c: &mut TelegramClient, p: &[u8], g: u32) {
    if let Some((user_id, access_hash, peer_name, media)) = c.pending_call_request.take() {
        begin_outgoing_call(c, user_id, access_hash, peer_name, media, p, g);
    }
    if let Some(req) = c.pending_incoming_call.take() {
        begin_incoming_call(c, req, p, g);
    }
}

fn begin_outgoing_call(
    c: &mut TelegramClient,
    user_id: i64,
    _access_hash: i64,
    peer_name: String,
    media: CallMedia,
    p: &[u8],
    g: u32,
) {
    let mut priv_a = [0u8; 256];
    if fill_random(&mut priv_a).is_err() {
        return;
    }
    let dh = DhParams { p, g };
    let res = VoipCallSession::new_outgoing(user_id, random_i32(), dh, &priv_a, media);
    priv_a.zeroize();
    let Ok((session, action)) = res else {
        return;
    };
    // A network request can outlive the initial tap. Take audio again on the actual transition.
    super::messaging::interrupt_for_call(c);
    let call_ui_id = alloc_call_ui_id(c, None);
    let call_handle = resolve_call_handle(c, user_id, &peer_name);
    let descriptor = build_call_ui_descriptor(call_ui_id, &peer_name, &call_handle, media);
    let call_ui_reported = report_outgoing_call(&descriptor).is_ok();
    c.call_ended_at_ms = None;
    c.active_call = Some(ActiveCall {
        session,
        tgcalls: None,
        tgcalls_connected_at_ms: None,
        video: CallVideoPipeline::new(),
        local_video_active: media.is_video(),
        camera_started: false,
        last_camera_seq: 0,
        screen: None,
        last_video_tx_ms: 0,
        video_events: None,
        pending_signaling: Vec::new(),
        peer_name,
        media,
        call_id: None,
        access_hash: None,
        endpoints: Vec::new(),
        webrtc_servers: Vec::new(),
        udp: None,
        bg_lease: None,
        audio_route: CallAudioRoute::Earpiece,
        handoff_state: CallNetworkHandoffState::Stable,
        handoff_count: 0,
        end_reason: None,
        last_ui_state: None,
        call_ui_id,
        call_ui_reported,
        call_ui_connected_reported: false,
        held: false,
        requested_mute: false,
    });
    let mut camera_banner = None;
    {
        let Some(ref mut call) = c.active_call else {
            return;
        };
        if call.local_video_active && !call.camera_started && call.screen.is_none() {
            camera_banner = ensure_call_camera_started(call);
        }
    }
    if let Some(msg) = camera_banner {
        c.status_banner = Some(msg);
    }
    dispatch_call_action(c, action);
    c.mark_dirty();
}

fn begin_incoming_call(c: &mut TelegramClient, req: types::PhoneCallRequested, p: &[u8], g: u32) {
    let mut g_a_hash = [0u8; 32];
    if req.g_a_hash.len() != 32 {
        return;
    }
    g_a_hash.copy_from_slice(&req.g_a_hash);
    let mut priv_b = [0u8; 256];
    if fill_random(&mut priv_b).is_err() {
        return;
    }
    let media = if req.video {
        CallMedia::Video
    } else {
        CallMedia::Audio
    };
    let dh = DhParams { p, g };
    let res = VoipCallSession::new_incoming(
        req.id,
        req.access_hash,
        req.admin_id,
        dh,
        g_a_hash,
        &priv_b,
        media,
    );
    priv_b.zeroize();
    let Ok((session, actions)) = res else {
        return;
    };
    let peer_name = c.users.get(&req.admin_id).map_or_else(
        || format!("User {}", req.admin_id),
        UserRecord::display_name,
    );
    super::messaging::interrupt_for_call(c);
    super::notifications::incoming_call(c, req.id, &peer_name);
    let call_ui_id = alloc_call_ui_id(c, Some(req.id));
    let call_handle = resolve_call_handle(c, req.admin_id, &peer_name);
    let descriptor = build_call_ui_descriptor(call_ui_id, &peer_name, &call_handle, media);
    let call_ui_reported = report_incoming_call(&descriptor).is_ok();
    c.call_ended_at_ms = None;
    c.active_call = Some(ActiveCall {
        session,
        tgcalls: None,
        tgcalls_connected_at_ms: None,
        video: CallVideoPipeline::new(),
        local_video_active: media.is_video(),
        camera_started: false,
        last_camera_seq: 0,
        screen: None,
        last_video_tx_ms: 0,
        video_events: None,
        pending_signaling: Vec::new(),
        peer_name,
        media,
        call_id: Some(req.id),
        access_hash: Some(req.access_hash),
        endpoints: Vec::new(),
        webrtc_servers: Vec::new(),
        udp: None,
        bg_lease: None,
        audio_route: CallAudioRoute::Earpiece,
        handoff_state: CallNetworkHandoffState::Stable,
        handoff_count: 0,
        end_reason: None,
        last_ui_state: None,
        call_ui_id,
        call_ui_reported,
        call_ui_connected_reported: false,
        held: false,
        requested_mute: false,
    });
    for action in actions {
        dispatch_call_action(c, action);
    }
    c.mark_dirty();
}

pub(crate) fn on_phone_call_rpc(c: &mut TelegramClient, body: &[u8], now_ms: u64) {
    if let Ok(resp) = types::phone::PhoneCall::from_bytes(body) {
        sync::ingest_users_chats(c, &resp.users, &[]);
        handle_phone_call(c, &resp.phone_call, now_ms);
    } else {
        sync::handle_updates_bytes(c, body, now_ms);
    }
}

pub(crate) fn handle_signaling_data(
    c: &mut TelegramClient,
    phone_call_id: i64,
    data: &[u8],
    now_ms: u64,
) {
    let mut out_signaling: Option<(i64, i64, Vec<Vec<u8>>)> = None;
    if let Some(ref mut call) = c.active_call
        && call.call_id == Some(phone_call_id)
    {
        if let Some(ref mut tg) = call.tgcalls {
            if let Err(err) = tg.handle_signaling(data, now_ms) {
                log::warn!("tgcalls signaling rejected: {err}");
                return;
            }
            send_tgcalls_udp(&mut call.udp, &tg.drain_udp());
            let sig = tg.drain_signaling();
            if !sig.is_empty()
                && let (Some(id), Some(hash)) = (call.call_id, call.access_hash)
            {
                out_signaling = Some((id, hash, sig));
            }
        } else {
            if call.pending_signaling.len() < 64 {
                call.pending_signaling.push(data.to_vec());
            }
            if let Ok(packets) = call.session.on_signaling_data(data, now_ms) {
                send_udp_datagrams(&mut call.udp, &packets);
            }
        }
    }
    if let Some((call_id, access_hash, payloads)) = out_signaling {
        dispatch_tgcalls_signaling(c, call_id, access_hash, payloads);
    }
}

pub(crate) fn handle_phone_call(
    c: &mut TelegramClient,
    call_enum: &enums::PhoneCall,
    _now_ms: u64,
) {
    match call_enum {
        enums::PhoneCall::Requested(req) => {
            if c.active_call.is_none() || c.call_ended_at_ms.is_some() {
                clear_call(c);
                c.pending_incoming_call = Some((**req).clone());
                secret::request_dh_config(c);
            }
        }
        enums::PhoneCall::Waiting(w) => {
            if let Some(ref mut call) = c.active_call {
                call.call_id = Some(w.id);
                call.access_hash = Some(w.access_hash);
                call.session.set_call_handle(w.id, w.access_hash);
                c.mark_dirty();
            }
        }
        enums::PhoneCall::Accepted(a) => {
            let action_opt = c.active_call.as_mut().and_then(|call| {
                call.call_id = Some(a.id);
                call.access_hash = Some(a.access_hash);
                call.session
                    .on_call_accepted(&a.g_b, a.id, a.access_hash, Vec::new())
                    .ok()
            });
            if let Some(action) = action_opt {
                dispatch_call_action(c, action);
                c.mark_dirty();
            }
        }
        enums::PhoneCall::PhoneCall(pc) => {
            let endpoints = extract_call_endpoints(&pc.connections);
            let webrtc_servers = extract_webrtc_servers(&pc.connections);
            log::info!(
                "PhoneCall confirmed id={} video={} p2p={} lib_versions={:?} reflectors={} webrtc_servers={}",
                pc.id,
                pc.video,
                pc.p2p_allowed,
                pc.protocol.library_versions,
                endpoints.len(),
                webrtc_servers.len()
            );
            let mut should_start_media = false;
            if let Some(ref mut call) = c.active_call {
                call.call_id = Some(pc.id);
                call.access_hash = Some(pc.access_hash);
                call.endpoints.clone_from(&endpoints);
                call.webrtc_servers.clone_from(&webrtc_servers);
                if matches!(
                    call.session.state(),
                    CallState::Confirming | CallState::Accepting
                ) {
                    if call
                        .session
                        .on_call_confirmed(&pc.g_a_or_b, pc.key_fingerprint, endpoints)
                        .is_ok()
                    {
                        should_start_media = true;
                    }
                } else if call.session.state() == CallState::Connecting {
                    // Caller receives endpoints in PhoneCall::PhoneCall after ConfirmCall.
                    call.session.set_endpoints(endpoints);
                    should_start_media = true;
                }
            }
            if should_start_media {
                start_call_media(c, webrtc_servers);
            }
            c.mark_dirty();
        }
        enums::PhoneCall::Discarded(d) => {
            let reason = extract_discard_reason(d.reason.as_ref());
            let feedback = if d.need_rating || d.need_debug {
                c.active_call.as_ref().and_then(|call| {
                    let access_hash = call.access_hash?;
                    let now_ms = unix_time_ms();
                    let metrics = call.session.metrics(now_ms);
                    let duration_secs = d
                        .duration
                        .and_then(|secs| u32::try_from(secs).ok())
                        .unwrap_or(metrics.duration_secs);
                    let relayed = call.tgcalls.as_ref().map_or_else(
                        || metrics.active_endpoint == Some(EndpointKind::Reflector),
                        TgCallsSession::is_relayed,
                    );
                    let debug_json = format!(
                        "{{\"rtt_ms\":{:.1},\"jitter_ms\":{:.1},\"loss_rate\":{:.4},\"relayed\":{},\"handoff_count\":{},\"audio_route\":\"{}\",\"video\":{}}}",
                        metrics.rtt_ms,
                        metrics.jitter_ms,
                        metrics.loss_rate,
                        relayed,
                        call.handoff_count,
                        call.audio_route.slug(),
                        d.video || call.media.is_video()
                    );
                    Some(PendingCallFeedback {
                        call_id: d.id,
                        access_hash,
                        peer_name: call.peer_name.clone(),
                        is_video: d.video || call.media.is_video(),
                        duration_secs,
                        need_rating: d.need_rating,
                        need_debug: d.need_debug,
                        debug_json: Some(debug_json),
                        submitting: false,
                        submitted: false,
                        error: None,
                    })
                })
            } else {
                None
            };
            if let Some(ref mut call) = c.active_call {
                call.end_reason = Some(reason);
                call.session.on_call_discarded(reason);
            }
            end_call_with_reason(c, reason, map_remote_end_reason(reason), None);
            if let Some(fb) = feedback {
                call_history::record_pending_feedback(c, fb);
            }
        }
        enums::PhoneCall::Empty(_) => {}
    }
}

fn dispatch_call_action(c: &mut TelegramClient, action: CallAction) {
    let protocol = types::PhoneCallProtocol {
        udp_p2p: true,
        udp_reflector: true,
        min_layer: VOIP_MIN_LAYER,
        max_layer: VOIP_MAX_LAYER,
        library_versions: vec!["9.0.0".to_owned(), "8.0.0".to_owned(), "2.4.4".to_owned()],
    };
    match action {
        CallAction::RequestCall {
            user_id,
            random_id,
            g_a_hash,
            video,
            ..
        } => {
            let access_hash = c.access_hash_for(ChatId::User(user_id));
            let req = functions::phone::RequestCall {
                video,
                user_id: enums::InputUser::InputUser(types::InputUser {
                    user_id,
                    access_hash,
                }),
                random_id,
                g_a_hash: g_a_hash.to_vec(),
                protocol,
            };
            c.send_rpc_tracked(&req, PendingRpc::RequestCall);
        }
        CallAction::ReceivedCall {
            call_id,
            access_hash,
        } => {
            let req = functions::phone::ReceivedCall {
                peer: types::InputPhoneCall {
                    id: call_id,
                    access_hash,
                },
            };
            c.send_rpc_tracked(&req, PendingRpc::ReceivedCall);
        }
        CallAction::AcceptCall {
            call_id,
            access_hash,
            g_b,
        } => {
            let req = functions::phone::AcceptCall {
                peer: types::InputPhoneCall {
                    id: call_id,
                    access_hash,
                },
                g_b,
                protocol,
            };
            c.send_rpc_tracked(&req, PendingRpc::AcceptCall);
        }
        CallAction::ConfirmCall {
            call_id,
            access_hash,
            g_a,
            key_fingerprint,
        } => {
            let req = functions::phone::ConfirmCall {
                peer: types::InputPhoneCall {
                    id: call_id,
                    access_hash,
                },
                g_a,
                key_fingerprint,
                protocol,
            };
            c.send_rpc_tracked(&req, PendingRpc::ConfirmCall);
        }
        CallAction::DiscardCall {
            call_id,
            access_hash,
            duration,
            reason,
            connection_id,
            video,
        } => {
            let tl_reason = match reason {
                CallEndReason::Missed => {
                    enums::PhoneCallDiscardReason::Missed(types::PhoneCallDiscardReasonMissed)
                }
                CallEndReason::Busy => {
                    enums::PhoneCallDiscardReason::Busy(types::PhoneCallDiscardReasonBusy)
                }
                CallEndReason::Disconnect => enums::PhoneCallDiscardReason::Disconnect(
                    types::PhoneCallDiscardReasonDisconnect,
                ),
                CallEndReason::Hangup => {
                    enums::PhoneCallDiscardReason::Hangup(types::PhoneCallDiscardReasonHangup)
                }
            };
            let req = functions::phone::DiscardCall {
                video,
                peer: types::InputPhoneCall {
                    id: call_id,
                    access_hash,
                },
                duration,
                reason: tl_reason,
                connection_id,
            };
            c.send_rpc_tracked(&req, PendingRpc::DiscardCall);
        }
        CallAction::SendSignalingData {
            call_id,
            access_hash,
            data,
        } => {
            let req = functions::phone::SendSignalingData {
                peer: types::InputPhoneCall {
                    id: call_id,
                    access_hash,
                },
                data,
            };
            c.send_rpc_tracked(&req, PendingRpc::SendSignalingData);
        }
    }
}

fn start_call_media(c: &mut TelegramClient, webrtc_servers: Vec<WebRtcIceServer>) {
    super::messaging::interrupt_for_call(c);
    let mut initial_signaling: Option<(i64, i64, Vec<Vec<u8>>)> = None;
    let mut camera_banner: Option<String> = None;
    {
        let Some(ref mut call) = c.active_call else {
            return;
        };
        if call.udp.is_none() {
            call.udp = bind_call_udp(&c.wake, &call.endpoints, &webrtc_servers);
        }
        if call.tgcalls.is_none()
            && !webrtc_servers.is_empty()
            && let Some(call_key) = call.session.shared_key().copied()
        {
            let mut entropy = [0u8; 32];
            if fill_random(&mut entropy).is_ok() {
                let now_ms = unix_time_ms();
                let mut key_copy = call_key;
                let rx_video_codecs = [VideoRxCodec::H264, VideoRxCodec::Vp8, VideoRxCodec::Vp9]
                    .into_iter()
                    .filter(|&codec| VideoDecoder::capabilities(decoder_codec(codec)).is_ok())
                    .collect();
                let cfg = TgCallsConfig {
                    is_outgoing: call.session.role() == CallRole::Caller,
                    video_enabled: true,
                    rx_video_codecs,
                    call_key: key_copy,
                    entropy,
                    now_unix_secs: now_ms / 1_000,
                    now_ms,
                    ice_servers: webrtc_servers,
                };
                key_copy.zeroize();
                entropy.zeroize();
                match TgCallsSession::new(cfg) {
                    Ok(mut tg) => {
                        tg.set_muted(call.held || call.requested_mute);
                        tg.set_local_video_active(call.local_video_active);
                        if let Some(local) = call.udp.as_ref().and_then(UdpSocketHandle::local_addr)
                        {
                            tg.add_local_candidate(local);
                        }
                        tg.start_initial_setup(now_ms);
                        for buffered in core::mem::take(&mut call.pending_signaling) {
                            if let Err(err) = tg.handle_signaling(&buffered, now_ms) {
                                log::debug!("buffered tgcalls signaling skipped: {err}");
                            }
                        }
                        send_tgcalls_udp(&mut call.udp, &tg.drain_udp());
                        let sig = tg.drain_signaling();
                        if !sig.is_empty()
                            && let (Some(id), Some(hash)) = (call.call_id, call.access_hash)
                        {
                            initial_signaling = Some((id, hash, sig));
                        }
                        call.tgcalls = Some(tg);
                    }
                    Err(err) => {
                        log::warn!("failed to start tgcalls WebRTC session, using fallback: {err}");
                    }
                }
            }
        }
        if call.local_video_active && !call.camera_started && call.screen.is_none() {
            camera_banner = ensure_call_camera_started(call);
        }
        if call.bg_lease.is_none() {
            call.bg_lease = Some(acquire_background_work("Active Telegram call"));
        }
        if call.call_ui_reported && !call.call_ui_connected_reported {
            let _ = report_call_connected(call.call_ui_id);
            call.call_ui_connected_reported = true;
        }
    }
    if let Some(msg) = camera_banner {
        c.status_banner = Some(msg);
    }
    if let Some((call_id, access_hash, payloads)) = initial_signaling {
        dispatch_tgcalls_signaling(c, call_id, access_hash, payloads);
    }
    apply_microphone(c, CallUiSync::FromOs);
    if let Err(err) = c.audio.start_playback() {
        log::warn!("failed to start call playback: {err}");
    }
}

fn bind_call_udp(
    wake: &coroflow::Sender<()>,
    endpoints: &[CallEndpoint],
    webrtc_servers: &[WebRtcIceServer],
) -> Option<UdpSocketHandle> {
    let has_v6 = endpoints.iter().any(|ep| ep.addr.is_ipv6())
        || webrtc_servers.iter().any(|s| s.addr.is_ipv6());
    let has_v4 = endpoints.iter().any(|ep| ep.addr.is_ipv4())
        || webrtc_servers.iter().any(|s| s.addr.is_ipv4());
    let primary = if has_v6 && !has_v4 {
        SocketAddr::new(IpAddr::V6(Ipv6Addr::UNSPECIFIED), 0)
    } else {
        SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0)
    };
    let fallback = if primary.is_ipv4() {
        SocketAddr::new(IpAddr::V6(Ipv6Addr::UNSPECIFIED), 0)
    } else {
        SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0)
    };
    let mut udp = sockets()
        .bind_udp(primary)
        .or_else(|_| sockets().bind_udp(fallback))
        .ok()?;
    let incoming = wake.clone();
    udp.on_readable(move |result| {
        if let Err(err) = result {
            log::warn!("Call socket stopped: {err}");
        }
        let _ = incoming.try_send(());
    })
    .ok()?;
    Some(udp)
}

// The ended banner can outlive the call. Its dismissal must not stop a new recording.
fn release_call_audio(c: &mut TelegramClient) {
    if c.call_ended_at_ms.is_none() && c.active_call.is_some() {
        c.audio.stop_capture();
        c.audio.stop_playback();
    }
}

fn end_call_with_reason(
    c: &mut TelegramClient,
    reason: CallEndReason,
    ui_reason: CallUiEndReason,
    banner: Option<String>,
) {
    c.posted_alerts.end_call();
    release_call_audio(c);
    if let Some(ref mut call) = c.active_call {
        if call.call_ui_reported {
            let _ = report_call_ended(call.call_ui_id, ui_reason);
            call.call_ui_reported = false;
        }
        if call.camera_started {
            stop_camera();
            call.camera_started = false;
        }
        call.screen = None;
        call.local_video_active = false;
        call.video.reset();
        call.video_events = None;
        call.udp = None;
        call.tgcalls = None;
        call.bg_lease = None;
        call.end_reason = Some(reason);
        call.session.on_call_discarded(reason);
    }
    c.call_ended_at_ms = Some(unix_time_ms());
    if let Some(msg) = banner {
        c.status_banner = Some(msg);
    }
    c.mark_dirty();
}

fn clear_call(c: &mut TelegramClient) {
    c.posted_alerts.end_call();
    release_call_audio(c);
    if let Some(ref mut call) = c.active_call {
        if call.call_ui_reported {
            let _ = report_call_ended(call.call_ui_id, CallUiEndReason::LocalEnded);
            call.call_ui_reported = false;
        }
        if call.camera_started {
            stop_camera();
        }
    }
    c.active_call = None;
    c.call_ended_at_ms = None;
    c.mark_dirty();
}

pub(super) struct VideoEvents {
    _frames: cranpose_services::CameraObserver,
    _state: cranpose_services::CameraObserver,
}

fn subscribe_video(call: &mut ActiveCall, wake: &coroflow::Sender<()>) {
    if !call.camera_started {
        call.video_events = None;
    } else if call.video_events.is_none() {
        let frames = wake.clone();
        let state = wake.clone();
        call.video_events = Some(VideoEvents {
            _frames: cranpose_services::observe_camera_frames(move |_| {
                let _ = frames.try_send(());
            }),
            _state: cranpose_services::observe_camera_state(move |_| {
                let _ = state.try_send(());
            }),
        });
    }
}

pub(super) fn deadline(c: &mut TelegramClient, now: u64) -> Option<u64> {
    if let Some(ended) = c.call_ended_at_ms {
        return Some(ended.saturating_add(CALL_ENDED_DISPLAY_MS));
    }
    let call = c.active_call.as_mut()?;
    let start = call
        .tgcalls_connected_at_ms
        .or_else(|| call.session.connected_at_ms());
    let second = start.map(|at| now.saturating_add(1000 - now.saturating_sub(at) % 1000));
    let network = if let Some(tg) = &mut call.tgcalls {
        tg.deadline_ms()
    } else {
        call.session.deadline_ms()
    };
    // Only schedule the frame-rate limit when a real frame arrived early.
    let send = call.last_video_tx_ms.saturating_add(VIDEO_TX_INTERVAL_MS);
    let waiting = call
        .tgcalls
        .as_ref()
        .is_some_and(TgCallsSession::is_connected)
        && if let Some(screen) = &mut call.screen {
            screen.has_frame()
        } else {
            call.local_video_active
                && latest_camera_frame().is_some_and(|f| f.sequence != call.last_camera_seq)
        };
    network
        .into_iter()
        .chain(second)
        .chain(waiting.then_some(send))
        .min()
}

pub(crate) fn tick_active_call(c: &mut TelegramClient, now_ms: u64) {
    if let Some(ended_at) = c.call_ended_at_ms {
        if now_ms.saturating_sub(ended_at) >= CALL_ENDED_DISPLAY_MS {
            clear_call(c);
        }
        return;
    }
    let mut out_signaling: Option<(i64, i64, Vec<Vec<u8>>)> = None;
    let mut fatal_disconnect: Option<String> = None;
    if c.active_call.as_ref().is_some_and(|call| {
        call.screen.is_some()
            && (!supports_screen(call)
                || !c.app_lock.visible()
                || cranpose_services::is_screen_capture_protected())
    }) {
        stop_screen(c);
    }
    let mut camera_banner: Option<String> = None;
    let mut mark_dirty = false;
    {
        let Some(ref mut call) = c.active_call else {
            return;
        };
        subscribe_video(call, &c.wake);
        if call.camera_started
            && call.local_video_active
            && let CameraState::Failed(err) = camera_state()
        {
            call.local_video_active = false;
            call.camera_started = false;
            if let Some(ref mut tg) = call.tgcalls {
                tg.set_local_video_active(false);
            }
            camera_banner = Some(format_camera_error(&err));
            mark_dirty = true;
        }
        if let Some(ref mut tg) = call.tgcalls {
            let local_addr = call
                .udp
                .as_ref()
                .and_then(UdpSocketHandle::local_addr)
                .unwrap_or_else(|| SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0));
            if let Some(ref mut udp) = call.udp {
                let mut buf = [0u8; 2048];
                for index in 0..MAX_UDP_READS_PER_TICK {
                    match udp.try_recv_from(&mut buf) {
                        Ok((n, from)) => {
                            if call.handoff_state == CallNetworkHandoffState::Switching {
                                call.handoff_state = CallNetworkHandoffState::Reconnected;
                                mark_dirty = true;
                            }
                            if let Err(err) = tg.handle_udp(from, local_addr, &buf[..n], now_ms) {
                                log::debug!("tgcalls UDP ignored/failed: {err}");
                            }
                        }
                        Err(_) => break,
                    }
                    if index + 1 == MAX_UDP_READS_PER_TICK {
                        let _ = c.wake.try_send(());
                    }
                }
            }
            let mut frame = [0.0_f32; FRAME_SAMPLES_20MS];
            let mut pcm_i16 = [0_i16; FRAME_SAMPLES_20MS];
            while c.audio.pop_capture_frame_20ms(&mut frame) {
                for (dst, &src) in pcm_i16.iter_mut().zip(&frame) {
                    *dst = (src.clamp(-1.0, 1.0) * 32_767.0).round() as i16;
                }
                if let Err(err) = tg.push_mic_pcm(&pcm_i16, now_ms) {
                    log::debug!("tgcalls mic push failed: {err}");
                }
            }
            while c.audio.playback_queued() < CALL_AUDIO_TARGET_BUFFER {
                tg.pull_speaker_pcm(&mut pcm_i16, now_ms);
                for (dst, &src) in frame.iter_mut().zip(&pcm_i16) {
                    *dst = f32::from(src) / 32_768.0;
                }
                if c.audio.push_playback(&frame) == 0 {
                    break;
                }
            }
            for au in tg.drain_video_access_units() {
                if call.video.submit_rx(tg, &au, now_ms) {
                    mark_dirty = true;
                }
            }
            if (call.local_video_active || call.screen.is_some())
                && tg.is_connected()
                && now_ms.saturating_sub(call.last_video_tx_ms) >= VIDEO_TX_INTERVAL_MS
            {
                if let Some(screen) = &mut call.screen {
                    if let Some(frame) = screen.next() {
                        tg.set_local_screen_active(true);
                        call.last_video_tx_ms = now_ms;
                        call.local_video_active |= call.video.send_tx(tg, &frame, now_ms);
                    }
                } else if let Some(cam_frame) = latest_camera_frame()
                    && cam_frame.sequence != call.last_camera_seq
                {
                    call.last_camera_seq = cam_frame.sequence;
                    call.last_video_tx_ms = now_ms;
                    call.video.send_tx(tg, &cam_frame, now_ms);
                }
            }
            tg.tick(now_ms);
            send_tgcalls_udp(&mut call.udp, &tg.drain_udp());
            let sig = tg.drain_signaling();
            if !sig.is_empty()
                && let (Some(id), Some(hash)) = (call.call_id, call.access_hash)
            {
                out_signaling = Some((id, hash, sig));
            }
            for ev in tg.drain_events() {
                match ev {
                    TgCallsOutput::Connected => {
                        call.tgcalls_connected_at_ms.get_or_insert(now_ms);
                        if call.call_ui_reported && !call.call_ui_connected_reported {
                            let _ = report_call_connected(call.call_ui_id);
                            call.call_ui_connected_reported = true;
                        }
                    }
                    TgCallsOutput::Disconnected(reason) => {
                        fatal_disconnect = Some(reason);
                    }
                    TgCallsOutput::Signaling(_) | TgCallsOutput::Udp { .. } => {}
                }
            }
            let metrics = call.session.metrics(now_ms);
            let connected = tg.is_connected();
            let ui_state = CallUiState {
                duration_secs: call
                    .tgcalls_connected_at_ms
                    .map_or(metrics.duration_secs, |start| {
                        (now_ms.saturating_sub(start) / 1000) as u32
                    }),
                state: if connected {
                    CallState::Active
                } else {
                    metrics.state
                },
                emojis: metrics.emojis,
                muted: metrics.muted,
                peer_muted: tg.is_peer_muted(),
                local_video_active: call.local_video_active,
                screen_share_active: call.screen.is_some() && call.local_video_active,
                can_send_video: tg.can_send_video(),
                peer_video_active: tg.is_peer_video_active(),
                peer_video_rotation: tg.peer_video_rotation(),
                active_endpoint: if connected {
                    Some(if tg.is_relayed() {
                        EndpointKind::Reflector
                    } else {
                        EndpointKind::PeerToPeer
                    })
                } else {
                    metrics.active_endpoint
                },
            };
            mark_dirty |= call.last_ui_state.replace(ui_state) != Some(ui_state);
        } else {
            if let Some(ref mut udp) = call.udp {
                let mut buf = [0u8; 2048];
                for index in 0..MAX_UDP_READS_PER_TICK {
                    match udp.try_recv_from(&mut buf) {
                        Ok((n, from)) => {
                            if call.handoff_state == CallNetworkHandoffState::Switching {
                                call.handoff_state = CallNetworkHandoffState::Reconnected;
                                mark_dirty = true;
                            }
                            if let Ok(replies) =
                                call.session.on_udp_datagram(from, &buf[..n], now_ms)
                            {
                                send_udp_datagrams_on(udp, &replies);
                            }
                        }
                        Err(_) => break,
                    }
                    if index + 1 == MAX_UDP_READS_PER_TICK {
                        let _ = c.wake.try_send(());
                    }
                }
            }
            let mut frame = [0.0_f32; FRAME_SAMPLES_20MS];
            while c.audio.pop_capture_frame_20ms(&mut frame) {
                let mut entropy = [0u8; 32];
                if fill_random(&mut entropy).is_ok()
                    && let Ok(Some(pkt)) =
                        call.session.push_capture_pcm_20ms(&frame, now_ms, &entropy)
                {
                    send_udp_datagrams(&mut call.udp, &[pkt]);
                }
            }
            while c.audio.playback_queued() < CALL_AUDIO_TARGET_BUFFER {
                let mut out = [0.0_f32; FRAME_SAMPLES_20MS];
                call.session.pull_playback_pcm_20ms(&mut out, now_ms);
                if c.audio.push_playback(&out) == 0 {
                    break;
                }
            }
            let mut entropy = [0u8; 32];
            if fill_random(&mut entropy).is_ok() {
                let outbound = call.session.tick(now_ms, &entropy);
                send_udp_datagrams(&mut call.udp, &outbound);
            }

            let metrics = call.session.metrics(now_ms);
            let ui_state = CallUiState {
                duration_secs: metrics.duration_secs,
                state: metrics.state,
                emojis: metrics.emojis,
                muted: metrics.muted,
                peer_muted: call.session.is_peer_muted(),
                local_video_active: call.local_video_active,
                screen_share_active: call.screen.is_some() && call.local_video_active,
                can_send_video: false,
                peer_video_active: false,
                peer_video_rotation: 0,
                active_endpoint: metrics.active_endpoint,
            };
            mark_dirty |= call.last_ui_state.replace(ui_state) != Some(ui_state);
        }
    }
    if let Some(msg) = camera_banner {
        c.status_banner = Some(msg);
    }
    if let Some((call_id, access_hash, payloads)) = out_signaling {
        dispatch_tgcalls_signaling(c, call_id, access_hash, payloads);
    }
    if let Some(reason) = fatal_disconnect {
        end_call_with_reason(
            c,
            CallEndReason::Disconnect,
            CallUiEndReason::Failed,
            Some(reason),
        );
    } else if mark_dirty {
        c.mark_dirty();
    }
}

fn target_tx_dimensions(uw: u32, uh: u32) -> Option<(u32, u32)> {
    if uw < 16 || uh < 16 {
        return None;
    }
    let long = uw.max(uh);
    let (scaled_w, scaled_h) = if long <= VIDEO_TX_MAX_EDGE {
        (uw, uh)
    } else if uw >= uh {
        (VIDEO_TX_MAX_EDGE, (uh * VIDEO_TX_MAX_EDGE) / uw)
    } else {
        ((uw * VIDEO_TX_MAX_EDGE) / uh, VIDEO_TX_MAX_EDGE)
    };
    let tw = ((scaled_w + 8) & !15).clamp(16, VIDEO_TX_MAX_EDGE);
    let th = ((scaled_h + 8) & !15).clamp(16, VIDEO_TX_MAX_EDGE);
    Some((tw, th))
}

#[inline]
fn inverse_rotate_coords(rot: u16, sw: usize, sh: usize, ux: usize, uy: usize) -> (usize, usize) {
    match rot {
        90 => (uy, sh - 1 - ux),
        180 => (sw - 1 - ux, sh - 1 - uy),
        270 => (sw - 1 - uy, ux),
        _ => (ux, uy),
    }
}

fn prepare_tx_nv12(frame: &CameraFrame, out: &mut Vec<u8>) -> Option<(u32, u32)> {
    let sw = frame.width as usize;
    let sh = frame.height as usize;
    if sw < 16 || sh < 16 {
        return None;
    }
    let rot = frame.rotation_degrees % 360;
    let (uw_u32, uh_u32) = match rot {
        90 | 270 => (frame.height, frame.width),
        _ => (frame.width, frame.height),
    };
    let (tw_u32, th_u32) = target_tx_dimensions(uw_u32, uh_u32)?;
    let (uw, uh) = (uw_u32 as usize, uh_u32 as usize);
    let (tw, th) = (tw_u32 as usize, th_u32 as usize);
    let y_len = tw * th;
    out.resize(y_len + y_len / 2, 128);
    let (y_plane, uv_plane) = out.split_at_mut(y_len);

    match frame.format {
        FrameFormat::Nv12 => {
            let src_y_len = sw * sh;
            if frame.bytes.len() < src_y_len + src_y_len / 2 {
                return None;
            }
            let (src_y, src_uv) = frame.bytes.split_at(src_y_len);
            for dy in 0..th {
                let uy = ((dy * uh + uh / 2) / th).min(uh - 1);
                let dst_row = &mut y_plane[dy * tw..(dy + 1) * tw];
                for (dx, dst) in dst_row.iter_mut().enumerate() {
                    let ux = ((dx * uw + uw / 2) / tw).min(uw - 1);
                    let (sx, sy) = inverse_rotate_coords(rot, sw, sh, ux, uy);
                    *dst = src_y[sy * sw + sx];
                }
            }
            let half_w = tw / 2;
            let half_h = th / 2;
            for cy in 0..half_h {
                let uy = (((cy * 2 + 1) * uh) / th).min(uh - 1);
                let uv_row = &mut uv_plane[cy * tw..(cy + 1) * tw];
                for cx in 0..half_w {
                    let ux = (((cx * 2 + 1) * uw) / tw).min(uw - 1);
                    let (sx, sy) = inverse_rotate_coords(rot, sw, sh, ux, uy);
                    let uv_idx = (sy / 2) * sw + (sx & !1);
                    uv_row[cx * 2] = src_uv[uv_idx];
                    uv_row[cx * 2 + 1] = src_uv[uv_idx + 1];
                }
            }
        }
        FrameFormat::Rgba8 | FrameFormat::Rgb8 => {
            let stride = if frame.format == FrameFormat::Rgba8 {
                4
            } else {
                3
            };
            if frame.bytes.len() < sw * sh * stride {
                return None;
            }
            for dy in 0..th {
                let uy = ((dy * uh + uh / 2) / th).min(uh - 1);
                let dst_row = &mut y_plane[dy * tw..(dy + 1) * tw];
                for (dx, dst) in dst_row.iter_mut().enumerate() {
                    let ux = ((dx * uw + uw / 2) / tw).min(uw - 1);
                    let (sx, sy) = inverse_rotate_coords(rot, sw, sh, ux, uy);
                    let p = (sy * sw + sx) * stride;
                    let r = i32::from(frame.bytes[p]);
                    let g = i32::from(frame.bytes[p + 1]);
                    let b = i32::from(frame.bytes[p + 2]);
                    *dst = ((77 * r + 150 * g + 29 * b + 128) >> 8).clamp(0, 255) as u8;
                }
            }
            let half_w = tw / 2;
            let half_h = th / 2;
            for cy in 0..half_h {
                let uy = (((cy * 2 + 1) * uh) / th).min(uh - 1);
                let uv_row = &mut uv_plane[cy * tw..(cy + 1) * tw];
                for cx in 0..half_w {
                    let ux = (((cx * 2 + 1) * uw) / tw).min(uw - 1);
                    let (sx, sy) = inverse_rotate_coords(rot, sw, sh, ux, uy);
                    let p = (sy * sw + sx) * stride;
                    let r = i32::from(frame.bytes[p]);
                    let g = i32::from(frame.bytes[p + 1]);
                    let b = i32::from(frame.bytes[p + 2]);
                    let u = ((-43 * r - 84 * g + 127 * b + 128) >> 8) + 128;
                    let v = ((127 * r - 106 * g - 21 * b + 128) >> 8) + 128;
                    uv_row[cx * 2] = u.clamp(0, 255) as u8;
                    uv_row[cx * 2 + 1] = v.clamp(0, 255) as u8;
                }
            }
        }
    }
    Some((tw_u32, th_u32))
}

fn open_call_video_decoder(
    decoder_slot: &mut Option<VideoDecoder>,
    codec_slot: &mut Option<VideoCodec>,
    frames_slot: &mut Option<DecodedFrames>,
    codec: VideoCodec,
) {
    let mut dec_cfg = DecoderConfig::new(codec, 1280, 720, DecoderOutput::Frames { depth: 4 });
    dec_cfg.input_wait = Duration::ZERO;
    dec_cfg.order = DecodeOrder::LowLatency;
    match VideoDecoder::new(dec_cfg) {
        Ok(decoder) => {
            *frames_slot = Some(decoder.frames());
            *decoder_slot = Some(decoder);
            *codec_slot = Some(codec);
        }
        Err(err) => {
            log::debug!("call {codec:?} hardware decoder unavailable: {err}");
        }
    }
}

fn dispatch_tgcalls_signaling(
    c: &mut TelegramClient,
    call_id: i64,
    access_hash: i64,
    payloads: Vec<Vec<u8>>,
) {
    for data in payloads {
        dispatch_call_action(
            c,
            CallAction::SendSignalingData {
                call_id,
                access_hash,
                data,
            },
        );
    }
}

fn send_tgcalls_udp(slot: &mut Option<UdpSocketHandle>, packets: &[(SocketAddr, Vec<u8>)]) {
    if let Some(ref mut udp) = *slot {
        for (dest, data) in packets {
            if let Err(err) = udp.try_send_to(data, *dest) {
                log::debug!("tgcalls UDP send failed to {dest}: {err}");
            }
        }
    }
}

fn send_udp_datagrams(slot: &mut Option<UdpSocketHandle>, packets: &[OutboundDatagram]) {
    if let Some(ref mut udp) = *slot {
        send_udp_datagrams_on(udp, packets);
    }
}

fn send_udp_datagrams_on(udp: &mut UdpSocketHandle, packets: &[OutboundDatagram]) {
    for pkt in packets {
        if let Err(err) = udp.try_send_to(&pkt.bytes, pkt.to) {
            log::debug!("UDP send failed to {}: {err}", pkt.to);
        }
    }
}
