//! Paid reactions through the public conversation, with virtual time and no Telegram account.
use std::{cell::RefCell, num::NonZeroU32, rc::Rc, sync::Arc, time::Duration};

use coroflow::{MutableStateFlow, TestScheduler};
use crangram_client::{
    AppSnapshot, ChatId, ClientCommand, StarAction, StarChannel, StarContribution, StarOptions,
    StarReview, StarSender, StarStep,
};
use crangram_ui::PreviewCommands;

use super::{
    scroll::scroll_to,
    support::{Robot, conversation, render_commands},
};

const CHANNEL: ChatId = ChatId::Channel(913);
const REVIEW: u64 = 7;

fn post() -> AppSnapshot {
    let mut s = conversation();
    s.active_chat = Some(CHANNEL);
    s.dialogs[0].id = CHANNEL;
    s.dialogs[0].is_channel = true;
    s.dialogs[0].can_post = false;
    s.star_reactions.available = Some(CHANNEL);
    s.star_reactions.review = Some(Arc::new(StarReview {
        id: REVIEW,
        chat: CHANNEL,
        message: 1,
        title: "News".into(),
        preview: "Earlier message".into(),
        step: StarStep::Choose(StarOptions {
            maximum: NonZeroU32::new(15).expect("limit"),
            mine: NonZeroU32::new(5),
            preferred: Some(StarSender::Anonymous),
            channels: vec![StarChannel {
                id: 601,
                title: "My updates".into(),
            }],
            contributed: true,
        }),
    }));
    s
}

struct View {
    robot: Robot,
    time: Rc<TestScheduler>,
    calls: Rc<RefCell<Vec<StarAction>>>,
    updates: MutableStateFlow<AppSnapshot>,
}

impl View {
    fn new(s: AppSnapshot) -> Self {
        let time = Rc::new(TestScheduler::new());
        let calls = Rc::new(RefCell::new(Vec::new()));
        let sink = Rc::clone(&calls);
        let updates = MutableStateFlow::new(s.clone());
        let commands = PreviewCommands::new(move |cmd| {
            if let ClientCommand::StarReaction(action) = cmd {
                sink.borrow_mut().push(action);
            }
        })
        .with_snapshots(updates.as_state_flow());
        let robot = render_commands(s, commands, Some(Rc::clone(&time)));
        let mut view = Self {
            robot,
            time,
            calls,
            updates,
        };
        view.flush();
        view
    }
    fn flush(&mut self) {
        self.time.run_current();
        self.robot.wait_for_motion();
    }
    fn tap(&mut self, tag: &str) {
        assert!(self.robot.find_by_tag(tag).click(), "{tag}");
        self.flush();
    }
    fn enter(&mut self, amount: &str) {
        self.tap("star-reaction-amount");
        assert!(self.robot.shell_mut().on_paste(amount));
        self.flush();
    }
    fn confirm(&mut self) {
        self.tap("star-reaction-review");
        self.tap("star-reaction-confirm");
        self.robot.find_by_tag("star-reaction-undo").assert_exists();
    }
    fn advance(&mut self, secs: u64) {
        self.time.advance_time_by(Duration::from_secs(secs));
        self.flush();
    }
}

#[test]
fn a_channel_menu_waits_for_eligibility_and_opens_the_selected_post() {
    let mut snap = post();
    snap.star_reactions.review = None;
    snap.star_reactions.available = None;
    let mut v = View::new(snap.clone());
    assert!(v.robot.find_by_text("12:00").click());
    v.flush();
    assert!(!v.robot.find_by_tag("star-reaction-open").exists());
    assert!(v.calls.borrow().contains(&StarAction::Check(CHANNEL)));
    snap.star_reactions.available = Some(CHANNEL);
    v.updates.set(snap);
    v.flush();
    v.tap("star-reaction-open");
    assert_eq!(v.calls.borrow().last(), Some(&StarAction::Open(CHANNEL, 1)));
}

#[test]
fn approval_keeps_the_full_undo_window_after_an_identical_second_confirmation() {
    let mut v = View::new(post());
    v.robot
        .find_by_text("News · Earlier message")
        .assert_exists();
    v.enter("10");
    v.tap("star-sender-channel-601");
    v.confirm();
    v.advance(4);
    assert!(v.calls.borrow().is_empty());
    v.tap("star-reaction-undo");
    v.confirm();
    v.advance(4);
    assert!(v.calls.borrow().is_empty());
    v.advance(1);
    v.advance(10);
    assert_eq!(
        *v.calls.borrow(),
        [StarAction::Send(StarContribution {
            review: REVIEW,
            amount: NonZeroU32::new(10).expect("amount"),
            sender: StarSender::Channel(601)
        })]
    );
}

#[test]
fn undo_close_and_post_removal_cancel_spending() {
    for reason in ["undo", "close", "post removal"] {
        let mut v = View::new(post());
        v.enter("1");
        v.confirm();
        match reason {
            "undo" => v.tap("star-reaction-undo"),
            "close" => v.tap("star-reaction-close"),
            _ => {
                let mut s = post();
                s.active_messages.clear();
                s.star_reactions.review = None;
                v.updates.set(s);
                v.flush();
            }
        }
        v.advance(10);
        assert!(
            v.calls
                .borrow()
                .iter()
                .all(|action| matches!(action, StarAction::Close(REVIEW))),
            "{reason}"
        );
    }
}

#[test]
fn invalid_amounts_cannot_reach_confirmation() {
    for amount in ["0", "11", "-1", "12.2", "4294967296"] {
        let mut v = View::new(post());
        v.enter(amount);
        let _ = v.robot.find_by_tag("star-reaction-review").click();
        v.flush();
        assert!(
            !v.robot.find_by_tag("star-reaction-confirm").exists(),
            "{amount}"
        );
        assert!(v.calls.borrow().is_empty());
    }
}

#[test]
fn a_narrow_large_text_dialog_can_edit_visibility_without_a_payment() {
    let mut v = View::new(post());
    v.robot.set_viewport(320, 568);
    v.robot.shell_mut().set_font_scale(1.3);
    v.flush();
    scroll_to(&mut v.robot, "star-sender-account", 510.);
    v.tap("star-sender-account");
    scroll_to(&mut v.robot, "star-visibility-review", 510.);
    v.tap("star-visibility-review");
    v.robot
        .find_by_text("Leaderboard identity · My account")
        .assert_exists();
    assert!(v.calls.borrow().is_empty());
    scroll_to(&mut v.robot, "star-reaction-confirm", 510.);
    v.tap("star-reaction-confirm");
    v.advance(10);
    assert_eq!(
        *v.calls.borrow(),
        [StarAction::Visibility(REVIEW, StarSender::Account)]
    );
}
