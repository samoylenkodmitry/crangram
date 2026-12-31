//! Public owner settings and Telegram requests in an offline session.
use std::sync::{Arc, Mutex};

use crangram_client::{BusinessSchedule as Week, BusinessTimezones, ClientCommand};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{
        enums,
        functions::{account::UpdateBusinessWorkHours, help::GetTimezonesList, users::GetFullUser},
        types,
    },
};

use super::{
    super::support::{ACCOUNT, Reply, SignedIn, blobs::lock},
    sample_user_full,
};

const ZONE: &str = "Europe/Belgrade";
type Requests = Arc<Mutex<Vec<UpdateBusinessWorkHours>>>;

fn owner(away: bool, log: Requests) -> SignedIn {
    let mut first_load = true;
    let mut app = SignedIn::new(move |query| {
        if GetFullUser::from_bytes(query).is_ok() {
            if !std::mem::take(&mut first_load) {
                return Reply::Result(false.to_bytes());
            }
            let mut full = sample_user_full(ACCOUNT, None, None, None, None, 0);
            full.business_work_hours = Some(types::BusinessWorkHours {
                open_now: true,
                timezone_id: ZONE.into(),
                weekly_open: vec![types::BusinessWeeklyOpen {
                    start_minute: 480,
                    end_minute: 720,
                }],
            });
            if away {
                full.business_away_message = Some(types::BusinessAwayMessage {
                    offline_only: false,
                    shortcut_id: 5,
                    schedule: enums::BusinessAwayMessageSchedule::OutsideWorkHours(
                        types::BusinessAwayMessageScheduleOutsideWorkHours,
                    ),
                    recipients: types::BusinessRecipients {
                        existing_chats: true,
                        new_chats: true,
                        contacts: true,
                        non_contacts: true,
                        exclude_selected: false,
                        users: None,
                    },
                });
            }
            return Reply::Result(
                types::users::UserFull {
                    full_user: full,
                    chats: vec![],
                    users: vec![],
                }
                .to_bytes(),
            );
        }
        if GetTimezonesList::from_bytes(query).is_ok() {
            return Reply::Result(
                types::help::TimezonesList {
                    hash: 11,
                    timezones: vec![types::Timezone {
                        id: ZONE.into(),
                        name: "Belgrade".into(),
                        utc_offset: 3600,
                    }],
                }
                .to_bytes(),
            );
        }
        if let Ok(request) = UpdateBusinessWorkHours::from_bytes(query) {
            let mut calls = lock(&log);
            calls.push(request);
            return Reply::Result((calls.len() > 1).to_bytes());
        }
        Reply::unknown()
    });
    app.client.dispatch(ClientCommand::LoadSelfExtendedProfile);
    app.client.dispatch(ClientCommand::LoadBusinessTimezones);
    assert!(app.tick_until(|c| {
        let state = &c.snapshot_ref().self_extended_profile;
        state.loaded
            && matches!(&state.business_timezones,BusinessTimezones::Ready(z) if z.as_ref()==[ZONE])
    }));
    app
}

fn change(app: &mut SignedIn, previous: Option<Week>, hours: Option<Week>) {
    app.client
        .dispatch(ClientCommand::UpdateBusinessHours { previous, hours });
    app.client.tick();
    assert!(app.tick_until(|c| !c.snapshot_ref().self_extended_profile.busy));
}

fn current(app: &SignedIn) -> Option<Week> {
    app.client
        .snapshot_ref()
        .self_extended_profile
        .business_schedule
        .clone()
}

#[test]
fn only_reviewed_hours_in_a_known_zone_take_effect_after_telegram_accepts() {
    let log = Requests::default();
    let mut app = owner(false, Arc::clone(&log));
    let previous = current(&app).expect("owner schedule");
    assert_eq!(previous.daily_ranges()[0], "08:00-12:00");
    let rows = [
        "01:00-02:00, 10:00-12:00, 08:00-10:30, 13:15-16:00",
        "",
        "",
        "",
        "",
        "",
        "22:00-01:00",
    ];
    let next = Week::parse(ZONE, rows).expect("week");
    assert_eq!(
        next.daily_ranges()[0],
        "00:00-02:00, 08:00-12:00, 13:15-16:00"
    );
    change(&mut app, None, Some(next.clone()));
    change(
        &mut app,
        Some(previous.clone()),
        Some(Week::parse("Unknown", rows).expect("week")),
    );
    assert!(lock(&log).is_empty());
    change(&mut app, Some(previous.clone()), Some(next.clone()));
    assert_eq!(current(&app).as_ref(), Some(&previous));
    assert!(
        app.client
            .snapshot_ref()
            .self_extended_profile
            .error
            .is_some()
    );
    change(&mut app, Some(previous.clone()), Some(next.clone()));
    assert_eq!(current(&app).as_ref(), Some(&next));
    {
        let calls = lock(&log);
        let req = calls[1].business_work_hours.as_ref().expect("publish");
        assert_eq!(req.timezone_id, ZONE);
        assert!(!req.open_now);
        assert_eq!(
            req.weekly_open
                .iter()
                .map(|v| (v.start_minute, v.end_minute))
                .collect::<Vec<_>>(),
            [(480, 720), (795, 960), (9960, 10200)]
        );
    }
    change(&mut app, Some(previous), None);
    assert_eq!(lock(&log).len(), 2);
    change(&mut app, Some(next), None);
    assert!(current(&app).is_none());
    assert!(
        !app.client
            .snapshot_ref()
            .self_extended_profile
            .business_hours_set
    );
    assert!(lock(&log)[2].business_work_hours.is_none());
}

#[test]
fn a_failed_refresh_blocks_changes_to_the_cached_week() {
    let log = Requests::default();
    let mut app = owner(false, Arc::clone(&log));
    let previous = current(&app);
    app.client.dispatch(ClientCommand::LoadSelfExtendedProfile);
    assert!(app.tick_until(|c| c.snapshot_ref().self_extended_profile.error.is_some()));
    change(&mut app, previous, None);
    assert!(lock(&log).is_empty());
}

#[test]
fn removing_hours_must_preserve_the_outside_hours_reply() {
    let log = Requests::default();
    let mut app = owner(true, Arc::clone(&log));
    let previous = current(&app);
    change(&mut app, previous.clone(), None);
    assert!(
        app.client
            .snapshot_ref()
            .self_extended_profile
            .error
            .as_deref()
            .is_some_and(|s| s.contains("away reply"))
    );
    assert_eq!(current(&app), previous);
    assert!(lock(&log).is_empty());
}

#[test]
fn the_editor_rejects_invalid_times_and_excess_periods_but_round_trips_whole_days() {
    for bad in [
        "",
        "09:00-9:00",
        "24:00-09:00",
        "12:00-24:01",
        "9:60-11:00",
        "09:00-11:00,",
        "09:00-10:00,11:00-12:00,13:00-14:00,15:00-16:00,17:00-18:00",
    ] {
        assert!(Week::parse(ZONE, [bad; 7]).is_err(), "{bad}");
    }
    for days in [
        ["00:00-24:00"; 7],
        ["00:00-24:00", "00:00-09:00", "", "", "", "", "23:00-05:30"],
    ] {
        let week = Week::parse(ZONE, days).expect("week");
        assert_eq!(
            Week::parse(ZONE, week.daily_ranges().each_ref().map(String::as_str)),
            Ok(week)
        );
    }
}

#[test]
fn failed_zone_lookup_can_retry_without_replacing_the_business_schedule() {
    let mut first_lookup = true;
    let mut app = SignedIn::new(move |query| {
        if let Ok(req) = GetTimezonesList::from_bytes(query) {
            assert_eq!(req.hash, 0);
            if std::mem::take(&mut first_lookup) {
                return Reply::Result(false.to_bytes());
            }
            let timezones = [ZONE, "Asia/Tokyo", "", ZONE]
                .into_iter()
                .map(|id| types::Timezone {
                    id: id.to_owned(),
                    name: String::new(),
                    utc_offset: 0,
                })
                .collect();
            return Reply::Result(
                types::help::TimezonesList {
                    hash: 42,
                    timezones,
                }
                .to_bytes(),
            );
        }
        Reply::unknown()
    });
    app.client.dispatch(ClientCommand::LoadBusinessTimezones);
    assert!(app.tick_until(
        |c| c.snapshot_ref().self_extended_profile.business_timezones
            == BusinessTimezones::Unavailable
    ));
    app.client.dispatch(ClientCommand::LoadBusinessTimezones);
    assert!(app.tick_until(|c|matches!(&c.snapshot_ref().self_extended_profile.business_timezones,BusinessTimezones::Ready(ids) if ids.as_ref()==["Asia/Tokyo",ZONE])));
    assert!(current(&app).is_none());
}
