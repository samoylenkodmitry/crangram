//! The menu beside the chat list: a button and a drag open it, a drag and a tap close it.

#![cfg(feature = "preview")]

mod support;

use std::{cell::RefCell, rc::Rc};

use crangram_client::ClientCommand;
use support::{Robot, conversation, render};

const PHONE: (u32, u32) = (390, 844);
const LIST_Y: f32 = 600.0;

type Sent = Rc<RefCell<Vec<ClientCommand>>>;

fn chat_list() -> (Robot, Sent) {
    let sent = Sent::default();
    let sink = Rc::clone(&sent);
    let mut snap = conversation();
    snap.active_chat = None;
    let mut robot = render(snap, move |command| sink.borrow_mut().push(command));
    robot.set_viewport(PHONE.0, PHONE.1);
    robot.wait_for_motion();
    (robot, sent)
}

fn is_open(robot: &mut Robot) -> bool {
    robot.find_by_tag("side-drawer").exists()
}

fn pull(robot: &mut Robot, from: f32, to: f32) {
    robot.drag(from, LIST_Y, to, LIST_Y);
    robot.wait_for_motion();
}

#[test]
fn a_drag_pulls_the_menu_out_and_back() {
    let (mut robot, sent) = chat_list();
    let button = robot.find_by_tag("open-menu-btn").bounds().expect("button");
    sent.borrow_mut().clear();
    pull(&mut robot, 40.0, 330.0);
    assert!(is_open(&mut robot));
    let aside = robot.find_by_tag("open-menu-btn").bounds().expect("button");
    assert!(aside.x - button.x > 200.0, "the page went to {}", aside.x);

    pull(&mut robot, 360.0, 60.0);
    assert!(!is_open(&mut robot));
    let back = robot.find_by_tag("open-menu-btn").bounds().expect("button");
    assert_eq!(back.x, button.x);
    assert!(
        sent.borrow().is_empty(),
        "the drags sent {:?}",
        sent.borrow()
    );
}

#[test]
fn a_short_drag_and_a_drag_along_the_list_leave_the_menu_shut() {
    let (mut robot, _) = chat_list();
    // The finger rests before it leaves, so the page gets no push.
    robot.mouse_move(40.0, LIST_Y);
    robot.mouse_down();
    for x in [50.0, 60.0, 70.0, 75.0] {
        robot.mouse_move(x, LIST_Y);
        (0..4).for_each(|_| robot.advance_time(16_666_667));
    }
    robot.mouse_up();
    robot.wait_for_motion();
    assert!(!is_open(&mut robot));
    robot.drag(200.0, 700.0, 215.0, 300.0);
    robot.wait_for_motion();
    assert!(!is_open(&mut robot));
}

#[test]
fn a_tap_on_the_page_shuts_the_menu() {
    let (mut robot, sent) = chat_list();
    assert!(robot.find_by_tag("open-menu-btn").click());
    robot.wait_for_motion();
    assert!(is_open(&mut robot));
    sent.borrow_mut().clear();
    robot.click_at(PHONE.0 as f32 - 20.0, LIST_Y);
    robot.wait_for_motion();
    assert!(!is_open(&mut robot));
    assert!(sent.borrow().is_empty(), "the tap sent {:?}", sent.borrow());
}

#[test]
fn a_row_of_the_menu_opens_its_page_and_shuts_the_menu() {
    let (mut robot, _) = chat_list();
    support::open_settings(&mut robot);
    robot.find_by_tag("settings-tune-glass").assert_exists();
    assert!(!is_open(&mut robot));
}
