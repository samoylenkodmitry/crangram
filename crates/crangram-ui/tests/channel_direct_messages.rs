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
                paid_stars: std::num::NonZeroU64::new(1),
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
                paid_stars: None,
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
    robot.find_by_text("Sender paid 1 Star").assert_exists();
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
        subscriber: true,
        price_stars: std::num::NonZeroU64::new(50),
        ..Default::default()
    };
    let sent = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&sent);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
    robot.find_by_text("50 Stars per message.").assert_exists();
    assert!(robot.find_by_tag("channel-dm-send").click());
    robot.wait_for_motion();
    assert!(
        !sent
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::SendChannelDirectMessage { .. }))
    );
}

#[test]
fn subscriber_reviews_one_draft_and_rechecks_after_a_price_change() {
    use coroflow::MutableStateFlow;
    use crangram_client::ChannelMessageQuote;
    let mut snap = conversation();
    let quote = ChannelMessageQuote {
        channel: ChatId::Channel(7_100),
        inbox: ChatId::Channel(7_700),
        sender: ChatId::User(5),
        stars: std::num::NonZeroU64::new(12).expect("Stars"),
        revision: 1,
    };
    snap.channel_direct_messages = ChannelDirectMessagesState {
        channel: Some(quote.channel),
        channel_title: "Daily Updates".into(),
        monoforum_chat: Some(quote.inbox),
        inbox_enabled: true,
        subscriber: true,
        active_peer: Some(quote.sender),
        price_stars: Some(quote.stars),
        quote: Some(quote),
        ..Default::default()
    };
    let sent = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&sent);
    let updates = MutableStateFlow::new(snap.clone());
    let actions = crangram_ui::PreviewCommands::new(move |cmd| sink.borrow_mut().push(cmd))
        .with_snapshots(updates.as_state_flow());
    let mut robot = support::render_commands(snap.clone(), actions, None);
    assert!(!robot.find_by_tag("channel-dm-empty").exists());
    assert!(!robot.find_by_tag("channel-dm-mode-toggle").exists());
    assert!(robot.find_by_tag("channel-dm-input").click());
    robot.wait_for_motion();
    assert!(robot.shell_mut().on_paste("A first question"));
    robot.wait_for_motion();
    assert!(robot.find_by_tag("channel-dm-send").click());
    robot.wait_for_motion();
    robot
        .find_by_text("Send to Daily Updates for 12 Stars?")
        .assert_exists();
    robot.find_by_text("A first question").assert_exists();
    assert!(robot.find_by_tag("paid-text-cancel").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("channel-dm-send").click());
    robot.wait_for_motion();
    robot.find_by_tag("paid-text-confirm").assert_exists();
    let revised = ChannelMessageQuote {
        stars: std::num::NonZeroU64::new(1).expect("Star"),
        revision: 2,
        ..quote
    };
    snap.channel_direct_messages.price_stars = Some(revised.stars);
    snap.channel_direct_messages.quote = Some(revised);
    updates.set(snap.clone());
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("paid-text-confirm").exists());
    assert!(!sent.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::ConfirmChannelMessage { .. }
            | ClientCommand::SendChannelDirectMessage { .. }
    )));
    assert!(robot.find_by_tag("channel-dm-send").click());
    robot.wait_for_motion();
    robot.find_by_text("Pay 1 Star and send").assert_exists();
    assert!(robot.find_by_tag("paid-text-confirm").click());
    robot.wait_for_motion();
    assert_eq!(
        sent.borrow()
            .iter()
            .filter_map(|cmd| match cmd {
                ClientCommand::ConfirmChannelMessage { quote, text } =>
                    Some((*quote, text.as_str())),
                _ => None,
            })
            .collect::<Vec<_>>(),
        vec![(revised, "A first question")]
    );
    snap.channel_direct_messages.quote = None;
    snap.channel_direct_messages.price_failed = true;
    updates.set(snap.clone());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("channel-dm-price-retry").click());
    robot.wait_for_motion();
    assert!(
        sent.borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::RefreshChannelMessagePrice))
    );
    snap.channel_direct_messages.price_failed = false;
    snap.channel_direct_messages.quote = Some(ChannelMessageQuote {
        revision: 3,
        ..revised
    });
    updates.set(snap.clone());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("channel-dm-send").click());
    robot.wait_for_motion();
    robot.find_by_text("A first question").assert_exists();
    assert!(robot.find_by_tag("paid-text-confirm").click());
    robot.wait_for_motion();
    snap.channel_direct_messages.last_sent = Some(42);
    updates.set(snap);
    robot.wait_for_motion();
    assert!(robot.find_by_tag("channel-dm-send").click());
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("paid-text-confirm").exists());
}

#[test]
fn subscriber_sees_the_delivery_fee_without_actions_on_their_own_post() {
    let mut snap = conversation();
    snap.channel_direct_messages = ChannelDirectMessagesState {
        channel: Some(ChatId::Channel(7_100)),
        channel_title: "Daily Updates".into(),
        monoforum_chat: Some(ChatId::Channel(7_700)),
        inbox_enabled: true,
        subscriber: true,
        active_peer: Some(ChatId::User(5)),
        messages: vec![ChannelDirectMessage {
            id: 303,
            sender_title: "You".into(),
            outgoing: true,
            date: 1_760_000_220,
            text: "My proposal".into(),
            paid_stars: std::num::NonZeroU64::new(7),
            suggested_post: Some(SuggestedPostView {
                status: SuggestedPostStatus::Pending,
                schedule_date: None,
                requires_payment: false,
            }),
        }],
        ..Default::default()
    };
    let mut robot = render(snap, |_| {});
    robot.find_by_text("You paid 7 Stars").assert_exists();
    robot
        .find_by_tag("suggested-post-badge-303")
        .assert_exists();
    assert!(!robot.find_by_tag("suggested-post-approve-303").exists());
    assert!(!robot.find_by_tag("suggested-post-reject-303").exists());
}
