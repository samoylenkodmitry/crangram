//! The server independently numbers membership and verification pages.
use crangram_tl::api::{enums, functions, types};
use crangram_voip::conference::{Conference, ConferenceError};

use super::{
    Active, DirtySlices, GroupCallRef, Operation, PendingRpc, Request, TelegramClient, abort,
    extract_input_group_call, input_group_call, now, request,
};

const MAIN: usize = 0;
const VERIFICATION: usize = 1;
// https://core.telegram.org/api/end-to-end/group-calls#handling-updates
const PAGE: i32 = 50;

pub(super) use crate::updates::receipts::items;

fn pages(
    value: &enums::Updates,
    call: GroupCallRef,
    index: usize,
) -> impl Iterator<Item = &types::UpdateGroupCallChainBlocks> {
    items(value).iter().filter_map(move |item| match item {
        enums::Update::GroupCallChainBlocks(p)
            if extract_input_group_call(&p.call) == Some(call)
                && usize::try_from(p.sub_chain_id) == Ok(index) =>
        {
            Some(p.as_ref())
        }
        _ => None,
    })
}

pub(super) fn confirm(
    crypto: &mut Conference,
    call: GroupCallRef,
    value: &enums::Updates,
) -> Result<([i32; 2], Vec<u8>), String> {
    let mut next = [None; 2];
    let mut commit = None;
    for index in [MAIN, VERIFICATION] {
        for page in pages(value, call, index) {
            if start(page).is_none() {
                return Err("Invalid conference offset".into());
            }
            for bytes in &page.blocks {
                if index == MAIN {
                    commit = Some(crypto.membership(bytes, now()).map_err(|e| e.to_string())?);
                } else if crypto
                    .verification(bytes)
                    .map_err(|e| e.to_string())?
                    .is_some()
                {
                    return Err("Unsolicited conference reveal".into());
                }
            }
            next[index] = Some(page.next_offset);
        }
    }
    match (next, commit) {
        ([Some(main), Some(verification)], Some(block)) => Ok(([main, verification], block)),
        _ => Err("Telegram did not confirm both conference chains".into()),
    }
}

fn start(page: &types::UpdateGroupCallChainBlocks) -> Option<i32> {
    page.next_offset
        .checked_sub(i32::try_from(page.blocks.len()).ok()?)
        .filter(|n| *n >= 0)
}

pub(super) enum PageStatus {
    Unrelated,
    Complete,
    More,
}

// An empty page at the requested offset confirms a successful refresh.
// Stale pages or updates for a different call cannot dismiss a warning.
pub(super) fn page_status(
    c: &TelegramClient,
    index: usize,
    offset: i32,
    value: &enums::Updates,
) -> PageStatus {
    let Some(visit) = &c.conference else {
        return PageStatus::Unrelated;
    };
    let mut status = PageStatus::Unrelated;
    for page in pages(value, visit.call, index) {
        if page.next_offset < offset {
            continue;
        }
        if page.blocks.len() == PAGE as usize {
            return PageStatus::More;
        }
        status = PageStatus::Complete;
    }
    status
}

pub(super) fn record_refresh(c: &mut TelegramClient, index: usize, status: super::RefreshStatus) {
    let Some(visit) = &mut c.conference else {
        return;
    };
    let Some(active) = &mut visit.active else {
        return;
    };
    let Some(chat) = c
        .group_call
        .conference
        .as_mut()
        .filter(|chat| chat.visit == visit.id)
    else {
        return;
    };
    active.refresh[index] = status;
    let any_delayed = active.refresh.contains(&super::RefreshStatus::Delayed);
    if chat.refresh_delayed != any_delayed {
        chat.refresh_delayed = any_delayed;
        c.mark_dirty_slices(DirtySlices::CALL);
    }
}

pub(super) fn publish(c: &mut TelegramClient, height: i32, block: Vec<u8>) -> Result<(), String> {
    let Some(visit) = &c.conference else {
        return Ok(());
    };
    let id = visit.id;
    let req = functions::phone::SendConferenceCallBroadcast {
        call: input_group_call(visit.call),
        block,
    };
    super::tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::Conference(Request {
            id,
            operation: Operation::Publish {
                height,
                block: req.block.clone(),
            },
        }),
    )
    .map(|_| ())
}

pub(super) fn retry(c: &mut TelegramClient, height: i32, block: Vec<u8>) {
    if let Some(active) = c.conference.as_mut().and_then(|v| v.active.as_mut()) {
        active.retry = Some((height, block));
    }
}

fn joined_visit(c: &TelegramClient) -> Option<u64> {
    let chat = c.group_call.joined_conference()?;
    let visit = c.conference.as_ref()?;
    (c.link.is_ready()
        && chat.visit == visit.id
        && chat.call_ref == visit.call
        && visit.active.is_some())
    .then_some(visit.id)
}

pub(super) fn fetch(c: &mut TelegramClient, index: usize) {
    if joined_visit(c).is_none() {
        return;
    }
    let Some(visit) = &c.conference else { return };
    let Some(active) = &visit.active else { return };
    // A gap in a fetched page must not recursively request that same range.
    if active.reading == Some(index) {
        return;
    }
    if c.pending_rpcs.values().any(|rpc| {
        matches!(rpc,PendingRpc::Conference(r)
        if r.id==visit.id && matches!(r.operation, Operation::Page { chain, .. } if chain == index))
    }) {
        return;
    }
    let req = functions::phone::GetGroupCallChainBlocks {
        call: input_group_call(visit.call),
        sub_chain_id: index as i32,
        offset: active.offsets[index],
        limit: PAGE,
    };
    let id = visit.id;
    let operation = Operation::Page {
        chain: index,
        offset: req.offset,
    };
    if let Err(reason) = request(c, id, &req, operation) {
        abort(c, &reason);
    }
}

pub(in crate::client) fn refresh(c: &mut TelegramClient, id: u64) {
    if joined_visit(c) != Some(id) {
        return;
    }
    let Some(active) = c
        .conference
        .as_mut()
        .filter(|v| v.id == id)
        .and_then(|v| v.active.as_mut())
    else {
        return;
    };
    active.crypto.expire(now());
    if let Some((height, block)) = active.retry.take()
        && active.crypto.height() == Some(height)
        && let Err(reason) = publish(c, height, block)
    {
        abort(c, &reason);
        return;
    }
    fetch(c, MAIN);
    fetch(c, VERIFICATION);
}

fn apply(
    active: &mut Active,
    chain: usize,
    page: &types::UpdateGroupCallChainBlocks,
) -> Result<Option<Vec<u8>>, ConferenceError> {
    let start = start(page).ok_or(ConferenceError::Chain)?;
    let mut outgoing = None;
    for (offset, bytes) in (start..page.next_offset).zip(&page.blocks) {
        if offset < active.offsets[chain] {
            continue;
        }
        if offset > active.offsets[chain] {
            return Err(ConferenceError::Ahead);
        }
        if chain == MAIN {
            outgoing = Some(active.crypto.membership(bytes, now())?);
            active.retry = None;
        } else if let Some(reveal) = active.crypto.verification(bytes)? {
            outgoing = Some(reveal);
        }
        active.offsets[chain] = offset + 1;
    }
    Ok(outgoing)
}

pub(in crate::client) fn blocks(c: &mut TelegramClient, page: &types::UpdateGroupCallChainBlocks) {
    if joined_visit(c).is_none() {
        return;
    }
    let Some(visit) = &mut c.conference else {
        return;
    };
    if extract_input_group_call(&page.call) != Some(visit.call) {
        return;
    }
    let Some(active) = &mut visit.active else {
        return;
    };
    let index = match page.sub_chain_id {
        0 => MAIN,
        1 => VERIFICATION,
        _ => return,
    };
    let Some(first) = start(page) else {
        abort(c, "Invalid conference update");
        return;
    };
    active.required_offsets[index] = active.required_offsets[index].max(page.next_offset);
    if first > active.offsets[index] {
        // Stop sending to the old membership as soon as a gap is visible.
        if let Some(chat) = &mut c.group_call.conference {
            chat.emojis = None;
        }
        c.mark_dirty_slices(DirtySlices::CALL);
        super::super::room_audio::membership_changed(c);
        fetch(c, index);
        return;
    }
    if page.next_offset <= active.offsets[index] {
        return;
    }
    let outgoing = match apply(active, index, page) {
        Ok(outgoing) => outgoing,
        // Verification can arrive ahead of a membership change. Recover the
        // membership first and retain the verification cursor for the next page.
        Err(ConferenceError::Ahead) => {
            if let Some(chat) = &mut c.group_call.conference {
                chat.emojis = None;
            }
            c.mark_dirty_slices(DirtySlices::CALL);
            super::super::room_audio::membership_changed(c);
            fetch(c, MAIN);
            return;
        }
        Err(reason) => {
            abort(c, &reason.to_string());
            return;
        }
    };
    if let Some(chat) = &mut c.group_call.conference {
        chat.participants = active.crypto.participants();
        let symbols = active.crypto.fingerprint();
        chat.verification = active.crypto.verification_progress();
        chat.emojis = if active.offsets == active.required_offsets {
            symbols
        } else {
            None
        };
        if chat.emojis.is_some() {
            visit.recovering = false;
        }
    }
    let height = active.crypto.height();
    super::super::room_audio::membership_changed(c);
    c.mark_dirty_slices(DirtySlices::CALL);
    if let (Some(block), Some(height)) = (outgoing, height)
        && let Err(reason) = publish(c, height, block)
    {
        abort(c, &reason);
    }
}
