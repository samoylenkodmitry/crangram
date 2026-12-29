//! Exercises dialog mention/reaction badges and conversation floating jump/clear-all controls.

#![cfg(feature = "preview")]

use std::{cell::RefCell, rc::Rc};

mod support;

use crangram_client::{ClientCommand, UnreadAlertKind, UnreadAlertsState};
use support::{CHAT, conversation, render};

#[test]
fn dialog_rows_render_mention_and_reaction_badges_only_when_nonzero() {
    let mut snap = conversation();
    snap.active_chat = None;
    snap.dialogs[0].unread_mentions_count = 0;
    snap.dialogs[0].unread_reactions_count = 0;

    let updates = coroflow::MutableStateFlow::new(snap.clone());
    let observer =
        crangram_ui::PreviewCommands::new(|_| {}).with_snapshots(updates.as_state_flow());
    let mut robot = support::render_commands(snap.clone(), observer, None);

    assert!(!robot.find_by_tag("dialog-unread-mentions").exists());
    assert!(!robot.find_by_tag("dialog-unread-reactions").exists());

    snap.dialogs[0].unread_mentions_count = 3;
    snap.dialogs[0].unread_reactions_count = 2;
    updates.set(snap);
    robot.wait_for_motion();

    robot.find_by_tag("dialog-unread-mentions").assert_exists();
    robot.find_by_tag("dialog-unread-reactions").assert_exists();
}

#[test]
fn floating_mention_and_reaction_buttons_jump_and_long_press_clears_all_on_narrow_screen() {
    let commands = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&commands);
    let mut snap = conversation();
    snap.unread_alerts = UnreadAlertsState {
        unread_mentions: 4,
        unread_reactions: 2,
        mentions_busy: false,
        reactions_busy: false,
        error: None,
    };

    let updates = coroflow::MutableStateFlow::new(snap.clone());
    let observer = crangram_ui::PreviewCommands::new(move |cmd| sink.borrow_mut().push(cmd))
        .with_snapshots(updates.as_state_flow());
    let mut robot = support::render_commands(snap.clone(), observer, None);
    robot.set_viewport(320, 640);
    robot.wait_for_motion();

    let mentions_bounds = robot
        .find_by_tag("unread-mentions-fab")
        .bounds()
        .expect("mentions fab");
    let reactions_bounds = robot
        .find_by_tag("unread-reactions-fab")
        .bounds()
        .expect("reactions fab");
    for (name, b) in [
        ("mentions", mentions_bounds),
        ("reactions", reactions_bounds),
    ] {
        assert!(
            b.width >= 44.0
                && b.height >= 44.0
                && b.x >= 0.0
                && b.x + b.width <= 320.0
                && b.y + b.height <= 640.0,
            "{name} fab bounds out of viewport: {b:?}"
        );
    }
    assert!(
        reactions_bounds.y + reactions_bounds.height <= mentions_bounds.y,
        "reaction fab must stack cleanly above mention fab without overlap"
    );

    assert!(robot.find_by_tag("unread-mentions-fab").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("unread-reactions-fab").click());
    robot.wait_for_motion();

    assert!(
        commands.borrow().iter().any(|cmd| matches!(
            cmd,
            ClientCommand::JumpNextUnreadAlert {
                chat: CHAT,
                kind: UnreadAlertKind::Mentions,
            }
        )),
        "expected JumpNextUnreadAlert(Mentions), got: {:?}",
        commands.borrow()
    );
    assert!(
        commands.borrow().iter().any(|cmd| matches!(
            cmd,
            ClientCommand::JumpNextUnreadAlert {
                chat: CHAT,
                kind: UnreadAlertKind::Reactions,
            }
        )),
        "expected JumpNextUnreadAlert(Reactions), got: {:?}",
        commands.borrow()
    );

    // Long-press opens QuickMenu with bulk clear action.
    assert!(robot.find_by_tag("unread-mentions-fab").long_press());
    robot.wait_for_motion();
    assert!(robot.find_by_text("Mark all mentions read").click());
    robot.wait_for_motion();
    assert!(
        commands.borrow().iter().any(|cmd| matches!(
            cmd,
            ClientCommand::ReadAllUnreadAlerts {
                chat: CHAT,
                kind: UnreadAlertKind::Mentions,
            }
        )),
        "expected ReadAllUnreadAlerts(Mentions), got: {:?}",
        commands.borrow()
    );

    assert!(robot.find_by_tag("unread-reactions-fab").long_press());
    robot.wait_for_motion();
    assert!(robot.find_by_text("Mark all reactions read").click());
    robot.wait_for_motion();
    assert!(
        commands.borrow().iter().any(|cmd| matches!(
            cmd,
            ClientCommand::ReadAllUnreadAlerts {
                chat: CHAT,
                kind: UnreadAlertKind::Reactions,
            }
        )),
        "expected ReadAllUnreadAlerts(Reactions), got: {:?}",
        commands.borrow()
    );

    // Error state surfaces clearly without hiding controls.
    snap.unread_alerts.error = Some("Reconnect to update unread mentions".into());
    updates.set(snap);
    robot.wait_for_motion();
    robot.find_by_tag("unread-alerts-error").assert_exists();
}

#[test]
fn floating_alert_buttons_stay_hidden_when_counts_are_zero() {
    let mut robot = render(conversation(), |_| {});
    assert!(!robot.find_by_tag("unread-mentions-fab").exists());
    assert!(!robot.find_by_tag("unread-reactions-fab").exists());
    assert!(!robot.find_by_tag("unread-alerts-error").exists());
}
