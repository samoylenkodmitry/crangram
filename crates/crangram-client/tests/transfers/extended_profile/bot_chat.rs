//! The account owner can pause or exclude a single private chat without revoking the bot.
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use crangram_client::{BotChatAction as Action, BotChatStatus as Status, TelegramClient};
use crangram_tl::api::functions::account;

use super::{
    ClientCommand, Reply, SignedIn, TlDeserialize, TlSerialize, enums,
    peer::{CHAT, USER, profile_with},
};

fn managed(answer: impl FnMut(&[u8]) -> Reply + Send + 'static) -> SignedIn {
    profile_with(
        |user| {
            user.settings.business_bot_id = Some(909);
            user.settings.business_bot_manage_url = Some("https://t.me/booking_bot".into());
            user.settings.business_bot_can_reply = true;
        },
        answer,
    )
}

fn access(client: &TelegramClient) -> Option<&crangram_client::BotChatAccess> {
    client
        .snapshot_ref()
        .chat_info
        .as_ref()?
        .extended
        .bot_chat
        .as_ref()
}

fn change(app: &mut SignedIn, revision: u64, action: Action) {
    app.client.dispatch(ClientCommand::ChangeBotChat {
        chat: CHAT,
        revision,
        action,
    });
    app.client.tick();
}

#[test]
fn pause_resume_and_exclusion_use_only_the_selected_peer_and_current_profile() {
    let calls = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&calls);
    let mut app = managed(move |wire| {
        assert!(account::UpdateConnectedBot::from_bytes(wire).is_err());
        let peer = if let Ok(req) = account::ToggleConnectedBotPaused::from_bytes(wire) {
            let index = count.fetch_add(1, Ordering::SeqCst);
            assert_eq!(req.paused, index == 0);
            req.peer
        } else if let Ok(req) = account::DisablePeerConnectedBot::from_bytes(wire) {
            assert_eq!(count.fetch_add(1, Ordering::SeqCst), 2);
            req.peer
        } else {
            return Reply::Silence;
        };
        assert!(matches!(peer,enums::InputPeer::User(p) if p.user_id==USER && p.access_hash==1001));
        Reply::Result(true.to_bytes())
    });
    let grant = access(&app.client).expect("managed");
    assert!(grant.can_reply);
    let before = grant.revision;
    change(&mut app, before, Action::Resume);
    change(&mut app, before, Action::Pause);
    change(&mut app, before, Action::Pause);
    assert!(app.tick_until(|c| access(c).is_some_and(|a| a.status == Status::Paused)));
    let paused = access(&app.client).expect("paused").revision;
    change(&mut app, before, Action::Exclude);
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    change(&mut app, paused, Action::Resume);
    assert!(app.tick_until(|c| access(c).is_some_and(|a| a.status == Status::Active)));
    let resumed = access(&app.client).expect("active").revision;
    change(&mut app, resumed, Action::Exclude);
    assert!(app.tick_until(|c| access(c).is_none()));
    assert_eq!(calls.load(Ordering::SeqCst), 3);
}

#[test]
fn a_failed_change_requires_a_fresh_profile_and_old_actions_expire() {
    let mut app = managed(|wire| {
        if account::ToggleConnectedBotPaused::from_bytes(wire).is_ok() {
            return Reply::Result(false.to_bytes());
        }
        assert!(account::DisablePeerConnectedBot::from_bytes(wire).is_err());
        Reply::Silence
    });
    let first = access(&app.client).expect("grant").revision;
    change(&mut app, first, Action::Pause);
    assert!(app.tick_until(|c| access(c).is_some_and(|a| a.status == Status::RefreshRequired)));
    change(&mut app, first, Action::Exclude);
    app.client.dispatch(ClientCommand::OpenChatInfo(CHAT));
    assert!(app.tick_until(|c| access(c).is_some_and(|a| a.revision != first)));
    change(&mut app, first, Action::Exclude);
    assert_eq!(access(&app.client).expect("grant").status, Status::Active);
    app.client.dispatch(ClientCommand::CloseChatInfo);
    change(&mut app, first, Action::Exclude);
    assert!(access(&app.client).is_none());
}

#[test]
fn a_delayed_pause_cannot_acknowledge_exclusion_from_a_new_profile() {
    use crangram_client::BusinessBotsStatus;
    use crangram_tl::api::types;
    let mut app = managed(|wire| {
        if account::ToggleConnectedBotPaused::from_bytes(wire).is_ok() {
            return Reply::Hold;
        }
        if account::DisablePeerConnectedBot::from_bytes(wire).is_ok() {
            return Reply::FlushOldestHeldResult(true.to_bytes());
        }
        if account::GetConnectedBots::from_bytes(wire).is_ok() {
            return Reply::Result(
                types::account::ConnectedBots {
                    connected_bots: vec![],
                    users: vec![],
                }
                .to_bytes(),
            );
        }
        Reply::Silence
    });
    let old = access(&app.client).expect("grant").revision;
    change(&mut app, old, Action::Pause);
    assert!(app.tick_until(|c| access(c).is_some_and(|a| a.status == Status::Changing)));
    app.client.dispatch(ClientCommand::OpenChatInfo(CHAT));
    assert!(app.tick_until(|c| access(c).is_some_and(|a| a.revision != old)));
    let new = access(&app.client).expect("refreshed").revision;
    change(&mut app, new, Action::Exclude);
    // This read completes after the delayed pause. The exclusion itself is still unanswered.
    app.client.dispatch(ClientCommand::LoadBusinessBots);
    assert!(app.tick_until(
        |c| c.snapshot_ref().self_extended_profile.business_bots.status
            == BusinessBotsStatus::Ready
    ));
    let grant = access(&app.client).expect("exclusion still pending");
    assert_eq!(grant.revision, new);
    assert_eq!(grant.status, Status::Changing);
}
