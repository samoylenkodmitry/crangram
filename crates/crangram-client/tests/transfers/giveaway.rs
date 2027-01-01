//! Giveaway status checks over an offline data center.
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use crangram_client::{ChatId, ClientCommand, GiveawayStatus, MessageAttachment, TelegramClient};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{
        enums,
        functions::{messages, payments},
        types,
    },
};

use super::support::{
    Reply, SignedIn,
    channel::{ChannelKind, channel, dialog_for_channel},
    history,
};

const NEWS: ChatId = ChatId::Channel(51);

fn post() -> Vec<u8> {
    let media = enums::MessageMedia::Giveaway(Box::new(types::MessageMediaGiveaway {
        only_new_subscribers: true,
        winners_are_visible: true,
        channels: vec![51],
        countries_iso2: None,
        prize_description: None,
        quantity: 3,
        months: Some(6),
        stars: None,
        until_date: 1_800_000_000,
    }));
    let results =
        enums::MessageMedia::GiveawayResults(Box::new(types::MessageMediaGiveawayResults {
            only_new_subscribers: true,
            refunded: false,
            channel_id: 51,
            additional_peers_count: None,
            launch_msg_id: 7,
            winners_count: 3,
            unclaimed_count: 0,
            winners: vec![],
            months: Some(6),
            stars: None,
            prize_description: None,
            until_date: 1_800_000_000,
        }));
    let mut page = types::messages::Messages::from_bytes(&history(&[(9, results), (7, media)]))
        .expect("history");
    for item in &mut page.messages {
        let enums::Message::Message(msg) = item else {
            panic!("post")
        };
        msg.peer_id = enums::Peer::Channel(types::PeerChannel { channel_id: 51 });
    }
    page.to_bytes()
}
fn app(expected: i32, mut respond: impl FnMut() -> Reply + Send + 'static) -> SignedIn {
    let mut app = SignedIn::new(move |data| {
        if messages::GetDialogs::from_bytes(data).is_ok_and(|r| r.folder_id != Some(1)) {
            return Reply::Result(
                types::messages::Dialogs {
                    dialogs: vec![dialog_for_channel(51)],
                    chats: vec![channel(51, "Daily", ChannelKind::Broadcast)],
                    messages: vec![],
                    users: vec![],
                    topics: None,
                }
                .to_bytes(),
            );
        }
        if messages::GetHistory::from_bytes(data)
            .is_ok_and(|r| matches!(r.peer,enums::InputPeer::Channel(p) if p.channel_id==51))
        {
            return Reply::Result(post());
        }
        if let Ok(req) = payments::GetGiveawayInfo::from_bytes(data) {
            assert_eq!(req.msg_id, expected);
            assert!(matches!(req.peer,enums::InputPeer::Channel(p) if p.channel_id==51));
            return respond();
        }
        Reply::Silence
    });
    assert!(app.tick_until(|c| !c.snapshot_ref().dialogs.is_empty()));
    app.client.dispatch(ClientCommand::OpenChat(Some(NEWS)));
    assert!(app.tick_until(|c| matches!(status(c), Some(GiveawayStatus::Idle))));
    app
}

fn status(client: &TelegramClient) -> Option<&GiveawayStatus> {
    let message = client
        .snapshot_ref()
        .active_messages
        .iter()
        .find(|m| m.id == 7)?;
    let Some(MessageAttachment::Giveaway {
        status, subtitle, ..
    }) = &message.attachment
    else {
        return None;
    };
    assert!(subtitle.contains("New subscribers only"));
    Some(status)
}
fn check(app: &mut SignedIn) {
    app.client.dispatch(ClientCommand::CheckGiveaway {
        chat: NEWS,
        source: 7,
    });
    app.client.tick();
}

#[test]
fn a_giveaway_rechecks_account_eligibility_and_then_shows_the_awarded_stars() {
    let mut step = 0;
    let mut app = app(7, move || {
        step += 1;
        match step {
            1 => Reply::Result(true.to_bytes()),
            2 | 3 => Reply::Result(
                types::payments::GiveawayInfo {
                    participating: step == 3,
                    preparing_results: false,
                    start_date: 1_700_000_000,
                    joined_too_early_date: (step == 2).then_some(1_600_000_000),
                    admin_disallowed_chat_id: None,
                    disallowed_country: None,
                }
                .to_bytes(),
            ),
            _ => Reply::Result(
                types::payments::GiveawayInfoResults {
                    winner: true,
                    refunded: step > 4,
                    start_date: 1_700_000_000,
                    gift_code_slug: None,
                    stars_prize: Some(40),
                    finish_date: 1_800_000_000,
                    winners_count: 3,
                    activated_count: None,
                }
                .to_bytes(),
            ),
        }
    });
    check(&mut app);
    assert!(app.tick_until(|c| matches!(status(c), Some(GiveawayStatus::Unavailable))));
    for label in ["joined before", "participating", "40 Stars", "refunded"] {
        check(&mut app);
        assert!(app.tick_until(
            |c| matches!(status(c),Some(GiveawayStatus::Answer(answer)) if answer.contains(label))
        ));
    }
}

#[test]
fn a_check_is_scoped_to_the_open_giveaway_and_cannot_repeat_in_flight() {
    let count = Arc::new(AtomicUsize::new(0));
    let calls = Arc::clone(&count);
    let mut app = app(7, move || {
        calls.fetch_add(1, Ordering::SeqCst);
        Reply::Silence
    });
    for (chat, source) in [(ChatId::Channel(52), 7), (NEWS, 8)] {
        app.client
            .dispatch(ClientCommand::CheckGiveaway { chat, source });
    }
    check(&mut app);
    check(&mut app);
    assert_eq!(count.load(Ordering::SeqCst), 1);
    assert!(matches!(
        status(&app.client),
        Some(GiveawayStatus::Checking)
    ));
    app.client.dispatch(ClientCommand::OpenChat(None));
    check(&mut app);
    assert_eq!(count.load(Ordering::SeqCst), 1);
    app.client.dispatch(ClientCommand::OpenChat(Some(NEWS)));
    assert!(app.tick_until(|c| matches!(status(c), Some(GiveawayStatus::Idle))));
}

#[test]
fn checking_the_winners_post_keeps_a_premium_code_out_of_the_timeline() {
    let mut a = app(9, || {
        Reply::Result(
            types::payments::GiveawayInfoResults {
                winner: true,
                refunded: false,
                start_date: 1_700_000_000,
                gift_code_slug: Some("private-reward".into()),
                stars_prize: None,
                finish_date: 1_800_000_000,
                winners_count: 3,
                activated_count: Some(2),
            }
            .to_bytes(),
        )
    });
    a.client.dispatch(ClientCommand::CheckGiveaway {
        chat: NEWS,
        source: 9,
    });
    assert!(a.tick_until(|c|c.snapshot_ref().active_messages.iter().any(|m|m.id==9
        && matches!(&m.attachment,Some(MessageAttachment::Giveaway{status:GiveawayStatus::Answer(answer),..}) if answer.contains("Premium")))));
    assert!(matches!(status(&a.client), Some(GiveawayStatus::Idle)));
    assert!(!format!("{:?}", a.client.snapshot_ref().active_messages).contains("private-reward"));
}
