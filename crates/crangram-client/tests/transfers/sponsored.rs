//! Public client integration with a scripted Telegram connection.
mod video;
use std::sync::{Arc, Mutex};

use crangram_client::{
    ChatId, ClientCommand as Command, ReportStep, SponsoredAction as Action, SponsoredKey,
};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{enums, functions::messages, types},
};

use super::{
    bot_interactions::sample_bot_user,
    support::{
        Reply, SignedIn,
        blobs::lock,
        channel::{ChannelKind, channel, dialog_for_channel},
    },
};

const CHANNEL: ChatId = ChatId::Channel(51);
const BOT: ChatId = ChatId::User(977);

fn app(mut answer: impl FnMut(&[u8]) -> Reply + Send + 'static) -> SignedIn {
    let mut app = SignedIn::new(move |data| {
        if let Ok(req) = messages::GetDialogs::from_bytes(data)
            && req.folder_id != Some(1)
        {
            return Reply::Result(
                types::messages::Dialogs {
                    dialogs: vec![dialog_for_channel(51), dialog_for_channel(52)],
                    chats: vec![
                        channel(51, "Updates", ChannelKind::Broadcast),
                        channel(52, "Discussion", ChannelKind::Supergroup),
                    ],
                    messages: vec![],
                    topics: None,
                    users: vec![sample_bot_user(977, 101, "Coffee", "coffee_bot")],
                }
                .to_bytes(),
            );
        }
        answer(data)
    });
    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.len() == 2));
    app
}
fn batch(reportable: bool) -> Reply {
    Reply::Result(offers(reportable).to_bytes())
}

fn offers(reportable: bool) -> types::messages::SponsoredMessages {
    types::messages::SponsoredMessages {
        posts_between: None,
        start_delay: None,
        between_delay: None,
        first_after_posts: None,
        messages: vec![types::SponsoredMessage {
            recommended: !reportable,
            can_report: reportable,
            random_id: vec![0, 229, 17],
            url: "https://example.org/offer".into(),
            title: "Coffee".into(),
            message: "☕ Daily".into(),
            entities: Some(vec![enums::MessageEntity::Bold(types::MessageEntityBold {
                offset: 2,
                length: 5,
            })]),
            button_text: "About".into(),
            sponsor_info: Some("Example".into()),
            additional_info: Some("One cup".into()),
            photo: None,
            media: None,
            color: None,
            min_display_duration: None,
            max_display_duration: None,
        }],
        chats: vec![],
        users: vec![],
    }
}

#[test]
fn channel_history_keeps_spacing_and_accounts_for_each_offer_separately() {
    let views = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&views);
    let mut a = app(move |q| {
        if messages::GetSponsoredMessages::from_bytes(q).is_ok() {
            let mut list = offers(true);
            list.posts_between = Some(3);
            list.first_after_posts = Some(2);
            let mut second = list.messages[0].clone();
            second.random_id = vec![9];
            list.messages.push(second.clone());
            list.messages.push(second);
            return Reply::Result(list.to_bytes());
        }
        if let Ok(req) = messages::ViewSponsoredMessage::from_bytes(q) {
            lock(&seen).push(req.random_id);
        }
        if let Ok(req) = messages::ReportSponsoredMessage::from_bytes(q) {
            assert_eq!(req.random_id, [9]);
            return Reply::Result(types::channels::SponsoredMessageReportResultReported.to_bytes());
        }
        Reply::Silence
    });
    a.client.dispatch(Command::OpenChat(Some(CHANNEL)));
    assert!(
        a.tick_until(|c| c.snapshot_ref().sponsored_history.is_some()
            || c.snapshot_ref().sponsored.is_some())
    );
    let snapshot = a.client.snapshot_ref();
    assert!(snapshot.sponsored.is_none());
    let history = snapshot.sponsored_history.as_ref().expect("channel offers");
    assert_eq!(history.first_after_posts.get(), 2);
    assert_eq!(history.posts_between.get(), 3);
    assert_eq!(history.cards.len(), 2);
    let first = history.cards[0].key.clone();
    let second = history.cards[1].key.clone();
    for key in [&first, &second, &first, &second] {
        a.client
            .dispatch(Command::Sponsored(key.clone(), Action::Viewed));
    }
    a.client
        .dispatch(Command::Sponsored(second.clone(), Action::Report));
    assert!(a.tick_until(|c| {
        c.snapshot_ref()
            .sponsored_history
            .as_ref()
            .is_some_and(|h| h.cards.len() == 1 && h.cards[0].key == first)
    }));
    a.client.dispatch(Command::Sponsored(first, Action::Viewed));
    a.client
        .dispatch(Command::Sponsored(second, Action::Viewed));
    open(&mut a, BOT);
    assert!(a.client.snapshot_ref().sponsored_history.is_none());
    assert_eq!(*lock(&views), [vec![0, 229, 17], vec![9]]);
}

fn open(app: &mut SignedIn, chat: ChatId) -> SponsoredKey {
    app.client.dispatch(Command::OpenChat(Some(chat)));
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .sponsored
            .as_ref()
            .is_some_and(|s| s.key.chat == chat)
    }));
    let card = app.client.snapshot_ref().sponsored.as_ref().expect("card");
    assert_eq!(card.sponsor.as_deref(), Some("Example"));
    let span = &card.entities[0];
    assert_eq!(&card.text[span.start..span.end], "Daily");
    card.key.clone()
}
pub(super) fn options(label: &str, token: u8) -> Reply {
    Reply::Result(
        types::channels::SponsoredMessageReportResultChooseOption {
            title: label.into(),
            options: vec![types::SponsoredMessageReportOption {
                text: "Misleading".into(),
                option: vec![0, token],
            }],
        }
        .to_bytes(),
    )
}
pub(super) fn at(app: &mut SignedIn, title: &str) {
    assert!(
        app.tick_until(|c| c
            .snapshot_ref()
            .report_flow
            .as_ref()
            .is_some_and(|r| !r.submitting
                && matches!(&r.step,ReportStep::ChooseOption{title:t,..} if t==title)))
    );
}
pub(super) fn choose(token: u8) -> Command {
    Command::ChooseReportOption {
        option: vec![0, token],
    }
}

#[test]
fn reports_follow_server_choices_and_only_remove_the_reported_offer() {
    let sent = Arc::new(Mutex::new(Vec::new()));
    let trace = Arc::clone(&sent);
    let mut a = app(move |q| {
        if let Ok(r) = messages::GetSponsoredMessages::from_bytes(q) {
            assert!(matches!(r.peer,enums::InputPeer::Channel(p) if p.channel_id==51));
            assert!(r.msg_id.is_none());
            return batch(true);
        }
        if let Ok(r) = messages::ReportSponsoredMessage::from_bytes(q) {
            assert_eq!(r.random_id, [0, 229, 17]);
            lock(&trace).push(r.option.clone());
            return match r.option.as_slice() {
                [] => options("Why?", 1),
                [0, 1] => options("Details", 2),
                [0, 2] => {
                    Reply::Result(types::channels::SponsoredMessageReportResultReported.to_bytes())
                }
                _ => panic!("unexpected option"),
            };
        }
        Reply::Silence
    });
    let key = open(&mut a, CHANNEL);
    let report = Command::Sponsored(key, Action::Report);
    a.client.dispatch(report.clone());
    a.client.dispatch(report);
    at(&mut a, "Why?");
    a.client.dispatch(choose(99));
    a.client.dispatch(choose(1));
    a.client.dispatch(choose(1));
    at(&mut a, "Details");
    a.client.dispatch(Command::ReportBack);
    at(&mut a, "Why?");
    a.client.dispatch(choose(1));
    at(&mut a, "Details");
    a.client.dispatch(choose(1));
    a.client.dispatch(choose(2));
    assert!(a.tick_until(|c| c.snapshot_ref().sponsored.is_none()
        && c.snapshot_ref().report_flow.as_ref().is_some_and(
            |r| matches!(&r.step,ReportStep::Submitted{summary} if summary.contains("reported"))
        )));
    assert_eq!(
        lock(&sent).as_slice(),
        [vec![], vec![0, 1], vec![0, 1], vec![0, 2]]
    );
}

#[test]
fn channels_and_bots_cache_offers_and_ignore_stale_clicks_and_duplicate_views() {
    let events = Arc::new(Mutex::new(Vec::new()));
    let sent = Arc::clone(&events);
    let mut a = app(move |q| {
        if let Ok(req) = messages::GetSponsoredMessages::from_bytes(q) {
            let label = match req.peer {
                enums::InputPeer::Channel(p) if p.channel_id == 51 => "channel",
                enums::InputPeer::User(p) if p.user_id == 977 && p.access_hash == 101 => "bot",
                _ => panic!("ineligible chat"),
            };
            lock(&sent).push(label);
            return batch(false);
        }
        if let Ok(req) = messages::ViewSponsoredMessage::from_bytes(q) {
            assert_eq!(req.random_id, [0, 229, 17]);
            lock(&sent).push("view");
        }
        if let Ok(req) = messages::ClickSponsoredMessage::from_bytes(q) {
            assert!(!req.media && !req.fullscreen);
            lock(&sent).push("click");
        }
        assert!(messages::ReportSponsoredMessage::from_bytes(q).is_err());
        Reply::Silence
    });
    for chat in [ChatId::User(45), ChatId::Channel(52)] {
        a.client.dispatch(Command::OpenChat(Some(chat)));
    }
    let key = open(&mut a, CHANNEL);
    a.client
        .dispatch(Command::Sponsored(key.clone(), Action::Report));
    for _ in 0..2 {
        a.client
            .dispatch(Command::Sponsored(key.clone(), Action::Viewed));
    }
    let bot = open(&mut a, BOT);
    a.client.dispatch(Command::Sponsored(
        key.clone(),
        Action::Open(crangram_client::SponsoredTarget::Link),
    ));
    a.client.dispatch(Command::Sponsored(bot, Action::Viewed));
    assert_eq!(open(&mut a, CHANNEL), key);
    a.client
        .dispatch(Command::Sponsored(key.clone(), Action::Viewed));
    a.client.dispatch(Command::Sponsored(
        key,
        Action::Open(crangram_client::SponsoredTarget::Link),
    ));
    assert!(a.tick_until(|_| lock(&events).contains(&"click")));
    assert_eq!(
        lock(&events).as_slice(),
        ["channel", "view", "bot", "view", "click"]
    );
    assert!(a.client.snapshot_ref().report_flow.is_none());
}

#[test]
fn a_premium_requirement_keeps_the_card_and_switching_chat_ends_the_report() {
    let mut a = app(|q| {
        if messages::GetSponsoredMessages::from_bytes(q).is_ok() {
            return batch(true);
        }
        if let Ok(r) = messages::ReportSponsoredMessage::from_bytes(q) {
            if r.option.is_empty() {
                return options("Hide", 3);
            }
            return Reply::Error(400, "PREMIUM_ACCOUNT_REQUIRED".into());
        }
        Reply::Silence
    });
    let key = open(&mut a, CHANNEL);
    a.client
        .dispatch(Command::Sponsored(key.clone(), Action::Report));
    at(&mut a, "Hide");
    a.client.dispatch(choose(3));
    assert!(a.tick_until(|c| {
        c.snapshot_ref()
            .report_flow
            .as_ref()
            .is_some_and(|r| r.error.as_deref().is_some_and(|s| s.contains("Premium")))
    }));
    assert_eq!(
        a.client
            .snapshot_ref()
            .sponsored
            .as_ref()
            .expect("retained")
            .key,
        key
    );
    a.client.dispatch(Command::OpenChat(Some(BOT)));
    assert!(a.tick_until(
        |c| c.snapshot_ref().active_chat == Some(BOT) && c.snapshot_ref().report_flow.is_none()
    ));
}

#[test]
fn expired_and_hidden_offers_leave_no_report_controls() {
    for hidden in [false, true] {
        let mut a = app(move |q| {
            if messages::GetSponsoredMessages::from_bytes(q).is_ok() {
                return batch(true);
            }
            if messages::ReportSponsoredMessage::from_bytes(q).is_ok() {
                if hidden {
                    return Reply::Result(
                        types::channels::SponsoredMessageReportResultAdsHidden.to_bytes(),
                    );
                }
                return Reply::Error(400, "AD_EXPIRED".into());
            }
            Reply::Silence
        });
        let key = open(&mut a, BOT);
        a.client.dispatch(Command::DismissBanner);
        a.client.dispatch(Command::Sponsored(key, Action::Report));
        assert!(a.tick_until(|c| c.snapshot_ref().sponsored.is_none()
            && c.snapshot_ref().report_flow.as_ref().is_some_and(|r| {
                if hidden {
                    matches!(&r.step,ReportStep::Submitted{summary} if summary.contains("hidden"))
                } else {
                    r.error.as_deref().is_some_and(|s| s.contains("expired"))
                }
            })));
        assert_eq!(
            a.client.snapshot_ref().status_banner,
            None,
            "An expired offer belongs in its own report dialog"
        );
    }
}

#[test]
fn an_unavailable_placement_never_puts_a_channel_error_over_the_next_chat() {
    let errors = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&errors);
    let mut a = app(move |wire| {
        if let Ok(request) = messages::GetSponsoredMessages::from_bytes(wire) {
            if let enums::InputPeer::Channel(channel) = request.peer {
                lock(&seen).push(channel.channel_id);
                return Reply::Error(400, "CHANNEL_INVALID".into());
            }
            return batch(false);
        }
        Reply::Silence
    });
    a.client.dispatch(Command::DismissBanner);
    a.client.dispatch(Command::OpenChat(Some(CHANNEL)));
    open(&mut a, BOT);
    assert_eq!(lock(&errors).as_slice(), [51]);
    assert_eq!(a.client.snapshot_ref().status_banner, None);
}
