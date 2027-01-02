//! Headless UI tests for Telegram Stories tray, viewer, interactions (`B04`), and publishing,
//! editing, archive, highlights, and paginated viewer lists (`B05`).

#![cfg(feature = "preview")]

use std::{cell::RefCell, rc::Rc};

mod support;

use crangram_client::{
    ActiveStoryViewer, ChatId, ClientCommand, PeerStoriesTrayItem, StoriesState, StoryAudience,
    StoryCollectionKind, StoryEntry, StoryMediaKind, StoryMuteAction, StoryPinAction,
    StoryViewerRow, StoryViewersPage, StoryViewersState,
};
use support::{conversation, render};

fn sample_story(peer: ChatId, id: i32, caption: &str, outgoing: bool, pinned: bool) -> StoryEntry {
    StoryEntry {
        id,
        peer,
        date: 1_700_000_000 + id,
        expire_date: 1_700_086_400 + id,
        caption: caption.into(),
        media_kind: StoryMediaKind::Photo,
        media_summary: "Photo story".into(),
        thumbnail: None,
        pinned,
        noforwards: false,
        edited: false,
        outgoing,
        audience: StoryAudience::Everyone,
        views_count: 14,
        forwards_count: 2,
        reactions_count: 3,
        sent_reaction: None,
        overlays: Default::default(),
        repost_source: None,
    }
}

#[test]
fn story_tray_and_incoming_viewer_dispatch_open_react_reply_mute_and_report() {
    let alice = ChatId::User(401);
    let alice_tray = PeerStoriesTrayItem {
        peer: alice,
        title: "Alice".into(),
        username: Some("alice".into()),
        avatar_color: 1,
        max_read_id: 10,
        muted: false,
        is_self: false,
        stories: vec![sample_story(alice, 11, "Fresh sunrise", false, false)],
    };

    // 1. Dialog list tray shows peer ring + "+ Story", "Archive", and "Highlights" controls.
    let mut tray_snap = conversation();
    tray_snap.active_chat = None;
    tray_snap.stories = StoriesState {
        peers: vec![alice_tray.clone()],
        ..StoriesState::default()
    };
    let tray_cmds = Rc::new(RefCell::new(Vec::new()));
    let tray_sink = Rc::clone(&tray_cmds);
    let mut robot = render(tray_snap, move |cmd| tray_sink.borrow_mut().push(cmd));

    robot.find_by_tag("story-tray-bar").assert_exists();
    assert_eq!(
        tray_cmds
            .borrow()
            .iter()
            .filter(|cmd| matches!(
                cmd,
                ClientCommand::LoadStoriesTray {
                    hidden: false,
                    next_page: false
                }
            ))
            .count(),
        1,
    );
    assert!(
        robot
            .find_by_tag(&format!("story-tray-peer-{}", alice.stable_key()))
            .click()
    );
    robot.wait_for_motion();
    assert!(tray_cmds.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::OpenStoryViewer { peer, story_id: None } if *peer == alice
    )));

    assert!(robot.find_by_tag("stories-add-btn").click());
    robot.wait_for_motion();
    assert!(
        tray_cmds
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::OpenStoryComposer))
    );

    assert!(robot.find_by_tag("stories-archive-btn").click());
    robot.wait_for_motion();
    assert!(tray_cmds.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::OpenStoryCollection {
            kind: StoryCollectionKind::Archive
        }
    )));
    drop(robot);

    // 2. Incoming story viewer dispatches reaction, reply, mute, and report.
    let mut viewer_snap = conversation();
    viewer_snap.stories = StoriesState {
        peers: vec![alice_tray],
        viewer: Some(ActiveStoryViewer {
            saved: None,
            peer: alice,
            story_index: 0,
            reply_sending: false,
            report_submitted: false,
            viewers: None,
        }),
        ..StoriesState::default()
    };
    let cmds = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&cmds);
    let mut robot = render(viewer_snap, move |cmd| sink.borrow_mut().push(cmd));

    robot.find_by_tag("story-viewer-dialog").assert_exists();
    assert!(robot.find_by_tag("story-react-1").click());
    robot.wait_for_motion();
    assert!(cmds.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::ReactToStory { peer, story_id: 11, emoji: Some(e) }
            if *peer == alice && e == "🔥"
    )));

    assert!(robot.find_by_tag("story-reply-input").click());
    robot.wait_for_motion();
    assert!(robot.shell_mut().on_paste("Nice photo!"));
    robot.wait_for_motion();
    assert!(robot.find_by_tag("story-reply-send").click());
    robot.wait_for_motion();
    assert!(cmds.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::ReplyToStory { peer, story_id: 11, text }
            if *peer == alice && text == "Nice photo!"
    )));

    assert!(robot.find_by_tag("story-mute-btn").click());
    robot.wait_for_motion();
    assert!(cmds.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::SetPeerStoriesMuted {
            peer,
            action: StoryMuteAction::Mute
        } if *peer == alice
    )));

    assert!(robot.find_by_tag("story-report-btn").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("story-report-input").click());
    robot.wait_for_motion();
    assert!(robot.shell_mut().on_paste("Spam"));
    robot.wait_for_motion();
    assert!(robot.find_by_tag("story-report-submit").click());
    robot.wait_for_motion();
    assert!(cmds.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::ReportStory { peer, story_id: 11, message }
            if *peer == alice && message == "Spam"
    )));
}

#[test]
fn own_story_composer_edit_highlights_collection_and_viewers_dispatch_commands() {
    let self_peer = ChatId::User(5);

    // 1. Publish Story Composer sets audience, expiration, highlight pin, and dispatches PublishStory.
    let mut comp_snap = conversation();
    comp_snap.stories = StoriesState {
        composer_open: true,
        ..StoriesState::default()
    };
    let comp_cmds = Rc::new(RefCell::new(Vec::new()));
    let comp_sink = Rc::clone(&comp_cmds);
    let mut robot = render(comp_snap, move |cmd| comp_sink.borrow_mut().push(cmd));

    robot.find_by_tag("story-composer-dialog").assert_exists();
    assert!(robot.find_by_tag("story-composer-caption").click());
    robot.wait_for_motion();
    assert!(robot.shell_mut().on_paste("Hello Stories"));
    robot.wait_for_motion();
    assert!(robot.find_by_tag("story-audience-close-friends").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("story-period-12h").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("story-composer-pin").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("story-composer-publish").click());
    robot.wait_for_motion();
    assert!(comp_cmds.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::PublishStory(d)
            if d.caption == "Hello Stories"
                && d.audience == StoryAudience::CloseFriends
                && d.period_secs == 43_200
                && d.pinned
    )));
    drop(robot);

    // 2. Own story viewer dispatches EditStory, ToggleStoryHighlight, LoadStoryViewers pagination, and DeleteStory.
    let mut own_snap = conversation();
    own_snap.stories = StoriesState {
        peers: vec![PeerStoriesTrayItem {
            peer: self_peer,
            title: "Me".into(),
            username: None,
            avatar_color: 2,
            max_read_id: 77,
            muted: false,
            is_self: true,
            stories: vec![sample_story(self_peer, 77, "Original", true, false)],
        }],
        viewer: Some(ActiveStoryViewer {
            saved: None,
            peer: self_peer,
            story_index: 0,
            reply_sending: false,
            report_submitted: false,
            viewers: Some(StoryViewersState {
                peer: self_peer,
                story_id: 77,
                loading: false,
                loading_more: false,
                error: None,
                views_count: 2,
                forwards_count: 0,
                reactions_count: 1,
                viewers: vec![StoryViewerRow {
                    user_id: 901,
                    display_name: "ViewerOne".into(),
                    viewed_at: 1_700_000_500,
                    reaction: Some("❤️".into()),
                    blocked: false,
                }],
                next_offset: Some("v_page2".into()),
            }),
        }),
        ..StoriesState::default()
    };
    let own_cmds = Rc::new(RefCell::new(Vec::new()));
    let own_sink = Rc::clone(&own_cmds);
    let mut robot = render(own_snap, move |cmd| own_sink.borrow_mut().push(cmd));

    robot.find_by_tag("story-viewers-panel").assert_exists();
    robot.find_by_tag("story-viewer-row-901").assert_exists();
    assert!(robot.find_by_tag("story-viewers-more").click());
    robot.wait_for_motion();
    assert!(own_cmds.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::LoadStoryViewers {
            peer,
            story_id: 77,
            page: StoryViewersPage::NextPage
        } if *peer == self_peer
    )));

    assert!(robot.find_by_tag("story-pin-btn").click());
    robot.wait_for_motion();
    assert!(own_cmds.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::ToggleStoryHighlight {
            peer,
            story_id: 77,
            action: StoryPinAction::Pin
        } if *peer == self_peer
    )));

    assert!(robot.find_by_tag("story-edit-btn").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("story-edit-audience-contacts").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("story-edit-save").click());
    robot.wait_for_motion();
    assert!(own_cmds.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::EditStory(d)
            if d.peer == self_peer && d.story_id == 77 && d.audience == StoryAudience::Contacts
    )));

    assert!(robot.find_by_tag("story-delete-btn").click());
    robot.wait_for_motion();
    assert!(own_cmds.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::DeleteStory { peer, story_id: 77 } if *peer == self_peer
    )));
    drop(robot);

    // 3. Stories Archive / Highlights dialog switches tabs and dispatches Pin/Delete.
    let mut coll_snap = conversation();
    coll_snap.stories = StoriesState {
        collection_open: Some(StoryCollectionKind::Archive),
        archive_stories: vec![sample_story(self_peer, 50, "Archived memory", true, false)],
        ..StoriesState::default()
    };
    let coll_cmds = Rc::new(RefCell::new(Vec::new()));
    let coll_sink = Rc::clone(&coll_cmds);
    let mut robot = render(coll_snap, move |cmd| coll_sink.borrow_mut().push(cmd));

    robot.find_by_tag("story-collection-dialog").assert_exists();
    robot.find_by_tag("story-collection-row-50").assert_exists();
    assert!(robot.find_by_tag("story-collection-view-50").click());
    robot.wait_for_motion();
    assert!(coll_cmds.borrow().iter().any(|cmd| matches!(cmd,
        ClientCommand::OpenStoryViewer { peer,story_id:Some(50) } if *peer == self_peer
    )));
    assert!(robot.find_by_tag("story-collection-pin-50").click());
    robot.wait_for_motion();
    assert!(coll_cmds.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::ToggleStoryHighlight {
            peer,
            story_id: 50,
            action: StoryPinAction::Pin
        } if *peer == self_peer
    )));
    assert!(robot.find_by_tag("story-collection-tab-highlights").click());
    robot.wait_for_motion();
    assert!(coll_cmds.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::OpenStoryCollection {
            kind: StoryCollectionKind::Highlights
        }
    )));
}

#[test]
fn a_live_ring_opens_the_stream_card_without_joining_the_call() {
    let peer = ChatId::Channel(710);
    let mut stream = sample_story(peer, 12, "Discussion", false, false);
    stream.media_kind = StoryMediaKind::Live(crangram_client::GroupCallRef {
        id: 950,
        access_hash: 951,
    });
    stream.expire_date = i32::MAX;
    let mut snap = conversation();
    snap.active_chat = None;
    snap.stories.peers = vec![PeerStoriesTrayItem {
        peer,
        title: "Workspace".into(),
        username: None,
        avatar_color: 2,
        max_read_id: 10,
        muted: false,
        is_self: false,
        stories: vec![sample_story(peer, 11, "Unread", false, false), stream],
    }];
    let commands = Rc::new(RefCell::new(Vec::new()));
    let observed = Rc::clone(&commands);
    let mut robot = render(snap, move |cmd| observed.borrow_mut().push(cmd));
    robot
        .find_by_tag(&format!("story-live-{}", peer.stable_key()))
        .assert_exists();
    assert!(
        robot
            .find_by_tag(&format!("story-tray-peer-{}", peer.stable_key()))
            .click()
    );
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(cmd,
        ClientCommand::OpenStoryViewer { peer: target, story_id: Some(12) } if *target == peer)));
    assert!(
        !commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::OpenStoryBroadcast(_)))
    );
}
