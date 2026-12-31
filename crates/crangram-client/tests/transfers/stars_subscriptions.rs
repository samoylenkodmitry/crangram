//! Telegram Stars subscription pages use a separate cursor even though the result type is shared.
use crangram_client::{ClientCommand, SearchPhase, StarsBalance, StarsPage, SubscriptionStatus};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{enums, functions::payments::GetStarsSubscriptions, types},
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
