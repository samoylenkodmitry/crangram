//! Load valid business zones on demand and submit a reviewed week.
use crangram_tl::{
    TlDeserialize,
    api::{enums::help::TimezonesList, functions},
};

use super::{PendingRpc, TelegramClient, tracked_rpc};
use crate::{
    AuthStage, AwaySchedule, BusinessSchedule, BusinessTimezones as Zones, DirtySlices, ReplyTiming,
};

pub(super) fn load(c: &mut TelegramClient) {
    if !matches!(c.auth_stage, AuthStage::Authorized)
        || matches!(
            c.self_extended_profile.business_timezones,
            Zones::Loading | Zones::Ready(_)
        )
    {
        return;
    }
    c.self_extended_profile.business_timezones = Zones::Loading;
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
    if tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &functions::help::GetTimezonesList { hash: 0 },
        PendingRpc::BusinessTimezones,
    )
    .is_err()
    {
        zones(c, None);
    }
}

pub(super) fn zones(c: &mut TelegramClient, body: Option<&[u8]>) {
    if c.self_extended_profile.business_timezones != Zones::Loading {
        return;
    }
    c.self_extended_profile.business_timezones = body
        .and_then(|b| TimezonesList::from_bytes(b).ok())
        .and_then(|list| {
            let TimezonesList::TimezonesList(value) = list else {
                return None;
            };
            let mut ids: Vec<_> = value
                .timezones
                .into_iter()
                .map(|z| z.id)
                .filter(|id| !id.trim().is_empty())
                .collect();
            ids.sort_unstable();
            ids.dedup();
            (!ids.is_empty()).then(|| Zones::Ready(ids.into()))
        })
        .unwrap_or(Zones::Unavailable);
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(super) fn update(
    c: &mut TelegramClient,
    previous: Option<BusinessSchedule>,
    hours: Option<BusinessSchedule>,
) {
    super::extended_profile::submit_business_change(c, move |c| {
        let state = &c.self_extended_profile;
        if !state.loaded
            || previous != state.business_schedule
            || state.business_hours_set != previous.is_some()
        {
            return Err("Reload your business hours before saving.".into());
        }
        if previous == hours {
            return Err("The opening hours have not changed.".into());
        }
        if let Some(schedule) = &hours {
            if !matches!(&state.business_timezones,Zones::Ready(ids) if ids.iter().any(|id|id==schedule.timezone()))
            {
                return Err("Choose a time zone from Telegram.".into());
            }
        } else if state.away.as_ref().is_some_and(|r| {
            matches!(
                r.timing,
                ReplyTiming::Away {
                    schedule: AwaySchedule::OutsideWorkHours,
                    ..
                }
            )
        }) {
            return Err("Change the away reply schedule before removing business hours.".into());
        }
        let req = functions::account::UpdateBusinessWorkHours {
            business_work_hours: hours.as_ref().map(BusinessSchedule::wire),
        };
        tracked_rpc(
            &mut c.link,
            &mut c.pending_rpcs,
            &req,
            PendingRpc::UpdateBusinessHours(hours),
        )?;
        Ok(())
    });
}

pub(super) fn finish(c: &mut TelegramClient, hours: Option<BusinessSchedule>, body: &[u8]) {
    let state = &mut c.self_extended_profile;
    state.busy = false;
    if matches!(bool::from_bytes(body), Ok(true)) {
        state.status_message = Some(
            if hours.is_some() {
                "Business hours saved."
            } else {
                "Business hours removed."
            }
            .into(),
        );
        state.business_hours_set = hours.is_some();
        state.business_schedule = hours;
        state.error = None;
    } else {
        state.error = Some("Telegram declined the business hours change.".into());
    }
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}
