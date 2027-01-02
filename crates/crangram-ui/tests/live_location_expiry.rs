//! A stationary conversation must stop offering updates at the server deadline.

#![cfg(feature = "preview")]

use std::{
    rc::Rc,
    sync::{Arc, Mutex},
    time::Duration,
};
mod support;
#[path = "support/virtual_clock.rs"]
mod virtual_clock;

use coroflow::{MutableStateFlow, TestScheduler};
use crangram_client::{ClientCommand, MessageAttachment};
use crangram_ui::PreviewCommands;
use cranpose_services::{clear_platform_clock, set_platform_clock};
use support::{conversation, render_commands};
use virtual_clock::VirtualClock;

// The platform clock is shared by every preview in this test process.
static CLOCK: Mutex<()> = Mutex::new(());

struct InstalledClock;

impl Drop for InstalledClock {
    fn drop(&mut self) {
        clear_platform_clock();
    }
}

#[test]
fn a_visible_live_location_expires_without_network_updates_and_respects_extensions() {
    let _clock = CLOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let time = Rc::new(TestScheduler::new());
    set_platform_clock(Arc::new(VirtualClock(Arc::clone(
        time.dispatcher().clock(),
    ))));
    let _installed = InstalledClock;
    let mut snap = live_share();
    let updates = MutableStateFlow::new(snap.clone());
    let commands = PreviewCommands::new(|cmd| {
        assert!(!matches!(cmd, ClientCommand::UpdateLiveLocation { .. }));
    })
    .with_snapshots(updates.as_state_flow());
    let mut robot = render_commands(snap.clone(), commands, Some(Rc::clone(&time)));
    time.run_current();
    robot.wait_for_motion();
    robot.find_by_tag("geo-live-stop-801").assert_exists();
    time.advance_time_by(Duration::from_secs(30));
    snap.active_messages[0].attachment = Some(location(120));
    updates.set(snap);
    time.run_current();
    robot.wait_for_motion();
    time.run_current();
    let boundary = Duration::from_secs(121);
    time.advance_time_by(boundary - Duration::from_millis(1) - time.now());
    robot.wait_for_motion();
    robot.find_by_tag("geo-live-stop-801").assert_exists();
    assert!(robot.find_by_tag("geo-live-edit-801").click());
    robot.wait_for_motion();
    robot.find_by_tag("location-picker-dialog").assert_exists();
    time.advance_time_by(boundary - time.now());
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("geo-live-stop-801").exists());
    assert!(!robot.find_by_tag("geo-live-edit-801").exists());
    assert!(!robot.find_by_tag("location-picker-dialog").exists());
    robot
        .find_by_text("Live Location · Expired")
        .assert_exists();
}

fn location(period_secs: i32) -> MessageAttachment {
    MessageAttachment::GeoLive {
        lat: 12.3456,
        lon: 23.4567,
        period_secs,
        proximity_radius: None,
    }
}

fn live_share() -> crangram_client::AppSnapshot {
    let mut snap = conversation();
    snap.accounts.active_account = Some(crangram_client::AccountKey::new(
        crangram_mtproto::Environment::Production,
        7,
    ));
    snap.active_messages.truncate(1);
    let msg = &mut snap.active_messages[0];
    msg.id = 801;
    msg.outgoing = true;
    msg.text.clear();
    msg.date = 1;
    msg.attachment = Some(location(60));
    snap
}

#[test]
fn updating_coordinates_edits_the_outgoing_share_without_sending_another_message() {
    use std::cell::RefCell;

    use crangram_client::LiveLocationAction;
    let _clock = CLOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut snap = live_share();
    snap.active_messages[0].date = crangram_client::schedule_now() as i32;
    let edits = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&edits);
    let mut robot = support::render(snap, move |cmd| match cmd {
        ClientCommand::SendLocation(_) => panic!("must edit the original share"),
        ClientCommand::UpdateLiveLocation {
            account,
            chat,
            message_id,
            action,
        } => {
            assert_eq!(account.user_id, 7);
            sink.borrow_mut().push((chat, message_id, action));
        }
        _ => {}
    });
    robot.set_viewport(320, 640);
    robot.wait_for_motion();
    assert!(robot.find_by_tag("geo-live-edit-801").click());
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("location-mode-live").exists());
    assert!(!robot.find_by_tag("location-period-900").exists());
    for (tag, value) in [("location-lat-input", "0"), ("location-lon-input", "-45.5")] {
        assert!(robot.find_by_tag(tag).click());
        robot.wait_for_motion();
        assert!(robot.shell_mut().on_paste(value));
        robot.wait_for_motion();
    }
    assert!(robot.find_by_tag("location-send-submit").click());
    robot.wait_for_motion();
    assert_eq!(
        *edits.borrow(),
        [(
            support::CHAT,
            801,
            LiveLocationAction::Update {
                lat: 0.0,
                lon: -45.5,
                heading: None,
                proximity_radius: None,
            }
        )]
    );
    assert!(!robot.find_by_tag("location-picker-dialog").exists());
}
