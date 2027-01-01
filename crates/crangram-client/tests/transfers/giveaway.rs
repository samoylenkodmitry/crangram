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
fn app(expected: i32, respond: impl FnMut() -> Reply + Send + 'static) -> SignedIn {
    app_with_gift(expected, respond, |_| panic!("unexpected gift check"))
}

fn app_with_gift(
    expected: i32,
    mut respond: impl FnMut() -> Reply + Send + 'static,
    mut review: impl FnMut(String) -> Reply + Send + 'static,
) -> SignedIn {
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
        assert!(payments::ApplyGiftCode::from_bytes(data).is_err());
        if let Ok(req) = payments::CheckGiftCode::from_bytes(data) {
            return review(req.slug);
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

fn prize(slug: &str) -> types::payments::GiveawayInfoResults {
    types::payments::GiveawayInfoResults {
        winner: true,
        refunded: false,
        start_date: 1_700_000_000,
        gift_code_slug: Some(slug.into()),
        stars_prize: None,
        finish_date: 1_800_000_000,
        winners_count: 3,
        activated_count: Some(2),
    }
}

#[test]
fn checking_the_winners_post_keeps_the_code_private_and_rechecks_before_review() {
    use crangram_client::{DeepLinkPreview, deep_link_preview::GiftStage};
    let checks = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&checks);
    let mut results = ["initial-reward", "fresh-reward"].into_iter();
    let mut a = app_with_gift(
        9,
        move || Reply::Result(prize(results.next().expect("one request per action")).to_bytes()),
        move |slug| {
            assert_eq!(slug, "fresh-reward");
            count.fetch_add(1, Ordering::SeqCst);
            Reply::Result(super::deep_link_preview::checked_gift(false))
        },
    );
    let review = ClientCommand::ReviewGiveawayGift {
        chat: NEWS,
        source: 9,
    };
    a.client.dispatch(review.clone());
    a.client.dispatch(ClientCommand::CheckGiveaway {
        chat: NEWS,
        source: 9,
    });
    assert!(a.tick_until(
        |c| c.snapshot_ref().active_messages.iter().any(|m| m.id == 9
            && matches!(
                &m.attachment,
                Some(MessageAttachment::Giveaway {
                    status: GiveawayStatus::PremiumWon,
                    ..
                })
            ))
    ));
    assert!(matches!(status(&a.client), Some(GiveawayStatus::Idle)));
    assert_eq!(checks.load(Ordering::SeqCst), 0);
    assert!(!a.client.snapshot_ref().deep_link_preview.is_open());
    assert!(!format!("{:?}", a.client.snapshot_ref().active_messages).contains("initial-reward"));
    a.client.dispatch(review.clone());
    a.client.dispatch(review);
    assert!(a.tick_until(|c| matches!(
        &c.snapshot_ref().deep_link_preview.preview,
        Some(DeepLinkPreview::GiftCode {
            stage: GiftStage::Ready(_),
            giveaway: true,
            ..
        })
    )));
    assert_eq!(checks.load(Ordering::SeqCst), 1);
    let state = &a.client.snapshot_ref().deep_link_preview;
    assert!(state.raw_link.is_none());
    assert!(!format!("{state:?}").contains("fresh-reward"));
}

#[test]
fn a_changed_prize_cannot_open_a_premium_review() {
    for changed in [
        types::payments::GiveawayInfoResults {
            refunded: true,
            ..prize("canceled")
        },
        types::payments::GiveawayInfoResults {
            winner: false,
            ..prize("lost")
        },
        types::payments::GiveawayInfoResults {
            stars_prize: Some(40),
            ..prize("ambiguous")
        },
        prize("invalid/slug"),
    ] {
        let mut results = [prize("eligible"), changed].into_iter();
        let mut a = app(7, move || {
            Reply::Result(results.next().expect("one recheck").to_bytes())
        });
        check(&mut a);
        assert!(a.tick_until(|c| matches!(status(c), Some(GiveawayStatus::PremiumWon))));
        a.client.dispatch(ClientCommand::ReviewGiveawayGift {
            chat: NEWS,
            source: 7,
        });
        assert!(a.tick_until(|c| matches!(status(c), Some(GiveawayStatus::Answer(_)))));
        assert!(!a.client.snapshot_ref().deep_link_preview.is_open());
    }
}
