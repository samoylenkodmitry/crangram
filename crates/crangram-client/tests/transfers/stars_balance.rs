//! Public account requests and asynchronous Telegram Stars updates.
use crangram_client::{ClientCommand, StarsBalance};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{enums, functions::payments::GetStarsStatus, types},
};

use super::support::{Reply, SignedIn};

fn stars(amount: i64, nanos: i32) -> enums::StarsAmount {
    enums::StarsAmount::StarsAmount(types::StarsAmount { amount, nanos })
}

fn status(balance: enums::StarsAmount) -> Vec<u8> {
    types::payments::StarsStatus {
        balance,
        subscriptions: None,
        subscriptions_next_offset: None,
        subscriptions_missing_balance: None,
        history: None,
        next_offset: None,
        chats: vec![],
        users: vec![],
    }
    .to_bytes()
}

fn push(balance: enums::StarsAmount) -> Vec<u8> {
    types::UpdateShort {
        update: enums::Update::StarsBalance(types::UpdateStarsBalance { balance }),
        date: cranpose_services::unix_time_secs() as i32,
    }
    .to_bytes()
}

fn balance(app: &SignedIn) -> StarsBalance {
    app.client
        .snapshot_ref()
        .self_extended_profile
        .stars_balance
}

fn load(app: &mut SignedIn) {
    app.client.dispatch(ClientCommand::LoadStarsBalance);
    app.client.tick();
}

fn expect_value(app: &mut SignedIn, expected: &str) {
    assert!(app.tick_until(|c| matches!(
        c.snapshot_ref().self_extended_profile.stars_balance,
        StarsBalance::Available(_)
    )));
    let StarsBalance::Available(amount) = balance(app) else {
        panic!("missing Stars")
    };
    assert_eq!(amount.to_string(), expected);
}

#[test]
fn only_an_explicit_request_loads_the_current_account_and_a_switch_clears_it() {
    let mut requested = false;
    let mut app = SignedIn::new(move |query| {
        let Ok(request) = GetStarsStatus::from_bytes(query) else {
            return Reply::Silence;
        };
        assert!(matches!(request.peer, enums::InputPeer::Self_(_)));
        assert!(!request.ton);
        assert!(!std::mem::replace(&mut requested, true));
        Reply::Result(status(stars(42, 1)))
    });
    assert!(app.tick_until(|c| c.snapshot_ref().connection.can_submit_message()));
    app.deliver(push(stars(20, 0)));
    assert_eq!(balance(&app), StarsBalance::Hidden);
    app.client.dispatch(ClientCommand::LoadStarsBalance);
    load(&mut app);
    expect_value(&mut app, "42.000000001 Stars");
    app.deliver(push(stars(1, 0)));
    expect_value(&mut app, "1 Star");
    app.deliver(push(stars(0, -500_000_000)));
    expect_value(&mut app, "-0.5 Stars");
    app.client.dispatch(ClientCommand::StartAddAccount);
    app.client.tick();
    assert_eq!(balance(&app), StarsBalance::Hidden);
}

#[test]
fn push_wins_over_an_older_response_and_other_currency_updates_are_ignored() {
    let mut app = SignedIn::new(|query| {
        if GetStarsStatus::from_bytes(query).is_ok() {
            return Reply::UpdateAndResult(push(stars(7, 500_000_000)), status(stars(30, 0)));
        }
        Reply::Silence
    });
    assert!(app.tick_until(|c| c.snapshot_ref().connection.can_submit_message()));
    load(&mut app);
    expect_value(&mut app, "7.5 Stars");
    app.deliver(push(enums::StarsAmount::StarsTonAmount(
        types::StarsTonAmount { amount: 3 },
    )));
    expect_value(&mut app, "7.5 Stars");
}

#[test]
fn errors_and_unsupported_amounts_never_display_a_zero_balance_and_allow_retry() {
    let mut responses = [
        Reply::Error(400, "BALANCE_UNAVAILABLE".into()),
        Reply::Result(Vec::new()),
        Reply::Result(status(stars(10, 1_000_000_000))),
        Reply::Result(status(enums::StarsAmount::StarsTonAmount(
            types::StarsTonAmount { amount: 3 },
        ))),
        Reply::Result(status(stars(0, 0))),
    ]
    .into_iter();
    let mut app = SignedIn::new(move |query| {
        if GetStarsStatus::from_bytes(query).is_ok() {
            return responses.next().expect("unexpected request");
        }
        Reply::Silence
    });
    assert!(app.tick_until(|c| c.snapshot_ref().connection.can_submit_message()));
    for _ in 0..4 {
        load(&mut app);
        assert!(
            app.tick_until(|c| c.snapshot_ref().self_extended_profile.stars_balance
                == StarsBalance::Unavailable)
        );
    }
    load(&mut app);
    expect_value(&mut app, "0 Stars");
}

#[test]
fn disconnect_releases_the_balance_request() {
    let mut app = SignedIn::new(|query| {
        if GetStarsStatus::from_bytes(query).is_ok() {
            return Reply::Disconnect;
        }
        Reply::Silence
    });
    assert!(app.tick_until(|c| c.snapshot_ref().connection.can_submit_message()));
    load(&mut app);
    assert!(app.tick_until(
        |c| c.snapshot_ref().self_extended_profile.stars_balance == StarsBalance::Unavailable
    ));
}
