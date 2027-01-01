//! Video placements use a separate request, schedule and impression ledger.
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use crangram_client::{SponsoredTarget, VideoWindow};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{enums, functions::messages, types},
};

use super::{
    super::support::{
        cinema::{FILM, FILM_BYTES, film_message},
        history,
    },
    Action, CHANNEL, Command, Reply, app, lock, offers,
};

fn movies() -> Vec<u8> {
    let raw = history(&[(FILM, film_message(FILM_BYTES))]);
    let mut list = types::messages::Messages::from_bytes(&raw).expect("history");
    if let enums::Message::Message(m) = &mut list.messages[0] {
        m.peer_id = enums::Peer::Channel(types::PeerChannel { channel_id: 51 });
        m.post = true;
    }
    types::messages::ChannelMessages {
        inexact: false,
        pts: 1,
        count: 1,
        offset_id_offset: None,
        messages: list.messages,
        topics: vec![],
        chats: vec![],
        users: vec![],
    }
    .to_bytes()
}

fn playlist() -> Vec<u8> {
    let mut list = offers(true);
    list.start_delay = Some(5);
    list.between_delay = Some(10);
    let mut first = list.messages.remove(0);
    first.min_display_duration = Some(3);
    first.max_display_duration = Some(10);
    first.random_id = vec![4];
    let mut second = first.clone();
    second.random_id = vec![6];
    let mut invalid = first.clone();
    invalid.random_id = vec![5];
    invalid.max_display_duration = Some(1);
    list.messages = vec![first.clone(), invalid, first, second];
    list.to_bytes()
}

#[derive(Default)]
struct Calls {
    videos: Vec<i32>,
    views: Vec<Vec<u8>>,
    clicks: Vec<messages::ClickSponsoredMessage>,
}

#[test]
fn fullscreen_uses_server_playtime_and_keeps_history_independent() {
    let log = Arc::new(Mutex::new(Calls::default()));
    let calls = Arc::clone(&log);
    let mut a = app(move |q| {
        if messages::GetHistory::from_bytes(q).is_ok() {
            return Reply::Result(movies());
        }
        if let Ok(req) = messages::GetSponsoredMessages::from_bytes(q) {
            if let Some(id) = req.msg_id {
                lock(&calls).videos.push(id);
                return Reply::Result(playlist());
            }
            return Reply::Result(offers(true).to_bytes());
        }
        if let Ok(req) = messages::ViewSponsoredMessage::from_bytes(q) {
            lock(&calls).views.push(req.random_id);
        }
        if let Ok(req) = messages::ClickSponsoredMessage::from_bytes(q) {
            lock(&calls).clicks.push(req);
        }
        Reply::Silence
    });
    let history_card = super::open(&mut a, CHANNEL);
    assert!(a.tick_until(|c| !c.snapshot_ref().active_messages.is_empty()));
    let start = || Command::SponsoredPlayback(Some((CHANNEL, i64::from(FILM))));
    a.client
        .dispatch(Command::SponsoredPlayback(Some((CHANNEL, -1))));
    a.client.dispatch(start());
    assert!(a.tick_until(|c| c.snapshot_ref().sponsored_video.is_some()));
    let plan = a
        .client
        .snapshot_ref()
        .sponsored_video
        .clone()
        .expect("video");
    assert_eq!(plan.offers.len(), 2);
    let at = |s| plan.window(Duration::from_secs(s));
    assert!(at(4).card.is_none());
    let first = at(5).card.expect("first").key.clone();
    assert_eq!(&*first.random_id, [4]);
    assert_eq!(at(5).next, Some(Duration::from_secs(3)));
    assert!(!at(7).dismissible);
    assert!(plan.dismiss(Duration::from_secs(7), &first).is_none());
    assert!(
        plan.dismiss(Duration::from_secs(8), &history_card)
            .is_none()
    );
    let skipped = plan.dismiss(Duration::from_secs(8), &first).expect("skip");
    assert_eq!(skipped, Duration::from_secs(15));
    assert!(at(14).dismissible);
    assert_eq!(at(15).next, Some(Duration::from_secs(10)));
    assert!(at(24).card.is_none());
    assert_eq!(&*at(25).card.expect("second").key.random_id, [6]);
    assert_eq!(at(35), VideoWindow::default());
    a.client.dispatch(start());
    a.client
        .dispatch(Command::Sponsored(first.clone(), Action::Viewed));
    a.client
        .dispatch(Command::Sponsored(first.clone(), Action::Viewed));
    a.client.dispatch(Command::Sponsored(
        first.clone(),
        Action::Open(SponsoredTarget::Link),
    ));
    a.client.dispatch(Command::SponsoredPlayback(None));
    a.client.dispatch(Command::Sponsored(
        first,
        Action::Open(SponsoredTarget::Link),
    ));
    assert!(a.tick_until(
        |c| c.snapshot_ref().sponsored_video.is_none() && !lock(&log).clicks.is_empty()
    ));
    assert_eq!(
        a.client
            .snapshot_ref()
            .sponsored
            .as_ref()
            .expect("history offer")
            .key,
        history_card
    );
    a.client.dispatch(start());
    assert!(a.tick_until(|c| c.snapshot_ref().sponsored_video.is_some()));
    let recorded = lock(&log);
    assert_eq!(recorded.videos, [FILM, FILM]);
    assert_eq!(recorded.views, [vec![4]]);
    assert_eq!(recorded.clicks.len(), 1);
    assert!(recorded.clicks[0].fullscreen && !recorded.clicks[0].media);
}
