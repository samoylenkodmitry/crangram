//! Encrypted 1:1 VoIP signaling, media pumping, IPv6 fallback, and ended-state holdback.

use core::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

use crangram_tl::{
    TlDeserialize,
    api::{enums, functions, types},
};
use crangram_voip::{
    audio::FRAME_SAMPLES_20MS,
    protocol::{
        CallAction, CallEndReason, CallEndpoint, CallMedia, CallState, DhParams, EndpointKind,
        OutboundDatagram, VOIP_MAX_LAYER, VOIP_MIN_LAYER, VoipCallSession,
    },
};
use cranpose_services::{
    UdpSocketHandle, acquire_background_work, fill_random, sockets, unix_time_ms,
};
use zeroize::Zeroize;

use super::{ActiveCall, PendingRpc, TelegramClient, random_i32, secret, sync};
use crate::{
    audio_bridge::AudioMode,
    model::ChatId,
    updates::{UserRecord, extract_call_endpoints, extract_discard_reason},
};

const CALL_AUDIO_TARGET_BUFFER: usize = FRAME_SAMPLES_20MS * 5;
const MAX_UDP_READS_PER_TICK: usize = 32;
const CALL_ENDED_DISPLAY_MS: u64 = 2_500;
const CALL_UI_TICK_INTERVAL_MS: u64 = 100;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct CallUiState {
    state: CallState,
    emojis: Option<[&'static str; 4]>,
    muted: bool,
    peer_muted: bool,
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
    c.pending_call_request = Some((user_id, access_hash, peer_name, media));
    c.send_rpc_tracked(&functions::phone::GetCallConfig, PendingRpc::GetCallConfig);
    secret::request_dh_config(c);
}

pub(crate) fn handle_accept_call(c: &mut TelegramClient) {
    c.send_rpc_tracked(&functions::phone::GetCallConfig, PendingRpc::GetCallConfig);
    let action_res = c.active_call.as_mut().map(|call| call.session.accept());
    match action_res {
        Some(Ok(action)) => {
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
        let muted = call.session.metrics(unix_time_ms()).muted;
        call.session.set_muted(!muted);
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
    if let Some(ref mut call) = c.active_call
        && call.call_id == Some(phone_call_id)
        && let Ok(packets) = call.session.on_signaling_data(data, now_ms)
    {
        send_udp_datagrams(&mut call.udp, &packets);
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
                start_call_media(c);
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
        library_versions: vec!["5.0.0".to_owned()],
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

fn start_call_media(c: &mut TelegramClient) {
    c.voice_player.stop(&mut c.audio);
    let Some(ref mut call) = c.active_call else {
        return;
    };
    if call.udp.is_none() {
        call.udp = bind_call_udp(&call.endpoints);
    }
    if call.bg_lease.is_none() {
        call.bg_lease = Some(acquire_background_work("Active Telegram call"));
    }
    if let Err(err) = c.audio.start_capture(AudioMode::Call) {
        log::warn!("failed to start call capture: {err}");
    }
    if let Err(err) = c.audio.start_playback() {
        log::warn!("failed to start call playback: {err}");
    }
}

fn bind_call_udp(endpoints: &[CallEndpoint]) -> Option<UdpSocketHandle> {
    let has_v6 = endpoints.iter().any(|ep| ep.addr.is_ipv6());
    let has_v4 = endpoints.iter().any(|ep| ep.addr.is_ipv4());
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
        call.udp = None;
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
    let Some(ref mut call) = c.active_call else {
        return;
    };
    if let Some(ref mut udp) = call.udp {
        let mut buf = [0u8; 2048];
        for _ in 0..MAX_UDP_READS_PER_TICK {
            match udp.try_recv_from(&mut buf) {
                Ok((n, from)) => {
                    if let Ok(replies) = call.session.on_udp_datagram(from, &buf[..n], now_ms) {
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
            && let Ok(Some(pkt)) = call.session.push_capture_pcm_20ms(&frame, now_ms, &entropy)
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
        active_endpoint: metrics.active_endpoint,
    };
    let state_changed = call.last_ui_state != Some(ui_state);
    call.last_ui_state = Some(ui_state);
    if state_changed || now_ms.saturating_sub(c.last_call_ui_tick_ms) >= CALL_UI_TICK_INTERVAL_MS {
        c.last_call_ui_tick_ms = now_ms;
        c.mark_dirty();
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
