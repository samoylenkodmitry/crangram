//! Real TL requests to the in-memory data center. No live business account.
use std::sync::{Arc, Mutex};

use crangram_client::{
    AwaySchedule, BusinessAudience, BusinessReply, BusinessReplyChange as Change, ClientCommand,
    QuickReplyAction, QuickReplyStatus, ReplyTiming, ShortcutId,
};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{
        enums,
        functions::{account, messages, users},
        types,
    },
};

use super::super::{
    extended_profile::{other_user, sample_user_full},
    support::{ACCOUNT, Reply, SignedIn, blobs::lock},
};

#[derive(Default)]
struct Log {
    greetings: Vec<account::UpdateBusinessGreetingMessage>,
    away: Vec<account::UpdateBusinessAwayMessage>,
}

fn open(log: Arc<Mutex<Log>>, accept: bool) -> SignedIn {
    let mut app = SignedIn::new(move |query| {
        if users::GetFullUser::from_bytes(query).is_ok() {
            let mut full = sample_user_full(ACCOUNT, None, None, None, None, 0);
            full.business_greeting_message = Some(types::BusinessGreetingMessage {
                shortcut_id: 9,
                no_activity_days: 14,
                recipients: types::BusinessRecipients {
                    existing_chats: false,
                    new_chats: true,
                    contacts: false,
                    non_contacts: false,
                    exclude_selected: true,
                    users: Some(vec![72]),
                },
            });
            return Reply::Result(
                types::users::UserFull {
                    full_user: full,
                    chats: vec![],
                    users: vec![other_user(72, 703)],
                }
                .to_bytes(),
            );
        }
        if messages::GetQuickReplies::from_bytes(query).is_ok() {
            return super::list();
        }
        if let Ok(req) = account::UpdateBusinessGreetingMessage::from_bytes(query) {
            lock(&log).greetings.push(req);
            return Reply::Result(accept.to_bytes());
        }
        if let Ok(req) = account::UpdateBusinessAwayMessage::from_bytes(query) {
            lock(&log).away.push(req);
            return Reply::Result(accept.to_bytes());
        }
        Reply::unknown()
    });
    app.client.dispatch(ClientCommand::LoadSelfExtendedProfile);
    super::request(&mut app, QuickReplyAction::Load);
    super::wait_for(&mut app, QuickReplyStatus::Ready);
    assert!(app.tick_until(|c| c.snapshot_ref().self_extended_profile.loaded));
    app
}

fn apply(app: &mut SignedIn, change: Change) {
    app.client
        .dispatch(ClientCommand::UpdateBusinessReply(change));
    app.client.tick();
    assert!(app.tick_until(|c| !c.snapshot_ref().self_extended_profile.busy));
}

fn greeting(app: &SignedIn) -> BusinessReply {
    app.client
        .snapshot_ref()
        .self_extended_profile
        .greeting
        .clone()
        .expect("saved greeting")
}

#[test]
fn greeting_retains_exceptions_and_requires_the_reviewed_version_for_removal() {
    let log = Arc::new(Mutex::new(Log::default()));
    let mut app = open(Arc::clone(&log), true);
    let old = greeting(&app);
    assert_eq!(old.timing, ReplyTiming::Greeting { inactive_days: 14 });
    let mut rule = old.clone();
    rule.timing = ReplyTiming::Greeting { inactive_days: 28 };
    let change = Change::Save {
        previous: Some(old.clone()),
        rule: rule.clone(),
    };
    for _ in 0..2 {
        app.client
            .dispatch(ClientCommand::UpdateBusinessReply(change.clone()));
    }
    assert!(
        app.tick_until(|c| c.snapshot_ref().self_extended_profile.greeting.as_ref() == Some(&rule))
    );
    apply(&mut app, Change::Disable(old));
    assert_eq!(greeting(&app), rule);
    apply(&mut app, Change::Disable(rule));
    assert!(
        app.client
            .snapshot_ref()
            .self_extended_profile
            .greeting
            .is_none()
    );
    let calls = lock(&log);
    let [set, clear] = calls.greetings.as_slice() else {
        panic!("one update and one removal")
    };
    let msg = set.message.as_ref().expect("rule");
    assert_eq!((msg.shortcut_id, msg.no_activity_days), (9, 28));
    assert!(msg.recipients.new_chats && msg.recipients.exclude_selected);
    assert!(
        matches!(msg.recipients.users.as_deref(),Some([enums::InputUser::InputUser(u)]) if u.user_id==72 && u.access_hash==703)
    );
    assert!(clear.message.is_none());
    assert!(calls.away.is_empty());
}

fn absence(schedule: AwaySchedule) -> BusinessReply {
    BusinessReply {
        shortcut: ShortcutId(9),
        audience: BusinessAudience {
            non_contacts: true,
            ..Default::default()
        },
        timing: ReplyTiming::Away {
            schedule,
            offline_only: true,
        },
    }
}

#[test]
fn an_away_period_uses_the_exact_range_and_never_changes_the_greeting() {
    let log = Arc::new(Mutex::new(Log::default()));
    let mut app = open(Arc::clone(&log), true);
    let old = greeting(&app);
    let start = i32::MAX - 3600;
    let end = i32::MAX;
    let rule = absence(AwaySchedule::Custom { start, end });
    apply(
        &mut app,
        Change::Save {
            previous: None,
            rule: rule.clone(),
        },
    );
    assert_eq!(
        app.client
            .snapshot_ref()
            .self_extended_profile
            .away
            .as_ref(),
        Some(&rule)
    );
    apply(&mut app, Change::Disable(rule));
    assert!(
        app.client
            .snapshot_ref()
            .self_extended_profile
            .away
            .is_none()
    );
    assert_eq!(greeting(&app), old);
    let calls = lock(&log);
    let [set, clear] = calls.away.as_slice() else {
        panic!("one update and one removal")
    };
    let msg = set.message.as_ref().expect("absence");
    assert!(msg.offline_only && msg.recipients.non_contacts);
    assert!(
        matches!(&msg.schedule, enums::BusinessAwayMessageSchedule::Custom(r) if r.start_date==start && r.end_date==end)
    );
    assert!(clear.message.is_none());
}

#[test]
fn invalid_audiences_and_intervals_never_reach_telegram_and_declined_writes_keep_the_rule() {
    let log = Arc::new(Mutex::new(Log::default()));
    let mut app = open(Arc::clone(&log), false);
    let old = greeting(&app);
    let mut invalid = old.clone();
    invalid.timing = ReplyTiming::Greeting { inactive_days: 10 };
    let mut unresolved = old.clone();
    unresolved.audience.users.push(945);
    let mut empty = old.clone();
    empty.audience = BusinessAudience::default();
    let mut missing = old.clone();
    missing.shortcut = ShortcutId(500);
    for rule in [invalid, unresolved, empty, missing] {
        apply(
            &mut app,
            Change::Save {
                previous: Some(old.clone()),
                rule,
            },
        );
        assert!(
            app.client
                .snapshot_ref()
                .self_extended_profile
                .error
                .is_some()
        );
    }
    for schedule in [
        AwaySchedule::Custom {
            start: 200,
            end: 90,
        },
        AwaySchedule::OutsideWorkHours,
    ] {
        apply(
            &mut app,
            Change::Save {
                previous: None,
                rule: absence(schedule),
            },
        );
        assert!(
            app.client
                .snapshot_ref()
                .self_extended_profile
                .error
                .is_some()
        );
    }
    assert!(lock(&log).greetings.is_empty());
    assert!(lock(&log).away.is_empty());
    apply(&mut app, Change::Disable(old.clone()));
    assert_eq!(greeting(&app), old);
    assert_eq!(lock(&log).greetings.len(), 1);
    assert!(
        app.client
            .snapshot_ref()
            .self_extended_profile
            .error
            .is_some()
    );
}
