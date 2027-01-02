//! The injected clock belongs to this test process. No host time zone is assumed.
#![cfg(feature = "preview")]

#[path = "support/scheduled.rs"]
mod scheduled;
mod support;

use std::sync::{Arc, Mutex, MutexGuard};

use crangram_client::{OutboxStatus, ScheduleDate, ScheduledAction};
use cranpose_services::{ClockProvider, clear_platform_clock, set_platform_clock};
use scheduled::{queue, record, tap};

const HOUR: i32 = 3600;
const DAY: i32 = HOUR * 24;
const JAN_1: i32 = 1_893_456_000;
const CHANGE: i32 = JAN_1 + 14 * DAY + 2 * HOUR;
static CLOCK: Mutex<()> = Mutex::new(());

struct Zone {
    before: i32,
    after: i32,
}

impl ClockProvider for Zone {
    fn unix_time_ms(&self) -> u64 {
        u64::try_from(JAN_1 - DAY).expect("December") * 1000
    }
    fn monotonic_nanos(&self) -> u64 {
        0
    }
    fn local_utc_offset_secs(&self, utc: i64) -> Option<i32> {
        Some(if utc < i64::from(CHANGE) {
            self.before
        } else {
            self.after
        })
    }
}

struct Installed {
    _guard: MutexGuard<'static, ()>,
}

impl Drop for Installed {
    fn drop(&mut self) {
        clear_platform_clock();
    }
}

fn install(before: i32, after: i32) -> Installed {
    let guard = CLOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    set_platform_clock(Arc::new(Zone { before, after }));
    Installed { _guard: guard }
}

fn at(instant: i32) -> crangram_client::AppSnapshot {
    let mut snap = queue(OutboxStatus::Ready);
    Arc::make_mut(snap.outbox.as_mut().expect("queue")).messages[0].date =
        ScheduleDate::At(instant);
    snap
}

fn pick_day(robot: &mut support::Robot, day: &str) {
    tap(robot, "scheduled-edit-42");
    assert!(robot.find_by_text(day).click());
    robot.wait_for_motion();
    tap(robot, "schedule-next");
}

#[test]
fn local_outbox_and_editor_roll_back_a_day_and_use_the_destination_offset() {
    let _zone = install(-3 * HOUR - HOUR / 2, -2 * HOUR - HOUR / 2);
    let (mut robot, _) = record(at(JAN_1));
    robot
        .find_by_text("2029-12-31 20:30 UTC-03:30")
        .assert_exists();
    drop(robot);
    let snap = at(JAN_1 + 12 * HOUR);
    let original = scheduled::original(&snap);
    let (mut robot, actions) = record(snap);
    pick_day(&mut robot, "16");
    robot
        .find_by_text("2030-01-16 08:30 UTC-02:30")
        .assert_exists();
    tap(&mut robot, "schedule-apply");
    assert_eq!(
        actions.borrow().as_slice(),
        [ScheduledAction::Reschedule(
            original,
            JAN_1 + 15 * DAY + 11 * HOUR
        )]
    );
}

#[test]
fn skipped_wall_time_cannot_move_an_outbox_item() {
    let _zone = install(0, HOUR);
    let snap = at(JAN_1 + 2 * HOUR + HOUR / 2);
    let original = scheduled::original(&snap);
    let (mut robot, actions) = record(snap);
    pick_day(&mut robot, "15");
    robot.find_by_tag("schedule-skipped").assert_exists();
    assert!(!robot.find_by_tag("schedule-apply").exists());
    assert!(actions.borrow().is_empty());
    tap(&mut robot, "schedule-back");
    assert!(robot.find_by_text("16").click());
    robot.wait_for_motion();
    tap(&mut robot, "schedule-next");
    tap(&mut robot, "schedule-apply");
    assert_eq!(
        actions.borrow().as_slice(),
        [ScheduledAction::Reschedule(
            original,
            JAN_1 + 15 * DAY + HOUR + HOUR / 2
        )]
    );
}

#[test]
fn repeated_minute_preserves_the_second_occurrence_and_allows_the_first() {
    let _zone = install(HOUR, 0);
    let later = CHANGE + HOUR / 2;
    for early in [false, true] {
        let snap = at(later);
        let original = scheduled::original(&snap);
        let (mut robot, actions) = record(snap);
        tap(&mut robot, "scheduled-edit-42");
        tap(&mut robot, "schedule-next");
        robot.find_by_text("2030-01-15 02:30 UTC").assert_exists();
        if early {
            tap(&mut robot, "schedule-earlier");
            robot
                .find_by_text("2030-01-15 02:30 UTC+01:00")
                .assert_exists();
        }
        tap(&mut robot, "schedule-apply");
        let expected = if early { later - HOUR } else { later };
        assert_eq!(
            actions.borrow().as_slice(),
            [ScheduledAction::Reschedule(original, expected)]
        );
    }
}

#[test]
fn a_zone_change_before_apply_requires_confirmation_of_the_new_offset() {
    let _zone = install(0, 0);
    let snap = at(JAN_1 + 12 * HOUR);
    let original = scheduled::original(&snap);
    let (mut robot, actions) = record(snap);
    tap(&mut robot, "scheduled-edit-42");
    tap(&mut robot, "schedule-next");
    set_platform_clock(Arc::new(Zone {
        before: HOUR,
        after: HOUR,
    }));
    tap(&mut robot, "schedule-apply");
    robot.find_by_tag("schedule-zone-change").assert_exists();
    robot
        .find_by_text("2030-01-01 12:00 UTC+01:00")
        .assert_exists();
    assert!(actions.borrow().is_empty());
    tap(&mut robot, "schedule-apply");
    assert_eq!(
        actions.borrow().as_slice(),
        [ScheduledAction::Reschedule(original, JAN_1 + 11 * HOUR)]
    );
}

#[test]
fn reopening_after_a_zone_change_offers_both_instants_with_their_original_seconds() {
    let _zone = install(HOUR, HOUR);
    let initial = JAN_1 + 23 * HOUR + 17;
    for keep in [true, false] {
        let mut snap = at(initial);
        Arc::make_mut(snap.outbox.as_mut().expect("outbox")).messages[0].original_offset = Some(0);
        let original = scheduled::original(&snap);
        let (mut robot, actions) = record(snap);
        robot
            .find_by_text("Originally 2030-01-01 23:00 UTC")
            .assert_exists();
        tap(&mut robot, "scheduled-edit-42");
        tap(&mut robot, "schedule-next");
        robot.find_by_tag("schedule-zone-change").assert_exists();
        if keep {
            tap(&mut robot, "schedule-keep-instant");
            robot
                .find_by_text("2030-01-02 00:00 UTC+01:00")
                .assert_exists();
        }
        assert!(actions.borrow().is_empty());
        tap(&mut robot, "schedule-apply");
        let expected = if keep { initial } else { initial - HOUR };
        assert_eq!(
            actions.borrow().as_slice(),
            [ScheduledAction::Reschedule(original, expected)]
        );
    }
}
