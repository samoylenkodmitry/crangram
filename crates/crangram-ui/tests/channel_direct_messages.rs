//! Headless UI tests for Channel Direct Messages (monoforum inbox),
//! free suggested posts review, and free inbox permissions (`G09`).

#![cfg(feature = "preview")]

mod support;

use std::{cell::RefCell, rc::Rc};

use crangram_client::{
    ChannelDirectMessage, ChannelDirectMessageKind, ChannelDirectMessagesState,
    ChannelDirectThreadSummary, ChannelInboxPermission, ChatId, ClientCommand,
    SuggestedPostDecision, SuggestedPostStatus, SuggestedPostView,
};
use support::{conversation, render};

#[test]
fn channel_direct_inbox_dialog_toggles_permission_reviews_suggestions_and_sends() {
    let channel = ChatId::Channel(7_100);
    let subscriber = ChatId::User(4_200);
    let mut snap = conversation();
    snap.channel_direct_messages = ChannelDirectMessagesState {
        channel: Some(channel),
        channel_title: "Daily Updates".into(),
        monoforum_chat: Some(ChatId::Channel(7_700)),
        inbox_enabled: true,
        can_manage_inbox: true,
        price_stars: None,
        threads: vec![ChannelDirectThreadSummary {
            peer: subscriber,
            title: "Alice".into(),
            top_message_id: 302,
            read_inbox_max_id: 300,
            read_outbox_max_id: 300,
            unread_count: 1,
            unread_mark: false,
        }],
        active_peer: Some(subscriber),
        messages: vec![
            ChannelDirectMessage {
                id: 301,
                sender_title: "Alice".into(),
                outgoing: false,
                date: 1_760_000_200,
                text: "Free community post".into(),
                suggested_post: Some(SuggestedPostView {
                    status: SuggestedPostStatus::Pending,
                    schedule_date: None,
                    requires_payment: false,
                }),
            },
            ChannelDirectMessage {
                id: 302,
                sender_title: "Alice".into(),
                outgoing: false,
                date: 1_760_000_210,
                text: "Paid Stars post".into(),
                suggested_post: Some(SuggestedPostView {
                    status: SuggestedPostStatus::Pending,
                    schedule_date: None,
                    requires_payment: true,
                }),
            },
        ],
        ..ChannelDirectMessagesState::default()
    };

    let sent = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&sent);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

    robot.find_by_tag("channel-dm-dialog").assert_exists();
    // Paid Stars suggestion must NOT expose an Approve button.
    assert!(!robot.find_by_tag("suggested-post-approve-302").exists());
    assert!(robot.find_by_tag("suggested-post-approve-301").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("channel-dm-perm-toggle").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("channel-dm-mode-toggle").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("channel-dm-send").click());
    robot.wait_for_motion();

    let cmds = sent.borrow();
    assert!(cmds.iter().any(|c| matches!(
        c,
        ClientCommand::ReviewSuggestedPost {
            msg_id: 301,
            decision: SuggestedPostDecision::Approve { .. }
        }
    )));
    assert!(cmds.iter().any(|c| matches!(
        c,
        ClientCommand::SetChannelInboxPermission {
            channel: ch,
            permission: ChannelInboxPermission::Disabled
        } if *ch == channel
    )));
    assert!(cmds.iter().any(|c| matches!(
        c,
        ClientCommand::SendChannelDirectMessage {
            peer,
            kind: ChannelDirectMessageKind::FreeSuggestedPost { .. },
            ..
        } if *peer == subscriber
    )));
}

#[test]
fn a_paid_inbox_discloses_the_price_and_disables_sending() {
    let mut snap = conversation();
    snap.channel_direct_messages = ChannelDirectMessagesState {
        channel: Some(ChatId::Channel(7_100)),
        channel_title: "Daily Updates".into(),
        monoforum_chat: Some(ChatId::Channel(7_700)),
        inbox_enabled: true,
        active_peer: Some(ChatId::User(4_200)),
        price_stars: std::num::NonZeroU64::new(50),
        ..Default::default()
    };
    let sent = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&sent);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
    robot
        .find_by_text("50 Stars per message. Paid sending is unavailable.")
        .assert_exists();
    assert!(robot.find_by_tag("channel-dm-send").click());
    robot.wait_for_motion();
    assert!(
        !sent
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::SendChannelDirectMessage { .. }))
    );
}
