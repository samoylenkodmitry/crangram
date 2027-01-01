//! Headless UI verification for chat allowed reactions, expanded custom-emoji picker,
//! paginated reaction participants list, and Settings default quick reaction (`M06`).

#![cfg(feature = "preview")]

#[path = "support/scroll.rs"]
mod scroll;
#[path = "reactions/star_review.rs"]
mod star_review;
mod support;

use std::{cell::RefCell, rc::Rc};

use crangram_client::{
    AllowedReactions, ChatId, ClientCommand, MessageReaction, MessageReactionsListView,
    ReactionCatalogView, ReactionKind, ReactionOption, ReactionPeerView,
};
use scroll::scroll_to;
use support::{CHAT, conversation, render};

#[test]
fn restricted_chat_quick_bar_and_expanded_picker_enforce_allowed_and_custom_emoji() {
    const CUSTOM_ID: i64 = 777_001;
    let commands = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&commands);

    let mut snap = conversation();
    snap.active_chat_reactions = AllowedReactions::Some(vec![
        ReactionKind::emoji("🔥"),
        ReactionKind::CustomEmoji(CUSTOM_ID),
    ]);
    snap.reaction_catalog = ReactionCatalogView {
        default_reaction: ReactionKind::emoji("👍"),
        default_label: "👍".into(),
        recent: vec![ReactionOption {
            reaction: ReactionKind::CustomEmoji(CUSTOM_ID),
            label: "🚀".into(),
            title: "Rocket".into(),
            available_free: false,
        }],
        available: vec![
            ReactionOption {
                reaction: ReactionKind::emoji("👍"),
                label: "👍".into(),
                title: "Thumbs Up".into(),
                available_free: true,
            },
            ReactionOption {
                reaction: ReactionKind::emoji("🔥"),
                label: "🔥".into(),
                title: "Fire".into(),
                available_free: true,
            },
        ],
        loading: false,
        saving_default: false,
        error: None,
    };

    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
    assert!(robot.find_by_text("12:00").click());
    robot.wait_for_motion();

    // Quick bar shows ONLY allowed reactions (recent custom emoji 🚀 + allowed 🔥), never disallowed 👍.
    robot.find_by_tag("reaction-quick-bar").assert_exists();
    robot.find_by_tag("quick-reaction-0").assert_exists();
    robot.find_by_tag("quick-reaction-1").assert_exists();
    assert!(!robot.find_by_tag("quick-reaction-2").exists());

    // Expanding loads catalog and picking custom emoji option dispatches ReactionKind::CustomEmoji.
    assert!(robot.find_by_tag("reaction-expand-btn").click());
    robot.wait_for_motion();
    assert!(
        commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::LoadReactionCatalog))
    );
    robot
        .find_by_tag("reaction-expanded-picker")
        .assert_exists();
    assert!(robot.find_by_tag("reaction-option-0").click());
    robot.wait_for_motion();

    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::ToggleReaction {
            chat,
            message_id: 1,
            reaction: ReactionKind::CustomEmoji(CUSTOM_ID),
        } if *chat == CHAT
    )));
}

#[test]
fn paid_star_total_is_read_only_and_leaves_the_free_star_action_available() {
    use crangram_client::ReactionSource;
    let mut snap = conversation();
    snap.active_messages[0].reactions = vec![
        MessageReaction {
            emoji: "⭐".into(),
            source: ReactionSource::PaidStars {
                mine: std::num::NonZeroU32::new(5),
            },
            count: 17,
            chosen: true,
        },
        MessageReaction {
            emoji: "⭐".into(),
            source: ReactionSource::Emoji,
            count: 2,
            chosen: false,
        },
    ];
    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
    robot.shell_mut().set_semantics_enabled(true);
    robot.set_viewport(320, 568);
    robot.shell_mut().set_font_scale(1.3);
    robot.wait_for_motion();
    robot.find_by_text("⭐ 17 Stars · 5 yours").assert_exists();
    let tree = cranpose_testing::placed_semantics_from_shell(robot.shell_mut()).expect("chat");
    let nodes = tree.flatten();
    let amount = nodes
        .iter()
        .find(|node| node.test_tag.as_deref() == Some("paid-star-total"))
        .expect("Star total");
    assert_eq!(amount.label.as_deref(), Some("17 Stars · 5 yours"));
    assert!(!amount.clickable);
    assert!(robot.find_by_text("⭐ 2").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|command| matches!(
        command, ClientCommand::ToggleReaction { reaction: ReactionKind::Emoji(value), .. } if value == "⭐"
    )));
}

#[test]
fn paid_stars_alone_offer_no_free_participant_list() {
    let mut snap = conversation();
    snap.active_messages[0].reactions = vec![MessageReaction {
        emoji: "⭐".into(),
        source: crangram_client::ReactionSource::PaidStars { mine: None },
        count: 1,
        chosen: false,
    }];
    let mut robot = render(snap, |_| {});
    robot.find_by_text("⭐ 1 Star").assert_exists();
    assert!(robot.find_by_text("12:00").click());
    robot.wait_for_motion();
    robot.find_by_tag("reaction-quick-bar").assert_exists();
    assert!(!robot.find_by_tag("msg-action-reactions").exists());
}

#[test]
fn disabled_reactions_chat_hides_quick_bar() {
    let mut snap = conversation();
    snap.active_chat_reactions = AllowedReactions::None;
    let mut robot = render(snap, |_| {});
    assert!(robot.find_by_text("12:00").click());
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("reaction-quick-bar").exists());
}

#[test]
fn reaction_participants_panel_filters_paginates_and_opens_profile() {
    let reactor = ChatId::User(202);
    let commands = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&commands);

    let mut snap = conversation();
    snap.active_messages[0].reactions = vec![
        MessageReaction {
            emoji: "⭐".into(),
            source: crangram_client::ReactionSource::PaidStars { mine: None },
            count: 40,
            chosen: false,
        },
        MessageReaction {
            emoji: "🔥".into(),
            source: crangram_client::ReactionSource::Emoji,
            count: 2,
            chosen: true,
        },
        MessageReaction {
            emoji: "🚀".into(),
            source: crangram_client::ReactionSource::CustomEmoji(777_001),
            count: 1,
            chosen: false,
        },
    ];
    snap.message_reactions = Some(MessageReactionsListView {
        chat: CHAT,
        message_id: 1,
        filter: None,
        total_count: 3,
        entries: vec![ReactionPeerView {
            peer_id: reactor,
            display_name: "Mila".into(),
            reaction: ReactionKind::emoji("🔥"),
            reaction_label: "🔥".into(),
            date: 1_700_000_500,
            time_label: "12:05".into(),
            is_self: false,
        }],
        next_offset: Some("cursor_2".into()),
        loading: false,
        error: None,
    });

    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
    assert!(robot.find_by_text("12:00").click());
    robot.wait_for_motion();

    robot.find_by_tag("msg-action-reactions").assert_exists();
    robot
        .find_by_tag("reaction-participants-panel")
        .assert_exists();
    robot.find_by_text("Mila").assert_exists();

    assert!(!robot.find_by_tag("reaction-filter-2").exists());
    // Filter by custom emoji pill.
    assert!(robot.find_by_tag("reaction-filter-1").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::LoadMessageReactions {
            chat,
            message_id: 1,
            filter: Some(ReactionKind::CustomEmoji(777_001)),
            offset: None,
        } if *chat == CHAT
    )));

    // Load next page using next_offset.
    assert!(robot.find_by_tag("reaction-participants-more").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::LoadMessageReactions {
            chat,
            message_id: 1,
            offset: Some(off),
            ..
        } if *chat == CHAT && off == "cursor_2"
    )));

    // Tapping a reactor opens their profile.
    assert!(robot.find_by_tag("reaction-peer-0").click());
    robot.wait_for_motion();
    assert!(
        commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::OpenChatInfo(peer) if *peer == reactor))
    );
}

#[test]
fn settings_default_quick_reaction_loads_catalog_and_saves_choice() {
    let commands = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&commands);
    let mut snap = conversation();
    snap.active_chat = None;
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

    assert!(robot.find_by_tag("open-settings-btn").click());
    robot.wait_for_motion();
    scroll_to(&mut robot, "settings-default-reaction-toggle", 600.0);
    assert!(
        robot
            .find_by_tag("settings-default-reaction-toggle")
            .click()
    );
    robot.wait_for_motion();
    assert!(
        commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::LoadReactionCatalog))
    );

    scroll_to(&mut robot, "settings-default-reaction-opt-1", 600.0);
    assert!(robot.find_by_tag("settings-default-reaction-opt-1").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::SetDefaultReaction(ReactionKind::Emoji(e)) if e == "❤️"
    )));
}
