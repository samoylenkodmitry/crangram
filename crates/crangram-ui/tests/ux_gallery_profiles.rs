//! Integration tests for swipeable media gallery, clickable profiles, and archived folder.
#![cfg(feature = "preview")]

mod support;

use std::{cell::RefCell, rc::Rc};

use crangram_client::model::{
    ChatId, ChatInfoView, ChatMemberSummary, ChatMessage, ClientCommand, DeliveryState, FolderTab,
    GalleryPhoto, MessageAttachment, PhotoDestination, SharedBytes, SharedMediaTab,
};
use cranpose::prelude::{Key, KeyEvent};
use support::{CHAT, conversation, render};

const PIXELS: (u32, u32) = (1920, 1080);

fn photo_message(id: i64, caption: &str) -> ChatMessage {
    use cranpose_services::{default_http_client, image_loader};

    let mut png = Vec::new();
    let (width, height) = PIXELS;
    let mut encoder = png::Encoder::new(&mut png, width, height);
    encoder.set_compression(png::Compression::Fast);
    let mut writer = encoder.write_header().expect("image header");
    writer
        .write_image_data(&vec![id.to_le_bytes()[0]; (width * height) as usize])
        .expect("image data");
    writer.finish().expect("complete image");
    let bytes = SharedBytes::from(png);
    // The decode worker runs on its own clock. Await its result before
    // driving gestures with the robot's frame clock.
    let request = crangram_ui::photo_request(CHAT, id, &bytes);
    let bitmap = pollster::block_on(image_loader().load(default_http_client(), &request))
        .expect("decode the original");
    assert_eq!((bitmap.width(), bitmap.height()), PIXELS);
    ChatMessage {
        protected: false,
        comments: None,
        id,
        sender_id: Some(ChatId::User(50)),
        sender_name: "Alice".into(),
        outgoing: false,
        text: caption.into(),
        entities: vec![],
        date: 1_700_000_000 + (id as i32) * 10,
        time_label: format!("12:{:02}", id % 60),
        edited: false,
        pinned: false,
        forwarded_from: None,
        forwarded_from_chat: None,
        reply_to_id: None,
        reply_preview: None,
        delivery: DeliveryState::Read,
        reactions: vec![],
        attachment: Some(MessageAttachment::Photo {
            bytes: Some(bytes),
            width: 320,
            height: 180,
            caption: String::new(),
            still: crangram_client::PhotoStill::Original,
            spoiler: false,
        }),
        ttl_seconds: 0,
        ttl_remaining_secs: None,
        is_service: false,
        views: None,
        post_author: None,
        grouped_id: None,
        fact_check: None,
    }
}

#[test]
fn gallery_navigates_across_chat_photos_zooms_saves_and_closes() {
    let commands = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&commands);
    let mut snap = conversation();
    snap.active_messages = vec![
        photo_message(11, "First shot"),
        photo_message(12, "Second shot"),
    ];

    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
    assert!(robot.find_by_text("First shot").exists());

    // Open gallery by clicking the first photo attachment.
    assert!(robot.find_by_tag("photo-attachment-11").click());
    robot.wait_for_motion();
    robot.find_by_tag("media-gallery-modal").assert_exists();
    robot.find_by_text("1 of 2 · 12:11").assert_exists();

    assert!(!robot.find_by_tag("gallery-next-btn").exists());
    let stage = robot
        .find_by_tag("gallery-stage")
        .bounds()
        .expect("photo surface");
    assert!(stage.width >= 479.0 && stage.height >= 799.0, "{stage:?}");
    let (x, y) = (stage.width / 2.0, stage.height / 2.0);
    robot.drag(x * 1.8, y, x * 0.2, y);
    robot.wait_for_motion();
    robot.find_by_text("2 of 2 · 12:12").assert_exists();
    robot.find_by_text("Second shot").assert_exists();

    // Navigate back via Left arrow key.
    assert!(
        robot
            .shell_mut()
            .on_key_event(&KeyEvent::key_down(Key::DirectionLeft, ""))
    );
    robot.wait_for_motion();
    robot.find_by_text("1 of 2 · 12:11").assert_exists();

    assert!(!robot.find_by_tag("gallery-zoom-btn").exists());
    robot.find_by_text("100%").assert_exists();
    double_tap(&mut robot, x, y);
    robot.find_by_text("400%").assert_exists();
    robot.drag(x * 1.8, y, x * 0.2, y);
    robot.wait_for_motion();
    robot.find_by_text("1 of 2 · 12:11").assert_exists();

    assert!(robot.find_by_tag("gallery-save-btn").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::RequestGalleryPhoto(
            GalleryPhoto {
                chat: CHAT,
                message_id: 11,
                discussion: None,
                ..
            },
            PhotoDestination::Save
        )
    )));

    // Escape closes the gallery cleanly.
    assert!(
        robot
            .shell_mut()
            .on_key_event(&KeyEvent::key_down(Key::Escape, ""))
    );
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("media-gallery-modal").exists());
}

#[test]
fn tapping_sender_forwarded_and_member_rows_opens_their_profiles() {
    let commands = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&commands);
    let group = ChatId::Group(400);
    let mut snap = conversation();
    snap.active_chat = Some(group);
    snap.dialogs[0].id = group;
    snap.dialogs[0].title = "Rust Group".into();
    snap.active_messages = vec![ChatMessage {
        protected: false,
        comments: None,
        id: 21,
        sender_id: Some(ChatId::User(707)),
        sender_name: "Bob".into(),
        outgoing: false,
        text: "Check this out".into(),
        entities: vec![],
        date: 1_700_000_100,
        time_label: "12:15".into(),
        edited: false,
        pinned: false,
        forwarded_from: Some("Rust News".into()),
        forwarded_from_chat: Some(ChatId::Channel(808)),
        reply_to_id: None,
        reply_preview: None,
        delivery: DeliveryState::Read,
        reactions: vec![],
        attachment: None,
        ttl_seconds: 0,
        ttl_remaining_secs: None,
        is_service: false,
        views: None,
        post_author: None,
        grouped_id: None,
        fact_check: None,
    }];
    snap.chat_info = Some(ChatInfoView {
        chat: group,
        title: "Rust Group".into(),
        username: None,
        phone: None,
        bio: "Group for Rustacean discussions".into(),
        member_count: Some(2),
        online_count: Some(1),
        common_chats_count: None,
        invite_link: None,
        blocked: false,
        is_channel: false,
        is_member: true,
        verified: false,
        loading: false,
        active_tab: SharedMediaTab::Media,
        shared_loading: false,
        shared_older: None,
        shared_through: None,
        shared_items: vec![],
        history_cleanup: Default::default(),
        avatar_bytes: None,
        avatar_color: 3,
        linked_chat_id: Some(ChatId::Channel(808)),
        linked_chat_title: Some("Rust News".into()),
        members: vec![ChatMemberSummary {
            user_id: 909,
            name: "Carol".into(),
            username: Some("carol_rs".into()),
            role: Some("Admin".into()),
            online: true,
            avatar_bytes: None,
        }],
        extended: Default::default(),
    });

    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

    // Inside ChatInfo modal: switch to Members tab and tap Carol to open her user profile.
    assert!(robot.find_by_tag("shared-tab-members").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("info-member-909").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("info-linked-chat").click());
    robot.wait_for_motion();

    let recorded = commands.borrow();
    assert!(
        recorded
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::OpenChatInfo(ChatId::User(909)))),
        "expected OpenChatInfo(User(909)), got: {recorded:?}"
    );
    assert!(
        recorded
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::OpenChatInfo(ChatId::Channel(808)))),
        "expected OpenChatInfo(Channel(808)), got: {recorded:?}"
    );
}

#[test]
fn tapping_message_sender_and_forwarded_header_opens_profiles() {
    let commands = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&commands);
    let group = ChatId::Group(401);
    let mut snap = conversation();
    snap.active_chat = Some(group);
    snap.dialogs[0].id = group;
    snap.active_messages = vec![ChatMessage {
        protected: false,
        comments: None,
        id: 22,
        sender_id: Some(ChatId::User(707)),
        sender_name: "Bob".into(),
        outgoing: false,
        text: "Shared note".into(),
        entities: vec![],
        date: 1_700_000_200,
        time_label: "12:16".into(),
        edited: false,
        pinned: false,
        forwarded_from: Some("Rust News".into()),
        forwarded_from_chat: Some(ChatId::Channel(808)),
        reply_to_id: None,
        reply_preview: None,
        delivery: DeliveryState::Read,
        reactions: vec![],
        attachment: None,
        ttl_seconds: 0,
        ttl_remaining_secs: None,
        is_service: false,
        views: None,
        post_author: None,
        grouped_id: None,
        fact_check: None,
    }];

    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
    assert!(robot.find_by_tag("msg-sender-22").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("msg-forwarded-22").click());
    robot.wait_for_motion();

    let recorded = commands.borrow();
    assert!(
        recorded
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::OpenChatInfo(ChatId::User(707)))),
        "expected sender profile open, got: {recorded:?}"
    );
    assert!(
        recorded
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::OpenChatInfo(ChatId::Channel(808)))),
        "expected forwarded channel profile open, got: {recorded:?}"
    );
}

#[test]
fn archived_chats_grouped_banner_opens_archived_folder() {
    let commands = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&commands);
    let mut snap = conversation();
    snap.active_chat = None;
    snap.folders = vec![
        FolderTab {
            id: 0,
            title: "All Chats".into(),
            unread_count: 1,
        },
        FolderTab {
            id: 1,
            title: "Archived".into(),
            unread_count: 5,
        },
    ];
    snap.active_folder_id = 0;

    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
    assert!(robot.find_by_tag("archived-chats-banner").click());
    robot.wait_for_motion();
    assert!(
        commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::SelectFolder(1))),
        "expected SelectFolder(1), got: {:?}",
        commands.borrow()
    );
}

#[test]
fn two_fingers_zoom_the_active_photo_without_paging() {
    use cranpose::prelude::{PointerId, PointerSource};

    let mut snap = conversation();
    snap.active_messages = vec![photo_message(11, "First"), photo_message(12, "Second")];
    let mut robot = render(snap, |_| {});
    assert!(robot.find_by_tag("photo-attachment-11").click());
    robot.wait_for_motion();
    let stage = robot.find_by_tag("gallery-stage").bounds().expect("stage");
    let (x, y) = (stage.width / 2.0, stage.height / 2.0);
    let finger = PointerId(2);
    let shell = robot.shell_mut();
    shell.set_pointer_source(PointerSource::Touch);
    shell.set_cursor(x - 40.0, y);
    assert!(shell.pointer_pressed());
    assert!(shell.secondary_pointer_pressed(finger, x + 40.0, y, None));
    for step in 1..=8 {
        let spread = 40.0 + 5.0 * step as f32;
        shell.set_cursor(x - spread, y);
        assert!(shell.secondary_pointer_moved(finger, x + spread, y, None));
    }
    assert!(shell.secondary_pointer_released(finger, x + 80.0, y, None));
    shell.pointer_released();
    robot.wait_for_motion();
    let texts = robot.get_all_text();
    let percent = texts
        .iter()
        .find_map(|s| s.strip_suffix('%')?.parse::<u32>().ok())
        .expect("zoom percentage");
    assert!(percent > 100, "{texts:?}");
    robot.find_by_text("1 of 2 · 12:11").assert_exists();
    robot.drag(x * 1.8, y, x * 0.2, y);
    robot.wait_for_motion();
    robot.find_by_text("1 of 2 · 12:11").assert_exists();
}

fn double_tap(robot: &mut support::Robot, x: f32, y: f32) {
    for time in [1000, 1200] {
        let shell = robot.shell_mut();
        let mut event = shell.exact_pointer_event_time(None);
        event.platform_time_ms = Some(time);
        shell.set_cursor_at_event_time(x, y, event);
        assert!(shell.pointer_pressed_at_event_time(event));
        event.platform_time_ms = Some(time + 30);
        shell.pointer_released_at_event_time(event);
    }
    robot.wait_for_motion();
}

#[test]
fn double_tap_maps_source_pixels_to_device_pixels_on_a_dense_screen() {
    for (density, expected) in [(2.0, "200%"), (3.0, "133%")] {
        let mut snap = conversation();
        snap.active_messages = vec![photo_message(15, "Original")];
        let mut robot = render(snap, |_| {});
        robot.shell_mut().set_density(density);
        robot.wait_for_motion();
        assert!(robot.find_by_tag("photo-attachment-15").click());
        robot.wait_for_motion();
        let stage = robot
            .find_by_tag("gallery-stage")
            .bounds()
            .expect("surface");
        assert_eq!(stage.width, 480.0);
        double_tap(&mut robot, stage.width / 2.0, stage.height / 2.0);
        let texts = robot.get_all_text();
        assert!(
            texts.iter().any(|text| text == expected),
            "density {density}: {texts:?}"
        );
    }
}

#[test]
fn gallery_rechecks_saving_and_sharing_after_each_page_change() {
    let mut snap = conversation();
    let mut restricted = photo_message(12, "Protected");
    restricted.protected = true;
    snap.active_messages = vec![photo_message(11, "Available"), restricted];
    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
    assert!(robot.find_by_tag("photo-attachment-11").click());
    robot.wait_for_motion();
    robot.find_by_tag("gallery-save-btn").assert_exists();
    let stage = robot.find_by_tag("gallery-stage").bounds().expect("photo");
    let y = stage.height * 0.5;
    robot.drag(stage.width * 0.9, y, stage.width * 0.1, y);
    robot.wait_for_motion();
    robot.find_by_text("2 of 2 · 12:12").assert_exists();
    assert!(!robot.find_by_tag("gallery-save-btn").exists());
    assert!(!robot.find_by_tag("gallery-share").exists());
    assert!(robot.find_by_tag("gallery-more").click());
    robot.wait_for_motion();
    assert!(!robot.find_by_text("Save photo").exists());
    assert!(robot.find_by_tag("gallery-more").click());
    robot.wait_for_motion();
    assert!(
        robot
            .shell_mut()
            .on_key_event(&KeyEvent::key_down(Key::DirectionLeft, ""))
    );
    robot.wait_for_motion();
    assert!(robot.find_by_tag("gallery-save-btn").click());
    robot.wait_for_idle();
    let exports: Vec<_> = commands
        .borrow()
        .iter()
        .filter_map(|cmd| match cmd {
            ClientCommand::RequestGalleryPhoto(
                GalleryPhoto {
                    chat: CHAT,
                    message_id,
                    ..
                },
                PhotoDestination::Save,
            ) => Some(*message_id),
            _ => None,
        })
        .collect();
    assert_eq!(exports, [11]);
}

fn changing_gallery(
    snap: &crangram_client::AppSnapshot,
) -> (
    support::Robot,
    coroflow::MutableStateFlow<crangram_client::AppSnapshot>,
) {
    let updates = coroflow::MutableStateFlow::new(snap.clone());
    let observer = crangram_ui::PreviewCommands::new(|cmd| {
        assert!(!matches!(
            cmd,
            ClientCommand::RequestExportMedia { .. } | ClientCommand::RequestGalleryPhoto(..)
        ));
    })
    .with_snapshots(updates.as_state_flow());
    let mut robot = gallery_with_share_sheet(snap.clone(), observer);
    assert!(robot.find_by_tag("photo-attachment-11").click());
    robot.wait_for_motion();
    robot.find_by_tag("media-gallery-modal").assert_exists();
    (robot, updates)
}

#[test]
fn gallery_keeps_save_and_share_hidden_for_a_static_inline_preview() {
    let mut snap = conversation();
    let mut item = photo_message(11, "Preview");
    let Some(MessageAttachment::Photo { still, .. }) = &mut item.attachment else {
        panic!("expected photo");
    };
    *still = crangram_client::PhotoStill::Preview;
    assert!(
        item.attachment
            .as_ref()
            .and_then(MessageAttachment::original_photo)
            .is_none()
    );
    snap.active_messages = vec![item];
    let (mut robot, _) = changing_gallery(&snap);
    assert!(!robot.find_by_tag("gallery-save-btn").exists());
    assert!(!robot.find_by_tag("gallery-share").exists());
}

#[test]
fn gallery_opens_a_live_photo_still_but_never_exports_the_inline_preview() {
    let mut message = photo_message(11, "Motion capture");
    let Some(MessageAttachment::Photo {
        bytes,
        width,
        height,
        ..
    }) = message.attachment
    else {
        panic!("photo fixture");
    };
    message.attachment = Some(MessageAttachment::LivePhoto {
        bytes,
        width,
        height,
        still: crangram_client::model::LivePhotoStill::Downloading,
        video_bytes: None,
        video_mime_type: "video/mp4".into(),
        duration_secs: 3,
        mode: crangram_client::LivePhotoMode::Still,
        caption: String::new(),
        downloading: false,
        spoiler: true,
    });
    let mut snap = conversation();
    snap.active_messages = vec![message];
    let changes = coroflow::MutableStateFlow::new(snap.clone());
    let commands = crangram_ui::PreviewCommands::new(|cmd| {
        assert!(!matches!(cmd, ClientCommand::DownloadDocument { .. }));
    })
    .with_snapshots(changes.as_state_flow());
    let mut robot = gallery_with_share_sheet(snap.clone(), commands);
    assert!(robot.find_by_tag("live-photo-surface-11").click());
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("media-gallery-modal").exists());
    assert!(robot.find_by_tag("live-photo-surface-11").click());
    // The progress indicator animates until the full still arrives.
    robot.wait_for_idle();
    robot.find_by_tag("media-gallery-modal").assert_exists();
    assert!(!robot.find_by_tag("gallery-reveal-11").exists());
    assert!(!robot.find_by_tag("gallery-save-btn").exists());
    let Some(MessageAttachment::LivePhoto {
        still, downloading, ..
    }) = &mut snap.active_messages[0].attachment
    else {
        panic!("live fixture")
    };
    *still = crangram_client::model::LivePhotoStill::Original;
    *downloading = true;
    changes.set(snap);
    robot.wait_for_motion();
    robot.find_by_tag("gallery-save-btn").assert_exists();
    robot.find_by_tag("gallery-share").assert_exists();
}

fn hidden_photo(source: i64) -> ChatMessage {
    let mut message = photo_message(source, "Hidden neighbor");
    message.id = 12;
    let Some(MessageAttachment::Photo { spoiler, .. }) = &mut message.attachment else {
        panic!("photo fixture");
    };
    *spoiler = true;
    message
}

#[test]
fn gallery_reveal_does_not_transfer_to_an_edited_album_tile() {
    let mut snap = conversation();
    snap.active_messages = vec![photo_message(11, ""), hidden_photo(12)];
    for message in &mut snap.active_messages {
        message.grouped_id = Some(777);
    }
    let updates = coroflow::MutableStateFlow::new(snap.clone());
    let commands =
        crangram_ui::PreviewCommands::new(|_| {}).with_snapshots(updates.as_state_flow());
    let mut robot = gallery_with_share_sheet(snap.clone(), commands);
    assert!(robot.find_by_tag("media-spoiler-veil-12").click());
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("media-spoiler-veil-12").exists());
    let mut replacement = hidden_photo(13);
    replacement.grouped_id = Some(777);
    snap.active_messages[1] = replacement;
    updates.set(snap);
    robot.wait_for_motion();
    robot.find_by_tag("media-spoiler-veil-12").assert_exists();
    assert!(!robot.find_by_tag("media-gallery-modal").exists());
}

#[test]
fn gallery_keeps_neighbors_covered_until_reveal_and_covers_replacements() {
    let mut snap = conversation();
    snap.active_messages = vec![photo_message(11, "Available"), hidden_photo(12)];
    let (mut robot, updates) = changing_gallery(&snap);
    let stage = robot.find_by_tag("gallery-stage").bounds().expect("photo");
    let y = stage.height * 0.5;
    robot.drag(stage.width * 0.9, y, stage.width * 0.1, y);
    robot.wait_for_motion();
    robot.find_by_text("2 of 2 · 12:12").assert_exists();
    assert!(!robot.find_by_tag("gallery-save-btn").exists());
    assert!(!robot.find_by_tag("gallery-share").exists());
    robot
        .find_by_tag("gallery-covered-thumb-12")
        .assert_exists();
    assert!(robot.find_by_tag("gallery-more").click());
    robot.wait_for_motion();
    assert!(!robot.find_by_text("Save photo").exists());
    assert!(robot.find_by_tag("gallery-more").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("gallery-reveal-12").click());
    robot.wait_for_motion();
    robot.find_by_tag("gallery-save-btn").assert_exists();
    assert!(!robot.find_by_tag("gallery-covered-thumb-12").exists());
    snap.active_messages[1] = hidden_photo(13);
    updates.set(snap);
    robot.wait_for_motion();
    robot.find_by_tag("gallery-reveal-12").assert_exists();
    assert!(!robot.find_by_tag("gallery-share").exists());
}

#[test]
fn gallery_withdraws_export_when_the_displayed_photo_gets_a_timer() {
    let mut snap = conversation();
    snap.active_messages = vec![photo_message(11, "Temporary")];
    let (mut robot, updates) = changing_gallery(&snap);
    robot.find_by_tag("gallery-share").assert_exists();
    snap.active_messages[0].ttl_seconds = 30;
    updates.set(snap);
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("gallery-save-btn").exists());
    assert!(!robot.find_by_tag("gallery-share").exists());
}

#[test]
fn gallery_drops_deleted_photos_and_revokes_an_open_menu() {
    let mut snap = conversation();
    snap.active_messages = vec![photo_message(11, "Original")];
    let (mut robot, updates) = changing_gallery(&snap);
    assert!(robot.find_by_tag("gallery-more").click());
    robot.wait_for_motion();
    robot.find_by_text("Save photo").assert_exists();
    snap.active_messages[0].protected = true;
    updates.set(snap.clone());
    robot.wait_for_motion();
    assert!(!robot.find_by_text("Save photo").exists());
    assert!(!robot.find_by_tag("gallery-share").exists());
    snap.active_messages.clear();
    updates.set(snap.clone());
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("gallery-save-btn").exists());
    assert!(!robot.find_by_tag("media-gallery-modal").exists());
    snap.active_messages
        .push(photo_message(11, "Later message"));
    updates.set(snap);
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("media-gallery-modal").exists());
}

#[test]
fn gallery_follows_the_displayed_photo_during_history_changes() {
    let mut snap = conversation();
    snap.active_messages = vec![photo_message(11, "First"), photo_message(12, "Second")];
    let (mut robot, updates) = changing_gallery(&snap);
    let stage = robot.find_by_tag("gallery-stage").bounds().expect("photo");
    let y = stage.height * 0.5;
    robot.drag(stage.width * 0.9, y, stage.width * 0.1, y);
    robot.wait_for_motion();
    robot.find_by_text("2 of 2 · 12:12").assert_exists();
    snap.active_messages.insert(0, photo_message(10, "Earlier"));
    updates.set(snap.clone());
    robot.wait_for_motion();
    robot.find_by_text("3 of 3 · 12:12").assert_exists();
    snap.active_messages.remove(1);
    updates.set(snap.clone());
    robot.wait_for_motion();
    robot.find_by_text("2 of 2 · 12:12").assert_exists();
    snap.active_messages.pop();
    updates.set(snap);
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("media-gallery-modal").exists());
}

fn gallery_with_share_sheet(
    initial: crangram_client::AppSnapshot,
    observer: crangram_ui::PreviewCommands,
) -> support::Robot {
    use crangram_ui::{CrangramPreview, PreviewOverlays};
    use cranpose::prelude::CompositionLocalProvider;
    use cranpose_coroflow::{ProvideViewModelStore, ViewModelStore};
    use cranpose_services::{
        ShareContent, ShareError, ShareSheet, ShareSheetRef, local_share_sheet,
    };
    use cranpose_testing::create_headless_robot_test;

    struct OfflineSheet;
    impl ShareSheet for OfflineSheet {
        fn is_supported(&self) -> bool {
            true
        }
        fn share(&self, _: ShareContent) -> Result<(), ShareError> {
            panic!("a preview cannot authorize sharing bytes directly");
        }
    }
    let sheet: ShareSheetRef = Rc::new(OfflineSheet);
    let store = ViewModelStore::default();
    store.put((), observer);
    let mut robot = create_headless_robot_test(320, 640, move || {
        CompositionLocalProvider([local_share_sheet().provides(Rc::clone(&sheet))], || {
            ProvideViewModelStore(store.clone(), || {
                CrangramPreview(initial.clone(), PreviewOverlays::default());
            });
        });
    });
    robot.wait_for_motion();
    robot
}

#[test]
fn platform_share_requires_client_approval_for_the_visible_original() {
    let mut snap = conversation();
    snap.active_messages = vec![photo_message(11, "Leaf")];
    let Some(MessageAttachment::Photo {
        bytes: Some(ref original),
        ..
    }) = snap.active_messages[0].attachment
    else {
        panic!("missing photo");
    };
    let expected = original.clone();
    let requests = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&requests);
    let updates = coroflow::MutableStateFlow::new(snap.clone());
    let observer = crangram_ui::PreviewCommands::new(move |cmd| {
        if let ClientCommand::RequestGalleryPhoto(photo, destination) = cmd {
            sink.borrow_mut().push((photo, destination));
        }
    })
    .with_snapshots(updates.as_state_flow());
    let mut robot = gallery_with_share_sheet(snap.clone(), observer);
    assert!(robot.find_by_tag("photo-attachment-11").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("gallery-share").click());
    robot.wait_for_idle();
    assert_eq!(
        requests.borrow().as_slice(),
        [(
            GalleryPhoto {
                chat: CHAT,
                message_id: 11,
                discussion: None,
                original: expected
            },
            PhotoDestination::Share
        )]
    );
    snap.active_messages[0].protected = true;
    updates.set(snap);
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("gallery-share").exists());
}

#[test]
fn a_locked_post_has_no_viewer_until_the_full_photo_arrives_and_stays_protected() {
    use coroflow::MutableStateFlow;
    let mut full = photo_message(113, "Photo post");
    full.protected = true;
    let mut locked = full.clone();
    locked.attachment = Some(MessageAttachment::PaidPreview {
        stars: 17,
        price: "17 Stars".into(),
        items: vec![crangram_client::PaidPreviewItem {
            description: "Photo · 1920 × 1080".into(),
            thumbnail: None,
        }],
    });
    let mut snap = conversation();
    snap.active_messages = vec![locked];
    let updates = MutableStateFlow::new(snap.clone());
    let sent = Rc::new(RefCell::new(Vec::new()));
    let output = Rc::clone(&sent);
    let actions = crangram_ui::PreviewCommands::new(move |cmd| output.borrow_mut().push(cmd))
        .with_snapshots(updates.as_state_flow());
    let mut robot = support::render_commands(snap.clone(), actions, None);
    robot.find_by_text("LOCKED").assert_exists();
    robot.find_by_text("17 Stars").assert_exists();
    assert!(!robot.find_by_tag("photo-attachment-113").exists());
    sent.borrow_mut().clear();
    assert!(robot.find_by_tag("paid-preview-review").click());
    robot.wait_for_motion();
    assert!(matches!(
        &sent.borrow()[..],
        [ClientCommand::ReviewInvoice {
            chat: CHAT,
            source: 113
        }]
    ));
    assert!(!robot.find_by_tag("media-gallery-modal").exists());
    snap.active_messages = vec![full];
    updates.set(snap);
    robot.wait_for_motion();
    assert!(!robot.find_by_text("17 Stars").exists());
    assert!(!robot.find_by_tag("paid-preview-review").exists());
    assert!(robot.find_by_tag("photo-attachment-113").click());
    robot.wait_for_motion();
    robot.find_by_tag("media-gallery-modal").assert_exists();
    assert!(!robot.find_by_tag("gallery-save-btn").exists());
    assert!(!robot.find_by_tag("gallery-share").exists());
}

#[test]
fn a_locked_album_shows_public_thumbnails_and_metadata_without_a_gallery() {
    use crangram_client::PaidPreviewItem;
    let mut album = photo_message(114, "Album post");
    album.protected = true;
    let Some(MessageAttachment::Photo { bytes, .. }) = album.attachment.take() else {
        panic!("generated image")
    };
    album.attachment = Some(MessageAttachment::PaidPreview {
        stars: 29,
        price: "29 Stars".into(),
        items: vec![
            PaidPreviewItem {
                description: "Photo · 800 × 600".into(),
                thumbnail: bytes,
            },
            PaidPreviewItem {
                description: "Video · 1:05 · 800 × 600".into(),
                thumbnail: None,
            },
        ],
    });
    let mut snap = conversation();
    snap.active_messages = vec![album];
    let mut robot = render(snap, |_| {});
    robot.find_by_text("29 Stars").assert_exists();
    robot.find_by_text("Photo · 800 × 600").assert_exists();
    robot
        .find_by_text("Video · 1:05 · 800 × 600")
        .assert_exists();
    robot.find_by_tag("paid-preview-thumb-0").assert_exists();
    assert!(!robot.find_by_tag("paid-preview-thumb-1").exists());
    assert!(!robot.find_by_tag("photo-attachment-114").exists());
    robot.find_by_tag("paid-preview").assert_exists();
    assert!(robot.find_by_tag("paid-preview-item-0").click());
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("media-gallery-modal").exists());
    robot.find_by_tag("reaction-quick-bar").assert_exists();
    robot.find_by_text("Reply").assert_exists();
    assert!(!robot.find_by_text("Forward").exists());
    assert!(!robot.find_by_text("Save").exists());
    assert!(!robot.find_by_text("Share").exists());
}

#[test]
fn reconnect_refreshes_only_stale_previews_inside_the_viewport() {
    let mut post = photo_message(120, "Protected post");
    post.protected = true;
    post.attachment = Some(MessageAttachment::PaidPreview {
        stars: 1,
        price: "1 Star".into(),
        items: vec![crangram_client::PaidPreviewItem {
            description: "Photo".into(),
            thumbnail: None,
        }],
    });
    let mut snap = conversation();
    snap.active_messages = (80..=120)
        .map(|id| {
            let mut row = post.clone();
            row.id = id;
            row.text = format!("Protected post {id}");
            row
        })
        .collect();
    snap.stale_paid_previews = vec![80, 120];
    snap.connection = crangram_client::ConnectionStatus::Disconnected;
    let sent = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&sent);
    let updates = coroflow::MutableStateFlow::new(snap.clone());
    let actions = crangram_ui::PreviewCommands::new(move |cmd| {
        if let ClientCommand::RefreshPaidPreviews { chat, visible } = cmd {
            sink.borrow_mut().push((chat, visible));
        }
    })
    .with_snapshots(updates.as_state_flow());
    let mut robot = support::render_commands(snap.clone(), actions, None);
    robot.wait_for_motion();
    assert!(sent.borrow().is_empty());
    robot.find_by_text("Protected post 120").assert_exists();
    assert!(!robot.find_by_text("Protected post 80").exists());
    snap.connection = crangram_client::ConnectionStatus::Connected;
    updates.set(snap);
    robot.wait_for_motion();
    assert_eq!(sent.borrow().as_slice(), &[(CHAT, vec![120])]);
}

use crangram_tl::api::{enums, types};
fn album_photo(id: i32) -> enums::MessageMedia {
    enums::MessageMedia::Photo(types::MessageMediaPhoto {
        spoiler: false,
        live_photo: false,
        photo: Some(enums::Photo::Photo(Box::new(types::Photo {
            has_stickers: false,
            id: i64::from(id),
            access_hash: 1,
            file_reference: vec![1],
            date: 1_700_000_000,
            sizes: vec![enums::PhotoSize::PhotoSize(Box::new(types::PhotoSize {
                r#type: "x".to_owned(),
                w: 800,
                h: 600,
                size: 128,
            }))],
            video_sizes: None,
            dc_id: 2,
        }))),
        ttl_seconds: None,
        video: None,
    })
}
#[cfg(feature = "video")]
fn album_video(id: i32) -> enums::MessageMedia {
    enums::MessageMedia::Document(Box::new(types::MessageMediaDocument {
        nopremium: false,
        spoiler: false,
        video: true,
        round: false,
        voice: false,
        document: Some(enums::Document::Document(Box::new(types::Document {
            id: i64::from(id),
            access_hash: 1,
            file_reference: vec![1],
            date: 1_700_000_000,
            mime_type: "video/mp4".to_owned(),
            size: 2048,
            thumbs: None,
            video_thumbs: None,
            dc_id: 2,
            attributes: vec![enums::DocumentAttribute::Video(Box::new(
                types::DocumentAttributeVideo {
                    round_message: false,
                    supports_streaming: true,
                    nosound: false,
                    duration: 5400.0,
                    w: 1920,
                    h: 1080,
                    preload_prefix_size: None,
                    video_start_ts: None,
                    video_codec: None,
                },
            ))],
        }))),
        alt_documents: None,
        video_cover: None,
        video_timestamp: None,
        ttl_seconds: None,
    }))
}
fn unlocked_album(last: enums::MessageMedia) -> ChatMessage {
    let mut post = photo_message(17, "Full album");
    let items = [album_photo(301), last].map(|media| {
        enums::MessageExtendedMedia::MessageExtendedMedia(Box::new(types::MessageExtendedMedia {
            media: Box::new(media),
        }))
    });
    post.protected = true;
    post.attachment = Some(MessageAttachment::PaidAlbum(
        crangram_client::PaidAlbum::from_extended(CHAT, post.id, &items).expect("complete album"),
    ));
    post
}

#[test]
fn a_delivered_invoice_opens_one_original_without_a_purchase_or_export() {
    use crangram_client::{InvoiceDelivery, PaidFile};
    let commands = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&commands);
    let mut snap = conversation();
    let mut post = photo_message(17, "");
    let item =
        enums::MessageExtendedMedia::MessageExtendedMedia(Box::new(types::MessageExtendedMedia {
            media: Box::new(album_photo(301)),
        }));
    post.protected = true;
    post.attachment = Some(MessageAttachment::IllustratedInvoice {
        badge: "RECEIPT".into(),
        title: "Photo guide".into(),
        subtitle: "3.45 USD".into(),
        photo: None,
        delivery: InvoiceDelivery::from_extended(CHAT, post.id, &item),
    });
    snap.active_messages = vec![post];
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
    robot.find_by_text("3.45 USD").assert_exists();
    assert!(!robot.find_by_tag("paid-preview-review").exists());
    assert!(robot.find_by_tag("paid-tile-17-0").click());
    // The preview records the request without returning photo bytes. The spinner stays active.
    robot.wait_for_idle();
    assert!(commands.borrow().iter().any(|cmd|matches!(cmd,ClientCommand::OpenPaidPhoto(request) if request.key().file==PaidFile::Photo(301))));
    assert!(!robot.find_by_tag("gallery-save-btn").exists());
    assert!(!robot.find_by_tag("gallery-share").exists());
}

#[test]
fn a_protected_album_opens_the_tapped_original_and_releases_it_on_page_change() {
    use crangram_client::PaidFile;
    let commands = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&commands);
    let mut snap = conversation();
    snap.active_messages = vec![unlocked_album(album_photo(302))];
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
    let opened = || {
        commands
            .borrow()
            .iter()
            .filter_map(|cmd| match cmd {
                ClientCommand::OpenPaidPhoto(request) => Some(request.key().file),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let closed = || {
        commands
            .borrow()
            .iter()
            .filter_map(|cmd| match cmd {
                ClientCommand::ClosePaidPhoto(request) => Some(request.key().file),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert!(opened().is_empty());
    assert!(robot.find_by_tag("paid-tile-17-1").click());
    robot.wait_until(std::time::Duration::from_secs(2), |r| {
        r.find_by_text("2 of 2").exists() && !opened().is_empty()
    });
    robot.find_by_text("2 of 2").assert_exists();
    assert_eq!(opened(), [PaidFile::Photo(302)]);
    assert!(!robot.find_by_tag("gallery-save-btn").exists());
    assert!(!robot.find_by_tag("gallery-share").exists());
    assert!(robot.find_by_tag("paid-thumb-17-0").click());
    robot.wait_until(std::time::Duration::from_secs(2), |r| {
        r.find_by_text("1 of 2").exists() && !closed().is_empty()
    });
    robot.find_by_text("1 of 2").assert_exists();
    assert_eq!(opened(), [PaidFile::Photo(302), PaidFile::Photo(301)]);
    assert_eq!(closed(), [PaidFile::Photo(302)]);
    assert!(robot.find_by_tag("gallery-close").click());
    robot.wait_until(std::time::Duration::from_secs(2), |r| {
        !r.find_by_tag("media-gallery-modal").exists() && closed().len() == 2
    });
    assert_eq!(closed(), opened());
}

#[cfg(feature = "video")]
#[test]
fn a_paid_video_opens_a_seekable_player_without_export_or_photo_actions() {
    let commands = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&commands);
    let mut snap = conversation();
    snap.active_messages = vec![unlocked_album(album_video(303))];
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
    assert!(robot.find_by_tag("paid-tile-17-1").click());
    robot.wait_until(std::time::Duration::from_secs(2), |r| {
        r.find_by_tag("paid-video-player").exists()
            && commands
                .borrow()
                .iter()
                .any(|cmd| matches!(cmd, ClientCommand::PlayPaidVideo { .. }))
    });
    robot.find_by_tag("paid-video-player").assert_exists();
    assert!(commands.borrow().iter().any(|cmd|matches!(cmd,ClientCommand::PlayPaidVideo{item,stream} if item.index==1 && item.file==crangram_client::PaidFile::Video(303) && stream.size()==2048)));
    for tag in [
        "gallery-save-btn",
        "gallery-share",
        "gallery-more",
        "gallery-scale",
    ] {
        assert!(!robot.find_by_tag(tag).exists(), "{tag}");
    }
}

#[test]
fn swiping_to_a_covered_paid_page_requests_nothing_before_reveal() {
    let mut next = album_photo(304);
    let enums::MessageMedia::Photo(photo) = &mut next else {
        panic!("photo")
    };
    photo.spoiler = true;
    let mut snap = conversation();
    snap.active_messages = vec![unlocked_album(next)];
    let commands = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
    let requested = || {
        commands.borrow().iter().any(
            |cmd| matches!(cmd,ClientCommand::OpenPaidPhoto(request) if request.key().index==1),
        )
    };
    assert!(robot.find_by_tag("paid-tile-17-0").click());
    robot.wait_until(std::time::Duration::from_secs(2), |r| {
        r.find_by_text("1 of 2").exists() && r.find_by_tag("gallery-stage").exists()
    });
    let stage = robot.find_by_tag("gallery-stage").bounds().expect("album");
    let y = stage.height * 0.5;
    robot.drag(stage.width * 0.9, y, stage.width * 0.1, y);
    robot.wait_until(std::time::Duration::from_secs(2), |r| {
        r.find_by_tag("gallery-reveal-17").exists() && r.find_by_text("2 of 2").exists()
    });
    robot.find_by_text("2 of 2").assert_exists();
    assert!(!requested());
    assert!(robot.find_by_tag("gallery-reveal-17").click());
    robot.wait_until(std::time::Duration::from_secs(2), |_| requested());
    assert!(requested());
    assert!(!robot.find_by_tag("gallery-save-btn").exists());
}
