//! Telegram Stars subscription pages use a separate cursor even though the result type is shared.
use crangram_client::{
    ClientCommand, SearchPhase, StarsBalance, StarsPage, SubscriptionAction, SubscriptionIntent,
    SubscriptionPhase, SubscriptionStatus,
};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{
        enums,
        functions::payments::{
            ChangeStarsSubscription, FulfillStarsSubscription, GetStarsSubscriptions,
        },
        types,
    },
};

use super::support::{Reply, SignedIn};

fn subscription(id: &str, period: i32) -> types::StarsSubscription {
    types::StarsSubscription {
        id: id.into(),
        peer: enums::Peer::User(types::PeerUser { user_id: 17 }),
        until_date: 1_900_000_000,
        pricing: types::StarsSubscriptionPricing {
            amount: 123,
            period,
        },
        title: Some("Updates".into()),
        photo: None,
        invoice_slug: None,
        chat_invite_hash: None,
        canceled: false,
        bot_canceled: false,
        missing_balance: false,
        can_refulfill: false,
    }
}

fn response(rows: Vec<types::StarsSubscription>, next: Option<&str>) -> Reply {
    Reply::Result(
        types::payments::StarsStatus {
            subscriptions: Some(rows),
            subscriptions_next_offset: next.map(str::to_owned),
            subscriptions_missing_balance: None,
            balance: enums::StarsAmount::StarsAmount(types::StarsAmount {
                amount: 25,
                nanos: 0,
            }),
            next_offset: Some("unrelated transactions".into()),
            history: None,
            users: vec![],
            chats: vec![],
        }
        .to_bytes(),
    )
}

fn load(app: &mut SignedIn, page: StarsPage, phase: SearchPhase) {
    app.client
        .dispatch(ClientCommand::LoadStarsSubscriptions(page));
    app.client
        .dispatch(ClientCommand::LoadStarsSubscriptions(page));
    app.client.tick();
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .self_extended_profile
            .stars_subscriptions
            .phase
            == phase
    }));
}

#[test]
fn subscription_pages_do_not_reveal_the_balance_or_reuse_the_transaction_cursor() {
    let mut stopped = subscription("monthly", 2_592_000);
    stopped.bot_canceled = true;
    let mut low = subscription("weekly", 604_800);
    low.missing_balance = true;
    let mut replies = [
        (
            "",
            response(
                vec![subscription("monthly", 2_592_000)],
                Some("subscription page"),
            ),
        ),
        (
            "subscription page",
            response(vec![subscription("invalid", 0)], Some("bad")),
        ),
        ("subscription page", response(vec![stopped, low], None)),
        ("", response(vec![subscription("invalid", 0)], None)),
        ("", response(vec![subscription("new", 3600)], None)),
    ]
    .into_iter();
    let mut app = SignedIn::new(move |query| {
        let Ok(req) = GetStarsSubscriptions::from_bytes(query) else {
            return Reply::Silence;
        };
        let (cursor, result) = replies.next().expect("extra subscription request");
        assert_eq!(req.offset, cursor);
        assert!(!req.missing_balance);
        assert!(matches!(req.peer, enums::InputPeer::Self_(_)));
        result
    });
    assert!(app.tick_until(|c| c.snapshot_ref().connection.can_submit_message()));
    load(&mut app, StarsPage::Latest, SearchPhase::Ready);
    load(&mut app, StarsPage::Older, SearchPhase::Failed);
    let first = &app
        .client
        .snapshot_ref()
        .self_extended_profile
        .stars_subscriptions;
    assert_eq!(first.entries.len(), 1);
    assert_eq!(first.entries[0].status, SubscriptionStatus::Renewing);
    assert_eq!(first.entries[0].amount.to_string(), "123 Stars");
    load(&mut app, StarsPage::Older, SearchPhase::Ready);
    let profile = &app.client.snapshot_ref().self_extended_profile;
    let list = &profile.stars_subscriptions;
    assert_eq!(profile.stars_balance, StarsBalance::Hidden);
    assert_eq!(list.entries.len(), 2);
    assert_eq!(list.entries[0].status, SubscriptionStatus::CanceledByBot);
    assert_eq!(
        list.entries[1].status,
        SubscriptionStatus::InsufficientBalance
    );
    assert!(list.next_offset.is_none());
    load(&mut app, StarsPage::Latest, SearchPhase::Failed);
    assert_eq!(
        app.client
            .snapshot_ref()
            .self_extended_profile
            .stars_subscriptions
            .entries
            .len(),
        2,
        "a failed refresh must retain the visible subscriptions"
    );
    load(&mut app, StarsPage::Latest, SearchPhase::Ready);
    let list = &app
        .client
        .snapshot_ref()
        .self_extended_profile
        .stars_subscriptions;
    assert_eq!(list.entries.len(), 1);
    assert_eq!(list.entries[0].id, "new");
    app.client.dispatch(ClientCommand::StartAddAccount);
    app.client.tick();
    assert!(
        app.client
            .snapshot_ref()
            .self_extended_profile
            .stars_subscriptions
            .entries
            .is_empty()
    );
}

fn review(app: &mut SignedIn, action: SubscriptionAction) -> i64 {
    let entry = &app
        .client
        .snapshot_ref()
        .self_extended_profile
        .stars_subscriptions
        .entries[0];
    let request = SubscriptionIntent::Review {
        id: entry.id.clone(),
        revision: entry.revision,
        action,
    };
    manage(app, request);
    let current = app
        .client
        .snapshot_ref()
        .self_extended_profile
        .subscription_review
        .as_ref()
        .expect("review");
    assert_eq!(current.action, action);
    assert_eq!(current.phase, SubscriptionPhase::Review);
    current.key
}

fn manage(app: &mut SignedIn, intent: SubscriptionIntent) {
    app.client
        .dispatch(ClientCommand::ManageSubscription(intent));
    app.client.tick();
}

#[test]
fn a_renewal_change_requires_fresh_terms_and_refreshes_after_telegram_accepts() {
    use SubscriptionIntent::{Cancel, Confirm};
    let mut stopped = false;
    let mut app = SignedIn::new(move |query| {
        if GetStarsSubscriptions::from_bytes(query).is_ok() {
            let mut row = subscription("monthly", 2_592_000);
            row.canceled = stopped;
            row.until_date = i32::MAX;
            return response(vec![row], None);
        }
        if let Ok(req) = ChangeStarsSubscription::from_bytes(query) {
            assert!(matches!(req.peer, enums::InputPeer::Self_(_)));
            assert_eq!(req.subscription_id, "monthly");
            assert_eq!(req.canceled, Some(!stopped));
            stopped = !stopped;
            return Reply::Result(true.to_bytes());
        }
        Reply::Silence
    });
    load(&mut app, StarsPage::Latest, SearchPhase::Ready);
    let stale = review(&mut app, SubscriptionAction::Stop);
    manage(&mut app, Cancel(stale));
    let previous = review(&mut app, SubscriptionAction::Stop);
    load(&mut app, StarsPage::Latest, SearchPhase::Ready);
    for (action, expected) in [
        (SubscriptionAction::Stop, SubscriptionStatus::Canceled),
        (SubscriptionAction::Resume, SubscriptionStatus::Renewing),
    ] {
        let key = review(&mut app, action);
        for old in [stale, previous] {
            manage(&mut app, Confirm(old));
            assert_eq!(
                app.client
                    .snapshot_ref()
                    .self_extended_profile
                    .subscription_review
                    .as_ref()
                    .expect("unchanged")
                    .key,
                key
            );
        }
        manage(&mut app, Confirm(key));
        manage(&mut app, Confirm(key));
        assert!(app.tick_until(|c| {
            let p = &c.snapshot_ref().self_extended_profile;
            p.subscription_review.is_none()
                && p.stars_subscriptions.phase == SearchPhase::Ready
                && p.stars_subscriptions.entries[0].status == expected
        }));
    }
}

#[test]
fn a_cancelled_channel_can_still_be_rejoined_without_restarting_renewal() {
    let mut active = false;
    let mut app = SignedIn::new(move |body| {
        if GetStarsSubscriptions::from_bytes(body).is_ok() {
            let mut row = subscription("library", 2_592_000);
            row.canceled = true;
            row.can_refulfill = !active;
            row.peer = enums::Peer::Channel(types::PeerChannel { channel_id: 71 });
            row.until_date = i32::MAX;
            return response(vec![row], None);
        }
        assert!(ChangeStarsSubscription::from_bytes(body).is_err());
        if let Ok(req) = FulfillStarsSubscription::from_bytes(body) {
            assert!(matches!(req.peer, enums::InputPeer::Self_(_)));
            assert_eq!(req.subscription_id, "library");
            assert!(!active);
            active = true;
            return Reply::Result(true.to_bytes());
        }
        Reply::Silence
    });
    load(&mut app, StarsPage::Latest, SearchPhase::Ready);
    let key = review(&mut app, SubscriptionAction::Rejoin);
    manage(&mut app, SubscriptionIntent::Confirm(key));
    assert!(app.tick_until(|c| {
        let row = &c
            .snapshot_ref()
            .self_extended_profile
            .stars_subscriptions
            .entries[0];
        !row.can_rejoin && row.status == SubscriptionStatus::Canceled
    }));
}

#[test]
fn a_refused_change_keeps_the_previous_terms_and_cannot_replay() {
    for failure in [
        Reply::Result(false.to_bytes()),
        Reply::Disconnect,
        Reply::Error(400, "SUBSCRIPTION_NOT_FOUND".into()),
    ] {
        let mut failure = Some(failure);
        let mut app = SignedIn::new(move |query| {
            if GetStarsSubscriptions::from_bytes(query).is_ok() {
                let mut row = subscription("weekly", 604_800);
                row.until_date = i32::MAX;
                return response(vec![row], None);
            }
            if ChangeStarsSubscription::from_bytes(query).is_ok() {
                return failure.take().expect("one submission");
            }
            Reply::Silence
        });
        load(&mut app, StarsPage::Latest, SearchPhase::Ready);
        let key = review(&mut app, SubscriptionAction::Stop);
        manage(&mut app, SubscriptionIntent::Confirm(key));
        assert!(app.tick_until(|c| {
            c.snapshot_ref()
                .self_extended_profile
                .subscription_review
                .as_ref()
                .is_some_and(|r| r.phase == SubscriptionPhase::Unconfirmed)
        }));
        manage(&mut app, SubscriptionIntent::Confirm(key));
        assert_eq!(
            app.client
                .snapshot_ref()
                .self_extended_profile
                .stars_subscriptions
                .entries[0]
                .status,
            SubscriptionStatus::Renewing
        );
    }
}

#[test]
fn expired_memberships_and_bot_cancellations_cannot_be_reactivated() {
    let mut app = SignedIn::new(|body| {
        if GetStarsSubscriptions::from_bytes(body).is_ok() {
            let mut expired = subscription("expired", 604_800);
            expired.canceled = true;
            expired.until_date = 1;
            let mut locked = subscription("locked", 604_800);
            locked.bot_canceled = true;
            locked.until_date = i32::MAX;
            return response(vec![expired, locked], None);
        }
        assert!(ChangeStarsSubscription::from_bytes(body).is_err());
        assert!(FulfillStarsSubscription::from_bytes(body).is_err());
        Reply::Silence
    });
    load(&mut app, StarsPage::Latest, SearchPhase::Ready);
    for index in [0, 1] {
        for action in [
            SubscriptionAction::Stop,
            SubscriptionAction::Resume,
            SubscriptionAction::Rejoin,
        ] {
            let row = &app
                .client
                .snapshot_ref()
                .self_extended_profile
                .stars_subscriptions
                .entries[index];
            let intent = SubscriptionIntent::Review {
                id: row.id.clone(),
                revision: row.revision,
                action,
            };
            manage(&mut app, intent);
            assert!(
                app.client
                    .snapshot_ref()
                    .self_extended_profile
                    .subscription_review
                    .is_none()
            );
        }
    }
}
