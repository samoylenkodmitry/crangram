//! Saved Messages must be able to switch from the timeline to source chats.
#![cfg(feature = "preview")]

mod support;
use crangram_client::{AccountProfile, AppSnapshot};
use support::{conversation, render};

fn saved() -> AppSnapshot {
    let mut s = conversation();
    s.profile = Some(AccountProfile {
        premium: false,
        user_id: 1,
        ..Default::default()
    });
    s
}

#[test]
fn by_chat_is_only_available_in_saved_messages() {
    let mut robot = render(saved(), |_| {});
    robot.set_viewport(320, 640);
    robot.wait_for_motion();
    robot.find_by_tag("saved-by-chat").assert_exists();
}

#[test]
fn ordinary_chats_do_not_expose_the_accounts_saved_sources() {
    let mut snap = saved();
    snap.profile.as_mut().expect("profile").user_id = 2;
    let mut ordinary = render(snap, |_| {});
    assert!(ordinary.find_by_tag("saved-by-chat").bounds().is_none());
}

use std::{cell::RefCell, rc::Rc, sync::Arc};

use crangram_client::{
    ChatId, ChatSearchHit, ClientCommand, SavedAction, SavedBrowser, SavedHistory, SavedSource,
    SearchPhase,
};

fn sources() -> SavedBrowser {
    SavedBrowser {
        sources: Arc::new(vec![SavedSource {
            peer: ChatId::User(71),
            name: "Notebook".into(),
            pinned: false,
            top_message: 42,
            latest: Some(ChatSearchHit {
                message_id: 42,
                sender_name: "Editor".into(),
                preview: "Planning notes".into(),
                time_label: "14:35".into(),
            }),
        }]),
        ..Default::default()
    }
}

#[test]
fn open_pin_retry_then_go_back_or_jump_to_a_saved_copy_on_a_narrow_screen() {
    let mut snap = saved();
    let updates = coroflow::MutableStateFlow::new(snap.clone());
    let actions = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&actions);
    let commands = crangram_ui::PreviewCommands::new(move |cmd| {
        if let ClientCommand::Saved(action) = cmd {
            sink.borrow_mut().push(action);
        }
    })
    .with_snapshots(updates.as_state_flow());
    let mut robot = support::render_commands(snap.clone(), commands, None);
    robot.set_viewport(320, 640);
    robot.wait_for_motion();
    let tap = |r: &mut support::Robot, tag: &str| {
        assert!(r.find_by_tag(tag).click(), "{tag}");
        r.wait_for_motion();
    };
    tap(&mut robot, "saved-by-chat");
    let mut list = sources();
    let source = &list.sources[0];
    let peer = source.peer;
    let pin = format!("saved-pin-{}", peer.stable_key());
    let select = format!("saved-source-{}", peer.stable_key());
    let history = SavedHistory {
        filter: crangram_client::SavedFilter::Source(peer),
        rows: Arc::new(vec![source.latest.clone().expect("message")]),
        next: None,
    };
    let mut show = |r: &mut support::Robot, state: &SavedBrowser| {
        snap.saved_browser = Some(state.clone());
        updates.set(snap.clone());
        r.wait_for_motion();
    };
    show(&mut robot, &list);
    robot.find_by_text("Notebook").assert_exists();
    tap(&mut robot, &pin);
    list.phase = SearchPhase::Loading;
    show(&mut robot, &list);
    let _ = robot.find_by_tag(&pin).click();
    robot.wait_for_motion();
    assert!(robot.find_by_tag("saved-browser").exists());
    list.phase = SearchPhase::Ready;
    Arc::make_mut(&mut list.sources)[0].pinned = true;
    show(&mut robot, &list);
    robot.find_by_text("Unpin").assert_exists();
    tap(&mut robot, &select);
    let mut selected = list.clone();
    selected.history = Some(history);
    selected.phase = SearchPhase::Failed;
    show(&mut robot, &selected);
    robot.find_by_text("Retry").assert_exists();
    tap(&mut robot, "saved-more");
    selected.phase = SearchPhase::Ready;
    show(&mut robot, &selected);
    tap(&mut robot, "saved-back");
    show(&mut robot, &list);
    tap(&mut robot, &select);
    show(&mut robot, &selected);
    tap(&mut robot, "saved-message-42");
    assert_eq!(
        *actions.borrow(),
        [
            SavedAction::Browse,
            SavedAction::Pin { peer, pinned: true },
            SavedAction::Select(peer),
            SavedAction::More,
            SavedAction::Back,
            SavedAction::Select(peer),
            SavedAction::Jump(42)
        ]
    );
}

#[test]
fn tag_selection_uses_the_real_reaction_and_preserves_the_source_list() {
    use crangram_client::{SavedFilter, SavedReaction, SavedTag};
    let mut snap = saved();
    let mut data = sources();
    snap.saved_browser = Some(data.clone());
    let updates = coroflow::MutableStateFlow::new(snap.clone());
    let actions = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&actions);
    let commands = crangram_ui::PreviewCommands::new(move |cmd| {
        if let ClientCommand::Saved(action) = cmd {
            sink.borrow_mut().push(action);
        }
    })
    .with_snapshots(updates.as_state_flow());
    let mut robot = support::render_commands(snap.clone(), commands, None);
    robot.set_viewport(320, 640);
    robot.wait_for_motion();
    assert!(robot.find_by_tag("saved-tags").click());
    let reaction = SavedReaction::Custom(987);
    data.tags = Some(Arc::new(vec![SavedTag {
        reaction: reaction.clone(),
        title: Some("Reading".into()),
        count: 2,
    }]));
    snap.saved_browser = Some(data.clone());
    updates.set(snap.clone());
    robot.wait_for_motion();
    robot.find_by_text("Reading").assert_exists();
    robot.find_by_text("2 messages").assert_exists();
    assert!(!robot.find_by_text("Notebook").exists());
    assert!(robot.find_by_tag("saved-tag-0").click());
    data.history = Some(SavedHistory {
        filter: SavedFilter::Tag(reaction.clone()),
        rows: Arc::new(vec![data.sources[0].latest.clone().expect("row")]),
        next: None,
    });
    snap.saved_browser = Some(data);
    updates.set(snap);
    robot.wait_for_motion();
    robot.find_by_text("Reading").assert_exists();
    assert!(robot.find_by_tag("saved-message-42").click());
    robot.wait_for_motion();
    assert_eq!(
        *actions.borrow(),
        [
            SavedAction::Tags,
            SavedAction::ViewTag(reaction),
            SavedAction::Jump(42)
        ]
    );
}

#[test]
fn naming_a_tag_uses_the_selected_custom_emoji() {
    use crangram_client::{SavedReaction, SavedTag};
    let mut snap = saved();
    let mut data = sources();
    let reaction = SavedReaction::Custom(987);
    data.tags = Some(Arc::new(vec![SavedTag {
        reaction: reaction.clone(),
        title: None,
        count: 1,
    }]));
    snap.saved_browser = Some(data);
    let actions = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&actions);
    let mut robot = render(snap, move |cmd| {
        if let ClientCommand::Saved(action) = cmd {
            sink.borrow_mut().push(action);
        }
    });
    robot.set_viewport(320, 640);
    robot.wait_for_motion();
    assert!(robot.find_by_tag("saved-edit-0").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("saved-tag-name").click());
    assert!(robot.shell_mut().on_paste("Заметки"));
    robot.wait_for_motion();
    assert!(robot.find_by_tag("saved-save-name").click());
    robot.wait_for_motion();
    assert_eq!(
        *actions.borrow(),
        [SavedAction::Rename {
            reaction,
            name: "Заметки".into()
        }]
    );
}
