//! Resolve the current time zone offset only for a profile that asks for it.
use crangram_tl::{
    TlDeserialize,
    api::{enums::help::TimezonesList, functions::help::GetTimezonesList},
};

use super::{PendingRpc, TelegramClient, tracked_rpc};
use crate::{BusinessZone, ChatId, DirtySlices};

pub(super) fn load(c: &mut TelegramClient, chat: ChatId) {
    let Some(hours) = c
        .chat_info
        .as_mut()
        .filter(|info| info.chat == chat)
        .and_then(|info| info.extended.business.hours.as_mut())
    else {
        return;
    };
    if hours.zone == BusinessZone::Loading {
        return;
    }
    hours.zone = BusinessZone::Loading;
    c.business_zone_seq = c.business_zone_seq.wrapping_add(1);
    let seq = c.business_zone_seq;
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
    if tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &GetTimezonesList { hash: 0 },
        PendingRpc::BusinessZone(seq),
    )
    .is_err()
    {
        finish(c, seq, None);
    }
}

pub(super) fn finish(c: &mut TelegramClient, seq: u64, body: Option<&[u8]>) {
    if c.business_zone_seq != seq {
        return;
    }
    let Some(hours) = c
        .chat_info
        .as_mut()
        .and_then(|info| info.extended.business.hours.as_mut())
        .filter(|hours| hours.zone == BusinessZone::Loading)
    else {
        return;
    };
    let offset = body
        .and_then(|data| TimezonesList::from_bytes(data).ok())
        .and_then(|response| {
            let TimezonesList::TimezonesList(list) = response else {
                return None;
            };
            let mut matching = list
                .timezones
                .iter()
                .filter(|zone| zone.id == hours.timezone);
            let seconds = matching.next()?.utc_offset;
            (matching.next().is_none()
                && seconds % 60 == 0
                && seconds.unsigned_abs() < 24 * 60 * 60)
                .then_some(seconds)
        });
    hours.zone = offset.map_or(BusinessZone::Unavailable, BusinessZone::Offset);
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}
