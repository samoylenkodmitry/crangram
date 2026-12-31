//! Account-owned automatic replies. Telegram performs all scheduling and delivery.
use crangram_tl::{
    TlDeserialize,
    api::{enums, functions::account, types},
};

use super::{PendingRpc, TelegramClient, tracked_rpc};
use crate::{
    AuthStage, AwaySchedule, BusinessAudience, BusinessReply, BusinessReplyChange as Change,
    DirtySlices, ReplyTiming, SelfExtendedProfileState, ShortcutId,
};

fn audience(raw: &types::BusinessRecipients) -> BusinessAudience {
    BusinessAudience {
        existing_chats: raw.existing_chats,
        new_chats: raw.new_chats,
        contacts: raw.contacts,
        non_contacts: raw.non_contacts,
        exclude_selected: raw.exclude_selected,
        users: raw.users.clone().unwrap_or_default(),
    }
}

pub(super) fn read(state: &mut SelfExtendedProfileState, full: &types::UserFull) {
    state.business_hours_set = full.business_work_hours.is_some();
    state.greeting = full
        .business_greeting_message
        .as_ref()
        .map(|rule| BusinessReply {
            shortcut: ShortcutId(rule.shortcut_id),
            audience: audience(&rule.recipients),
            timing: ReplyTiming::Greeting {
                inactive_days: rule.no_activity_days,
            },
        });
    state.away = full.business_away_message.as_ref().map(|rule| {
        use enums::BusinessAwayMessageSchedule as Schedule;
        let schedule = match &rule.schedule {
            Schedule::Always(_) => AwaySchedule::Always,
            Schedule::OutsideWorkHours(_) => AwaySchedule::OutsideWorkHours,
            Schedule::Custom(range) => AwaySchedule::Custom {
                start: range.start_date,
                end: range.end_date,
            },
        };
        BusinessReply {
            shortcut: ShortcutId(rule.shortcut_id),
            audience: audience(&rule.recipients),
            timing: ReplyTiming::Away {
                schedule,
                offline_only: rule.offline_only,
            },
        }
    });
}

fn recipients(
    c: &TelegramClient,
    filter: &BusinessAudience,
) -> Result<types::InputBusinessRecipients, &'static str> {
    if filter.is_empty() {
        return Err("Select at least one recipient.");
    }
    let mut users = Vec::with_capacity(filter.users.len());
    for &uid in &filter.users {
        let Some(user @ enums::InputUser::InputUser(_)) = c.input_user_for(uid) else {
            return Err("Refresh the recipient list before saving.");
        };
        users.push(user);
    }
    Ok(types::InputBusinessRecipients {
        existing_chats: filter.existing_chats,
        new_chats: filter.new_chats,
        contacts: filter.contacts,
        non_contacts: filter.non_contacts,
        exclude_selected: filter.exclude_selected,
        users: (!users.is_empty()).then_some(users),
    })
}

fn schedule(
    hours: bool,
    value: AwaySchedule,
) -> Result<enums::BusinessAwayMessageSchedule, &'static str> {
    use enums::BusinessAwayMessageSchedule as Schedule;
    match value {
        AwaySchedule::Always => Ok(Schedule::Always(types::BusinessAwayMessageScheduleAlways)),
        AwaySchedule::OutsideWorkHours if hours => Ok(Schedule::OutsideWorkHours(
            types::BusinessAwayMessageScheduleOutsideWorkHours,
        )),
        AwaySchedule::OutsideWorkHours => Err("Set opening hours before using this schedule."),
        AwaySchedule::Custom { start, end }
            if start > 0
                && start < end
                && i64::from(end) > cranpose_services::unix_time_secs() as i64 =>
        {
            Ok(Schedule::Custom(types::BusinessAwayMessageScheduleCustom {
                start_date: start,
                end_date: end,
            }))
        }
        AwaySchedule::Custom { .. } => Err("Choose an end after the start and in the future."),
    }
}

fn submit(c: &mut TelegramClient, change: Change) -> Result<(), String> {
    let profile = &c.self_extended_profile;
    let timing = change.timing();
    let current = if timing.is_greeting() {
        &profile.greeting
    } else {
        &profile.away
    };
    if !profile.loaded || current.as_ref() != change.reviewed() {
        return Err("Reload automatic replies before saving.".into());
    }
    let input = match &change {
        Change::Disable(_) => None,
        Change::Save { rule, .. } => {
            if !profile
                .quick_replies
                .entries
                .iter()
                .any(|entry| entry.id == rule.shortcut && entry.count > 0)
            {
                return Err("Select an available quick reply.".into());
            }
            Some((rule.shortcut.0, recipients(c, &rule.audience)?))
        }
    };
    let pending = PendingRpc::UpdateBusinessReply(change);
    match timing {
        ReplyTiming::Greeting { inactive_days } => {
            if input.is_some() && !ReplyTiming::GREETING_DAYS.contains(&inactive_days) {
                return Err("Choose a supported greeting interval.".into());
            }
            let message =
                input.map(
                    |(shortcut_id, recipients)| types::InputBusinessGreetingMessage {
                        shortcut_id,
                        recipients,
                        no_activity_days: inactive_days,
                    },
                );
            tracked_rpc(
                &mut c.link,
                &mut c.pending_rpcs,
                &account::UpdateBusinessGreetingMessage { message },
                pending,
            )?;
        }
        ReplyTiming::Away {
            schedule: when,
            offline_only,
        } => {
            let message = if let Some((shortcut_id, recipients)) = input {
                Some(types::InputBusinessAwayMessage {
                    shortcut_id,
                    recipients,
                    offline_only,
                    schedule: schedule(profile.business_hours_set, when)?,
                })
            } else {
                None
            };
            tracked_rpc(
                &mut c.link,
                &mut c.pending_rpcs,
                &account::UpdateBusinessAwayMessage { message },
                pending,
            )?;
        }
    }
    Ok(())
}

pub(super) fn update(c: &mut TelegramClient, change: Change) {
    if !matches!(c.auth_stage, AuthStage::Authorized)
        || c.self_extended_profile.busy
        || c.self_extended_profile.loading
    {
        return;
    }
    let result = submit(c, change);
    let state = &mut c.self_extended_profile;
    state.status_message = None;
    state.busy = result.is_ok();
    state.error = result.err();
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(super) fn finish(c: &mut TelegramClient, change: Change, body: &[u8]) {
    let state = &mut c.self_extended_profile;
    state.busy = false;
    if matches!(bool::from_bytes(body), Ok(true)) {
        let slot = if change.timing().is_greeting() {
            &mut state.greeting
        } else {
            &mut state.away
        };
        let (value, message) = match change {
            Change::Save { rule, .. } => (Some(rule), "Automatic reply saved."),
            Change::Disable(_) => (None, "Automatic reply disabled."),
        };
        *slot = value;
        state.error = None;
        state.status_message = Some(message.into());
    } else {
        state.error = Some("Telegram declined the automatic reply change.".into());
    }
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}
