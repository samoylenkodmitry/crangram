//! Headless UI tests for broadcast channel story publishing and read-only boost status (`G13`).

#![cfg(feature = "preview")]

use std::{cell::RefCell, rc::Rc};

mod support;

use crangram_client::{ChannelStoryQuota, ChatId, ClientCommand, StoriesState};
use support::{conversation, render};

#[test]
fn channel_story_composer_shows_boost_quota_and_dispatches_publish_channel_story() {
    let channel = ChatId::Channel(505);
    let mut snap = conversation();
    snap.stories = StoriesState {
        composer_open: true,
        composer_target: Some(channel),
        channel_quota: Some(ChannelStoryQuota {
            channel,
            channel_title: "Daily Digest".to_owned(),
            loading: false,
            can_post: true,
            remaining_count: 2,
            level: 3,
            boosts: 9,
            next_level_boosts: Some(12),
            boost_url: Some("https://t.me/boost/daily".to_owned()),
            error: None,
        }),
        ..StoriesState::default()
    };

    let cmds = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&cmds);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
    robot.set_viewport(390, 844);
    robot.wait_for_motion();

    assert!(robot.find_by_tag("channel-story-quota-badge").exists());
    assert!(
        robot
            .find_by_text("Level 3 · 9 boosts / 12 · 2 free story slot(s) left")
            .exists()
    );
    assert!(robot.find_by_tag("channel-story-copy-boost").exists());
    assert!(robot.find_by_tag("story-composer-publish").click());
    robot.wait_for_motion();

    let sent = cmds.borrow();
    assert!(sent.iter().any(|cmd| matches!(
        cmd,
        ClientCommand::PublishChannelStory { channel: ch, .. } if *ch == channel
    )));
}
