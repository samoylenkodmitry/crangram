//! Headless UI tests for contact sharing, static/live location picker, and live stop controls (`M11`).

#![cfg(feature = "preview")]

use std::{cell::RefCell, rc::Rc};

mod support;

use crangram_client::{
    ClientCommand, ContactSummary, LiveLocationAction, LocationShareMode, MessageAttachment,
};
use support::{CHAT, conversation, render};

#[test]
fn attach_menu_opens_location_picker_and_dispatches_live_location_share() {
    let mut snap = conversation();
    snap.dialogs[0].draft = None;
    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

    assert!(robot.find_by_tag("composer-attach-btn").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("composer-attach-location").click());
    robot.wait_for_motion();
    robot.find_by_tag("location-picker-dialog").assert_exists();

    assert!(robot.find_by_tag("location-preset-london").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("location-mode-live").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("location-period-28800").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("location-send-submit").click());
    robot.wait_for_motion();

    assert!(!robot.find_by_tag("location-picker-dialog").exists());
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::SendLocation(draft)
            if draft.chat == CHAT
                && (draft.lat - 51.5074).abs() < 1e-4
                && (draft.lon + 0.1278).abs() < 1e-4
                && matches!(
                    draft.mode,
                    LocationShareMode::Live {
                        period_secs: 28_800,
                        ..
                    }
                )
    )));
}

#[test]
fn attach_menu_contact_picker_sends_saved_contact_and_manual_contact() {
    let mut snap = conversation();
    snap.dialogs[0].draft = None;
    snap.contacts.push(ContactSummary {
        user_id: 901,
        access_hash: 9_010,
        name: "Ada Lovelace".into(),
        username: Some("ada".into()),
        phone: Some("+447700900123".into()),
        online: true,
    });
    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

    // 1. Pick saved contact directly from the picker.
    assert!(robot.find_by_tag("composer-attach-btn").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("composer-attach-contact").click());
    robot.wait_for_motion();
    robot.find_by_tag("contact-share-dialog").assert_exists();
    assert!(robot.find_by_tag("contact-share-pick-0").click());
    robot.wait_for_motion();

    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::SendContact(draft)
            if draft.chat == CHAT
                && draft.first_name == "Ada"
                && draft.last_name == "Lovelace"
                && draft.phone == "+447700900123"
    )));

    // 2. Re-open and send manual contact details.
    commands.borrow_mut().clear();
    assert!(robot.find_by_tag("composer-attach-btn").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("composer-attach-contact").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("contact-share-first-name").click());
    assert!(robot.shell_mut().on_paste("Alan"));
    robot.wait_for_motion();
    assert!(robot.find_by_tag("contact-share-phone").click());
    assert!(robot.shell_mut().on_paste("+447700900456"));
    robot.wait_for_motion();
    assert!(robot.find_by_tag("contact-share-submit").click());
    robot.wait_for_motion();

    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::SendContact(draft)
            if draft.chat == CHAT
                && draft.first_name == "Alan"
                && draft.phone == "+447700900456"
    )));
}

#[test]
fn outgoing_active_live_location_shows_stop_control_while_stopped_and_incoming_hide_it() {
    let mut snap = conversation();
    let mut outgoing_live = snap.active_messages[0].clone();
    outgoing_live.id = 801;
    outgoing_live.outgoing = true;
    outgoing_live.text.clear();
    outgoing_live.attachment = Some(MessageAttachment::GeoLive {
        lat: 44.8125,
        lon: 20.4612,
        period_secs: 3_600,
    });

    let mut outgoing_stopped = snap.active_messages[0].clone();
    outgoing_stopped.id = 802;
    outgoing_stopped.outgoing = true;
    outgoing_stopped.text.clear();
    outgoing_stopped.attachment = Some(MessageAttachment::GeoLive {
        lat: 44.8125,
        lon: 20.4612,
        period_secs: 0,
    });

    let mut incoming_live = snap.active_messages[0].clone();
    incoming_live.id = 803;
    incoming_live.outgoing = false;
    incoming_live.text.clear();
    incoming_live.attachment = Some(MessageAttachment::GeoLive {
        lat: 48.8566,
        lon: 2.3522,
        period_secs: 900,
    });

    snap.active_messages = vec![incoming_live, outgoing_stopped, outgoing_live];

    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

    robot.find_by_tag("geo-live-stop-801").assert_exists();
    assert!(!robot.find_by_tag("geo-live-stop-802").exists());
    assert!(!robot.find_by_tag("geo-live-stop-803").exists());
    robot
        .find_by_text("Live Location · Stopped")
        .assert_exists();

    assert!(robot.find_by_tag("geo-live-stop-801").click());
    robot.wait_for_motion();

    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::UpdateLiveLocation {
            chat,
            message_id: 801,
            action: LiveLocationAction::Stop,
        } if *chat == CHAT
    )));
}
