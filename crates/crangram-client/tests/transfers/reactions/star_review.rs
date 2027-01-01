//! Paid reactions through the public Telegram client and a synthetic channel.
use std::{
    num::NonZeroU32,
    sync::{Arc, Mutex},
    time::Duration,
};

use crangram_client::{ChatId, ClientCommand, StarAction, StarContribution, StarSender, StarStep};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{
        enums,
        functions::{channels, help, messages},
        types,
    },
};

use super::{
    super::{
        account_limits::config,
        support::{CHAT, Reply, SignedIn},
    },
    channel_full_with_reactions, channel_record, star_reactions, text_message,
};

const NEWS: ChatId = ChatId::Channel(913);
const POST: i32 = 42;
const AUTHOR: i64 = 601;

#[derive(Default)]
struct Calls {
    send: Vec<messages::SendPaidReaction>,
    visibility: Vec<messages::TogglePaidReactionPrivacy>,
}

fn broadcast(id: i64, title: &str) -> enums::Chat {
    let mut channel = channel_record(id, title);
    if let enums::Chat::Channel(c) = &mut channel {
        c.broadcast = true;
        c.megagroup = false;
    }
    channel
}

fn updates(changes: Vec<enums::Update>) -> Vec<u8> {
    enums::Updates::Updates(Box::new(types::Updates {
        updates: changes,
        users: vec![],
        chats: vec![],
        date: 1_700_000_500,
        seq: 0,
    }))
    .to_bytes()
}

fn setup(limit: f64, enabled: bool) -> (SignedIn, Arc<Mutex<Calls>>) {
    let log = Arc::new(Mutex::new(Calls::default()));
    let sink = Arc::clone(&log);
    let mut app = SignedIn::new(move |body| {
        if let Ok(req) = messages::GetHistory::from_bytes(body) {
            let chats = vec![broadcast(913, "News")];
            if let enums::InputPeer::Channel(ch) = req.peer {
                let peer = enums::Peer::Channel(types::PeerChannel {
                    channel_id: ch.channel_id,
                });
                return Reply::Result(
                    types::messages::ChannelMessages {
                        inexact: false,
                        pts: 1,
                        count: 2,
                        offset_id_offset: None,
                        messages: vec![
                            text_message(peer.clone(), POST, "Report", Some(star_reactions(17))),
                            text_message(peer, POST - 1, "No contributions", None),
                        ],
                        topics: vec![],
                        chats,
                        users: vec![],
                    }
                    .to_bytes(),
                );
            }
            return Reply::Result(
                types::messages::Messages {
                    messages: vec![],
                    topics: vec![],
                    chats,
                    users: vec![],
                }
                .to_bytes(),
            );
        }
        if channels::GetFullChannel::from_bytes(body).is_ok() {
            let mut response = channel_full_with_reactions(913, None);
            if let enums::ChatFull::ChannelFull(full) = &mut response.full_chat {
                full.paid_reactions_available = enabled;
            }
            response.chats = vec![broadcast(913, "News")];
            return Reply::Result(response.to_bytes());
        }
        if messages::GetPaidReactionPrivacy::from_bytes(body).is_ok() {
            return Reply::Result(updates(vec![enums::Update::PaidReactionPrivacy(
                types::UpdatePaidReactionPrivacy {
                    private: enums::PaidReactionPrivacy::Anonymous(
                        types::PaidReactionPrivacyAnonymous,
                    ),
                },
            )]));
        }
        if help::GetAppConfig::from_bytes(body).is_ok() {
            return config(&[("stars_paid_reaction_amount_max", limit)]);
        }
        if let Ok(req) = channels::GetSendAs::from_bytes(body)
            && req.for_paid_reactions
        {
            return Reply::Result(
                types::channels::SendAsPeers {
                    peers: vec![
                        types::SendAsPeer {
                            premium_required: false,
                            peer: enums::Peer::Channel(types::PeerChannel { channel_id: AUTHOR }),
                        },
                        types::SendAsPeer {
                            premium_required: true,
                            peer: enums::Peer::Channel(types::PeerChannel { channel_id: 602 }),
                        },
                    ],
                    chats: vec![broadcast(AUTHOR, "My updates"), broadcast(602, "Premium")],
                    users: vec![],
                }
                .to_bytes(),
            );
        }
        if let Ok(req) = messages::SendPaidReaction::from_bytes(body) {
            let account = matches!(req.private,Some(enums::PaidReactionPrivacy::Peer(ref p)) if matches!(p.peer,enums::InputPeer::Self_(_)));
            sink.lock().expect("calls").send.push(req);
            if account {
                return Reply::Error(400, "BALANCE_TOO_LOW".into());
            }
            return Reply::Result(updates(vec![]));
        }
        if let Ok(req) = messages::TogglePaidReactionPrivacy::from_bytes(body) {
            sink.lock().expect("calls").visibility.push(req);
            return Reply::Result(true.to_bytes());
        }
        Reply::Silence
    });
    assert!(app.tick_until(|c| c.snapshot_ref().active_chat == Some(CHAT)));
    app.client.dispatch(ClientCommand::OpenChat(Some(NEWS)));
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .active_messages
            .iter()
            .any(|m| m.id == i64::from(POST))
    }));
    act(&mut app, StarAction::Check(NEWS));
    if enabled {
        assert!(app.tick_until(|c| c.snapshot_ref().star_reactions.available == Some(NEWS)));
    } else {
        app.client.tick();
    }
    (app, log)
}

fn act(app: &mut SignedIn, action: StarAction) {
    app.client.dispatch(ClientCommand::StarReaction(action));
}

fn open(app: &mut SignedIn, message: i32) -> u64 {
    let old = app
        .client
        .snapshot_ref()
        .star_reactions
        .review
        .as_ref()
        .map(|r| r.id);
    act(app, StarAction::Open(NEWS, i64::from(message)));
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .star_reactions
            .review
            .as_ref()
            .is_some_and(|r| {
                Some(r.id) != old && r.message == message && !matches!(r.step, StarStep::Loading)
            })
    }));
    app.client
        .snapshot_ref()
        .star_reactions
        .review
        .as_ref()
        .expect("review")
        .id
}

fn send(id: u64, n: u32, sender: StarSender) -> StarAction {
    StarAction::Send(StarContribution {
        review: id,
        amount: NonZeroU32::new(n).expect("amount"),
        sender,
    })
}

fn completed(app: &mut SignedIn, expected: &str) {
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .star_reactions
            .review
            .as_ref()
            .is_some_and(|r| matches!(&r.step,StarStep::Result(text) if text.contains(expected)))
    }));
}

#[test]
fn confirmation_checks_the_remaining_limit_sender_and_post_before_one_charge() {
    let (mut app, log) = setup(15., true);
    let id = open(&mut app, POST);
    let review = app
        .client
        .snapshot_ref()
        .star_reactions
        .review
        .as_ref()
        .expect("review");
    let StarStep::Choose(options) = &review.step else {
        panic!("options")
    };
    assert_eq!(review.preview, "Report");
    assert_eq!(options.remaining(), 10);
    assert_eq!(options.preferred, Some(StarSender::Anonymous));
    assert_eq!(options.channels.len(), 1);
    assert_eq!(options.channels[0].id, AUTHOR);
    act(&mut app, send(id, 11, StarSender::Anonymous));
    act(&mut app, send(id, 2, StarSender::Channel(602)));
    act(&mut app, send(id, 2, StarSender::Channel(999)));
    let now = || Duration::from_millis(cranpose_services::unix_time_ms()).as_secs();
    let before = now();
    let action = send(id, 10, StarSender::Channel(AUTHOR));
    act(&mut app, action);
    act(&mut app, action);
    completed(&mut app, "Stars sent");
    act(&mut app, action);
    app.client.tick();
    let calls = log.lock().expect("calls");
    assert_eq!(calls.send.len(), 1);
    let wire = &calls.send[0];
    assert_eq!((wire.msg_id, wire.count), (POST, 10));
    assert!(matches!(&wire.peer,enums::InputPeer::Channel(c) if c.channel_id==913));
    assert!(
        matches!(&wire.private,Some(enums::PaidReactionPrivacy::Peer(p)) if matches!(&p.peer,enums::InputPeer::Channel(channel) if channel.channel_id==AUTHOR))
    );
    let stamp = u64::from_le_bytes(wire.random_id.to_le_bytes()) >> 32;
    assert!((before..=now()).contains(&stamp));
}

#[test]
fn a_visibility_edit_requires_a_prior_contribution_and_never_charges() {
    let (mut app, log) = setup(99., true);
    let empty = open(&mut app, POST - 1);
    act(&mut app, StarAction::Visibility(empty, StarSender::Account));
    let id = open(&mut app, POST);
    act(&mut app, StarAction::Visibility(id, StarSender::Anonymous));
    completed(&mut app, "Visibility updated");
    let calls = log.lock().expect("calls");
    assert!(calls.send.is_empty());
    assert_eq!(calls.visibility.len(), 1);
    assert_eq!(calls.visibility[0].msg_id, POST);
    assert!(matches!(
        &calls.visibility[0].private,
        enums::PaidReactionPrivacy::Anonymous(_)
    ));
}

#[test]
fn stale_and_closed_reviews_do_not_authorize_a_payment() {
    let (mut app, log) = setup(20., true);
    let first = open(&mut app, POST);
    act(&mut app, StarAction::Close(first));
    let next = open(&mut app, POST);
    act(&mut app, send(first, 1, StarSender::Account));
    app.client.dispatch(ClientCommand::OpenChat(None));
    act(&mut app, send(next, 1, StarSender::Account));
    app.client.tick();
    assert!(app.client.snapshot_ref().star_reactions.review.is_none());
    assert!(log.lock().expect("calls").send.is_empty());
}

#[test]
fn a_changed_total_cannot_spend_a_previous_approval() {
    let (mut app, log) = setup(20., true);
    let id = open(&mut app, POST);
    let mut total = star_reactions(19);
    total.top_reactors.as_mut().expect("leaders")[1].count = 7;
    let update = types::UpdateMessageReactions {
        peer: enums::Peer::Channel(types::PeerChannel { channel_id: 913 }),
        msg_id: POST,
        top_msg_id: None,
        saved_peer_id: None,
        reactions: total,
    };
    app.deliver(updates(vec![enums::Update::MessageReactions(Box::new(
        update,
    ))]));
    act(&mut app, send(id, 1, StarSender::Anonymous));
    completed(&mut app, "changed");
    assert!(log.lock().expect("calls").send.is_empty());
}

#[test]
fn disabled_posts_and_missing_limits_never_offer_payment() {
    {
        let (mut app, log) = setup(20., false);
        act(&mut app, StarAction::Open(NEWS, i64::from(POST)));
        assert!(app.client.snapshot_ref().star_reactions.review.is_none());
        assert!(log.lock().expect("calls").send.is_empty());
    }
    let (mut app, log) = setup(0., true);
    let id = open(&mut app, POST);
    act(&mut app, send(id, 1, StarSender::Anonymous));
    completed(&mut app, "limit");
    assert!(log.lock().expect("calls").send.is_empty());
}

#[test]
fn an_insufficient_balance_never_retries_as_a_different_sender() {
    let (mut app, log) = setup(20., true);
    let id = open(&mut app, POST);
    act(&mut app, send(id, 1, StarSender::Account));
    completed(&mut app, "more Stars");
    assert_eq!(log.lock().expect("calls").send.len(), 1);
}
