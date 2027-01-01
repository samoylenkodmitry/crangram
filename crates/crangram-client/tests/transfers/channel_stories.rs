//! Offline integration tests for free broadcast channel story publishing and read-only boost status (`G13`).

use std::sync::{Arc, Mutex};

use crangram_client::{
    ChatId, ClientCommand, DEFAULT_STORY_PERIOD_SECS, StoryAudience, StoryDraft,
};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{
        enums,
        functions::{
            messages::GetDialogs,
            premium::GetBoostsStatus,
            stories::{CanSendStory, SendStory},
            upload::SaveFilePart,
        },
        types,
    },
};

use super::support::{Reply, SignedIn, blobs::lock};

const ALLOWED_CH_ID: i64 = 9_900_111;
const ALLOWED_CH_HASH: i64 = 44_111;
const DENIED_CH_ID: i64 = 9_900_222;
const DENIED_CH_HASH: i64 = 44_222;

fn make_channel(id: i64, hash: i64, title: &str, post_stories: bool) -> enums::Chat {
    enums::Chat::Channel(Box::new(types::Channel {
        creator: post_stories,
        left: false,
        broadcast: true,
        verified: false,
        megagroup: false,
        restricted: false,
        signatures: false,
        min: false,
        scam: false,
        has_link: false,
        has_geo: false,
        slowmode_enabled: false,
        call_active: false,
        call_not_empty: false,
        fake: false,
        gigagroup: false,
        noforwards: false,
        join_to_send: false,
        join_request: false,
        forum: false,
        stories_hidden: false,
        stories_hidden_min: false,
        stories_unavailable: false,
        signature_profiles: false,
        autotranslation: false,
        broadcast_messages_allowed: false,
        monoforum: false,
        forum_tabs: false,
        forum_sidebar: false,
        in_news: false,
        id,
        access_hash: Some(hash),
        title: title.into(),
        username: Some("daily_chan".into()),
        photo: enums::ChatPhoto::Empty(types::ChatPhotoEmpty),
        date: 1_700_000_000,
        restriction_reason: None,
        admin_rights: None,
        banned_rights: None,
        default_banned_rights: None,
        participants_count: Some(1200),
        usernames: None,
        stories_max_id: None,
        color: None,
        profile_color: None,
        emoji_status: None,
        level: Some(2),
        subscription_until_date: None,
        bot_verification_icon: None,
        send_paid_messages_stars: None,
        linked_monoforum_id: None,
        linked_community_id: None,
        pinned_msg_id: None,
    }))
}

mod prepaid;
fn boosts_status(prepaid_giveaways: Option<Vec<enums::PrepaidGiveaway>>) -> Reply {
    Reply::Result(
        types::premium::BoostsStatus {
            my_boost: false,
            level: 2,
            current_level_boosts: 2,
            boosts: 5,
            gift_boosts: None,
            next_level_boosts: Some(8),
            premium_audience: None,
            boost_url: "https://t.me/boost/daily_chan".to_owned(),
            prepaid_giveaways,
            my_boost_slots: None,
        }
        .to_bytes(),
    )
}

fn folder(req: GetDialogs) -> Reply {
    if req.folder_id == Some(1) {
        return Reply::Result(
            enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
                dialogs: vec![],
                messages: vec![],
                chats: vec![],
                users: vec![],
                topics: None,
            }))
            .to_bytes(),
        );
    }

    dialogs_reply()
}

fn dialogs_reply() -> Reply {
    let dialog_for = |ch_id: i64| {
        enums::Dialog::Dialog(Box::new(types::Dialog {
            pinned: false,
            unread_mark: false,
            view_forum_as_messages: false,
            spam: false,
            peer: enums::Peer::Channel(types::PeerChannel { channel_id: ch_id }),
            top_message: 1,
            read_inbox_max_id: 1,
            read_outbox_max_id: 1,
            unread_count: 0,
            unread_mentions_count: 0,
            unread_reactions_count: 0,
            unread_poll_votes_count: 0,
            notify_settings: types::PeerNotifySettings {
                show_previews: None,
                silent: None,
                mute_until: None,
                ios_sound: None,
                android_sound: None,
                other_sound: None,
                stories_muted: None,
                stories_hide_sender: None,
                stories_ios_sound: None,
                stories_android_sound: None,
                stories_other_sound: None,
            },
            pts: None,
            draft: None,
            folder_id: None,
            ttl_period: None,
        }))
    };
    Reply::Result(
        enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
            dialogs: vec![dialog_for(ALLOWED_CH_ID), dialog_for(DENIED_CH_ID)],
            messages: vec![],
            chats: vec![
                make_channel(ALLOWED_CH_ID, ALLOWED_CH_HASH, "Owned News", true),
                make_channel(DENIED_CH_ID, DENIED_CH_HASH, "Read Only News", false),
            ],
            users: vec![],
            topics: None,
        }))
        .to_bytes(),
    )
}

#[test]
fn channel_story_checks_permissions_loads_quota_and_boosts_and_publishes_to_channel_peer() {
    let sent_story_peer = Arc::new(Mutex::new(Option::<i64>::None));
    let peer_c = Arc::clone(&sent_story_peer);

    let mut app = SignedIn::new(move |body| {
        if let Ok(req) = GetDialogs::from_bytes(body) {
            return folder(req);
        }
        if CanSendStory::from_bytes(body).is_ok() {
            return Reply::Result(
                types::stories::CanSendStoryCount { count_remains: 3 }.to_bytes(),
            );
        }
        if GetBoostsStatus::from_bytes(body).is_ok() {
            return boosts_status(None);
        }
        if SaveFilePart::from_bytes(body).is_ok() {
            return Reply::Result(true.to_bytes());
        }
        if let Ok(req) = SendStory::from_bytes(body) {
            if let enums::InputPeer::Channel(ch) = req.peer {
                *lock(&peer_c) = Some(ch.channel_id);
            }
            return Reply::Result(
                enums::Updates::Updates(Box::new(types::Updates {
                    updates: vec![],
                    users: vec![],
                    chats: vec![],
                    date: 1_700_000_900,
                    seq: 1,
                }))
                .to_bytes(),
            );
        }
        Reply::Silence
    });

    let allowed = ChatId::Channel(ALLOWED_CH_ID);
    let denied = ChatId::Channel(DENIED_CH_ID);
    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.iter().any(|d| d.id == allowed)));

    // 1. Non-admin channel is honestly blocked without issuing paid prompts or RPCs.
    app.client
        .dispatch(ClientCommand::OpenChannelStoryComposer { channel: denied });
    app.client.tick();
    let denied_quota = app
        .client
        .snapshot_ref()
        .stories
        .channel_quota
        .clone()
        .expect("denied quota state");
    assert!(!denied_quota.can_post);
    assert!(denied_quota.error.is_some());

    // 2. Authorized channel loads free slot count & read-only boost level, then sends story targeting channel peer.
    app.client
        .dispatch(ClientCommand::OpenChannelStoryComposer { channel: allowed });
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .stories
            .channel_quota
            .as_ref()
            .is_some_and(|q| q.channel == allowed && !q.loading && q.level == 2)
    }));
    let quota = app
        .client
        .snapshot_ref()
        .stories
        .channel_quota
        .clone()
        .expect("loaded quota");
    assert!(quota.can_post);
    assert_eq!(quota.remaining_count, 3);
    assert_eq!(quota.level, 2);
    assert_eq!(quota.boosts, 5);
    assert_eq!(quota.next_level_boosts, Some(8));
    assert_eq!(
        quota.boost_url.as_deref(),
        Some("https://t.me/boost/daily_chan")
    );

    app.client.dispatch(ClientCommand::PublishChannelStory {
        channel: allowed,
        draft: Box::new(StoryDraft {
            media_bytes: vec![1, 2, 3, 4],
            file_name: "update.png".to_owned(),
            mime_type: "image/png".to_owned(),
            caption: "Channel launch!".to_owned(),
            audience: StoryAudience::Everyone,
            period_secs: DEFAULT_STORY_PERIOD_SECS,
            pinned: true,
            noforwards: false,
            overlays: Default::default(),
            repost_source: None,
        }),
    });
    assert!(app.tick_until(|_| *lock(&sent_story_peer) == Some(ALLOWED_CH_ID)));
}

fn personal_boosts(who: Option<i64>, expires: i32) -> Reply {
    let assigned = |id| enums::Peer::Channel(types::PeerChannel { channel_id: id });
    let slot = |slot, peer: Option<i64>, expires, cooldown_until_date| types::MyBoost {
        slot,
        peer: peer.map(assigned),
        date: expires - 7200,
        expires,
        cooldown_until_date,
    };
    Reply::Result(
        types::premium::MyBoosts {
            my_boosts: vec![
                slot(0, who, expires, None),
                slot(4, Some(DENIED_CH_ID), expires, Some(expires - 1)),
                slot(5, None, expires - 7200, None),
                slot(8, Some(ALLOWED_CH_ID), expires, None),
            ],
            chats: vec![
                make_channel(ALLOWED_CH_ID, ALLOWED_CH_HASH, "Owned News", true),
                make_channel(DENIED_CH_ID, DENIED_CH_HASH, "Other News", false),
            ],
            users: vec![],
        }
        .to_bytes(),
    )
}

fn open_boosts(app: &mut SignedIn, channel: ChatId) -> i64 {
    use crangram_client::{BoostAction, BoostStep};
    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.iter().any(|d| d.id == channel)));
    app.client.dispatch(ClientCommand::OpenChatInfo(channel));
    app.client
        .dispatch(ClientCommand::ChannelBoost(BoostAction::Open(channel)));
    assert!(app.tick_until(|c| matches!(
        c.snapshot_ref().channel_boost.as_ref().filter(|p|p.channel==channel).map(|p| &p.step),
        Some(BoostStep::Choose(_))
    )));
    app.client
        .snapshot_ref()
        .channel_boost
        .as_ref()
        .expect("slots")
        .revision
}

#[test]
fn profile_boost_reviews_assignments_rechecks_availability_and_validates_the_receipt() {
    use crangram_client::{BoostAction, BoostStep, schedule_now};
    use crangram_tl::api::functions::premium::{ApplyBoost, GetMyBoosts};
    let expires = i32::try_from(schedule_now() + 3600).expect("future");
    let sends = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&sends);
    let mut loads = 0;
    let mut app = SignedIn::new(move |body| {
        if let Ok(req) = GetDialogs::from_bytes(body) {
            return folder(req);
        }
        if GetMyBoosts::from_bytes(body).is_ok() {
            loads += 1;
            // The slot moves on another device between selection and the first confirmation.
            return personal_boosts((loads > 1).then_some(DENIED_CH_ID), expires);
        }
        if let Ok(req) = ApplyBoost::from_bytes(body) {
            assert!(
                matches!(req.peer,enums::InputPeer::Channel(ref p) if p.channel_id==ALLOWED_CH_ID && p.access_hash==ALLOWED_CH_HASH)
            );
            let mut attempts = lock(&seen);
            attempts.push(req.slots);
            return personal_boosts(
                Some(if attempts.len() == 1 {
                    DENIED_CH_ID
                } else {
                    ALLOWED_CH_ID
                }),
                expires,
            );
        }
        Reply::Silence
    });
    let channel = ChatId::Channel(ALLOWED_CH_ID);
    let act = ClientCommand::ChannelBoost;
    let mut list = open_boosts(&mut app, channel);
    let panel = app
        .client
        .snapshot_ref()
        .channel_boost
        .as_ref()
        .expect("choices");
    assert!(
        matches!(&panel.step, BoostStep::Choose(slots) if slots.len()==3 && slots[0].assigned.is_none())
    );
    for slot in [4, 5, 8] {
        app.client.dispatch(act(BoostAction::Select(list, slot)));
    }
    app.client.tick();
    assert_eq!(
        app.client
            .snapshot_ref()
            .channel_boost
            .as_ref()
            .expect("unchanged")
            .revision,
        list
    );
    let mut stale = list;
    for attempt in 0..3 {
        app.client.dispatch(act(BoostAction::Select(list, 0)));
        app.client.dispatch(act(BoostAction::Confirm(stale)));
        app.client.tick();
        let review = app
            .client
            .snapshot_ref()
            .channel_boost
            .as_ref()
            .expect("review");
        let BoostStep::Review(slot) = &review.step else {
            panic!("missing review")
        };
        assert_eq!(slot.name.as_deref(), (attempt > 0).then_some("Other News"));
        stale = review.revision;
        app.client.dispatch(act(BoostAction::Confirm(stale)));
        app.client.dispatch(act(BoostAction::Confirm(stale)));
        app.client.tick();
        assert!(app.tick_until(|c| {
            c.snapshot_ref()
                .channel_boost
                .as_ref()
                .is_some_and(|p| matches!(p.step, BoostStep::Failed(_) | BoostStep::Applied(_)))
        }));
        assert_eq!(lock(&sends).len(), attempt);
        let outcome = app
            .client
            .snapshot_ref()
            .channel_boost
            .as_ref()
            .expect("result");
        if attempt < 2 {
            assert!(matches!(outcome.step, BoostStep::Failed(_)));
            app.client
                .dispatch(act(BoostAction::Refresh(outcome.revision)));
            assert!(app.tick_until(|c| {
                c.snapshot_ref()
                    .channel_boost
                    .as_ref()
                    .is_some_and(|p| matches!(p.step, BoostStep::Choose(_)))
            }));
            list = app
                .client
                .snapshot_ref()
                .channel_boost
                .as_ref()
                .expect("refreshed")
                .revision;
        } else {
            assert!(
                matches!(&outcome.step,BoostStep::Applied(slot) if slot.assigned==Some(channel))
            );
        }
    }
    assert_eq!(*lock(&sends), [Some(vec![0]), Some(vec![0])]);
    app.client.dispatch(ClientCommand::CloseChatInfo);
    app.client.dispatch(act(BoostAction::Confirm(stale)));
    app.client.tick();
    assert!(app.client.snapshot_ref().channel_boost.is_none());
}

#[test]
fn an_interrupted_boost_needs_a_fresh_review_and_never_replays() {
    use crangram_client::{BoostAction, BoostStep, schedule_now};
    use crangram_tl::api::functions::premium::{ApplyBoost, GetMyBoosts};
    let attempts = Arc::new(Mutex::new(0));
    let sent = Arc::clone(&attempts);
    let expires = i32::try_from(schedule_now() + 3600).expect("future");
    let mut app = SignedIn::new(move |body| {
        if let Ok(req) = GetDialogs::from_bytes(body) {
            return folder(req);
        }
        if GetMyBoosts::from_bytes(body).is_ok() {
            return personal_boosts(None, expires);
        }
        if ApplyBoost::from_bytes(body).is_ok() {
            *lock(&sent) += 1;
            return Reply::Disconnect;
        }
        Reply::Silence
    });
    let list = open_boosts(&mut app, ChatId::Channel(DENIED_CH_ID));
    let act = ClientCommand::ChannelBoost;
    app.client.dispatch(act(BoostAction::Select(list, 0)));
    app.client.tick();
    let review = app
        .client
        .snapshot_ref()
        .channel_boost
        .as_ref()
        .expect("review")
        .revision;
    app.client.dispatch(act(BoostAction::Confirm(review)));
    assert!(
        app.tick_until(|c| c.snapshot_ref().channel_boost.as_ref().is_some_and(
            |p| matches!(&p.step,BoostStep::Failed(error) if error.contains("Connection lost"))
        ))
    );
    app.client.dispatch(act(BoostAction::Confirm(review)));
    app.client.tick();
    assert_eq!(*lock(&attempts), 1);
}
