//! Headless UI tests for bot URL login confirmation, requested peer selection,
//! and Telegram Games leaderboard / score submission / sharing (`B03`).

#![cfg(feature = "preview")]

mod support;

use std::{cell::RefCell, rc::Rc};

use coroflow::MutableStateFlow;
use crangram_client::{
    ActiveGameSession, BotExtensionsState, ChatId, ClientCommand, GameHighScoreRow,
    GameScoreUpdate, RequestedPeerCandidate, RequestedPeerFilter, RequestedPeerRequest,
    UrlAuthDecision, UrlAuthPrompt, UrlAuthTarget,
};
use crangram_ui::PreviewCommands;
use support::{conversation, render, render_commands};

#[test]
fn bot_login_confirmation_and_requested_peer_picker_dispatch_commands() {
    let mut snap = conversation();
    snap.bot_extensions = BotExtensionsState {
        url_auth_prompt: Some(UrlAuthPrompt {
            target: UrlAuthTarget {
                chat: Some(ChatId::User(7770)),
                message_id: Some(10),
                button_id: Some(42),
                url: "https://example.org/login".into(),
            },
            bot_id: 7770,
            bot_title: "AuthBot".into(),
            bot_username: Some("authbot".into()),
            domain: "example.org".into(),
            request_write_access: true,
            request_phone_number: true,
            match_codes_first: false,
            is_app: false,
            request_wallet: false,
            browser: Some("Cranpose".into()),
            platform: Some("macOS".into()),
            region: None,
            match_codes: Vec::new(),
        }),
        ..BotExtensionsState::default()
    };

    let sent = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&sent);
    let snapshots = MutableStateFlow::new(snap.clone());
    let commands = PreviewCommands::new(move |cmd| sink.borrow_mut().push(cmd))
        .with_snapshots(snapshots.as_state_flow());
    let mut robot = render_commands(snap.clone(), commands, None);

    robot.find_by_tag("bot-url-auth-dialog").assert_exists();
    robot.find_by_tag("bot-url-auth-domain").assert_exists();
    assert!(robot.find_by_tag("bot-url-auth-write").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("bot-url-auth-accept").click());
    robot.wait_for_motion();

    assert!(
        sent.borrow().iter().any(|cmd| matches!(
            cmd,
            ClientCommand::AcceptBotUrlAuth(UrlAuthDecision {
                write_allowed: true,
                share_phone_number: false,
                match_code: None,
            })
        )),
        "expected AcceptBotUrlAuth with write_allowed=true, got {:?}",
        sent.borrow()
    );

    // Switch snapshot to Requested Peer Picker dialog.
    let mut picker_snap = snap;
    picker_snap.bot_extensions = BotExtensionsState {
        peer_picker: Some(RequestedPeerRequest {
            chat: ChatId::User(7770),
            message_id: 11,
            button_id: 9,
            button_text: "Choose Channel".into(),
            filter: RequestedPeerFilter::Broadcast {
                creator: true,
                has_username: Some(true),
            },
            max_quantity: 2,
        }),
        peer_candidates: vec![
            RequestedPeerCandidate {
                chat: ChatId::Channel(9101),
                title: "My News".into(),
                username: Some("mynews".into()),
                is_bot: false,
                is_group: false,
                is_broadcast: true,
                is_forum: false,
                is_creator: true,
                avatar_color: 2,
            },
            RequestedPeerCandidate {
                chat: ChatId::Channel(9102),
                title: "Second Channel".into(),
                username: Some("second".into()),
                is_bot: false,
                is_group: false,
                is_broadcast: true,
                is_forum: false,
                is_creator: true,
                avatar_color: 4,
            },
        ],
        ..BotExtensionsState::default()
    };
    snapshots.set(picker_snap);
    robot.wait_for_motion();

    robot.find_by_tag("bot-peer-picker-dialog").assert_exists();
    let tag1 = format!("bot-peer-cand-{}", ChatId::Channel(9101).stable_key());
    let tag2 = format!("bot-peer-cand-{}", ChatId::Channel(9102).stable_key());
    assert!(robot.find_by_tag(&tag1).click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag(&tag2).click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("bot-peer-picker-submit").click());
    robot.wait_for_motion();

    let expected = vec![ChatId::Channel(9101), ChatId::Channel(9102)];
    assert!(
        sent.borrow().iter().any(|cmd| matches!(
            cmd,
            ClientCommand::SubmitBotRequestedPeers(peers) if *peers == expected
        )),
        "expected SubmitBotRequestedPeers with both channels, got {:?}",
        sent.borrow()
    );
}

#[test]
fn telegram_game_leaderboard_play_update_and_share_dispatch_commands() {
    let mut snap = conversation();
    snap.bot_extensions = BotExtensionsState {
        active_game: Some(ActiveGameSession {
            chat: ChatId::User(7780),
            message_id: 55,
            title: "Space Hop".into(),
            description: "Dodge asteroids".into(),
            launch_url: Some("https://games.example.org/space-hop".into()),
            scores: vec![
                GameHighScoreRow {
                    pos: 1,
                    user_id: 1,
                    display_name: "Alice".into(),
                    score: 150,
                    is_self: true,
                },
                GameHighScoreRow {
                    pos: 2,
                    user_id: 2,
                    display_name: "Bob".into(),
                    score: 90,
                    is_self: false,
                },
            ],
            loading: false,
            submitting_score: false,
        }),
        ..BotExtensionsState::default()
    };

    let sent = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&sent);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

    robot.find_by_tag("bot-game-dialog").assert_exists();
    robot.find_by_tag("bot-game-score-1").assert_exists();
    robot.find_by_tag("bot-game-score-2").assert_exists();

    assert!(robot.find_by_tag("bot-game-play").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("bot-game-share").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("bot-game-score-input").click());
    robot.shell_mut().on_paste("320");
    robot.wait_for_motion();
    assert!(robot.find_by_tag("bot-game-submit-score").click());
    robot.wait_for_motion();

    let cmds = sent.borrow();
    assert!(
        cmds.iter().any(|cmd| matches!(
            cmd,
            ClientCommand::OpenTelegramLink(u) if u == "https://games.example.org/space-hop"
        )),
        "expected OpenTelegramLink for play button, got {cmds:?}"
    );
    assert!(
        cmds.iter().any(|cmd| matches!(
            cmd,
            ClientCommand::ShareBotGameScore { target_chat }
                if *target_chat == ChatId::User(7780)
        )),
        "expected ShareBotGameScore, got {cmds:?}"
    );
    assert!(
        cmds.iter().any(|cmd| matches!(
            cmd,
            ClientCommand::SubmitBotGameScore(GameScoreUpdate {
                score: 320,
                edit_message: true,
                force: false,
            })
        )),
        "expected SubmitBotGameScore(320), got {cmds:?}"
    );
}
