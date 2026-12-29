//! Account lifetime changes use the signed-in test data center and no real account.
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use crangram_client::{AccountInactivity as State, ClientCommand, InactivityDays};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{
        functions::account::{GetAccountTtl, SetAccountTtl},
        types::AccountDaysTtl,
    },
};

use crate::support::{Reply, SignedIn};

fn period(days: i32) -> InactivityDays {
    InactivityDays::new(days).expect("positive period")
}
fn change(from: i32, to: i32) -> ClientCommand {
    ClientCommand::SetInactivity {
        current: period(from),
        requested: period(to),
    }
}
fn load(app: &mut SignedIn) {
    app.client.dispatch(ClientCommand::LoadInactivity);
    app.client.tick();
}

#[test]
fn only_a_confirmed_new_period_reaches_telegram_and_only_once() {
    let writes = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&writes);
    let mut app = SignedIn::new(move |query| {
        if GetAccountTtl::from_bytes(query).is_ok() {
            return Reply::Result(AccountDaysTtl { days: 365 }.to_bytes());
        }
        if let Ok(set) = SetAccountTtl::from_bytes(query) {
            assert_eq!(set.ttl.days, 180);
            seen.fetch_add(1, Ordering::SeqCst);
            return Reply::Result(true.to_bytes());
        }
        Reply::Silence
    });
    app.client.tick();
    app.client.dispatch(change(365, 90));
    load(&mut app);
    assert_eq!(
        app.client.snapshot_ref().inactivity,
        State::Current(period(365))
    );
    app.client.dispatch(change(365, 365));
    app.client.dispatch(change(90, 120));
    app.client.dispatch(change(365, 180));
    app.client.dispatch(change(365, 180));
    app.client.dispatch(ClientCommand::LoadInactivity);
    app.client.tick();
    assert_eq!(
        app.client.snapshot_ref().inactivity,
        State::Updated(period(180))
    );
    app.client.dispatch(change(365, 90));
    app.client.tick();
    assert_eq!(writes.load(Ordering::SeqCst), 1);
}

#[test]
fn invalid_period_retains_the_confirmed_setting_and_uncertain_writes_require_a_read() {
    let mut app = SignedIn::new(move |query| {
        if GetAccountTtl::from_bytes(query).is_ok() {
            return Reply::Result(AccountDaysTtl { days: 212 }.to_bytes());
        }
        if let Ok(set) = SetAccountTtl::from_bytes(query) {
            return match set.ttl.days {
                5 => Reply::Error(400, "TTL_DAYS_INVALID".into()),
                60 => Reply::Result(false.to_bytes()),
                _ => panic!("a new read is required"),
            };
        }
        Reply::Silence
    });
    app.client.tick();
    load(&mut app);
    app.client.dispatch(change(212, 5));
    app.client.tick();
    assert_eq!(
        app.client.snapshot_ref().inactivity,
        State::InvalidPeriod(period(212))
    );
    app.client.dispatch(change(212, 60));
    app.client.tick();
    assert_eq!(app.client.snapshot_ref().inactivity, State::Unconfirmed);
    app.client.dispatch(change(212, 90));
    load(&mut app);
    assert_eq!(
        app.client.snapshot_ref().inactivity,
        State::Current(period(212))
    );
    assert!(app.client.snapshot_ref().status_banner.is_none());
}

#[test]
fn invalid_server_period_never_enables_save() {
    assert!(InactivityDays::new(-1).is_none());
    assert!(InactivityDays::new(0).is_none());
    let mut app = SignedIn::new(move |query| {
        if GetAccountTtl::from_bytes(query).is_ok() {
            Reply::Result(AccountDaysTtl { days: 0 }.to_bytes())
        } else {
            Reply::Silence
        }
    });
    app.client.tick();
    load(&mut app);
    assert_eq!(app.client.snapshot_ref().inactivity, State::Unavailable);
    app.client.dispatch(change(1, 30));
    app.client.tick();
    assert_eq!(app.client.snapshot_ref().inactivity, State::Unavailable);
}
