//! Headless UI tests for Parity Wave 3B (8 previously `Unverified` README rows):
//! - `L109` Complete external verification challenges (provider handoff, cancellation, fallback)
//! - `L565` Send and view a Live or Motion Photo (Still, Motion, Loop in composer & bubble)
//! - `L836` Browse a personalized channel feed (availability fallback, tabs, density, feedback, hide/restore)
//! - `L884` Comment during a live stream (overlay, host delete moderation, paid-highlight separation)
//! - `L885` Stream from an external broadcasting app (RTMP config, masked key, reveal, copy, revoke)
//! - `L937` Edit story overlays (movable caption, URL link, music, reaction sticker)
//! - `L938` Repost an eligible story or channel message (attribution & protected block)
//! - `L939` Broadcast a live story (audience, chat overlay, end/save replay controls)

#![cfg(feature = "preview")]

#[path = "support/scroll.rs"]
mod scroll;
mod support;

use std::{cell::RefCell, rc::Rc};

use crangram_client::{
    ActiveGroupCall, ActiveStoryViewer, AuthStage, ChannelFeedAvailability, ChannelFeedDensity,
    ChannelFeedState, ChannelFeedTab, ChatId, ChatMessage, ClientCommand, CodeDelivery,
    ConnectionStatus, DeliveryState, FeedChannelVisibility, FeedInterestCategory, FeedPostEntry,
    FeedPostFeedback, GroupCallCommentItem, GroupCallCommentModeration, GroupCallJoinMode,
    GroupCallKind, GroupCallRef, GroupCallRtmpConfig, GroupCallState, HiddenFeedChannel,
    LivePhotoMode, LiveStoryEndAction, LiveStoryPhase, LiveStorySession, LiveStoryTarget,
    MessageAttachment, PeerStoriesTrayItem, ResendMethod, ResendOption, RtmpKeyVisibility,
    RtmpUrlAction, StoriesState, StoryAudience, StoryCaptionPosition, StoryEntry, StoryLinkOverlay,
    StoryMediaKind, StoryMusicOverlay, StoryOverlays, StoryReactionOverlay, StoryRepostSource,
};
use crangram_ui::{CrangramPreview, PreviewCommands, PreviewOverlays};
use cranpose::prelude::{CompositionLocalProvider, local_uri_handler};
use cranpose_coroflow::{ProvideViewModelStore, ViewModelStore};
use cranpose_services::{UriHandler, UriHandlerError};
use cranpose_testing::{RobotTestRule, TestRenderer, create_headless_robot_test};
use scroll::scroll_to;
use support::{CHAT, conversation, render};

struct RecordingUriHandler {
    opened: Rc<RefCell<Vec<String>>>,
    fail: bool,
}

impl UriHandler for RecordingUriHandler {
    fn open_uri(&self, uri: &str) -> Result<(), UriHandlerError> {
        if self.fail {
            return Err(UriHandlerError::OpenFailed("browser unavailable".into()));
        }
        self.opened.borrow_mut().push(uri.to_owned());
        Ok(())
    }
}

fn render_with_uri(
    snapshot: crangram_client::AppSnapshot,
    uri_handler: Rc<dyn UriHandler>,
    record: impl Fn(ClientCommand) + 'static,
) -> RobotTestRule<TestRenderer> {
    let store = ViewModelStore::default();
    store.put((), PreviewCommands::new(record));
    let mut robot = create_headless_robot_test(480, 800, move || {
        let handler = Rc::clone(&uri_handler);
        CompositionLocalProvider([local_uri_handler().provides(handler)], || {
            ProvideViewModelStore(store.clone(), || {
                CrangramPreview(snapshot.clone(), PreviewOverlays::default());
            });
        });
    });
    robot.wait_for_motion();
    robot
}

fn sample_message(id: i64, text: &str) -> ChatMessage {
    ChatMessage {
        protected: false,
        comments: None,
        id,
        sender_id: Some(CHAT),
        sender_name: "Alice".into(),
        outgoing: false,
        text: text.into(),
        entities: vec![],
        date: 1_760_000_000 + id as i32,
        time_label: "12:00".into(),
        edited: false,
        pinned: false,
        forwarded_from: None,
        forwarded_from_chat: None,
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
    }
}

#[test]
fn external_verification_handles_provider_handoff_fallback_and_cancellation() {
    let mut snap = conversation();
    snap.auth = AuthStage::EnterCode {
        phone: "+15550100".into(),
        delivery: CodeDelivery::Fragment("https://fragment.com/number/9988".into(), 6),
        revision: 1,
        resend: Some(ResendOption {
            method: ResendMethod::Sms,
            available_at_ms: 0,
        }),
    };
    snap.connection = ConnectionStatus::Connected;

    let opened = Rc::new(RefCell::new(Vec::new()));
    let cmds = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&cmds);
    let mut robot = render_with_uri(
        snap.clone(),
        Rc::new(RecordingUriHandler {
            opened: Rc::clone(&opened),
            fail: false,
        }),
        move |cmd| sink.borrow_mut().push(cmd),
    );

    robot
        .find_by_tag("verification-open-provider")
        .assert_exists();
    robot.find_by_tag("verification-open-provider").click();
    robot.wait_for_motion();
    assert_eq!(
        opened.borrow().as_slice(),
        &["https://fragment.com/number/9988".to_owned()]
    );
    robot
        .find_by_tag("verification-provider-status")
        .assert_exists();

    robot.find_by_tag("verification-resend").click();
    robot.find_by_tag("verification-qr-fallback").click();
    robot.find_by_tag("verification-back").click();
    robot.wait_for_motion();
    assert!(
        cmds.borrow()
            .iter()
            .any(|c| matches!(c, ClientCommand::ResendCode))
    );
    assert!(
        cmds.borrow()
            .iter()
            .any(|c| matches!(c, ClientCommand::StartQrLogin))
    );
    assert!(
        cmds.borrow()
            .iter()
            .any(|c| matches!(c, ClientCommand::CancelSignIn))
    );
    drop(robot);

    // Failed external handoff surfaces an explicit error instead of silently failing.
    snap.auth = AuthStage::EnterCode {
        phone: "+15550100".into(),
        delivery: CodeDelivery::Fragment("https://fragment.com/number/9988".into(), 6),
        revision: 2,
        resend: None,
    };
    let mut fail_robot = render_with_uri(
        snap,
        Rc::new(RecordingUriHandler {
            opened: Rc::new(RefCell::new(Vec::new())),
            fail: true,
        }),
        |_| {},
    );
    fail_robot.find_by_tag("verification-open-provider").click();
    fail_robot.wait_for_motion();
    fail_robot
        .find_by_tag("verification-provider-error")
        .assert_exists();
}

#[test]
fn live_photo_only_requests_the_motion_document_after_the_spoiler_is_revealed() {
    let mut snap = conversation();
    let mut live_msg = sample_message(601, "");
    live_msg.attachment = Some(MessageAttachment::LivePhoto {
        still: crangram_client::model::LivePhotoStill::Preview,
        bytes: None,
        width: 640,
        height: 480,
        video_bytes: None,
        video_mime_type: "video/mp4".into(),
        duration_secs: 3,
        mode: LivePhotoMode::Motion,
        caption: String::new(),
        downloading: false,
        spoiler: true,
    });
    snap.active_messages = vec![live_msg];
    let requests = Rc::new(RefCell::new(Vec::new()));
    let observed = Rc::clone(&requests);
    let chat = snap.active_chat.expect("active chat");
    let mut robot = render(snap, move |cmd| {
        if let ClientCommand::DownloadDocument { chat, message_id } = cmd {
            observed.borrow_mut().push((chat, message_id));
        }
    });
    robot.wait_for_motion();
    assert!(robot.find_by_tag("live-photo-surface-601").click());
    robot.wait_for_motion();
    assert!(requests.borrow().is_empty());
    assert!(robot.find_by_tag("live-photo-surface-601").click());
    robot.wait_for_motion();
    assert_eq!(requests.borrow().as_slice(), [(chat, 601)]);
    assert!(!robot.find_by_text("LIVE PLAYING · 3s").exists());
}

#[test]
fn live_photo_bubble_switches_between_still_motion_and_loop() {
    let mut snap = conversation();
    let frames: Vec<_> = (0..4)
        .map(|id| {
            crangram_client::CapturedRgbaFrame::new(
                64,
                48,
                vec![id * 48; 64 * 48 * 4],
                u64::from(id) * 250,
            )
            .expect("captured frame")
        })
        .collect();
    let clip =
        crangram_client::recompress_rgba_video(&frames, crangram_client::MediaQuality::Original)
            .expect("motion clip");
    let mut live_msg = sample_message(601, "");
    live_msg.attachment = Some(MessageAttachment::LivePhoto {
        still: crangram_client::model::LivePhotoStill::Preview,
        bytes: None,
        width: 800,
        height: 600,
        video_bytes: Some(crangram_client::SharedBytes::from(clip)),
        video_mime_type: "video/mp4".into(),
        duration_secs: 3,
        mode: LivePhotoMode::Motion,
        caption: "Ocean waves".into(),
        downloading: false,
        spoiler: false,
    });
    snap.active_messages = vec![live_msg];

    let mut robot = render(snap, |_| {});
    let mut bounds = |tag: &str| robot.find_by_tag(tag).bounds().expect("visible mode");
    let card = bounds("live-photo-card-601");
    let still = bounds("live-photo-mode-still-601");
    let motion = bounds("live-photo-mode-motion-601");
    let repeat = bounds("live-photo-mode-loop-601");
    assert!(
        motion.width > still.width,
        "Motion needs more space than Still"
    );
    for item in [still, motion, repeat] {
        assert!(item.x >= card.x && item.x + item.width <= card.x + card.width);
        assert!(item.y >= card.y && item.y + item.height <= card.y + card.height);
    }
    robot
        .find_by_text("LIVE · tap to play (3s)")
        .assert_exists();

    robot.find_by_tag("live-photo-mode-loop-601").click();
    robot.wait_for_motion();
    #[cfg(feature = "video")]
    {
        robot.find_by_text("LOOP · 3s motion").assert_exists();
        robot.find_by_tag("live-photo-player-601").assert_exists();
    }
    #[cfg(not(feature = "video"))]
    robot
        .find_by_text("Playback failed · tap to retry")
        .assert_exists();

    robot.find_by_tag("live-photo-mode-still-601").click();
    robot.wait_for_motion();
    robot.find_by_text("Still photo").assert_exists();
    assert!(!robot.find_by_tag("live-photo-player-601").exists());
}

#[test]
fn channel_feed_dialog_renders_availability_preferences_and_post_actions() {
    let mut snap = conversation();
    let chan = ChatId::Channel(50_001);
    snap.channel_feed = ChannelFeedState {
        open: true,
        loading: false,
        tab: ChannelFeedTab::Subscribed,
        density: ChannelFeedDensity::Expanded,
        exclude_archive: false,
        availability: ChannelFeedAvailability::Unavailable(
            "Personalized feed is unavailable on this Telegram server.".into(),
        ),
        posts: vec![FeedPostEntry {
            chat: chan,
            channel_title: "Systems Daily".into(),
            msg_id: 91,
            date: 1_760_000_000,
            text: "Zero-copy frame scheduling notes".into(),
            views: 980,
            feedback: FeedPostFeedback::None,
        }],
        categories: vec![FeedInterestCategory {
            id: 4,
            title: "Rust".into(),
            emoji: Some("🦀".into()),
            selected: true,
        }],
        hidden_channels: vec![HiddenFeedChannel {
            chat: ChatId::Channel(50_002),
            title: "Muted News".into(),
            hidden_at: 1_760_000_000,
        }],
        status_message: None,
        error: None,
    };

    let cmds = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&cmds);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

    robot.find_by_tag("channel-feed-dialog").assert_exists();
    robot
        .find_by_tag("channel-feed-unavailable")
        .assert_exists();
    robot.find_by_tag("channel-feed-tab-foryou").click();
    robot.find_by_tag("channel-feed-density-toggle").click();
    robot.find_by_tag("channel-feed-cat-4").click();
    let post_key = chan.stable_key();
    robot
        .find_by_tag(&format!("channel-feed-like-{post_key}-91"))
        .click();
    robot
        .find_by_tag(&format!("channel-feed-hide-{post_key}"))
        .click();
    let hidden_key = ChatId::Channel(50_002).stable_key();
    scroll_to(
        &mut robot,
        &format!("channel-feed-unhide-{hidden_key}"),
        700.0,
    );
    robot
        .find_by_tag(&format!("channel-feed-unhide-{hidden_key}"))
        .click();
    robot.wait_for_motion();

    let dispatched = cmds.borrow();
    assert!(dispatched.iter().any(|c| matches!(
        c,
        ClientCommand::SelectChannelFeedTab(ChannelFeedTab::ForYou)
    )));
    assert!(dispatched.iter().any(|c| matches!(
        c,
        ClientCommand::SetChannelFeedDensity(ChannelFeedDensity::Compact)
    )));
    assert!(
        dispatched
            .iter()
            .any(|c| matches!(c, ClientCommand::ToggleFeedInterestCategory(4)))
    );
    assert!(dispatched.iter().any(|c| matches!(
        c,
        ClientCommand::SetFeedPostFeedback {
            msg_id: 91,
            feedback: FeedPostFeedback::Liked,
            ..
        }
    )));
    assert!(dispatched.iter().any(|c| matches!(
        c,
        ClientCommand::SetFeedChannelVisibility {
            visibility: FeedChannelVisibility::Hidden,
            ..
        }
    )));
    assert!(dispatched.iter().any(|c| matches!(
        c,
        ClientCommand::SetFeedChannelVisibility {
            visibility: FeedChannelVisibility::Visible,
            ..
        }
    )));
}

#[test]
fn live_stream_comments_and_masked_rtmp_controls_dispatch_expected_commands() {
    check_comment_controls(true);
}

#[test]
fn a_viewer_can_delete_only_their_own_live_comment() {
    check_comment_controls(false);
}

fn check_comment_controls(admin: bool) {
    let mut snap = conversation();
    snap.profile = Some(crangram_client::AccountProfile {
        user_id: 501,
        ..Default::default()
    });
    snap.group_call = GroupCallState {
        open: true,
        target_chat: Some(ChatId::Channel(77_001)),
        room: Some(ActiveGroupCall {
            chat: Some(ChatId::Channel(77_001)),
            chat_title: "Keynote".into(),
            call_ref: GroupCallRef {
                id: 300_001,
                access_hash: 300_002,
            },
            kind: GroupCallKind::LiveStream,
            title: "Live Launch".into(),
            participants_count: 85,
            joined: true,
            join_mode: GroupCallJoinMode::Speaker,
            media_mode: Some(crangram_client::GroupCallMediaMode::Rtmp),
            self_source: 1,
            self_muted: false,
            self_hand_raised: false,
            join_muted: true,
            can_manage: admin,
            messages_enabled: true,
            schedule_date: None,
            schedule_subscribed: false,
            record_start_date: None,
            record_video_active: false,
            rtmp_stream: true,
            listeners_hidden: true,
            invite_link: None,
            participants: vec![],
            participants_next_offset: String::new(),
            stream_dc_id: None,
            stream_channels: vec![],
            replay_timestamp_ms: None,
            comments: vec![
                GroupCallCommentItem {
                    id: 11,
                    sender_peer: ChatId::User(501),
                    sender_name: "Maya".into(),
                    date: 1_760_000_000,
                    text: "Great sound!".into(),
                    from_admin: false,
                    paid_stars: None,
                },
                GroupCallCommentItem {
                    id: 12,
                    sender_peer: ChatId::User(502),
                    sender_name: "Alex".into(),
                    date: 1_760_000_005,
                    text: "Highlighted cheer".into(),
                    from_admin: false,
                    paid_stars: Some(50),
                },
            ],
            rtmp: Some(GroupCallRtmpConfig {
                url: "rtmps://dc4-1.rtmp.t.me/s/".into(),
                key_ready: true,
                revision: 1,
                visibility: RtmpKeyVisibility::Masked,
                loading: false,
                revoked_count: 0,
            }),
            version: 1,
        }),
        ..GroupCallState::default()
    };

    let cmds = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&cmds);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

    scroll_to(&mut robot, "group-call-comments-card", 700.0);
    robot
        .find_by_tag("group-call-comments-policy")
        .assert_exists();
    robot.find_by_text("Alex · Highlight (50★)").assert_exists();

    scroll_to(&mut robot, "group-call-comment-delete-11", 700.0);
    robot.find_by_tag("group-call-comment-delete-11").click();
    robot.wait_for_motion();

    if !admin {
        assert!(!robot.find_by_tag("group-call-rtmp-card").exists());
        assert!(!robot.find_by_tag("group-call-comment-delete-12").exists());
        assert!(cmds.borrow().iter().any(|cmd| matches!(cmd,
            ClientCommand::DeleteGroupCallComments { call, message_ids, moderation: GroupCallCommentModeration::DeleteOnly }
            if call.id == 300_001 && message_ids == &[11]
        )));
        return;
    }

    scroll_to(&mut robot, "group-call-comment-delete-12", 700.0);
    assert!(robot.find_by_tag("group-call-comment-delete-12").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("live-comment-all").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("live-comment-cancel").click());
    robot.wait_for_motion();
    assert!(
        !cmds
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::ModerateLiveComment(_)))
    );
    assert!(robot.find_by_tag("group-call-comment-delete-12").click());
    robot.wait_for_motion();
    robot.find_by_text("Delete comment").assert_exists();
    assert!(robot.find_by_tag("live-comment-all").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("live-comment-confirm").click());
    robot.wait_for_motion();
    assert!(cmds.borrow().iter().any(
        |cmd| matches!(cmd,ClientCommand::ModerateLiveComment(action)
        if action.author==ChatId::User(502) && action.message_id==12
            && action.scope==crangram_client::LiveCommentScope::Participant
            && action.moderation==GroupCallCommentModeration::DeleteOnly)
    ));
    scroll_to(&mut robot, "group-call-rtmp-key", 700.0);
    robot
        .find_by_text("Stream Key: ••••••••••••")
        .assert_exists();

    scroll_to(&mut robot, "group-call-rtmp-reveal", 700.0);
    assert!(robot.find_by_tag("group-call-rtmp-reveal").click());
    assert!(robot.find_by_tag("group-call-rtmp-revoke").click());
    robot.wait_for_motion();
    robot
        .find_by_tag("group-call-rtmp-revoke-dialog")
        .assert_exists();
    assert!(!cmds.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::LoadGroupCallRtmpUrl {
            action: RtmpUrlAction::Revoke,
            ..
        }
    )));
    assert!(robot.find_by_text("Replace stream key").click());
    robot.wait_for_motion();

    let dispatched = cmds.borrow();
    assert!(dispatched.iter().any(|c| matches!(
        c,
        ClientCommand::DeleteGroupCallComments {
            call: GroupCallRef { id: 300_001, .. },
            message_ids,
            moderation: GroupCallCommentModeration::DeleteOnly,
        } if message_ids == &[11]
    )));
    assert!(dispatched.iter().any(|c| matches!(
        c,
        ClientCommand::SetGroupCallRtmpKeyVisibility{target,visibility:RtmpKeyVisibility::Revealed} if target.call.id==300_001 && target.revision==Some(1)
    )));
    assert!(dispatched.iter().any(|c| matches!(
        c,
        ClientCommand::LoadGroupCallRtmpUrl{target,action:RtmpUrlAction::Revoke} if target.call.id==300_001 && target.revision==Some(1)
    )));
}

#[test]
fn stories_viewer_renders_overlays_repost_protection_and_live_story_controls() {
    let alice = ChatId::User(901);
    let mut snap = conversation();
    let eligible_story = StoryEntry {
        id: 1,
        peer: alice,
        date: 1_760_000_000,
        expire_date: 1_760_086_400,
        caption: "Sunset".into(),
        media_kind: StoryMediaKind::Photo,
        media_summary: "Photo story".into(),
        thumbnail: None,
        pinned: false,
        noforwards: false,
        edited: false,
        outgoing: false,
        audience: StoryAudience::Everyone,
        views_count: 10,
        forwards_count: 1,
        reactions_count: 2,
        sent_reaction: None,
        overlays: StoryOverlays {
            caption_pos: StoryCaptionPosition {
                x_permille: 400,
                y_permille: 300,
            },
            link: Some(StoryLinkOverlay {
                url: "https://cranpose.dev".into(),
                x_permille: 500,
                y_permille: 640,
            }),
            reaction: Some(StoryReactionOverlay {
                emoji: "🔥".into(),
                dark: true,
                flipped: true,
                x_permille: 700,
                y_permille: 300,
            }),
            music: Some(StoryMusicOverlay {
                title: "Neon".into(),
                performer: "Astra".into(),
                document_id: None,
                access_hash: 0,
                file_reference: vec![],
            }),
        },
        repost_source: Some(StoryRepostSource::ChannelPost {
            channel: ChatId::Channel(44_001),
            msg_id: 7,
            channel_title: "Design News".into(),
            excerpt: "New glass look".into(),
            protected: false,
        }),
    };
    snap.stories = StoriesState {
        peers: vec![PeerStoriesTrayItem {
            peer: alice,
            title: "Alice".into(),
            username: Some("alice".into()),
            avatar_color: 1,
            max_read_id: 0,
            muted: false,
            is_self: false,
            stories: vec![eligible_story],
        }],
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
    let mut robot = render(snap.clone(), move |cmd| sink.borrow_mut().push(cmd));

    robot
        .find_by_tag("story-repost-attribution")
        .assert_exists();
    robot
        .find_by_tag("story-viewer-link-overlay")
        .assert_exists();
    robot
        .find_by_tag("story-viewer-music-overlay")
        .assert_exists();
    robot
        .find_by_tag("story-viewer-reaction-overlay")
        .assert_exists();
    scroll_to(&mut robot, "story-repost-btn", 700.0);
    robot.find_by_tag("story-repost-btn").click();
    robot.wait_for_motion();
    assert!(cmds.borrow().iter().any(|c| matches!(
        c,
        ClientCommand::OpenRepostStory {
            peer,
            story_id: 1
        } if *peer == alice
    )));
    drop(robot);

    let call = GroupCallRef {
        id: 45001,
        access_hash: 45002,
    };
    let entry = &mut snap.stories.peers[0].stories[0];
    entry.media_kind = StoryMediaKind::Live(call);
    let destination = entry.broadcast().expect("incoming stream");
    let listener = Rc::clone(&cmds);
    let mut live = render(snap.clone(), move |cmd| listener.borrow_mut().push(cmd));
    assert!(live.find_by_tag("story-open-broadcast").click());
    live.wait_for_motion();
    assert!(
        cmds.borrow().iter().any(
            |cmd| matches!(cmd,ClientCommand::OpenStoryBroadcast(story) if *story==destination)
        )
    );
    assert!(
        !cmds
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::JoinStoryBroadcast(_)))
    );
    drop(live);
    // The publisher has a separate panel for comments and replay controls.
    snap.stories.viewer = None;
    snap.stories.live_story_open = true;
    let target = LiveStoryTarget {
        id: 77,
        call: GroupCallRef {
            id: 91,
            access_hash: 42,
        },
    };
    snap.stories.live_story = Some(LiveStorySession {
        moderating: false,
        authors: crangram_client::SendAsState {
            chat: ChatId::User(99),
            peers: vec![crangram_client::SendAsOption {
                peer: ChatId::Channel(710),
                title: "Live channel".into(),
                username: None,
                subtitle: "Channel".into(),
                premium_required: false,
                avatar_color: 0,
                avatar_bytes: None,
            }],
            selected: Some(ChatId::Channel(710)),
            loading: false,
            saving: false,
            error: None,
        },
        comment_policy: crangram_client::LiveCommentPolicy {
            characters: Some(3),
            lifetime_secs: Some(90),
        },
        peer: ChatId::User(99),
        target: Some(target),
        caption: "Live Demo".into(),
        audience: StoryAudience::CloseFriends,
        messages_enabled: true,
        rtmp_stream: false,
        phase: LiveStoryPhase::Live,
        sending: false,
        sent: None,
        comments: vec![GroupCallCommentItem {
            id: 1,
            sender_peer: alice,
            sender_name: "Alice".into(),
            date: 1_760_000_000,
            text: "Looks awesome!".into(),
            from_admin: false,
            paid_stars: None,
        }],
    });
    let live_cmds = Rc::new(RefCell::new(Vec::new()));
    let live_sink = Rc::clone(&live_cmds);
    let mut live_robot = render(snap, move |cmd| live_sink.borrow_mut().push(cmd));
    live_robot.find_by_tag("live-story-dialog").assert_exists();
    assert!(
        live_robot
            .find_by_tag("live-story-comment-delete-1")
            .click()
    );
    live_robot.wait_for_motion();
    live_robot
        .find_by_tag("live-comment-review")
        .assert_exists();
    assert!(live_robot.find_by_tag("live-comment-cancel").click());
    live_robot.wait_for_motion();
    live_robot
        .find_by_text("ON AIR · Audience: Close Friends")
        .assert_exists();
    live_robot
        .find_by_tag("live-story-comment-1")
        .assert_exists();
    live_robot
        .find_by_text("Comment as Live channel")
        .assert_exists();
    assert!(live_robot.find_by_tag("live-story-author").click());
    live_robot.wait_for_motion();
    live_robot.find_by_tag("send-as-dialog").assert_exists();
    assert!(
        live_cmds.borrow().iter().any(
            |cmd| matches!(cmd,ClientCommand::LoadLiveStoryAuthors(actual) if *actual==target)
        )
    );
    live_robot.find_by_tag("send-as-close-btn").click();
    live_robot.wait_for_motion();
    assert!(live_robot.find_by_tag("live-story-comment-input").click());
    assert!(live_robot.shell_mut().on_paste("🌍пример"));
    live_robot.wait_for_motion();
    live_robot
        .find_by_tag("live-comment-length-warning")
        .assert_exists();
    live_robot.find_by_tag("live-story-comment-send").click();
    assert!(
        !live_cmds
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::SendLiveStoryComment { .. }))
    );
    live_robot.find_by_tag("live-story-end-save-replay").click();
    live_robot.wait_for_motion();
    assert!(live_cmds.borrow().iter().any(|c| matches!(
        c,
        ClientCommand::EndLiveStory{target:actual,action:LiveStoryEndAction::SaveReplay} if *actual == target
    )));
}
