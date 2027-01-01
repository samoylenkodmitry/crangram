//! Room recording runs on Telegram. Only a matching room update can supply a
//! recording time. Some mutations return an update envelope without the room.
use crangram_tl::{
    TlDeserialize,
    api::{enums, functions, types},
};

use super::{PendingRpc, TelegramClient, input_group_call, set_error, sync, tracked_rpc};
use crate::{
    ActiveGroupCall, DirtySlices, GroupCallKind, GroupCallRecordAction, GroupCallRef,
    VideoOrientation,
};

#[derive(Clone, Copy, Debug)]
enum Target {
    Audio,
    Video,
    Stopped,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Request {
    call: GroupCallRef,
    visit: u64,
    target: Target,
}

impl Request {
    fn current(self, c: &TelegramClient) -> bool {
        self.visit == c.group_call_seq
            && c.group_call
                .room
                .as_ref()
                .is_some_and(|room| room.call_ref == self.call)
    }

    fn matches(self, room: &ActiveGroupCall) -> bool {
        match self.target {
            Target::Audio => room.record_start_date.is_some() && !room.record_video_active,
            Target::Video => room.record_start_date.is_some() && room.record_video_active,
            Target::Stopped => room.record_start_date.is_none(),
        }
    }
}

pub(super) fn detach(c: &mut TelegramClient) {
    if c.pending_rpcs.values().any(|rpc| {
        matches!(rpc,
        PendingRpc::ToggleGroupCallRecord(request) | PendingRpc::ConfirmGroupCallRecord(request)
        if request.current(c))
    }) {
        c.group_call.busy = false;
    }
    c.group_call.recording_stopped = None;
}

pub(in crate::client) fn change(
    c: &mut TelegramClient,
    call: GroupCallRef,
    expected_start: Option<i32>,
    action: GroupCallRecordAction,
) {
    if c.group_call.busy || c.group_call.loading || !c.group_call.open {
        return;
    }
    let Some(room) = c
        .group_call
        .room
        .as_ref()
        .filter(|room| room.call_ref == call)
    else {
        return;
    };
    if !room.can_manage || room.kind == GroupCallKind::Conference {
        set_error(c, "Recording requires a group or broadcast host.");
        return;
    }
    let stopping = matches!(action, GroupCallRecordAction::Stop);
    if expected_start != room.record_start_date || stopping != expected_start.is_some() {
        set_error(
            c,
            "The recording changed. Review the current room before trying again.",
        );
        return;
    }
    if !stopping && room.schedule_date.is_some() {
        set_error(c, "Start the scheduled room before recording.");
        return;
    }
    if !c.link.is_ready() {
        set_error(c, "Reconnect to control room recording.");
        return;
    }
    let (target, title, video_portrait) = match action {
        GroupCallRecordAction::StartAudio { title } => (Target::Audio, title, None),
        GroupCallRecordAction::StartVideo { title, orientation } => (
            Target::Video,
            title,
            Some(orientation == VideoOrientation::Portrait),
        ),
        GroupCallRecordAction::Stop => (Target::Stopped, None, None),
    };
    let request = Request {
        call,
        visit: c.group_call_seq,
        target,
    };
    let req = functions::phone::ToggleGroupCallRecord {
        start: !stopping,
        video: video_portrait.is_some(),
        call: input_group_call(call),
        title: title.filter(|name| !name.trim().is_empty()),
        video_portrait,
    };
    c.group_call.error = None;
    c.group_call.status_message = None;
    c.group_call.recording_stopped = None;
    match tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::ToggleGroupCallRecord(request),
    ) {
        Ok(_) => c.group_call.busy = true,
        Err(error) => c.group_call.error = Some(error),
    }
    c.mark_dirty_slices(DirtySlices::CALL);
}

pub(in crate::client) fn failed(c: &mut TelegramClient, request: Request, error: String) {
    if request.current(c) {
        c.group_call.busy = false;
        c.group_call.status_message = None;
        set_error(c, &error);
    }
}

fn finish(c: &mut TelegramClient, request: Request) -> bool {
    if !request.current(c) {
        return true;
    }
    if !c
        .group_call
        .room
        .as_ref()
        .is_some_and(|room| request.matches(room))
    {
        return false;
    }
    c.group_call.busy = false;
    c.group_call.error = None;
    c.group_call.status_message = Some(match request.target {
        Target::Audio => "Audio recording started".into(),
        Target::Video => "Video recording started".into(),
        Target::Stopped => {
            c.group_call.recording_stopped = Some(request.call);
            "Recording stopped. Telegram sends the files to Saved Messages.".into()
        }
    });
    c.mark_dirty_slices(DirtySlices::CALL);
    true
}

pub(in crate::client) fn changed(
    c: &mut TelegramClient,
    request: Request,
    body: &[u8],
    now_ms: u64,
) {
    if !request.current(c) {
        return;
    }
    let Ok(updates) = enums::Updates::from_bytes(body) else {
        failed(
            c,
            request,
            "Telegram returned an unreadable recording result.".into(),
        );
        return;
    };
    c.group_call.busy = false;
    sync::process_updates(c, updates, now_ms);
    if finish(c, request) {
        return;
    }
    // Read once, without replacing the joined room or restarting its stream.
    let req = functions::phone::GetGroupCall {
        call: input_group_call(request.call),
        limit: super::PARTICIPANTS_PAGE_LIMIT,
    };
    match tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::ConfirmGroupCallRecord(request),
    ) {
        Ok(_) => c.group_call.busy = true,
        Err(error) => failed(c, request, error),
    }
}

pub(in crate::client) fn confirmed(c: &mut TelegramClient, request: Request, body: &[u8]) {
    if !request.current(c) {
        return;
    }
    if let Ok(response) = types::phone::GroupCall::from_bytes(body) {
        match response.call {
            enums::GroupCall::GroupCall(gc) if gc.id == request.call.id && !gc.min => {
                if let Some(room) = c.group_call.room.as_mut()
                    && gc.version >= room.version
                {
                    room.record_start_date = gc.record_start_date;
                    room.record_video_active =
                        gc.record_start_date.is_some() && gc.record_video_active;
                }
            }
            enums::GroupCall::Discarded(call) if call.id == request.call.id => {
                c.group_call.busy = false;
                super::broadcast_end(c, call.id);
                return;
            }
            _ => {}
        }
    }
    if !finish(c, request) {
        failed(
            c,
            request,
            "Telegram did not confirm the requested recording change.".into(),
        );
    }
}
