//! Account-specific private chat permissions through the public client and in-memory server.
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use crangram_client::{
    ClientCommand, ContactPolicy, LinkPreview, SendDeliveryMode, client::DispatchFeedback,
};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{
        enums,
        functions::{
            messages::{ForwardMessages, GetHistory, SendMessage},
            users::GetFullUser,
        },
        types,
    },
};

use super::{
    extended_profile::{other_user, sample_user_full},
    support::{CHAT, Reply, SignedIn, history},
};

fn recipient(price: Option<i64>, premium: bool) -> enums::User {
    let mut u = other_user(77, 7700);
    if let enums::User::User(user) = &mut u {
        user.contact = false;
        user.mutual_contact = false;
        user.send_paid_messages_stars = price;
        user.contact_require_premium = premium;
    }
    u
}

fn page(user: enums::User) -> Reply {
    let item = enums::MessageMedia::Empty(types::MessageMediaEmpty {});
    let mut result =
        types::messages::Messages::from_bytes(&history(&[(7, item)])).expect("history");
    result.users.push(user);
    Reply::Result(result.to_bytes())
}

fn full(id: i64, user: enums::User, price: Option<i64>, premium: bool) -> Reply {
    let mut profile = sample_user_full(id, None, None, None, None, 0);
    profile.send_paid_messages_stars = price;
    profile.contact_require_premium = premium;
    Reply::Result(
        types::users::UserFull {
            full_user: profile,
            users: vec![user],
            chats: vec![],
        }
        .to_bytes(),
    )
}

fn text() -> ClientCommand {
    ClientCommand::SendText {
        chat: CHAT,
        text: "keep draft".into(),
        entities: vec![],
        reply_to_id: None,
        quote: None,
        preview: LinkPreview::Automatic,
        delivery_mode: SendDeliveryMode::Normal,
    }
}

#[test]
fn private_price_blocks_send_and_forward_until_explicit_waiver() {
    let requests = Arc::new(AtomicUsize::new(0));
    let lookups = Arc::clone(&requests);
    let messages = Arc::new(AtomicUsize::new(0));
    let sends = Arc::clone(&messages);
    let mut app = SignedIn::new(move |q| {
        if GetHistory::from_bytes(q).is_ok() {
            return page(recipient(Some(20), false));
        }
        if let Ok(req) = GetFullUser::from_bytes(q) {
            assert!(
                matches!(req.id, enums::InputUser::InputUser(u) if u.user_id == 77 && u.access_hash == 7700)
            );
            let price = if lookups.fetch_add(1, Ordering::SeqCst) == 0 {
                17
            } else {
                0
            };
            return full(77, recipient(Some(17), false), Some(price), false);
        }
        if let Ok(req) = SendMessage::from_bytes(q) {
            assert!(req.allow_paid_stars.is_none());
            sends.fetch_add(1, Ordering::SeqCst);
        }
        assert!(ForwardMessages::from_bytes(q).is_err());
        Reply::Silence
    });
    assert!(app.tick_until(|c| c.snapshot_ref().active_contact_policy == ContactPolicy::Stars(17)));
    assert_eq!(
        app.client.dispatch_with_feedback(text()),
        DispatchFeedback::KeepDraft
    );
    assert_eq!(
        app.client.dispatch_with_feedback(ClientCommand::SendDice {
            chat: CHAT,
            emoticon: "🎲".into(),
            reply_to_id: None,
        }),
        DispatchFeedback::KeepDraft
    );
    app.client.dispatch(ClientCommand::ForwardMessage {
        source: CHAT,
        message_id: 7,
        destination: CHAT,
    });
    app.client.tick();
    assert_eq!(requests.load(Ordering::SeqCst), 1);
    assert_eq!(messages.load(Ordering::SeqCst), 0);
    app.client
        .dispatch(ClientCommand::RefreshContactPolicy(CHAT));
    assert!(app.tick_until(|c| c.snapshot_ref().active_contact_policy == ContactPolicy::Exempt));
    assert_eq!(requests.load(Ordering::SeqCst), 2);
    assert_eq!(
        app.client.dispatch_with_feedback(text()),
        DispatchFeedback::Handled
    );
    assert!(app.tick_until(|_| messages.load(Ordering::SeqCst) == 1));
}

#[test]
fn failed_or_mismatched_private_lookup_retries_without_sending_or_repeating() {
    let mut lookups = 0;
    let mut app = SignedIn::new(move |q| {
        if GetHistory::from_bytes(q).is_ok() {
            return page(recipient(None, true));
        }
        if GetFullUser::from_bytes(q).is_ok() {
            lookups += 1;
            return match lookups {
                1 => Reply::Error(400, "USER_ID_INVALID".into()),
                2 => full(88, recipient(None, true), None, false),
                3 => full(77, recipient(None, true), None, true),
                4 => full(77, recipient(None, true), None, false),
                _ => panic!("duplicate request"),
            };
        }
        assert!(SendMessage::from_bytes(q).is_err());
        Reply::Silence
    });
    assert!(
        app.tick_until(|c| c.snapshot_ref().active_contact_policy == ContactPolicy::Unavailable)
    );
    assert!(app.client.snapshot_ref().status_banner.is_none());
    for policy in [
        ContactPolicy::Unavailable,
        ContactPolicy::Premium,
        ContactPolicy::Free,
    ] {
        app.client
            .dispatch(ClientCommand::RefreshContactPolicy(CHAT));
        app.client
            .dispatch(ClientCommand::RefreshContactPolicy(CHAT));
        assert_eq!(
            app.client.dispatch_with_feedback(text()),
            DispatchFeedback::KeepDraft
        );
        app.client.tick();
        assert!(
            app.tick_until(|c| c.snapshot_ref().active_contact_policy == policy),
            "{policy:?}"
        );
        if !policy.can_send() {
            assert_eq!(
                app.client.dispatch_with_feedback(text()),
                DispatchFeedback::KeepDraft
            );
        }
    }
}

#[test]
fn ordinary_private_history_does_not_fetch_a_full_profile() {
    let mut app = SignedIn::new(move |q| {
        if GetHistory::from_bytes(q).is_ok() {
            return page(recipient(None, false));
        }
        assert!(GetFullUser::from_bytes(q).is_err());
        Reply::Silence
    });
    assert!(app.tick_until(|c| !c.snapshot_ref().active_messages.is_empty()));
    app.client.tick();
    assert_eq!(
        app.client.snapshot_ref().active_contact_policy,
        ContactPolicy::Free
    );
}

#[test]
fn a_new_price_during_lookup_invalidates_the_old_waiver() {
    let mut lookups = 0;
    let mut app = SignedIn::new(move |q| {
        if GetHistory::from_bytes(q).is_ok() {
            return page(recipient(Some(5), false));
        }
        if GetFullUser::from_bytes(q).is_ok() {
            lookups += 1;
            if lookups == 1 {
                let update = types::Updates {
                    updates: vec![],
                    users: vec![recipient(Some(23), false)],
                    chats: vec![],
                    date: 1,
                    seq: 0,
                };
                let Reply::Result(old) = full(77, recipient(Some(5), false), Some(0), false) else {
                    unreachable!()
                };
                return Reply::UpdateAndResult(update.to_bytes(), old);
            }
            assert_eq!(lookups, 2);
            return full(77, recipient(Some(23), false), Some(23), false);
        }
        Reply::Silence
    });
    assert!(app.tick_until(|c| matches!(
        c.snapshot_ref().active_contact_policy,
        ContactPolicy::Stars(_) | ContactPolicy::Exempt
    )));
    assert_eq!(
        app.client.snapshot_ref().active_contact_policy,
        ContactPolicy::Stars(23)
    );
    assert_eq!(
        app.client.dispatch_with_feedback(text()),
        DispatchFeedback::KeepDraft
    );
}

#[test]
fn paid_private_text_needs_fresh_consent_after_a_reprice_and_never_replays() {
    let calls = Arc::new(AtomicUsize::new(0));
    let sends = Arc::clone(&calls);
    let mut prices = [17, 24].into_iter();
    let mut app = SignedIn::new(move |data| {
        if GetHistory::from_bytes(data).is_ok() {
            return page(recipient(Some(20), false));
        }
        if GetFullUser::from_bytes(data).is_ok() {
            let amount = prices.next().expect("no repeated lookup");
            return full(77, recipient(Some(amount), false), Some(amount), false);
        }
        if let Ok(req) = SendMessage::from_bytes(data) {
            let attempt = sends.fetch_add(1, Ordering::SeqCst);
            assert!(matches!(req.peer,enums::InputPeer::User(user) if user.user_id == 77));
            assert_eq!(req.message, "hello");
            assert_eq!(req.entities.as_ref().map(Vec::len), Some(1));
            assert!(!req.clear_draft && req.schedule_date.is_none());
            if attempt == 0 {
                assert_eq!(req.allow_paid_stars, Some(17));
                return Reply::Error(403, "ALLOW_PAYMENT_REQUIRED_24".into());
            }
            assert_eq!(attempt, 1, "no duplicate send");
            assert_eq!(req.allow_paid_stars, Some(24));
            return Reply::Result(
                enums::Updates::UpdateShortSentMessage(Box::new(types::UpdateShortSentMessage {
                    out: true,
                    id: 78,
                    pts: 11,
                    pts_count: 1,
                    date: 1_700_000_050,
                    media: None,
                    entities: None,
                    ttl_period: None,
                }))
                .to_bytes(),
            );
        }
        Reply::Silence
    });
    let send = |quote| ClientCommand::ConfirmPrivateText {
        quote,
        text: "**hello**".into(),
    };
    assert!(app.tick_until(|c| c.snapshot_ref().private_text.quote.is_some()));
    let original = app
        .client
        .snapshot_ref()
        .private_text
        .quote
        .expect("first price");
    assert_eq!(original.stars.get(), 17);
    assert_eq!(
        app.client.dispatch_with_feedback(text()),
        DispatchFeedback::KeepDraft
    );
    let mut wrong = original;
    wrong.recipient = crangram_client::ChatId::User(78);
    assert_eq!(
        app.client.dispatch_with_feedback(send(wrong)),
        DispatchFeedback::KeepDraft
    );
    assert_eq!(
        app.client.dispatch_with_feedback(send(original)),
        DispatchFeedback::Handled
    );
    assert_eq!(
        app.client.dispatch_with_feedback(send(original)),
        DispatchFeedback::KeepDraft
    );
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .private_text
            .quote
            .is_some_and(|q| q.stars.get() == 24)
    }));
    let revised = app
        .client
        .snapshot_ref()
        .private_text
        .quote
        .expect("new price");
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert_eq!(
        app.client.dispatch_with_feedback(send(original)),
        DispatchFeedback::KeepDraft
    );
    assert_eq!(
        app.client.dispatch_with_feedback(send(revised)),
        DispatchFeedback::Handled
    );
    assert!(app.tick_until(|c| c.snapshot_ref().private_text.delivered == Some(revised.revision)));
    assert!(
        app.client
            .snapshot_ref()
            .active_messages
            .iter()
            .any(|m| m.id == 78 && m.outgoing && m.text == "hello")
    );
    assert_eq!(
        app.client.dispatch_with_feedback(send(revised)),
        DispatchFeedback::KeepDraft
    );
    let next = app
        .client
        .snapshot_ref()
        .private_text
        .quote
        .expect("next message");
    app.client.dispatch(ClientCommand::OpenChat(None));
    app.client.dispatch(ClientCommand::OpenChat(Some(CHAT)));
    assert_eq!(
        app.client.dispatch_with_feedback(send(next)),
        DispatchFeedback::KeepDraft
    );
    app.client.tick();
    assert_eq!(calls.load(Ordering::SeqCst), 2);
}

#[test]
fn insufficient_balance_and_unconfirmed_payment_keep_the_draft_until_a_receipt() {
    let attempts = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&attempts);
    let mut app = SignedIn::new(move |data| {
        if GetHistory::from_bytes(data).is_ok() {
            return page(recipient(Some(12), false));
        }
        if GetFullUser::from_bytes(data).is_ok() {
            return full(77, recipient(Some(12), false), Some(12), false);
        }
        if let Ok(req) = SendMessage::from_bytes(data) {
            assert_eq!(req.allow_paid_stars, Some(12));
            let index = counter.fetch_add(1, Ordering::SeqCst);
            if index == 0 {
                return Reply::Error(400, "BALANCE_TOO_LOW".into());
            }
            assert_eq!(index, 1);
            return Reply::Result(
                types::Updates {
                    updates: vec![enums::Update::MessageId(types::UpdateMessageId {
                        id: 91,
                        random_id: req.random_id.wrapping_add(1),
                    })],
                    users: vec![],
                    chats: vec![],
                    date: 1_700_000_501,
                    seq: 0,
                }
                .to_bytes(),
            );
        }
        Reply::Silence
    });
    assert!(app.tick_until(|c| c.snapshot_ref().private_text.quote.is_some()));
    for (index, expected) in ["enough Stars", "did not confirm"].into_iter().enumerate() {
        let quote = app
            .client
            .snapshot_ref()
            .private_text
            .quote
            .expect("fresh review");
        app.client.dispatch(ClientCommand::ConfirmPrivateText {
            quote,
            text: "Question".into(),
        });
        assert!(app.tick_until(|c| {
            c.snapshot_ref()
                .status_banner
                .as_deref()
                .is_some_and(|v| v.contains(expected))
        }));
        let state = app.client.snapshot_ref().private_text;
        assert!(!state.sending);
        assert!(state.delivered.is_none());
        assert!(state.quote.is_some_and(|new| new != quote));
        assert_eq!(attempts.load(Ordering::SeqCst), index + 1);
    }
}
