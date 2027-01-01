//! These transfers use the in-memory Telegram server only.
use std::sync::{Arc, Mutex};

use crangram_client::{
    BoostAction, BoostStep, ChannelBoost, ChatId, ClientCommand, GiveawayAction as Action,
    GiveawayStep as Step, GiveawayTerms, schedule_now,
};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{
        enums,
        functions::{help::GetAppConfig, payments::LaunchPrepaidGiveaway, premium::GetMyBoosts},
        types,
    },
};

use super::{
    ALLOWED_CH_ID, DENIED_CH_ID, GetBoostsStatus, GetDialogs, Reply, SignedIn, boosts_status,
    folder, lock, open_boosts, personal_boosts,
};

fn prize_list(quantity: i32) -> Reply {
    boosts_status(Some(vec![
        enums::PrepaidGiveaway::PrepaidGiveaway(Box::new(types::PrepaidGiveaway {
            id: 21,
            months: 3,
            quantity,
            date: 1_700_000_000,
        })),
        enums::PrepaidGiveaway::PrepaidStarsGiveaway(Box::new(types::PrepaidStarsGiveaway {
            id: 24,
            stars: 600,
            quantity,
            boosts: 5,
            date: 1_700_000_001,
        })),
    ]))
}

fn post(req: LaunchPrepaidGiveaway, wrong: bool) -> Reply {
    use enums::InputStorePaymentPurpose as Purpose;
    let peer = |p: &enums::InputPeer| matches!(p,enums::InputPeer::Channel(c) if c.channel_id==ALLOWED_CH_ID);
    assert!(peer(&req.peer));
    let (months, stars, until) = match req.purpose {
        Purpose::InputStorePaymentPremiumGiveaway(p) => {
            assert_eq!(req.giveaway_id, 21);
            assert!(peer(&p.boost_peer) && p.only_new_subscribers && !p.winners_are_visible);
            assert!(p.currency.is_empty() && p.amount == 0);
            (Some(3), None, p.until_date)
        }
        Purpose::InputStorePaymentStarsGiveaway(p) => {
            assert_eq!(req.giveaway_id, 24);
            assert!(peer(&p.boost_peer) && p.only_new_subscribers && !p.winners_are_visible);
            assert_eq!((p.users, p.stars), (2, 600));
            assert!(p.currency.is_empty() && p.amount == 0);
            (None, Some(600), p.until_date)
        }
        _ => panic!("unexpected payment purpose"),
    };
    let mut message = super::super::forum::message(634, until - 3600, "", None);
    if let enums::Message::Message(m) = &mut message {
        m.post = true;
        m.peer_id = enums::Peer::Channel(types::PeerChannel {
            channel_id: ALLOWED_CH_ID,
        });
        m.media = Some(enums::MessageMedia::Giveaway(Box::new(
            types::MessageMediaGiveaway {
                only_new_subscribers: true,
                winners_are_visible: wrong,
                channels: vec![ALLOWED_CH_ID],
                countries_iso2: None,
                prize_description: None,
                quantity: 2,
                months,
                stars,
                until_date: until,
            },
        )));
    }
    Reply::Result(
        types::Updates {
            updates: vec![enums::Update::NewChannelMessage(
                types::UpdateNewChannelMessage {
                    message,
                    pts: 1,
                    pts_count: 1,
                },
            )],
            chats: vec![],
            users: vec![],
            date: until - 3600,
            seq: 0,
        }
        .to_bytes(),
    )
}

fn host(calls: Arc<Mutex<usize>>, changed: bool, wrong: bool) -> SignedIn {
    let mut checks = 0;
    SignedIn::new(move |body| {
        if let Ok(req) = GetDialogs::from_bytes(body) {
            return folder(req);
        }
        if GetMyBoosts::from_bytes(body).is_ok() {
            return personal_boosts(None, i32::try_from(schedule_now() + 3600).expect("future"));
        }
        if GetBoostsStatus::from_bytes(body).is_ok() {
            checks += 1;
            return prize_list(if checks > 1 && changed { 4 } else { 2 });
        }
        if GetAppConfig::from_bytes(body).is_ok() {
            return super::super::account_limits::config(&[("giveaway_period_max", 7200.0)]);
        }
        if let Ok(req) = LaunchPrepaidGiveaway::from_bytes(body) {
            *lock(&calls) += 1;
            return post(req, wrong);
        }
        Reply::Silence
    })
}

fn send(app: &mut SignedIn, revision: i64, action: Action) {
    app.client
        .dispatch(ClientCommand::ChannelBoost(BoostAction::Giveaway(
            revision, action,
        )));
}

fn panel(app: &SignedIn) -> &ChannelBoost {
    app.client
        .snapshot_ref()
        .channel_boost
        .as_ref()
        .expect("channel profile")
}

fn setup(app: &mut SignedIn, id: i64) -> i64 {
    let revision = open_boosts(app, ChatId::Channel(ALLOWED_CH_ID));
    send(app, revision, Action::Open);
    assert!(
        app.tick_until(|c| c.snapshot_ref().channel_boost.as_ref().is_some_and(
            |p| matches!(&p.step,BoostStep::Giveaway(Step::Choose(choices)) if choices.len()==2)
        ))
    );
    let pick = panel(app).revision;
    send(app, pick, Action::Select(id));
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .channel_boost
            .as_ref()
            .is_some_and(|p| matches!(p.step, BoostStep::Giveaway(Step::Setup(_, 7200))))
    }));
    panel(app).revision
}

fn terms(seconds: i64) -> GiveawayTerms {
    GiveawayTerms {
        until: i32::try_from(schedule_now() + seconds).expect("future"),
        new_members_only: true,
        show_winners: false,
    }
}

#[test]
fn only_the_reviewed_prize_can_launch_and_the_post_must_match() {
    for (id, changed, wrong) in [
        (21, true, false),
        (21, false, true),
        (21, false, false),
        (24, false, false),
    ] {
        let calls = Arc::new(Mutex::new(0));
        let mut app = host(Arc::clone(&calls), changed, wrong);
        let first = setup(&mut app, id);
        send(&mut app, first, Action::Review(terms(3600)));
        send(&mut app, first, Action::Launch);
        app.client.tick();
        assert!(matches!(
            panel(&app).step,
            BoostStep::Giveaway(Step::Review(_))
        ));
        assert_eq!(*lock(&calls), 0);
        let review = panel(&app).revision;
        send(&mut app, review, Action::Launch);
        send(&mut app, review, Action::Launch);
        assert!(
            app.tick_until(|c| c
                .snapshot_ref()
                .channel_boost
                .as_ref()
                .is_some_and(|p| matches!(
                    p.step,
                    BoostStep::Giveaway(Step::Published) | BoostStep::Failed(_)
                )))
        );
        assert_eq!(*lock(&calls), usize::from(!changed));
        assert_eq!(
            matches!(panel(&app).step, BoostStep::Giveaway(Step::Published)),
            !changed && !wrong
        );
    }
}

#[test]
fn member_access_and_overlong_giveaways_cannot_consume_a_prize() {
    let calls = Arc::new(Mutex::new(0));
    let mut app = host(Arc::clone(&calls), false, false);
    let denied = open_boosts(&mut app, ChatId::Channel(DENIED_CH_ID));
    send(&mut app, denied, Action::Open);
    app.client.tick();
    assert!(!panel(&app).manages_giveaways);
    assert_eq!(panel(&app).revision, denied);
    let early = setup(&mut app, 24);
    send(&mut app, early, Action::Review(terms(86400)));
    app.client.tick();
    assert!(matches!(panel(&app).step, BoostStep::Failed(_)));
    assert_eq!(*lock(&calls), 0);
}

#[test]
fn leaving_the_profile_cancels_a_giveaway_while_telegram_rechecks_the_prize() {
    let calls = Arc::new(Mutex::new(0));
    let mut app = host(Arc::clone(&calls), false, false);
    let selected = setup(&mut app, 21);
    send(&mut app, selected, Action::Review(terms(3600)));
    app.client.tick();
    let review = panel(&app).revision;
    send(&mut app, review, Action::Launch);
    app.client.dispatch(ClientCommand::CloseChatInfo);
    let reopened = open_boosts(&mut app, ChatId::Channel(DENIED_CH_ID));
    send(&mut app, review, Action::Launch);
    app.client.tick();
    assert_eq!(panel(&app).revision, reopened);
    assert_eq!(*lock(&calls), 0);
}
