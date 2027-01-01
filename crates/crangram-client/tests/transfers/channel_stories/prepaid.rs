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
    let (months, stars, until, peers, countries, description) = match req.purpose {
        Purpose::InputStorePaymentPremiumGiveaway(p) => {
            assert_eq!(req.giveaway_id, 21);
            assert!(peer(&p.boost_peer) && p.only_new_subscribers && !p.winners_are_visible);
            assert!(p.currency.is_empty() && p.amount == 0);
            (
                Some(3),
                None,
                p.until_date,
                p.additional_peers,
                p.countries_iso2,
                p.prize_description,
            )
        }
        Purpose::InputStorePaymentStarsGiveaway(p) => {
            assert_eq!(req.giveaway_id, 24);
            assert!(peer(&p.boost_peer) && p.only_new_subscribers && !p.winners_are_visible);
            assert_eq!((p.users, p.stars), (2, 600));
            assert!(p.currency.is_empty() && p.amount == 0);
            (
                None,
                Some(600),
                p.until_date,
                p.additional_peers,
                p.countries_iso2,
                p.prize_description,
            )
        }
        _ => panic!("unexpected payment purpose"),
    };
    let mut channels = vec![ALLOWED_CH_ID];
    if let Some(extra) = peers {
        assert!(
            matches!(extra.as_slice(),[enums::InputPeer::Channel(ch)] if ch.channel_id==DENIED_CH_ID && ch.access_hash==super::DENIED_CH_HASH)
        );
        assert_eq!(
            countries.as_deref(),
            Some(["RS".to_owned(), "IT".to_owned()].as_slice())
        );
        assert_eq!(description.as_deref(), Some("A signed print"));
        channels.push(DENIED_CH_ID);
    } else {
        assert!(description.is_none() && countries.is_none());
    }
    let mut message = super::super::forum::message(634, until - 3600, "", None);
    if let enums::Message::Message(m) = &mut message {
        m.post = true;
        m.peer_id = enums::Peer::Channel(types::PeerChannel {
            channel_id: ALLOWED_CH_ID,
        });
        m.media = Some(enums::MessageMedia::Giveaway(Box::new(
            types::MessageMediaGiveaway {
                only_new_subscribers: true,
                winners_are_visible: wrong && description.is_none(),
                channels,
                countries_iso2: countries,
                prize_description: if wrong { None } else { description },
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
    host_with(calls, changed, wrong, folder)
}

fn host_with(
    calls: Arc<Mutex<usize>>,
    changed: bool,
    wrong: bool,
    dialogs: fn(GetDialogs) -> Reply,
) -> SignedIn {
    let mut checks = 0;
    SignedIn::new(move |body| {
        if let Ok(req) = GetDialogs::from_bytes(body) {
            return dialogs(req);
        }
        if GetMyBoosts::from_bytes(body).is_ok() {
            return personal_boosts(None, i32::try_from(schedule_now() + 3600).expect("future"));
        }
        if GetBoostsStatus::from_bytes(body).is_ok() {
            checks += 1;
            return prize_list(if checks > 1 && changed { 4 } else { 2 });
        }
        if GetAppConfig::from_bytes(body).is_ok() {
            return super::super::account_limits::config(&[
                ("giveaway_period_max", 7200.0),
                ("giveaway_countries_max", 2.0),
                ("giveaway_add_peers_max", 1.0),
            ]);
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
            .is_some_and(|p| matches!(&p.step, BoostStep::Giveaway(Step::Setup(_,options)) if options.period==7200))
    }));
    panel(app).revision
}

fn terms(seconds: i64) -> GiveawayTerms {
    GiveawayTerms {
        until: i32::try_from(schedule_now() + seconds).expect("future"),
        new_members_only: true,
        show_winners: false,
        countries: vec![],
        channels: vec![],
        prize_description: None,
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

#[test]
fn both_prepaid_prizes_require_the_reviewed_memberships_regions_and_description() {
    for (id, wrong) in [(21, false), (24, false), (21, true)] {
        let calls = Arc::new(Mutex::new(0));
        let mut app = host(Arc::clone(&calls), false, wrong);
        let revision = setup(&mut app, id);
        let BoostStep::Giveaway(Step::Setup(_, options)) = &panel(&app).step else {
            panic!("options")
        };
        assert_eq!(options.countries, 2);
        assert_eq!(options.channel_limit, 1);
        assert_eq!(options.channels.len(), 1);
        assert_eq!(options.channels[0].id, DENIED_CH_ID);
        let mut proposal = terms(3600);
        proposal.countries = vec!["RS".into(), "IT".into()];
        proposal.channels = options.channels.clone();
        proposal.prize_description = Some("A signed print".into());
        send(&mut app, revision, Action::Review(proposal.clone()));
        app.client.tick();
        assert!(
            matches!(&panel(&app).step,BoostStep::Giveaway(Step::Review(review)) if review.terms==proposal)
        );
        let launch = panel(&app).revision;
        send(&mut app, launch, Action::Launch);
        assert!(
            app.tick_until(|c| c
                .snapshot_ref()
                .channel_boost
                .as_ref()
                .is_some_and(|p| matches!(
                    &p.step,
                    BoostStep::Giveaway(Step::Published) | BoostStep::Failed(_)
                )))
        );
        assert_eq!(
            matches!(&panel(&app).step, BoostStep::Giveaway(Step::Published)),
            !wrong
        );
        assert_eq!(*lock(&calls), 1);
    }
}

fn private_chats(req: GetDialogs) -> Reply {
    let Reply::Result(body) = folder(req) else {
        panic!("dialogs")
    };
    let mut reply = enums::messages::Dialogs::from_bytes(&body).expect("dialogs");
    if let enums::messages::Dialogs::Dialogs(page) = &mut reply
        && !page.chats.is_empty()
    {
        for entry in &mut page.chats {
            if let enums::Chat::Channel(chat) = entry
                && chat.id == DENIED_CH_ID
            {
                chat.username = None;
            }
        }
        let mut group = super::make_channel(803, 777, "Local club", false);
        if let enums::Chat::Channel(chat) = &mut group {
            chat.username = None;
            chat.broadcast = false;
            chat.megagroup = true;
        }
        page.chats.push(group);
    }
    Reply::Result(reply.to_bytes())
}

#[test]
fn private_membership_requires_a_matching_review_within_the_server_limit() {
    use crangram_client::GiveawayAccess;
    let calls = Arc::new(Mutex::new(0));
    let mut app = host_with(Arc::clone(&calls), false, false, private_chats);
    let revision = setup(&mut app, 21);
    let BoostStep::Giveaway(Step::Setup(_, options)) = &panel(&app).step else {
        panic!("options")
    };
    let choices = options.channels.clone();
    assert_eq!(choices.len(), 2);
    assert_eq!(choices[0].access, GiveawayAccess::PrivateGroup);
    assert_eq!(choices[1].access, GiveawayAccess::PrivateChannel);
    let mut proposal = terms(3600);
    proposal.channels = choices;
    send(&mut app, revision, Action::Review(proposal.clone()));
    app.client.tick();
    assert!(matches!(panel(&app).step, BoostStep::Failed(_)));

    let revision = setup(&mut app, 24);
    proposal.channels.retain(|chat| chat.id == DENIED_CH_ID);
    proposal.countries = vec!["RS".into(), "IT".into()];
    proposal.prize_description = Some("A signed print".into());
    send(&mut app, revision, Action::Review(proposal));
    app.client.tick();
    assert!(matches!(
        panel(&app).step,
        BoostStep::Giveaway(Step::Review(_))
    ));
    let launch = panel(&app).revision;
    send(&mut app, launch, Action::Launch);
    assert!(app.tick_until(|client| {
        client
            .snapshot_ref()
            .channel_boost
            .as_ref()
            .is_some_and(|panel| matches!(panel.step, BoostStep::Giveaway(Step::Published)))
    }));
    assert_eq!(*lock(&calls), 1);
}

#[test]
fn an_invalid_audience_never_reaches_launch() {
    let calls = Arc::new(Mutex::new(0));
    let mut app = host(Arc::clone(&calls), false, false);
    for selection in [vec!["ZZ"], vec!["RS", "RS"], vec!["RS", "IT", "SE"], vec![]] {
        let revision = setup(&mut app, 21);
        let mut proposal = terms(3600);
        if selection.is_empty() {
            let BoostStep::Giveaway(Step::Setup(_, options)) = &panel(&app).step else {
                panic!("options")
            };
            proposal.channels = options.channels.clone();
            proposal.channels[0].id = ALLOWED_CH_ID;
        }
        proposal.countries = selection.into_iter().map(str::to_owned).collect();
        send(&mut app, revision, Action::Review(proposal));
        app.client.tick();
        assert!(matches!(panel(&app).step, BoostStep::Failed(_)));
    }
    assert_eq!(*lock(&calls), 0);
}
