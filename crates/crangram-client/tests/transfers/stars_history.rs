//! Read-only Stars history through the public client commands.

use crangram_client::{ClientCommand, SearchPhase, StarTransferStatus, StarsBalance, StarsPage};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{enums, functions::payments::GetStarsTransactions, types},
};

use super::support::{Reply, SignedIn};

fn stars(amount: i64, nanos: i32) -> enums::StarsAmount {
    enums::StarsAmount::StarsAmount(types::StarsAmount { amount, nanos })
}

fn item(refund: bool, pending: bool) -> types::StarsTransaction {
    types::StarsTransaction {
        refund,
        pending,
        failed: false,
        gift: false,
        reaction: false,
        stargift_upgrade: false,
        business_transfer: false,
        stargift_resale: false,
        posts_search: false,
        stargift_prepaid_upgrade: false,
        stargift_drop_original_details: false,
        phonegroup_message: false,
        stargift_auction_bid: false,
        offer: false,
        id: "order".into(),
        amount: stars(0, if refund { 5 } else { -5 }),
        date: 1_710_000_123,
        peer: enums::StarsTransactionPeer::AppStore(types::StarsTransactionPeerAppStore),
        title: Some("A book".into()),
        description: None,
        photo: None,
        transaction_date: None,
        transaction_url: None,
        bot_payload: None,
        msg_id: None,
        extended_media: None,
        subscription_period: None,
        giveaway_post_id: None,
        stargift: None,
        floodskip_number: None,
        starref_commission_permille: None,
        starref_peer: None,
        starref_amount: None,
        paid_messages: None,
        premium_gift_months: None,
        ads_proceeds_from_date: None,
        ads_proceeds_to_date: None,
    }
}

fn page(history: Vec<types::StarsTransaction>, cursor: Option<&str>) -> Reply {
    Reply::Result(
        types::payments::StarsStatus {
            balance: stars(999, 0),
            subscriptions: None,
            subscriptions_next_offset: None,
            subscriptions_missing_balance: None,
            history: Some(history),
            next_offset: cursor.map(str::to_owned),
            chats: vec![],
            users: vec![],
        }
        .to_bytes(),
    )
}

fn request(app: &mut SignedIn, which: StarsPage, expected: SearchPhase) {
    app.client.dispatch(ClientCommand::LoadStarsHistory(which));
    app.client.dispatch(ClientCommand::LoadStarsHistory(which));
    app.client.tick();
    assert!(
        app.tick_until(|c| c.snapshot_ref().self_extended_profile.stars_history.phase == expected)
    );
}

#[test]
fn transactions_follow_the_server_cursor_and_keep_refunds_separate_after_a_retry() {
    let mut replies = [
        ("", page(vec![item(false, true)], Some("server token/+"))),
        (
            "server token/+",
            Reply::Error(400, "HISTORY_UNAVAILABLE".into()),
        ),
        (
            "server token/+",
            page(vec![item(false, false), item(true, false)], None),
        ),
    ]
    .into_iter();
    let mut app = SignedIn::new(move |query| {
        let Ok(r) = GetStarsTransactions::from_bytes(query) else {
            return Reply::Silence;
        };
        let (cursor, reply) = replies.next().expect("unexpected extra history request");
        assert!(matches!(r.peer, enums::InputPeer::Self_(_)));
        assert!(!r.ton && !r.inbound && !r.outbound && !r.ascending);
        assert!(r.subscription_id.is_none() && r.limit > 0);
        assert_eq!(r.offset, cursor);
        reply
    });
    assert!(app.tick_until(|c| c.snapshot_ref().connection.can_submit_message()));
    request(&mut app, StarsPage::Latest, SearchPhase::Ready);
    let account = &app.client.snapshot_ref().self_extended_profile;
    assert_eq!(account.stars_balance, StarsBalance::Hidden);
    assert_eq!(
        account.stars_history.entries[0].status,
        StarTransferStatus::Pending
    );
    let banner = app.client.snapshot_ref().status_banner.clone();
    request(&mut app, StarsPage::Older, SearchPhase::Failed);
    assert_eq!(app.client.snapshot_ref().status_banner, banner);
    assert_eq!(
        app.client
            .snapshot_ref()
            .self_extended_profile
            .stars_history
            .entries
            .len(),
        1
    );
    request(&mut app, StarsPage::Older, SearchPhase::Ready);
    let history = &app
        .client
        .snapshot_ref()
        .self_extended_profile
        .stars_history;
    assert_eq!(history.entries.len(), 2);
    assert_eq!(history.entries[0].status, StarTransferStatus::Complete);
    assert_eq!(history.entries[0].source, "App Store");
    assert_eq!(history.entries[0].amount.to_string(), "-0.000000005 Stars");
    assert!(history.entries[1].refund);
    assert_eq!(history.entries[1].amount.to_string(), "0.000000005 Stars");
    assert!(history.next_offset.is_none());
    request(&mut app, StarsPage::Older, SearchPhase::Ready);
    app.client.dispatch(ClientCommand::StartAddAccount);
    app.client.tick();
    assert!(
        app.client
            .snapshot_ref()
            .self_extended_profile
            .stars_history
            .entries
            .is_empty()
    );
}

#[test]
fn an_invalid_page_does_not_replace_the_previous_entries_or_advance_the_cursor() {
    let mut invalid = item(true, false);
    invalid.amount = enums::StarsAmount::StarsTonAmount(types::StarsTonAmount { amount: 49 });
    let mut replies = [
        page(vec![item(false, true)], Some("one")),
        page(vec![item(false, false), invalid], Some("two")),
        page(vec![], Some("one")),
        page(vec![], None),
    ]
    .into_iter();
    let mut app = SignedIn::new(move |query| {
        if GetStarsTransactions::from_bytes(query).is_err() {
            return Reply::Silence;
        }
        replies.next().expect("unplanned request")
    });
    assert!(app.tick_until(|c| c.snapshot_ref().connection.can_submit_message()));
    request(&mut app, StarsPage::Latest, SearchPhase::Ready);
    for _ in 0..2 {
        request(&mut app, StarsPage::Older, SearchPhase::Failed);
        let history = &app
            .client
            .snapshot_ref()
            .self_extended_profile
            .stars_history;
        assert_eq!(history.next_offset.as_deref(), Some("one"));
        assert_eq!(history.entries[0].status, StarTransferStatus::Pending);
    }
    request(&mut app, StarsPage::Latest, SearchPhase::Ready);
    let history = &app
        .client
        .snapshot_ref()
        .self_extended_profile
        .stars_history;
    assert!(history.entries.is_empty());
    assert!(history.next_offset.is_none());
}
