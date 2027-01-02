//! Exercises grouped media albums (`grouped_id`) and the chat/channel info drawer.

#![cfg(feature = "preview")]

use std::{cell::RefCell, rc::Rc};

#[path = "support/header_blur.rs"]
mod header_blur;
#[path = "support/scroll.rs"]
mod scroll;
mod support;
#[path = "support/tab.rs"]
mod tab;

use crangram_client::{
    BlockAction, ChannelMembershipAction, ChatId, ChatInfoView, ChatMessage, ClientCommand,
    DeliveryState, MessageAttachment, SharedMediaItem, SharedMediaTab,
};
use cranpose::prelude::{Key, KeyEvent};
use scroll::scroll_to;
use support::{CHAT, conversation, render};

fn grouped_photo(id: i64, caption: &str, group: i64) -> ChatMessage {
    ChatMessage {
        protected: false,
        comments: None,
        id,
        sender_id: None,
        sender_name: "Channel".into(),
        outgoing: false,
        text: caption.into(),
        entities: vec![],
        date: 1_700_000_000 + (id as i32),
        time_label: "12:10".into(),
        edited: false,
        pinned: false,
        forwarded_from: None,
        forwarded_from_chat: None,
        reply_to_id: None,
        reply_preview: None,
        delivery: DeliveryState::Read,
        reactions: vec![],
        attachment: Some(MessageAttachment::Photo {
            bytes: None,
            width: 800,
            height: 600,
            caption: String::new(),
            still: crangram_client::PhotoStill::Preview,
            spoiler: false,
        }),
        ttl_seconds: 0,
        ttl_remaining_secs: None,
        is_service: false,
        views: Some(42),
        post_author: None,
        grouped_id: Some(group),
        fact_check: None,
    }
}

#[test]
fn consecutive_grouped_photos_render_as_single_album_bubble() {
    let mut snap = conversation();
    snap.active_messages = vec![
        grouped_photo(10, "Album caption", 777),
        grouped_photo(11, "", 777),
        grouped_photo(12, "", 777),
    ];

    let mut robot = render(snap, |_| {});
    robot.find_by_tag("media-album-10").assert_exists();
    assert!(!robot.find_by_tag("media-album-11").exists());
    robot.find_by_text("Album caption").assert_exists();
    let second = robot.find_by_tag("album-tile-11").center().expect("second");
    let third = robot.find_by_tag("album-tile-12").center().expect("third");
    assert!((second.x - third.x).abs() < 1.0 && third.y > second.y);
}

#[test]
fn the_album_footer_opens_comments_for_the_item_that_owns_the_thread() {
    let mut snap = conversation();
    let chat = ChatId::Channel(88);
    snap.active_chat = Some(chat);
    snap.dialogs[0].id = chat;
    snap.dialogs[0].is_channel = true;
    snap.dialogs[0].can_post = false;
    let mut owner = grouped_photo(12, "", 51);
    owner.comments = Some(crangram_client::PostComments {
        group_id: 77,
        count: 6,
    });
    owner.edited = true;
    owner.post_author = Some("Reading group coordinator".into());
    snap.active_messages = vec![grouped_photo(11, "Album caption", 51), owner];
    let posts = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&posts);
    let mut robot = render(snap, move |cmd| {
        if let ClientCommand::Discussion(target, crangram_client::DiscussionAction::Open) = cmd {
            log.borrow_mut().push(target);
        }
    });
    robot.set_viewport(320, 568);
    robot.wait_for_motion();
    robot.find_by_tag("media-album-11").assert_exists();
    let action = robot
        .find_by_tag("post-comments-12")
        .bounds()
        .expect("thread button");
    let time = robot.find_by_text("12:10").bounds().expect("time");
    assert!(time.width > 0.0 && time.x + time.width <= 320.0);
    assert!(action.height >= 44.0);
    assert!(robot.find_by_text("6 comments").click());
    robot.wait_for_idle();
    assert_eq!(
        posts.borrow().as_slice(),
        &[crangram_client::DiscussionTarget {
            channel_id: 88,
            post_id: Some(12)
        }]
    );
}

#[test]
fn tapping_chat_header_opens_chat_info() {
    let commands = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(conversation(), move |cmd| sink.borrow_mut().push(cmd));

    assert!(robot.find_by_tag("chat-header-info").click());
    robot.wait_for_motion();
    assert!(
        commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::OpenChatInfo(CHAT))),
        "expected OpenChatInfo(CHAT), got: {:?}",
        commands.borrow()
    );
}

fn profile() -> crangram_client::AppSnapshot {
    let mut snap = conversation();
    snap.accounts.active_account = Some(crangram_client::AccountKey::new(
        crangram_mtproto::Environment::Production,
        7,
    ));
    snap.chat_info = Some(ChatInfoView {
        chat: CHAT,
        title: "Alice".into(),
        username: Some("alice_dev".into()),
        phone: None,
        bio: "Rust engineer building CranGram".into(),
        member_count: None,
        online_count: None,
        common_chats_count: Some(3),
        invite_link: None,
        blocked: false,
        is_channel: false,
        is_member: true,
        verified: true,
        loading: false,
        active_tab: SharedMediaTab::Media,
        shared_loading: false,
        shared_older: None,
        shared_through: None,
        shared_items: vec![SharedMediaItem {
            forward_id: None,
            message_id: 1,
            date: 0,
            sender_name: "Alice".into(),
            title: "Design spec".into(),
            subtitle: "application/pdf".into(),
            time_label: "12:00".into(),
            thumb_bytes: None,
        }],
        history_cleanup: crangram_client::HistoryCleanupCapabilities {
            can_revoke_for_everyone: true,
            can_delete_date_range: true,
            can_set_auto_delete: true,
            auto_delete_ttl: 0,
        },
        avatar_bytes: None,
        avatar_color: 2,
        linked_chat_id: None,
        linked_chat_title: None,
        members: vec![],
        extended: Default::default(),
    });

    snap
}

#[test]
fn only_an_uncovered_conversation_marks_visible_messages_read() {
    for (snapshot, visible) in [(profile(), false), (conversation(), true)] {
        let time = Rc::new(coroflow::TestScheduler::new());
        let receipts = Rc::new(RefCell::new(Vec::new()));
        let sink = Rc::clone(&receipts);
        let mut robot = support::render_with_scheduler(
            snapshot,
            move |cmd| {
                if let ClientCommand::MarkRead { chat: CHAT, max_id } = cmd {
                    sink.borrow_mut().push(max_id);
                }
            },
            Some(Rc::clone(&time)),
        );
        robot.wait_for_motion();
        time.advance_until_idle();
        robot.wait_for_idle();
        assert_eq!(
            !receipts.borrow().is_empty(),
            visible,
            "receipts: {receipts:?}"
        );
    }
}

#[test]
fn profile_search_opens_the_visible_chat_search() {
    let snap = profile();
    let updates = coroflow::MutableStateFlow::new(snap.clone());
    let server = updates.clone();
    let observer = crangram_ui::PreviewCommands::new(move |cmd| {
        if matches!(cmd, ClientCommand::CloseChatInfo) {
            server.update(|prev| {
                let mut next = prev.clone();
                next.chat_info = None;
                next
            });
        }
    })
    .with_snapshots(updates.as_state_flow());
    let mut robot = support::render_commands(snap, observer, None);
    let surface = robot
        .find_by_tag("chat-info-modal")
        .bounds()
        .expect("fullscreen profile");
    assert!(surface.width >= 479.0 && surface.height >= 799.0);
    assert!(robot.find_by_tag("info-search").click());
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("chat-info-modal").exists());
    robot.find_by_tag("in-chat-search-bar").assert_exists();
}

#[test]
fn shared_track_uses_a_readable_label_and_requests_playback() {
    let mut snap = profile();
    let info = snap.chat_info.as_mut().expect("profile");
    info.active_tab = SharedMediaTab::Audio;
    info.shared_items[0].title = "Learning_Rust.m4a".into();
    snap.active_messages[0].attachment = Some(MessageAttachment::Audio {
        title: "Learning_Rust.m4a".into(),
        performer: None,
        mime_type: "audio/mp4".into(),
        duration_secs: 30,
        size_bytes: 200,
        downloaded: false,
        downloading: false,
    });
    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
    robot.find_by_text("Learning Rust").assert_exists();
    assert!(robot.find_by_tag("shared-item-1").click());
    robot.wait_for_idle();
    let plays = |command: &ClientCommand| matches!(command, ClientCommand::PlayQueueTrack { stream, .. } if stream.is_of(CHAT, 1));
    assert!(commands.borrow().iter().any(plays));
}

#[test]
fn chat_info_drawer_switches_tabs_runs_actions_and_confirms_clear_history() {
    let commands = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&commands);
    let snap = profile();
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
    robot.find_by_tag("chat-info-modal").assert_exists();
    robot
        .find_by_text("Rust engineer building CranGram")
        .assert_exists();
    robot.find_by_text("@alice_dev").assert_exists();

    tab::assert_tabs(
        &mut robot,
        &[("shared-tab-media", true), ("shared-tab-files", false)],
    );
    assert!(robot.find_by_tag("shared-tab-files").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("info-more").click());
    robot.wait_for_motion();
    scroll_to(&mut robot, "info-block-btn", 790.0);
    assert!(robot.find_by_tag("info-block-btn").click());
    robot.wait_for_motion();

    // First clear tap asks for confirmation; second tap dispatches ClearChatHistory.
    assert!(robot.find_by_tag("info-more").click());
    robot.wait_for_motion();
    scroll_to(&mut robot, "info-clear-btn", 790.0);
    assert!(robot.find_by_tag("info-clear-btn").click());
    robot.wait_for_motion();
    assert!(
        !commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::ClearChatHistory(_))),
        "first clear tap must only ask for confirmation"
    );
    assert!(robot.find_by_tag("info-clear-confirm").click());
    robot.wait_for_motion();

    let recorded = commands.borrow();
    assert!(recorded.iter().any(|cmd| matches!(
        cmd,
        ClientCommand::LoadSharedMedia {
            chat: CHAT,
            tab: SharedMediaTab::Files
        }
    )));
    assert!(recorded.iter().any(|cmd| matches!(
        cmd,
        ClientCommand::UpdateUserBlock {
            chat: CHAT,
            action: BlockAction::Block
        }
    )));
    assert!(
        recorded
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::ClearChatHistory(CHAT)))
    );
    drop(recorded);

    assert!(
        robot
            .shell_mut()
            .on_key_event(&KeyEvent::key_down(Key::Escape, ""))
    );
    robot.wait_for_motion();
    assert!(
        commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::CloseChatInfo))
    );
}

#[test]
fn channel_info_drawer_exposes_leave_channel_action() {
    let commands = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&commands);
    let channel = ChatId::Channel(505);
    let mut snap = conversation();
    snap.chat_info = Some(ChatInfoView {
        chat: channel,
        title: "leetcode_daily".into(),
        username: Some("leetcode_daily".into()),
        phone: None,
        bio: "Daily algorithm problems".into(),
        member_count: Some(12_400),
        online_count: None,
        common_chats_count: None,
        invite_link: Some("https://t.me/leetcode_daily".into()),
        blocked: false,
        is_channel: true,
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
        avatar_color: 4,
        linked_chat_id: None,
        linked_chat_title: None,
        members: vec![],
        extended: Default::default(),
    });

    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
    assert!(robot.find_by_tag("info-more").click());
    robot.wait_for_motion();
    scroll_to(&mut robot, "info-membership-btn", 790.0);
    assert!(robot.find_by_tag("info-membership-btn").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::UpdateChannelMembership {
            chat,
            action: ChannelMembershipAction::Leave
        } if *chat == channel
    )));
}

#[test]
fn the_profile_blurs_tracks_under_its_controls_after_scrolling() {
    for insets in header_blur::insets() {
        let mut snapshot = profile();
        let info = snapshot.chat_info.as_mut().expect("profile");
        info.active_tab = SharedMediaTab::Audio;
        let track = &info.shared_items[0];
        info.shared_items = (1..=12)
            .map(|id| SharedMediaItem {
                forward_id: None,
                message_id: id,
                title: format!("Track {id}"),
                ..track.clone()
            })
            .collect();
        let mut robot = support::render_with_insets(
            snapshot,
            crangram_ui::PreviewCommands::default(),
            None,
            insets,
        );
        robot.set_viewport(320, 640);
        robot.wait_for_motion();
        let from = robot.find_by_text("Audio").center().expect("audio tab");
        let to = robot.find_by_text("Alice").center().expect("name");
        // The profile actions can push the tab center below the safe viewport.
        let bottom = robot.viewport_size().1 as f32 - insets.bottom;
        let start = from.y.min(bottom - (bottom - to.y) / 4.0);
        robot.drag(from.x, start, to.x, to.y);
        header_blur::check_header(&mut robot, Some("info-more"), insets.top);
        let track = robot.find_by_text("Track 6").bounds().expect("sixth track");
        assert!(
            track.y >= insets.top && track.y + track.height <= bottom,
            "{track:?}"
        );
    }
}

#[test]
fn shared_media_offers_an_older_page_and_plays_a_loaded_voice_note() {
    let mut snapshot = profile();
    let profile = snapshot.chat_info.as_mut().expect("profile");
    profile.active_tab = SharedMediaTab::Voice;
    profile.shared_older = Some(1);
    profile.shared_items[0].title = "Voice message".into();
    snapshot.active_messages[0].attachment = Some(MessageAttachment::VoiceNote {
        duration_secs: 19,
        waveform: vec![],
        playing: false,
        progress: 0.0,
        ogg_bytes: Some(crangram_client::SharedBytes::from(vec![1, 2, 3])),
    });
    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(snapshot, move |c| sink.borrow_mut().push(c));
    assert!(robot.find_by_tag("shared-more").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|c| matches!(
        c,
        ClientCommand::LoadOlderSharedMedia {
            chat: CHAT,
            tab: SharedMediaTab::Voice
        }
    )));
    assert!(robot.find_by_tag("shared-item-1").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|c| matches!(
        c,
        ClientCommand::ToggleVoicePlayback {
            chat: CHAT,
            message_id: 1
        }
    )));
}

#[test]
fn profile_tabs_scroll_to_animated_media_on_a_phone() {
    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(profile(), move |c| sink.borrow_mut().push(c));
    robot.set_viewport(320, 740);
    robot.wait_for_motion();
    let y = robot
        .find_by_tag("shared-tab-media")
        .center()
        .expect("tabs")
        .y;
    robot.drag(284.0, y, 30.0, y);
    robot.wait_for_motion();
    robot.drag(284.0, y, 30.0, y);
    robot.wait_for_motion();
    assert!(robot.find_by_tag("shared-tab-gifs").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|c| matches!(
        c,
        ClientCommand::LoadSharedMedia {
            chat: CHAT,
            tab: SharedMediaTab::Gifs
        }
    )));
    assert!(!robot.find_by_tag("shared-more").exists());
}

#[test]
fn shared_calendar_uses_the_current_tab_and_clears_the_bound() {
    let mut snap = profile();
    let info = snap.chat_info.as_mut().expect("profile");
    info.active_tab = SharedMediaTab::Photos;
    let day = crangram_client::HistoryDay::from_unix_days(19_000).expect("day");
    info.shared_through = Some(day);
    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
    assert!(robot.find_by_tag("shared-date").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("history-date-apply").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("shared-all-dates").click());
    robot.wait_for_idle();
    let dates: Vec<_> = commands
        .borrow()
        .iter()
        .filter_map(|cmd| match cmd {
            ClientCommand::SharedMediaThrough {
                chat: CHAT,
                tab: SharedMediaTab::Photos,
                through,
            } => Some(*through),
            _ => None,
        })
        .collect();
    assert_eq!(dates, [Some(day), None]);
}

#[test]
fn shared_selection_excludes_restricted_items_and_asks_before_forwarding() {
    let mut snap = profile();
    let target = ChatId::User(99);
    let mut recipient = snap.dialogs[0].clone();
    recipient.id = target;
    recipient.title = "Destination".into();
    snap.dialogs.push(recipient);
    let profile = snap.chat_info.as_mut().expect("profile");
    let base = &profile.shared_items[0];
    profile.shared_items = (1..=3)
        .map(|id| SharedMediaItem {
            message_id: i64::from(id),
            forward_id: (id != 2).then_some(id),
            ..base.clone()
        })
        .collect();
    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
    robot.set_viewport(480, 1100);
    robot.wait_for_motion();
    for tag in [
        "shared-select",
        "shared-item-1",
        "shared-item-2",
        "shared-check-3",
        "shared-forward",
    ] {
        assert!(robot.find_by_tag(tag).click(), "{tag}");
        robot.wait_for_motion();
    }
    robot.find_by_text("Forward 2 messages").assert_exists();
    assert!(robot.find_by_text("Destination").click());
    robot.wait_for_motion();
    assert!(commands.borrow().is_empty());
    assert!(robot.find_by_tag("confirm-forward").click());
    robot.wait_for_idle();
    assert!(commands.borrow().iter().any(|cmd|matches!(cmd,ClientCommand::ForwardMessages{source:CHAT,message_ids,destination} if *destination==target && message_ids==&[1,3])));
}

#[test]
fn a_narrow_profile_reveals_the_selected_tab_when_reopened() {
    let mut snap = profile();
    snap.chat_info.as_mut().expect("profile").active_tab = SharedMediaTab::Gifs;
    let mut robot = render(snap, |_| {});
    robot.set_viewport(320, 640);
    robot.wait_for_motion();
    let selected = robot
        .find_by_tag("shared-tab-gifs")
        .center()
        .expect("Selected GIFs");
    assert!((0.0..320.0).contains(&selected.x), "{selected:?}");
}

#[test]
fn a_recovered_album_caption_is_attached_to_the_edited_tile() {
    let mut snap = conversation();
    snap.active_messages = vec![
        grouped_photo(10, "", 777),
        grouped_photo(11, "Previous", 777),
    ];
    for message in &mut snap.active_messages {
        message.outgoing = true;
    }
    snap.interrupted_edits = vec![crangram_client::InterruptedEdit {
        message_id: 11,
        text: "New caption".into(),
        preview: crangram_client::LinkPreview::Automatic,
        original_changed: false,
    }]
    .into();
    let sent = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&sent);
    let mut robot = render(snap, move |cmd| match cmd {
        ClientCommand::EditMessage {
            message_id, text, ..
        } => log.borrow_mut().push((message_id, text)),
        ClientCommand::SendText { .. } => panic!("caption was sent as text"),
        _ => {}
    });
    robot.set_viewport(320, 700);
    robot.wait_for_motion();
    let photo = robot
        .find_by_tag("album-tile-11")
        .bounds()
        .expect("second tile");
    let edit = robot
        .find_by_tag("resume-edit")
        .bounds()
        .expect("caption review");
    assert!(edit.y >= photo.y + photo.height);
    assert!(robot.find_by_tag("resume-edit").click());
    robot.wait_for_motion();
    assert!(sent.borrow().is_empty());
    assert!(robot.find_by_tag("composer").click());
    let input = robot
        .shell_mut()
        .ime_editor_state()
        .expect("caption editor");
    assert_eq!(input.text, "New caption");
    assert!(
        robot
            .shell_mut()
            .on_ime_action(cranpose::prelude::ImeAction::Send)
    );
    robot.wait_for_motion();
    assert_eq!(sent.borrow().as_slice(), [(11, "New caption".to_owned())]);
}

#[test]
fn channel_profile_reviews_the_source_and_target_before_moving_a_boost() {
    use crangram_client::{BoostAction, BoostSlot, BoostStep, ChannelBoost, schedule_now};
    let channel = ChatId::Channel(505);
    let mut snap = profile();
    let info = snap.chat_info.as_mut().expect("profile");
    info.chat = channel;
    info.title = "Local news".into();
    info.is_channel = true;
    let expires = i32::try_from(schedule_now() + 3600).expect("future");
    let boost = BoostSlot {
        slot: 7,
        assigned: Some(ChatId::Channel(541)),
        name: Some("Daily digest".into()),
        expires,
        cooldown_until: None,
    };
    let mut locked = boost.clone();
    locked.slot = 10;
    locked.cooldown_until = Some(expires - 1);
    let steps = coroflow::MutableStateFlow::new(snap.clone());
    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let actions = crangram_ui::PreviewCommands::new(move |cmd| {
        if let ClientCommand::ChannelBoost(action) = cmd {
            sink.borrow_mut().push(action);
        }
    })
    .with_snapshots(steps.as_state_flow());
    let mut robot = support::render_commands(snap.clone(), actions, None);
    robot.set_viewport(390, 844);
    robot.wait_for_motion();
    assert!(robot.find_by_tag("info-more").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("chat-info-boost").click());
    robot.wait_for_motion();
    assert_eq!(*commands.borrow(), [BoostAction::Open(channel)]);
    snap.channel_boost = Some(ChannelBoost {
        channel,
        manages_giveaways: false,
        revision: 11,
        step: BoostStep::Choose(vec![boost.clone(), locked]),
    });
    steps.set(snap.clone());
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("boost-select-10").exists());
    assert!(!robot.find_by_tag("boost-confirm").exists());
    assert!(robot.find_by_tag("boost-select-7").click());
    robot.wait_for_motion();
    assert_eq!(commands.borrow().last(), Some(&BoostAction::Select(11, 7)));
    robot.set_viewport(320, 568);
    for revision in [12, 13] {
        snap.channel_boost = Some(ChannelBoost {
            channel,
            manages_giveaways: false,
            revision,
            step: BoostStep::Review(boost.clone()),
        });
        steps.set(snap.clone());
        robot.wait_for_motion();
        robot
            .find_by_text("Move one boost from Daily digest to Local news?")
            .assert_exists();
        assert!(
            robot
                .find_by_tag(if revision == 12 {
                    "boost-close"
                } else {
                    "boost-confirm"
                })
                .click()
        );
        robot.wait_for_motion();
    }
    assert_eq!(
        *commands.borrow(),
        [
            BoostAction::Open(channel),
            BoostAction::Select(11, 7),
            BoostAction::Close(12),
            BoostAction::Confirm(13)
        ]
    );
}

#[test]
fn prepaid_giveaway_uses_the_calendar_and_requires_a_second_confirmation() {
    use crangram_client::{
        BoostAction, BoostStep, ChannelBoost, GiveawayAccess, GiveawayAction, GiveawayChannel,
        GiveawayOptions, GiveawayPrize, GiveawayReview, GiveawayStep, PrepaidGiveaway,
    };
    let channel = ChatId::Channel(505);
    let mut snap = profile();
    let info = snap.chat_info.as_mut().expect("profile");
    info.chat = channel;
    info.title = "Local news".into();
    info.is_channel = true;
    let prize = PrepaidGiveaway {
        id: 55,
        quantity: 2,
        prize: GiveawayPrize::Stars(600),
    };
    let panel = |revision, step| {
        Some(ChannelBoost {
            channel,
            revision,
            step,
            manages_giveaways: true,
        })
    };
    snap.channel_boost = panel(101, BoostStep::Choose(Vec::new()));
    let steps = coroflow::MutableStateFlow::new(snap.clone());
    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let actions = crangram_ui::PreviewCommands::new(move |cmd| {
        if let ClientCommand::ChannelBoost(action) = cmd {
            sink.borrow_mut().push(action);
        }
    })
    .with_snapshots(steps.as_state_flow());
    let mut robot = support::render_commands(snap.clone(), actions, None);
    robot.set_viewport(320, 568);
    robot.wait_for_motion();
    assert!(robot.find_by_tag("giveaways-open").click());
    robot.wait_for_motion();
    snap.channel_boost = panel(102, BoostStep::Giveaway(GiveawayStep::Choose(vec![prize])));
    steps.set(snap.clone());
    robot.wait_for_motion();
    robot.find_by_text("Giveaway · Local news").assert_exists();
    robot
        .find_by_text("2 winners · 600 Stars total")
        .assert_exists();
    assert!(robot.find_by_tag("giveaway-pick-55").click());
    robot.wait_for_motion();
    let required = GiveawayChannel {
        id: 803,
        title: "Reports".into(),
        access: GiveawayAccess::Public("reports".into()),
    };
    let private = GiveawayChannel {
        id: 804,
        title: "Local club".into(),
        access: GiveawayAccess::PrivateGroup,
    };
    let options = GiveawayOptions {
        period: 86400,
        countries: 1,
        channel_limit: 2,
        channels: vec![required.clone(), private.clone()],
    };
    snap.channel_boost = panel(
        103,
        BoostStep::Giveaway(GiveawayStep::Setup(prize, options)),
    );
    steps.set(snap.clone());
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("giveaway-launch").exists());
    for tag in [
        "giveaway-date",
        "schedule-next",
        "schedule-apply",
        "giveaway-new",
        "giveaway-options",
        "giveaway-add-country",
        "country-AF",
        "giveaway-add-channel",
        "giveaway-require-803",
        "giveaway-add-channel",
        "giveaway-require-804",
        "giveaway-private-cancel",
        "giveaway-require-804",
        "giveaway-private-confirm",
        "giveaway-prize",
    ] {
        assert!(robot.find_by_tag(tag).click(), "{tag}");
        robot.wait_for_motion();
    }
    assert!(robot.shell_mut().on_paste("A signed print"));
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("giveaway-add-country").exists());
    assert!(!robot.find_by_tag("giveaway-add-channel").exists());
    assert!(robot.find_by_tag("giveaway-options-done").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("giveaway-review").click());
    robot.wait_for_motion();
    let actions = commands.borrow().clone();
    let [
        BoostAction::Giveaway(101, GiveawayAction::Open),
        BoostAction::Giveaway(102, GiveawayAction::Select(55)),
        BoostAction::Giveaway(103, GiveawayAction::Review(terms)),
    ] = actions.as_slice()
    else {
        panic!("unexpected giveaway actions: {:?}", commands.borrow())
    };
    assert!(terms.new_members_only && !terms.show_winners);
    assert_eq!(terms.countries, ["AF"]);
    assert_eq!(terms.channels, [required, private]);
    assert_eq!(terms.prize_description.as_deref(), Some("A signed print"));
    let reviewed = GiveawayStep::Review(GiveawayReview {
        prepaid: prize,
        terms: terms.clone(),
    });
    snap.channel_boost = panel(104, BoostStep::Giveaway(reviewed));
    steps.set(snap);
    robot.wait_for_motion();
    robot.find_by_text("New members only").assert_exists();
    robot
        .find_by_text("Eligible countries · Afghanistan")
        .assert_exists();
    robot
        .find_by_text("Must join Private group · Local club")
        .assert_exists();
    robot
        .find_by_text("Must join Reports · @reports")
        .assert_exists();
    robot
        .find_by_text("Extra prize from you · A signed print")
        .assert_exists();
    robot
        .find_by_text("Winners will stay private")
        .assert_exists();
    assert!(robot.find_by_tag("giveaway-launch").click());
    robot.wait_for_motion();
    assert_eq!(
        commands.borrow().last(),
        Some(&BoostAction::Giveaway(104, GiveawayAction::Launch))
    );
}
