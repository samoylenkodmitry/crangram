//! Headless UI tests for the multi-photo/video album composer modal (`M01`).

#![cfg(feature = "preview")]

mod support;

use std::{cell::RefCell, rc::Rc};

use crangram_client::{
    AlbumCaptionPosition, AlbumComposerItem, AlbumComposerState, AlbumMediaKind,
    AlbumMoveDirection, AlbumSendSilence, AlbumSpoilerMode, ClientCommand,
};
use support::{CHAT, conversation, render};

#[test]
fn album_composer_dialog_reorders_toggles_options_and_sends() {
    let mut snap = conversation();
    snap.album_composer = AlbumComposerState {
        chat: Some(CHAT),
        items: vec![
            AlbumComposerItem {
                id: 11,
                kind: AlbumMediaKind::Photo,
                file_name: "one.jpg".into(),
                mime_type: "image/jpeg".into(),
                size_bytes: 2048,
                preview_bytes: None,
                caption: "First".into(),
                spoiler: AlbumSpoilerMode::Visible,
            },
            AlbumComposerItem {
                id: 22,
                kind: AlbumMediaKind::Video,
                file_name: "two.mp4".into(),
                mime_type: "video/mp4".into(),
                size_bytes: 8192,
                preview_bytes: None,
                caption: "Second".into(),
                spoiler: AlbumSpoilerMode::Visible,
            },
        ],
        ..AlbumComposerState::default()
    };

    let sent = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&sent);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

    robot.find_by_tag("album-composer-dialog").assert_exists();
    assert!(robot.find_by_tag("album-item-down-11").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("album-item-spoiler-11").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("album-item-caption-apply-11").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("album-item-remove-22").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("album-caption-position").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("album-silence-toggle").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("album-composer-send").click());
    robot.wait_for_motion();

    let cmds = sent.borrow();
    assert!(cmds.iter().any(|c| matches!(
        c,
        ClientCommand::MoveAlbumItem {
            item_id: 11,
            direction: AlbumMoveDirection::Down
        }
    )));
    assert!(cmds.iter().any(|c| matches!(
        c,
        ClientCommand::SetAlbumItemSpoiler {
            item_id: 11,
            spoiler: AlbumSpoilerMode::Spoiler
        }
    )));
    assert!(cmds.iter().any(|c| matches!(
        c,
        ClientCommand::UpdateAlbumItemCaption {
            item_id: 11,
            caption
        } if caption == "First"
    )));
    assert!(
        cmds.iter()
            .any(|c| matches!(c, ClientCommand::RemoveAlbumItem { item_id: 22 }))
    );
    assert!(cmds.iter().any(|c| matches!(
        c,
        ClientCommand::SetAlbumCaptionPosition(AlbumCaptionPosition::Above)
    )));
    assert!(cmds.iter().any(|c| matches!(
        c,
        ClientCommand::SetAlbumSendSilence(AlbumSendSilence::Silent)
    )));
    assert!(cmds.iter().any(|c| matches!(c, ClientCommand::SendAlbum)));
}
