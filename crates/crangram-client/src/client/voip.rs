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
        BaselineH264Encoder, TgCallsConfig, TgCallsOutput, TgCallsSession, VideoRxCodec,
        WebRtcIceServer,
    },
};
use cranpose_services::{
    AccessUnit, CameraError, CameraState, DecoderConfig, DecoderOutput, LensFacing,
    UdpSocketHandle, VideoCodec, VideoDecoder, acquire_background_work, camera, camera_lenses,
    camera_state, fill_random, latest_camera_frame, sockets, start_camera, stop_camera,
    unix_time_ms,
};
use zeroize::Zeroize;

use super::{ActiveCall, PendingRpc, TelegramClient, random_i32, secret, sync};
use crate::{
    audio_bridge::AudioMode,
    model::ChatId,
    updates::{UserRecord, extract_call_endpoints, extract_discard_reason, extract_webrtc_servers},
};

const CALL_AUDIO_TARGET_BUFFER: usize = FRAME_SAMPLES_20MS * 5;
const MAX_UDP_READS_PER_TICK: usize = 128;
const CALL_ENDED_DISPLAY_MS: u64 = 2_500;
const CALL_UI_TICK_INTERVAL_MS: u64 = 100;
const VIDEO_TX_INTERVAL_MS: u64 = 100;
const VIDEO_TX_RTP_STEP_90KHZ: u32 = 9_000;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct CallUiState {
    state: CallState,
    emojis: Option<[&'static str; 4]>,
    muted: bool,
    peer_muted: bool,
    local_video_active: bool,
    peer_video_active: bool,
    peer_video_rotation: i32,
    active_endpoint: Option<EndpointKind>,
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
    c.pending_call_request = Some((user_id, resolved_hash, peer_name, media));
    c.send_rpc_tracked(&functions::phone::GetCallConfig, PendingRpc::GetCallConfig);
    secret::request_dh_config(c);
}

fn format_camera_error(err: &CameraError) -> String {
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
    let lenses = camera_lenses();
    if lenses.active.is_none()
        && let Some(front) = lenses
            .lenses
            .iter()
            .find(|lens| lens.facing == LensFacing::Front)
        && let Some(cam) = camera()
    {
        let _ = cam.use_lens(&front.id);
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
            end_call_with_reason(c, CallEndReason::Disconnect, Some(err.to_string()));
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
        end_call_with_reason(c, CallEndReason::Hangup, None);
    }
}

pub(crate) fn handle_toggle_call_mute(c: &mut TelegramClient) {
    if let Some(ref mut call) = c.active_call {
        let next_muted = !call.session.metrics(unix_time_ms()).muted;
        call.session.set_muted(next_muted);
        if let Some(ref mut tg) = call.tgcalls {
            tg.set_muted(next_muted);
        }
        c.mark_dirty();
    }
}

pub(crate) fn handle_toggle_call_speaker(c: &mut TelegramClient) {
    if let Some(ref mut call) = c.active_call {
        let speaker = call.session.metrics(unix_time_ms()).speaker;
        call.session.set_speaker(!speaker);
        c.mark_dirty();
    }
}

pub(crate) fn handle_toggle_call_video(c: &mut TelegramClient) {
    let banner = {
        let Some(ref mut call) = c.active_call else {
            return;
        };
        let next = !call.local_video_active;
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

pub(crate) fn on_call_config(c: &mut TelegramClient, body: &[u8]) {
    if let Ok(cfg) = types::DataJson::from_bytes(body) {
        c.call_config_json = Some(cfg.data);
    }
}

pub(crate) fn on_call_rpc_error(c: &mut TelegramClient, message: String) {
    if c.active_call.is_some() || c.pending_call_request.is_some() {
        c.pending_call_request = None;
        end_call_with_reason(c, CallEndReason::Disconnect, Some(message));
    } else {
        c.status_banner = Some(message);
        c.mark_dirty();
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
    c.call_ended_at_ms = None;
    c.active_call = Some(ActiveCall {
        session,
        tgcalls: None,
        tgcalls_connected_at_ms: None,
        video_decoder: None,
        video_decoder_codec: None,
        remote_video_frames: None,
        video_rx_pts_us: 0,
        video_rx_submitted: 0,
        h264_encoder: BaselineH264Encoder::new(),
        local_video_active: media.is_video(),
        camera_started: false,
        last_camera_seq: 0,
        last_video_tx_ms: 0,
        video_tx_ts: 0,
        pending_signaling: Vec::new(),
        peer_name,
        media,
        call_id: None,
        access_hash: None,
        endpoints: Vec::new(),
        udp: None,
        bg_lease: None,
        end_reason: None,
        last_ui_state: None,
    });
    let mut camera_banner = None;
    {
        let Some(ref mut call) = c.active_call else {
            return;
        };
        if call.local_video_active && !call.camera_started {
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
    c.maybe_notify(&peer_name, "Incoming call", ChatId::User(req.admin_id));
    c.call_ended_at_ms = None;
    c.active_call = Some(ActiveCall {
        session,
        tgcalls: None,
        tgcalls_connected_at_ms: None,
        video_decoder: None,
        video_decoder_codec: None,
        remote_video_frames: None,
        video_rx_pts_us: 0,
        video_rx_submitted: 0,
        h264_encoder: BaselineH264Encoder::new(),
        local_video_active: media.is_video(),
        camera_started: false,
        last_camera_seq: 0,
        last_video_tx_ms: 0,
        video_tx_ts: 0,
        pending_signaling: Vec::new(),
        peer_name,
        media,
        call_id: Some(req.id),
        access_hash: Some(req.access_hash),
        endpoints: Vec::new(),
        udp: None,
        bg_lease: None,
        end_reason: None,
        last_ui_state: None,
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
            if let Some(ref mut call) = c.active_call {
                call.end_reason = Some(reason);
                call.session.on_call_discarded(reason);
            }
            end_call_with_reason(c, reason, None);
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
    c.voice_player.stop(&mut c.audio);
    let mut initial_signaling: Option<(i64, i64, Vec<Vec<u8>>)> = None;
    let mut camera_banner: Option<String> = None;
    {
        let Some(ref mut call) = c.active_call else {
            return;
        };
        if call.udp.is_none() {
            call.udp = bind_call_udp(&call.endpoints, &webrtc_servers);
        }
        if call.tgcalls.is_none()
            && !webrtc_servers.is_empty()
            && let Some(call_key) = call.session.shared_key().copied()
        {
            let mut entropy = [0u8; 32];
            if fill_random(&mut entropy).is_ok() {
                let now_ms = unix_time_ms();
                let mut key_copy = call_key;
                let mut rx_video_codecs = Vec::new();
                if VideoDecoder::capabilities(VideoCodec::H264).is_ok() {
                    rx_video_codecs.push(VideoRxCodec::H264);
                }
                if VideoDecoder::capabilities(VideoCodec::Vp9).is_ok() {
                    rx_video_codecs.push(VideoRxCodec::Vp9);
                }
                if rx_video_codecs.is_empty() {
                    rx_video_codecs.push(VideoRxCodec::H264);
                }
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
        if call.video_decoder.is_none() {
            open_call_video_decoder(
                &mut call.video_decoder,
                &mut call.video_decoder_codec,
                &mut call.remote_video_frames,
                VideoCodec::H264,
            );
        }
        if call.local_video_active && !call.camera_started {
            camera_banner = ensure_call_camera_started(call);
        }
        if call.bg_lease.is_none() {
            call.bg_lease = Some(acquire_background_work("Active Telegram call"));
        }
    }
    if let Some(msg) = camera_banner {
        c.status_banner = Some(msg);
    }
    if let Some((call_id, access_hash, payloads)) = initial_signaling {
        dispatch_tgcalls_signaling(c, call_id, access_hash, payloads);
    }
    if let Err(err) = c.audio.start_capture(AudioMode::Call) {
        log::warn!("failed to start call capture: {err}");
    }
    if let Err(err) = c.audio.start_playback() {
        log::warn!("failed to start call playback: {err}");
    }
}

fn bind_call_udp(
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
    sockets()
        .bind_udp(primary)
        .or_else(|_| sockets().bind_udp(fallback))
        .ok()
}

fn end_call_with_reason(c: &mut TelegramClient, reason: CallEndReason, banner: Option<String>) {
    c.audio.stop_capture();
    c.audio.stop_playback();
    if let Some(ref mut call) = c.active_call {
        if call.camera_started {
            stop_camera();
            call.camera_started = false;
        }
        call.local_video_active = false;
        call.video_decoder = None;
        call.video_decoder_codec = None;
        call.remote_video_frames = None;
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
    c.audio.stop_capture();
    c.audio.stop_playback();
    if let Some(ref call) = c.active_call
        && call.camera_started
    {
        stop_camera();
    }
    c.active_call = None;
    c.call_ended_at_ms = None;
    c.mark_dirty();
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
    let mut camera_banner: Option<String> = None;
    let mut mark_dirty = false;
    {
        let Some(ref mut call) = c.active_call else {
            return;
        };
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
                for _ in 0..MAX_UDP_READS_PER_TICK {
                    match udp.try_recv_from(&mut buf) {
                        Ok((n, from)) => {
                            if let Err(err) = tg.handle_udp(from, local_addr, &buf[..n], now_ms) {
                                log::debug!("tgcalls UDP ignored/failed: {err}");
                            }
                        }
                        Err(_) => break,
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
                let target_codec = match au.codec {
                    VideoRxCodec::H264 => VideoCodec::H264,
                    VideoRxCodec::Vp9 => VideoCodec::Vp9,
                };
                if call.video_decoder_codec != Some(target_codec) {
                    open_call_video_decoder(
                        &mut call.video_decoder,
                        &mut call.video_decoder_codec,
                        &mut call.remote_video_frames,
                        target_codec,
                    );
                    mark_dirty = true;
                }
                if let Some(ref mut decoder) = call.video_decoder {
                    call.video_rx_pts_us = call.video_rx_pts_us.saturating_add(33_333);
                    let unit = AccessUnit {
                        data: &au.data,
                        timestamp: Duration::from_micros(call.video_rx_pts_us),
                        metadata: 0,
                    };
                    match decoder.submit(unit) {
                        Ok(()) => {
                            call.video_rx_submitted += 1;
                            if call.video_rx_submitted == 1 {
                                log::info!(
                                    "call video decoder submitted first {:?} frame ({} bytes, keyframe={})",
                                    target_codec,
                                    au.data.len(),
                                    au.is_keyframe
                                );
                            }
                        }
                        Err(cranpose_services::DecoderError::NeedsKeyframe) => {
                            tg.request_keyframe(now_ms);
                        }
                        Err(err) => {
                            log::debug!("call video decoder submit skipped: {err}");
                        }
                    }
                }
            }
            if call.local_video_active
                && tg.is_connected()
                && now_ms.saturating_sub(call.last_video_tx_ms) >= VIDEO_TX_INTERVAL_MS
                && let Some(cam_frame) = latest_camera_frame()
                && cam_frame.sequence != call.last_camera_seq
            {
                call.last_camera_seq = cam_frame.sequence;
                call.last_video_tx_ms = now_ms;
                let upright = cam_frame.upright_rgba8();
                let annex_b =
                    call.h264_encoder
                        .encode_rgba(&upright.rgba, upright.width, upright.height);
                if !annex_b.is_empty() {
                    call.video_tx_ts = call.video_tx_ts.wrapping_add(VIDEO_TX_RTP_STEP_90KHZ);
                    if let Err(err) = tg.push_video_annex_b(&annex_b, call.video_tx_ts, now_ms) {
                        log::debug!("tgcalls video push failed: {err}");
                    }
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
                state: if connected {
                    CallState::Active
                } else {
                    metrics.state
                },
                emojis: metrics.emojis,
                muted: metrics.muted,
                peer_muted: tg.is_peer_muted(),
                local_video_active: call.local_video_active,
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
            let state_changed = call.last_ui_state != Some(ui_state);
            call.last_ui_state = Some(ui_state);
            if state_changed
                || now_ms.saturating_sub(c.last_call_ui_tick_ms) >= CALL_UI_TICK_INTERVAL_MS
            {
                c.last_call_ui_tick_ms = now_ms;
                mark_dirty = true;
            }
        } else {
            if let Some(ref mut udp) = call.udp {
                let mut buf = [0u8; 2048];
                for _ in 0..MAX_UDP_READS_PER_TICK {
                    match udp.try_recv_from(&mut buf) {
                        Ok((n, from)) => {
                            if let Ok(replies) =
                                call.session.on_udp_datagram(from, &buf[..n], now_ms)
                            {
                                send_udp_datagrams_on(udp, &replies);
                            }
                        }
                        Err(_) => break,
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
                state: metrics.state,
                emojis: metrics.emojis,
                muted: metrics.muted,
                peer_muted: call.session.is_peer_muted(),
                local_video_active: call.local_video_active,
                peer_video_active: false,
                peer_video_rotation: 0,
                active_endpoint: metrics.active_endpoint,
            };
            let state_changed = call.last_ui_state != Some(ui_state);
            call.last_ui_state = Some(ui_state);
            if state_changed
                || now_ms.saturating_sub(c.last_call_ui_tick_ms) >= CALL_UI_TICK_INTERVAL_MS
            {
                c.last_call_ui_tick_ms = now_ms;
                mark_dirty = true;
            }
        }
    }
    if let Some(msg) = camera_banner {
        c.status_banner = Some(msg);
    }
    if let Some((call_id, access_hash, payloads)) = out_signaling {
        dispatch_tgcalls_signaling(c, call_id, access_hash, payloads);
    }
    if let Some(reason) = fatal_disconnect {
        end_call_with_reason(c, CallEndReason::Disconnect, Some(reason));
    } else if mark_dirty {
        c.mark_dirty();
    }
}

fn open_call_video_decoder(
    decoder_slot: &mut Option<VideoDecoder>,
    codec_slot: &mut Option<VideoCodec>,
    frames_slot: &mut Option<cranpose_services::DecodedFrames>,
    codec: VideoCodec,
) {
    let mut dec_cfg = DecoderConfig::new(codec, 1280, 720, DecoderOutput::Frames { depth: 4 });
    dec_cfg.input_wait = Duration::ZERO;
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
