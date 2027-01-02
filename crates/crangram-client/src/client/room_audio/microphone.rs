use crangram_mtproto::RpcErrorInfo;
use crangram_tl::{
    TlDeserialize,
    api::{enums, functions, types},
};

use super::super::{
    PendingRpc, TelegramClient, format_rpc_error, group_calls::input_group_call, sync, tracked_rpc,
};
use crate::{DirtySlices, audio_bridge::AudioMode};

pub(in crate::client) fn mute(c: &mut TelegramClient) {
    if let Some(session) = &mut c.room_audio {
        session.pending_unmute = false;
        session.device.stop_capture();
    }
    if let Some(state) = &mut c.group_call.audio {
        state.microphone = false;
        c.mark_dirty_slices(DirtySlices::CALL);
    }
}

pub(in crate::client) fn change(c: &mut TelegramClient, request: super::Request) {
    let super::Request { visit, enabled } = request;
    let Some(state) = c.group_call.audio.filter(|s| s.visit == visit) else {
        return;
    };
    if !enabled {
        mute(c);
    } else if c.group_call.watching_story.is_some()
        || !state.ready
        || state.microphone
        || state.changing
        || !c.group_call.open
        || !c.app_lock.visible()
        || cranpose_services::microphone_permission()
            != cranpose_services::MicrophonePermission::Granted
    {
        return;
    }
    let Some(session) = &mut c.room_audio else {
        return;
    };
    let Some(room) = c
        .group_call
        .room
        .as_ref()
        .filter(|room| session.matches(room))
    else {
        return;
    };
    if enabled
        && (c.audio.is_capturing()
            || room
                .participants
                .iter()
                .any(|p| p.is_self && p.muted && !p.can_self_unmute))
    {
        c.group_call.error = Some("The microphone is busy or the host has muted you".into());
        c.mark_dirty_slices(DirtySlices::CALL);
        return;
    }
    let request = functions::phone::EditGroupCallParticipant {
        call: input_group_call(room.call_ref),
        participant: enums::InputPeer::Self_(types::InputPeerSelf),
        muted: Some(!enabled),
        volume: None,
        raise_hand: None,
        video_stopped: None,
        video_paused: None,
        presentation_paused: None,
    };
    match tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &request,
        PendingRpc::RoomMicrophone(super::Request { visit, enabled }),
    ) {
        Ok(_) => {
            session.pending_unmute = enabled;
            if let Some(state) = &mut c.group_call.audio {
                state.changing = true;
            }
            c.group_call.error = None;
        }
        Err(reason) => c.group_call.error = Some(reason),
    }
    c.mark_dirty_slices(DirtySlices::CALL);
}

pub(in crate::client) fn confirmed(
    c: &mut TelegramClient,
    request: super::Request,
    body: &[u8],
    now_ms: u64,
) {
    let super::Request { visit, enabled } = request;
    if !c.group_call.audio.is_some_and(|s| s.visit == visit) {
        return;
    }
    let Ok(updates) = enums::Updates::from_bytes(body) else {
        failed(
            c,
            visit,
            "Telegram did not confirm the microphone change".into(),
        );
        return;
    };
    sync::process_updates(c, updates, now_ms);
    let Some(state) = c.group_call.audio.as_mut().filter(|s| s.visit == visit) else {
        return;
    };
    state.changing = false;
    let Some(session) = &mut c.room_audio else {
        return;
    };
    if let Some(room) = c
        .group_call
        .room
        .as_mut()
        .filter(|room| session.matches(room))
    {
        if enabled
            && std::mem::take(&mut session.pending_unmute)
            && state.ready
            && c.app_lock.visible()
            && c.group_call.open
            && !c.audio.is_capturing()
        {
            match session.device.start_capture(AudioMode::Call) {
                Ok(()) => {
                    room.self_muted = false;
                    state.microphone = true;
                }
                Err(reason) => {
                    change(
                        c,
                        super::Request {
                            visit,
                            enabled: false,
                        },
                    );
                    c.group_call.error = Some(format!("Microphone unavailable. {reason}"));
                }
            }
        } else {
            room.self_muted = true;
        }
    }
    c.mark_dirty_slices(DirtySlices::CALL);
}

fn failed(c: &mut TelegramClient, visit: u64, reason: String) {
    if let Some(state) = c.group_call.audio.as_mut().filter(|s| s.visit == visit) {
        state.changing = false;
        mute(c);
        c.group_call.error = Some(reason);
        c.mark_dirty_slices(DirtySlices::CALL);
    }
}

pub(in crate::client) fn rejected(c: &mut TelegramClient, visit: u64, error: &RpcErrorInfo) {
    if !super::super::conference::media_membership_lost(c, visit, error) {
        failed(c, visit, format_rpc_error(error));
    }
}
