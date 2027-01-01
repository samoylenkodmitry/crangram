//! Headless UI tests for group calls, scheduled rooms, raise hand, host moderation (`C01`),
//! and live broadcasts with viewer mode, screen sharing, recording badge, and replay (`C02`).

#![cfg(feature = "preview")]

use std::{cell::RefCell, rc::Rc};

#[path = "support/scroll.rs"]
mod scroll;
mod support;

use crangram_client::{
    AccountProfile, ActiveGroupCall, ChatId, ClientCommand, DeepLinkPreview, DeepLinkPreviewState,
    GroupCallInviteScope, GroupCallJoinMode, GroupCallKind, GroupCallParticipantAction,
    GroupCallParticipantView, GroupCallRecordAction, GroupCallRef, GroupCallScreenShareAction,
    GroupCallState, GroupCallStreamChannelView, ScheduledReminderAction,
};
use scroll::scroll_to;
use support::{conversation, render};

fn with_profile(mut snap: crangram_client::AppSnapshot) -> crangram_client::AppSnapshot {
    snap.profile = Some(AccountProfile {
        premium: false,
        user_id: 5,
        first_name: "Dmitry".into(),
        last_name: String::new(),
        username: Some("notmyname2".into()),
        phone: None,
        dc_id: 2,
        environment: "Production".into(),
        secret_chat_count: 0,
        cached_blobs: 0,
        push_status: "Inactive".into(),
        avatar_bytes: None,
    });
    snap
}

#[test]
fn group_call_sheet_creates_scheduled_live_broadcast() {
    let mut snap = with_profile(conversation());
    snap.group_call = GroupCallState {
        open: true,
        target_chat: Some(ChatId::Channel(9_200)),
        ..GroupCallState::default()
    };

    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

    robot.find_by_tag("group-call-create-form").assert_exists();
    assert!(robot.find_by_tag("group-call-mode-live").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("group-call-sched-1h").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("group-call-create-submit").click());
    robot.wait_for_motion();

    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::CreateGroupCall {
            chat: ChatId::Channel(9_200),
            schedule_date: Some(_),
            kind: GroupCallKind::LiveStream,
            ..
        }
    )));
}

fn broadcast() -> crangram_client::AppSnapshot {
    let mut snap = with_profile(conversation());
    snap.group_call = GroupCallState {
        open: true,
        target_chat: Some(ChatId::Channel(9_200)),
        room: Some(ActiveGroupCall {
            chat: Some(ChatId::Channel(9_200)),
            chat_title: "Rust Live".into(),
            call_ref: GroupCallRef {
                id: 808_001,
                access_hash: 909_002,
            },
            kind: GroupCallKind::LiveStream,
            title: "Release Keynote".into(),
            participants_count: 142,
            joined: true,
            join_mode: GroupCallJoinMode::Speaker,
            self_source: 77,
            self_muted: true,
            self_hand_raised: false,
            join_muted: true,
            can_manage: true,
            messages_enabled: true,
            schedule_date: Some(1_700_003_600),
            schedule_subscribed: false,
            record_start_date: Some(1_700_000_100),
            record_video_active: true,
            media_mode: Some(crangram_client::GroupCallMediaMode::Rtmp),
            rtmp_stream: true,
            listeners_hidden: true,
            invite_link: Some("https://t.me/rust_live?livestream=xyz".into()),
            participants: vec![GroupCallParticipantView {
                peer: ChatId::User(55),
                display_name: "Nadia".into(),
                source: 550,
                is_self: false,
                muted: true,
                can_self_unmute: false,
                muted_by_you: false,
                raise_hand_rating: Some(99),
                volume_percent: 100,
                has_video: false,
                camera_endpoint: None,
                presentation_endpoint: None,
                is_screen_sharing: false,
                active_date: None,
            }],
            participants_next_offset: String::new(),
            stream_dc_id: Some(2),
            stream_channels: vec![GroupCallStreamChannelView {
                channel: 1,
                scale: 1,
                last_timestamp_ms: 120_000,
            }],
            replay_timestamp_ms: None,
            comments: Vec::new(),
            rtmp: None,
            version: 3,
        }),
        ..GroupCallState::default()
    };

    snap
}

#[test]
fn replay_moves_from_the_selected_position_and_shows_distance_from_live() {
    let mut snap = broadcast();
    let room = snap.group_call.room.as_mut().expect("room");
    room.replay_timestamp_ms = Some(60_000);
    room.stream_channels.insert(
        0,
        GroupCallStreamChannelView {
            channel: 2,
            scale: 0,
            last_timestamp_ms: 70_000,
        },
    );
    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(snap, move |cmd| {
        if let ClientCommand::SeekGroupCallReplay(at) = cmd {
            sink.borrow_mut().push(at);
        }
    });
    robot.find_by_text("01:00 behind live").assert_exists();
    for tag in [
        "group-call-replay-back",
        "group-call-replay-forward",
        "group-call-replay-live",
    ] {
        assert!(robot.find_by_tag(tag).click(), "{tag}");
        robot.wait_for_motion();
    }
    assert_eq!(&*commands.borrow(), &[Some(30_000), Some(90_000), None]);
}

#[test]
fn rtmp_room_allows_moderation_recording_and_replay_without_screen_sharing() {
    let snap = broadcast();

    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

    robot
        .find_by_tag("group-call-recording-badge")
        .assert_exists();
    robot.find_by_tag("group-call-invite-link").assert_exists();

    assert!(!robot.find_by_tag("group-call-watch").exists());
    assert!(robot.find_by_tag("group-call-reminder-toggle").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("group-call-raise-hand").click());
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("group-call-screen-share").exists());
    assert!(robot.find_by_tag("group-call-record-toggle").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("group-call-record-confirm").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("group-call-export-invite").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("group-call-replay-back").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("group-call-allow-speak-55").click());
    robot.wait_for_motion();

    let recorded = commands.borrow();
    assert!(recorded.iter().any(|c| matches!(
        c,
        ClientCommand::ToggleScheduledGroupCallReminder(ScheduledReminderAction::Subscribe)
    )));
    assert!(recorded.iter().any(|c| matches!(
        c,
        ClientCommand::EditGroupCallParticipant {
            peer: ChatId::User(5),
            action: GroupCallParticipantAction::RaiseHand,
        }
    )));
    assert!(recorded.iter().any(|c| matches!(
        c,
        ClientCommand::ToggleGroupCallRecord {
            expected_start: Some(1_700_000_100),
            action: GroupCallRecordAction::Stop,
            ..
        }
    )));
    assert!(recorded.iter().any(|c| matches!(
        c,
        ClientCommand::ExportGroupCallInvite(GroupCallInviteScope::Speakers)
    )));
    assert!(
        recorded
            .iter()
            .any(|c| matches!(c, ClientCommand::SeekGroupCallReplay(Some(90_000))))
    );
    assert!(recorded.iter().any(|c| matches!(
        c,
        ClientCommand::EditGroupCallParticipant {
            peer: ChatId::User(55),
            action: GroupCallParticipantAction::AllowSelfUnmute,
        }
    )));
}

#[test]
fn host_selects_portrait_recording_and_confirms_before_dispatch() {
    let mut snap = broadcast();
    let room = snap.group_call.room.as_mut().expect("room");
    room.schedule_date = None;
    room.record_start_date = None;
    room.record_video_active = false;
    let call = room.call_ref;
    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
    for tag in [
        "group-call-record-toggle",
        "group-call-record-video",
        "group-call-record-portrait",
    ] {
        assert!(robot.find_by_tag(tag).click());
        robot.wait_for_motion();
    }
    assert!(
        !commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::ToggleGroupCallRecord { .. }))
    );
    assert!(robot.find_by_tag("group-call-record-confirm").click());
    assert!(commands.borrow().iter().any(
        |cmd| matches!(cmd, ClientCommand::ToggleGroupCallRecord {
        call: selected,
        expected_start: None,
        action: GroupCallRecordAction::StartVideo {
            orientation: crangram_client::VideoOrientation::Portrait, title: None
        }
    } if *selected == call)
    ));
}

#[test]
fn standalone_conference_link_creates_copies_and_opens_from_history_and_deep_link() {
    // 1. Call History dialog creates a new conference link and opens a pasted t.me/call/ slug.
    let mut history_snap = with_profile(conversation());
    history_snap.active_chat = None;
    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(history_snap, move |cmd| {
        sink.borrow_mut().push(cmd);
    });
    support::open_settings(&mut robot);
    robot.wait_for_motion();
    scroll_to(&mut robot, "settings-call-history", 700.0);
    assert!(robot.find_by_tag("settings-call-history").click());
    robot.wait_for_motion();
    robot.find_by_tag("call-history-dialog").assert_exists();
    assert!(robot.find_by_tag("call-history-new-conference").click());
    robot.wait_for_motion();
    assert!(
        commands
            .borrow()
            .iter()
            .any(|c| matches!(c, ClientCommand::CreateConferenceCall))
    );

    scroll_to(&mut robot, "settings-call-history", 700.0);
    assert!(robot.find_by_tag("settings-call-history").click());
    robot.wait_for_motion();
    robot.find_by_tag("call-history-dialog").assert_exists();
    assert!(robot.find_by_tag("call-history-conference-input").click());
    assert!(robot.shell_mut().on_paste("https://t.me/call/standAlone99"));
    robot.wait_for_motion();
    assert!(robot.find_by_tag("call-history-open-conference").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|c| matches!(
        c,
        ClientCommand::OpenConferenceCallLink(link) if link == "https://t.me/call/standAlone99"
    )));
    drop(robot);

    // 2. Active standalone conference sheet renders Encrypted Conference badge, note, Copy Link, and End Conference (no placeholder Join button).
    let mut conf_snap = with_profile(conversation());
    conf_snap.group_call = GroupCallState {
        open: true,
        target_chat: None,
        room: Some(ActiveGroupCall {
            chat: None,
            chat_title: "Encrypted Conference".into(),
            call_ref: GroupCallRef {
                id: 990_011,
                access_hash: 770_022,
            },
            kind: GroupCallKind::Conference,
            title: "Encrypted Conference".into(),
            participants_count: 1,
            joined: false,
            join_mode: GroupCallJoinMode::Speaker,
            self_source: 0,
            self_muted: false,
            self_hand_raised: false,
            join_muted: false,
            can_manage: true,
            messages_enabled: true,
            schedule_date: None,
            schedule_subscribed: false,
            record_start_date: None,
            record_video_active: false,
            media_mode: None,
            rtmp_stream: false,
            listeners_hidden: false,
            invite_link: Some("https://t.me/call/standAlone99".into()),
            participants: vec![],
            participants_next_offset: String::new(),
            stream_dc_id: None,
            stream_channels: vec![],
            replay_timestamp_ms: None,
            comments: Vec::new(),
            rtmp: None,
            version: 1,
        }),
        ..GroupCallState::default()
    };
    let conf_cmds = Rc::new(RefCell::new(Vec::new()));
    let conf_sink = Rc::clone(&conf_cmds);
    let mut conf_robot = render(conf_snap.clone(), move |cmd| {
        conf_sink.borrow_mut().push(cmd)
    });
    conf_robot
        .find_by_text("Encrypted Conference")
        .assert_exists();
    conf_robot
        .find_by_tag("group-call-conference-note")
        .assert_exists();
    assert!(!conf_robot.find_by_tag("group-call-join-speaker").exists());
    assert!(!conf_robot.find_by_tag("group-call-join-viewer").exists());
    assert!(!conf_robot.find_by_tag("group-call-record-toggle").exists());
    assert!(conf_robot.find_by_tag("group-call-copy-invite").click());
    conf_robot.wait_for_motion();
    conf_robot.find_by_text("Copied").assert_exists();
    assert!(conf_robot.find_by_tag("group-call-discard").click());
    conf_robot.wait_for_motion();
    assert!(
        conf_cmds
            .borrow()
            .iter()
            .any(|c| matches!(c, ClientCommand::DiscardGroupCall))
    );
    drop(conf_robot);

    // A joined call uses the conference text command and keeps the field until confirmation.
    let room = conf_snap.group_call.room.as_mut().expect("room");
    room.joined = true;
    conf_snap.group_call.conference_draft_visit = Some(42);
    conf_snap.group_call.conference = Some(crangram_client::ConferenceChat {
        visit: 42,
        call_ref: room.call_ref,
        verification: None,
        refresh_delayed: false,
        participants: 2,
        emojis: Some(["🍏", "🐘", "🎲", "🐟"]),
        reactions: Default::default(),
        messages: Default::default(),
        sending: false,
        sent: None,
    });
    let sink = Rc::clone(&conf_cmds);
    let updates = coroflow::MutableStateFlow::new(conf_snap.clone());
    let commands = crangram_ui::PreviewCommands::new(move |cmd| sink.borrow_mut().push(cmd))
        .with_snapshots(updates.as_state_flow());
    let mut joined = support::render_commands(conf_snap.clone(), commands, None);
    joined.set_viewport(480, 960);
    joined.wait_for_motion();
    scroll_to(&mut joined, "conference-fingerprint", 920.0);
    assert!(joined.find_by_tag("conference-fingerprint").click());
    joined.wait_for_motion();
    joined.find_by_tag("call-symbols-large").assert_exists();

    let mut pending = conf_snap.clone();
    let connecting = pending.group_call.conference.as_mut().expect("conference");
    connecting.emojis = None;
    connecting.verification = Some(crangram_client::ConferenceVerification::Commitments(1));
    connecting.refresh_delayed = true;
    updates.set(pending.clone());
    joined.wait_for_motion();
    assert!(!joined.find_by_tag("conference-fingerprint").exists());
    joined
        .find_by_tag("conference-verification-pending")
        .assert_exists();
    joined
        .find_by_text("Checking keys · 1 of 2 responses")
        .assert_exists();
    joined
        .find_by_tag("conference-refresh-delayed")
        .assert_exists();
    let confirming = pending.group_call.conference.as_mut().expect("conference");
    confirming.verification = Some(crangram_client::ConferenceVerification::Confirmations(0));
    confirming.refresh_delayed = false;
    updates.set(pending);
    joined.wait_for_motion();
    joined
        .find_by_text("Confirming keys · 0 of 2 responses")
        .assert_exists();
    assert!(!joined.find_by_tag("conference-refresh-delayed").exists());
    assert!(!joined.find_by_tag("conference-fingerprint").exists());
    updates.set(conf_snap.clone());
    joined.wait_for_motion();
    joined.find_by_tag("call-symbols-compact").assert_exists();
    assert!(!joined.find_by_tag("fmt-code").exists());
    for tag in [
        "fmt-bold",
        "fmt-italic",
        "fmt-strike",
        "fmt-spoiler",
        "fmt-underline",
    ] {
        joined.find_by_tag(tag).assert_exists();
    }
    scroll_to(&mut joined, "conference-message-input", 920.0);
    assert!(joined.find_by_tag("conference-message-input").click());
    assert!(joined.shell_mut().on_paste("📄 План"));
    joined.wait_for_motion();
    assert!(joined.find_by_tag("fmt-underline").click());
    joined.wait_for_motion();
    assert!(joined.find_by_tag("conference-message-send").click());
    joined.wait_for_motion();
    assert!(conf_cmds.borrow().iter().any(|cmd| matches!(cmd,
        ClientCommand::SendConferenceText { visit: 42, text } if text == "📄 <u>План</u>"
    )));
    let draft = "📄 <u>План</u>";
    joined.find_by_text(draft).assert_exists();

    // A recipient can get the first message while the sender rewrites the same words.
    let chat = conf_snap
        .group_call
        .conference
        .as_mut()
        .expect("conference");
    chat.sending = true;
    updates.set(conf_snap.clone());
    joined.wait_for_motion();
    assert!(joined.find_by_tag("conference-message-input").click());
    assert!(joined.shell_mut().on_ime_set_selection(0, draft.len()));
    assert!(
        joined
            .shell_mut()
            .on_key_event(&cranpose::prelude::KeyEvent::key_down(
                cranpose::prelude::Key::Backspace,
                "",
            ))
    );
    joined.wait_for_motion();
    assert!(joined.shell_mut().on_paste(draft));
    joined.wait_for_motion();
    let chat = conf_snap
        .group_call
        .conference
        .as_mut()
        .expect("conference");
    chat.sending = false;
    chat.sent = Some(1);
    updates.set(conf_snap.clone());
    joined.wait_for_motion();
    joined.find_by_text(draft).assert_exists();

    assert!(joined.find_by_tag("conference-message-send").click());
    joined.wait_for_motion();
    conf_snap
        .group_call
        .conference
        .as_mut()
        .expect("conference")
        .sent = Some(2);
    updates.set(conf_snap.clone());
    joined.wait_for_motion();
    assert!(!joined.find_by_text(draft).exists());

    let retry = "keep in the editor";
    assert!(joined.find_by_tag("conference-message-input").click());
    assert!(joined.shell_mut().on_paste(retry));
    joined.wait_for_motion();
    let before = conf_cmds.borrow().len();
    // Keep the old chat in the snapshot during recovery. A disconnected
    // room must still hide the previous comparison and disable sending.
    let mut replacement = conf_snap
        .group_call
        .conference
        .clone()
        .expect("first visit");
    conf_snap.group_call.busy = true;
    conf_snap.group_call.room.as_mut().expect("room").joined = false;
    updates.set(conf_snap.clone());
    joined.wait_for_motion();
    assert!(!joined.find_by_tag("conference-message-input").exists());
    assert!(!joined.find_by_tag("conference-fingerprint").exists());
    replacement.visit = 43;
    replacement.sent = None;
    conf_snap.group_call.busy = false;
    conf_snap.group_call.room.as_mut().expect("room").joined = true;
    conf_snap.group_call.conference = Some(replacement);
    updates.set(conf_snap.clone());
    joined.wait_for_motion();
    joined.find_by_text(retry).assert_exists();
    assert!(
        !conf_cmds.borrow()[before..]
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::SendConferenceText { .. }))
    );
    scroll_to(&mut joined, "conference-message-send", 920.0);
    assert!(joined.find_by_tag("conference-message-send").click());
    assert!(conf_cmds.borrow().iter().any(|cmd| matches!(cmd,
        ClientCommand::SendConferenceText { visit: 43, text } if text == retry
    )));

    // A deliberate new visit to the same room cannot inherit this draft.
    conf_snap.group_call.conference_draft_visit = Some(44);
    conf_snap
        .group_call
        .conference
        .as_mut()
        .expect("same room")
        .visit = 44;
    updates.set(conf_snap);
    joined.wait_for_motion();
    assert!(!joined.find_by_text(retry).exists());
    drop(joined);

    // 3. Failed conference lookup state renders only the error with no stale room actions.
    let mut failed_snap = with_profile(conversation());
    failed_snap.group_call = GroupCallState {
        open: true,
        target_chat: None,
        room: None,
        error: Some("INVITE_SLUG_EXPIRED".into()),
        ..GroupCallState::default()
    };
    let mut failed_robot = render(failed_snap, |_| {});
    failed_robot.find_by_tag("group-call-error").assert_exists();
    assert!(!failed_robot.find_by_tag("group-call-copy-invite").exists());
    assert!(!failed_robot.find_by_tag("group-call-discard").exists());
    assert!(!failed_robot.find_by_tag("group-call-refresh").exists());
    assert!(!failed_robot.find_by_tag("group-call-create-form").exists());
    drop(failed_robot);

    // 4. Standalone t.me/call/<slug> deep link sheet opens the conference by slug.
    let mut link_snap = with_profile(conversation());
    link_snap.deep_link_preview = DeepLinkPreviewState {
        raw_link: Some("https://t.me/call/standAlone99".into()),
        preview: Some(DeepLinkPreview::Call {
            username: None,
            slug: Some("standAlone99".into()),
            video: false,
            resolved_chat: None,
        }),
        ..DeepLinkPreviewState::default()
    };
    let link_cmds = Rc::new(RefCell::new(Vec::new()));
    let link_sink = Rc::clone(&link_cmds);
    let mut link_robot = render(link_snap, move |cmd| link_sink.borrow_mut().push(cmd));
    assert!(
        link_robot
            .find_by_tag("deep-link-call-open-conference")
            .click()
    );
    link_robot.wait_for_motion();
    assert!(link_cmds.borrow().iter().any(|c| matches!(
        c,
        ClientCommand::OpenConferenceCallLink(slug) if slug == "standAlone99"
    )));
}

#[cfg(feature = "video")]
#[test]
fn watch_controls_require_a_joined_stream_and_stop_only_the_active_visit() {
    let mut snap = broadcast();
    let room = snap.group_call.room.as_mut().expect("room");
    room.schedule_date = None;
    room.joined = false;
    let call = room.call_ref;
    {
        let mut robot = render(snap.clone(), |_| {});
        assert!(!robot.find_by_tag("group-call-watch").exists());
    }
    snap.group_call.room.as_mut().expect("room").joined = true;
    let commands = Rc::new(RefCell::new(Vec::new()));
    {
        let sink = Rc::clone(&commands);
        let mut robot = render(snap.clone(), move |cmd| sink.borrow_mut().push(cmd));
        assert!(robot.find_by_tag("group-call-watch").click());
        robot.wait_for_motion();
    }
    assert!(
        commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::WatchBroadcast(target) if *target == call))
    );
    snap.group_call.broadcast = Some(crangram_client::BroadcastPlayback {
        generation: 56,
        quality: crangram_client::BroadcastQuality::High,
        intent: crangram_client::BroadcastIntent::Play,
        source: crangram_client::BroadcastSource::Auto,
        retry: None,
        current: None,
        next: None,
    });
    let sink = Rc::clone(&commands);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
    assert!(!robot.find_by_tag("group-call-watch").exists());
    robot
        .find_by_tag("group-call-playback-status")
        .assert_exists();
    assert!(!robot.find_by_tag("group-call-refresh").exists());
    assert!(!robot.find_by_tag("group-call-video-quality").exists());
    assert!(robot.find_by_tag("group-call-playback-toggle").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::SetBroadcastIntent {
            generation: 56,
            intent: crangram_client::BroadcastIntent::Pause
        }
    )));
    assert!(robot.find_by_tag("group-call-stop").click());
    robot.wait_for_motion();
    assert!(
        commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::StopBroadcast(56)))
    );
}

#[cfg(feature = "video")]
#[test]
fn participant_quality_targets_the_active_stream_and_hides_for_audio_only() {
    use crangram_client::{
        BroadcastIntent, BroadcastPlayback, BroadcastQuality, BroadcastSource, GroupCallMediaMode,
    };
    let mut snap = broadcast();
    let room = snap.group_call.room.as_mut().expect("room");
    room.schedule_date = None;
    room.joined = true;
    room.media_mode = Some(GroupCallMediaMode::ParticipantStreams);
    snap.group_call.broadcast = Some(BroadcastPlayback {
        generation: 81,
        quality: BroadcastQuality::High,
        intent: BroadcastIntent::Pause,
        source: BroadcastSource::Auto,
        current: None,
        next: None,
        retry: None,
    });
    let commands = Rc::new(RefCell::new(Vec::new()));
    {
        let sink = Rc::clone(&commands);
        let mut robot = render(snap.clone(), move |cmd| sink.borrow_mut().push(cmd));
        assert!(robot.find_by_tag("group-call-quality-low").click());
        robot.wait_for_motion();
    }
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::SelectBroadcastQuality {
            generation: 81,
            quality: BroadcastQuality::Low
        }
    )));
    snap.group_call.broadcast.as_mut().expect("player").source = BroadcastSource::AudioOnly;
    let mut robot = render(snap, |_| {});
    assert!(!robot.find_by_tag("group-call-video-quality").exists());
}

#[cfg(feature = "video")]
#[test]
fn a_pending_broadcast_part_retries_once_after_the_protocol_delay() {
    use crangram_client::{BroadcastPlayback, BroadcastRetry};
    let mut snap = broadcast();
    snap.group_call.room.as_mut().expect("room").schedule_date = None;
    snap.group_call.broadcast = Some(BroadcastPlayback {
        generation: 10,
        quality: crangram_client::BroadcastQuality::High,
        intent: crangram_client::BroadcastIntent::Play,
        source: crangram_client::BroadcastSource::Auto,
        current: None,
        next: None,
        retry: Some(BroadcastRetry {
            request_id: 13,
            at_ms: 118_000,
        }),
    });
    let scheduler = Rc::new(coroflow::TestScheduler::new());
    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let _robot = support::render_with_scheduler(
        snap,
        move |cmd| {
            if let ClientCommand::RetryBroadcastPart(id) = cmd {
                sink.borrow_mut().push(id);
            }
        },
        Some(Rc::clone(&scheduler)),
    );
    scheduler.run_current();
    assert!(commands.borrow().is_empty());
    scheduler.advance_time_by(BroadcastRetry::DELAY);
    scheduler.run_current();
    assert_eq!(&*commands.borrow(), &[13]);
    scheduler.advance_time_by(BroadcastRetry::DELAY);
    scheduler.run_current();
    assert_eq!(&*commands.borrow(), &[13]);
}

#[test]
fn compact_room_wraps_refresh_below_the_recording_label_with_large_type() {
    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(broadcast(), move |cmd| sink.borrow_mut().push(cmd));
    robot.set_viewport(320, 640);
    robot.shell_mut().set_font_scale(1.3);
    robot.wait_for_motion();
    let badge = robot
        .find_by_tag("group-call-recording-badge")
        .bounds()
        .expect("indicator");
    let refresh = robot
        .find_by_tag("group-call-refresh")
        .bounds()
        .expect("refresh");
    assert!(
        refresh.y >= badge.y + badge.height,
        "{refresh:?} and {badge:?}"
    );
    assert!(robot.find_by_tag("group-call-refresh").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(
        |cmd| matches!(cmd, ClientCommand::LoadGroupCall { call_ref, .. } if call_ref.id == 808_001)
    ));
}

fn screen_session(screen: crangram_client::GroupScreenShare) -> crangram_client::AppSnapshot {
    let mut snap = broadcast();
    let room = snap.group_call.room.as_mut().expect("joined room");
    room.rtmp_stream = false;
    room.schedule_date = None;
    room.media_mode = Some(crangram_client::GroupCallMediaMode::WebRtc);
    snap.group_call.audio = Some(crangram_client::GroupAudioState {
        visit: 73,
        ready: true,
        changing: false,
        microphone: false,
        camera: None,
        screen: Some(screen),
        can_watch: false,
    });
    snap
}

#[test]
fn a_screen_share_needs_confirmation_for_this_visit() {
    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(
        screen_session(crangram_client::GroupScreenShare::Off),
        move |cmd| {
            sink.borrow_mut().push(cmd);
        },
    );
    for tag in [
        "group-call-screen-share",
        "group-call-screen-cancel",
        "group-call-screen-share",
    ] {
        assert!(robot.find_by_tag(tag).click());
        robot.wait_for_motion();
    }
    assert!(
        !commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::ToggleGroupCallScreenShare { .. }))
    );
    assert!(robot.find_by_tag("group-call-screen-confirm").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::ToggleGroupCallScreenShare {
            visit: 73,
            action: GroupCallScreenShareAction::Start
        }
    )));
}

#[test]
fn a_busy_room_can_still_cancel_or_stop_screen_capture() {
    use crangram_client::GroupScreenShare;
    for state in [GroupScreenShare::Starting, GroupScreenShare::Sharing] {
        let mut snap = screen_session(state);
        snap.group_call.busy = true;
        let commands = Rc::new(RefCell::new(Vec::new()));
        let sink = Rc::clone(&commands);
        let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
        assert!(robot.find_by_tag("group-call-screen-stop").click());
        robot.wait_for_motion();
        assert!(commands.borrow().iter().any(|cmd| matches!(
            cmd,
            ClientCommand::ToggleGroupCallScreenShare {
                visit: 73,
                action: GroupCallScreenShareAction::Stop
            }
        )));
    }
}
