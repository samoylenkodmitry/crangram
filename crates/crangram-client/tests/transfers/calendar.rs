//! Calendar reads never replace the timeline or queue original photos.
use crangram_client::{
    CalendarSource, CalendarStatus, CalendarWindow, ClientCommand, HistoryDay, SharedMediaTab,
};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{
        enums,
        functions::messages::{GetHistory, GetReplies, GetSearchResultsCalendar},
        types,
    },
};

use crate::support::{CHAT, Reply, SignedIn, history, photo};

const START: i32 = 1_699_920_000;
const DAY: i32 = 86_400;

fn day(offset: i32) -> HistoryDay {
    HistoryDay::from_unix_seconds(i64::from(START + offset * DAY)).expect("UTC date")
}

fn window(topic: Option<i32>) -> CalendarWindow {
    CalendarWindow {
        source: CalendarSource::History(CHAT, topic),
        first: day(0),
        last: day(5),
    }
}

fn photos() -> types::messages::Messages {
    let items = (1..=5).map(|id| (id, photo(id, 512))).collect::<Vec<_>>();
    let mut page = types::messages::Messages::from_bytes(&history(&items)).expect("history");
    for row in &mut page.messages {
        let enums::Message::Message(m) = row else {
            panic!("photo")
        };
        m.date = START + (m.id - 1) * DAY;
        let Some(enums::MessageMedia::Photo(media)) = m.media.as_mut() else {
            panic!("photo")
        };
        media.spoiler = m.id == 2;
        media.ttl_seconds = (m.id == 3).then_some(5);
        m.noforwards = m.id == 4;
        let Some(enums::Photo::Photo(p)) = media.photo.as_mut() else {
            panic!("photo")
        };
        p.sizes.push(enums::PhotoSize::PhotoCachedSize(Box::new(
            types::PhotoCachedSize {
                r#type: "s".into(),
                w: 2,
                h: 2,
                bytes: vec![1, 2, 3],
            },
        )));
    }
    page
}

#[test]
fn all_messages_general_and_a_topic_use_their_own_dates_without_replacing_history() {
    for topic in [None, Some(1), Some(42)] {
        let mut app = SignedIn::new(move |data| {
            let (scope, end) = if let Ok(q) = GetHistory::from_bytes(data) {
                (None, q.offset_date)
            } else if let Ok(q) = GetReplies::from_bytes(data) {
                (Some(q.msg_id), q.offset_date)
            } else {
                return Reply::Silence;
            };
            if end == 0 {
                return Reply::Result(history(&[]));
            }
            assert_eq!((scope, end), (topic, START + 6 * DAY));
            Reply::Result(photos().to_bytes())
        });
        app.client.tick();
        if topic.is_some() {
            app.client.dispatch(ClientCommand::SelectForumTopic {
                chat: CHAT,
                topic_id: topic,
            });
            app.client.tick();
        }
        let mut query = window(topic);
        query.first = day(1);
        app.client.dispatch(ClientCommand::LoadCalendar(query));
        app.client.tick();
        let state = app.client.snapshot_ref();
        let dates = state.calendar.as_ref().expect("calendar");
        assert_eq!(dates.status, CalendarStatus::Complete);
        assert!(state.active_messages.is_empty());
        assert_eq!(dates.days.len(), 4);
        assert!(!dates.days.contains_key(&day(0)));
        for n in 1..=3 {
            assert_eq!(dates.days[&day(n)], None);
        }
        assert_eq!(dates.days[&day(4)].as_deref(), Some([1, 2, 3].as_slice()));
        app.client
            .dispatch(ClientCommand::CloseCalendar(query.source));
        app.client.tick();
        assert!(app.client.snapshot_ref().calendar.is_none());
    }
}

#[test]
fn profile_calendar_uses_its_media_filter_and_marks_days_with_no_inline_image() {
    let mut app = SignedIn::new(move |data| {
        let Ok(q) = GetSearchResultsCalendar::from_bytes(data) else {
            return Reply::Silence;
        };
        assert!(matches!(
            q.filter,
            enums::MessagesFilter::InputMessagesFilterPhotoVideo(_)
        ));
        assert_eq!(q.offset_date, START + DAY * 6);
        Reply::Result(
            types::messages::SearchResultsCalendar {
                inexact: false,
                count: 6,
                min_date: START,
                min_msg_id: 1,
                offset_id_offset: None,
                periods: vec![types::SearchResultsCalendarPeriod {
                    date: START + 5 * DAY,
                    min_msg_id: 6,
                    max_msg_id: 6,
                    count: 1,
                }],
                messages: photos().messages,
                users: vec![],
                chats: vec![],
            }
            .to_bytes(),
        )
    });
    app.client.tick();
    app.client.dispatch(ClientCommand::OpenChatInfo(CHAT));
    let mut query = window(None);
    query.source = CalendarSource::Shared(CHAT, SharedMediaTab::Media);
    app.client.dispatch(ClientCommand::LoadCalendar(query));
    app.client.tick();
    let dates = app
        .client
        .snapshot_ref()
        .calendar
        .as_ref()
        .expect("calendar");
    assert_eq!(dates.days[&day(5)], None);
    assert!(dates.days[&day(0)].is_some());
    assert_eq!(dates.days.len(), 6);
    app.client.dispatch(ClientCommand::CloseChatInfo);
    app.client.tick();
    assert!(app.client.snapshot_ref().calendar.is_none());
}

#[test]
fn failure_is_local_and_a_new_month_ignores_the_older_response() {
    let mut app = SignedIn::new(move |data| {
        let Ok(q) = GetHistory::from_bytes(data) else {
            return Reply::Silence;
        };
        match q.offset_date {
            0 => Reply::Result(history(&[])),
            d if d == START + 6 * DAY => Reply::Error(400, "DATE_INVALID".into()),
            _ => Reply::Result(photos().to_bytes()),
        }
    });
    app.client.tick();
    let mut q = window(None);
    app.client.dispatch(ClientCommand::LoadCalendar(q));
    app.client.tick();
    assert_eq!(
        app.client
            .snapshot_ref()
            .calendar
            .as_ref()
            .expect("calendar")
            .status,
        CalendarStatus::Failed
    );
    assert!(app.client.snapshot_ref().status_banner.is_none());
    app.client.dispatch(ClientCommand::LoadCalendar(q));
    q.last = day(1);
    app.client.dispatch(ClientCommand::LoadCalendar(q));
    app.client.tick();
    let page = app
        .client
        .snapshot_ref()
        .calendar
        .as_ref()
        .expect("calendar");
    assert_eq!(page.status, CalendarStatus::Complete);
    assert_eq!(page.days.len(), 2);
    assert_eq!(page.window, q);
}

#[test]
fn a_busy_day_is_skipped_once_even_if_the_server_repeats_its_page() {
    let mut first = true;
    let mut app = SignedIn::new(move |data| {
        let Ok(q) = GetHistory::from_bytes(data) else {
            return Reply::Silence;
        };
        if q.offset_date == 0 {
            return Reply::Result(history(&[]));
        }
        assert_eq!(q.offset_date, START + if first { 6 * DAY } else { 4 * DAY });
        first = false;
        let mut page = photos();
        let busy = page.messages.pop().expect("a photo");
        page.messages = (1..=q.limit)
            .map(|id| {
                let mut m = busy.clone();
                if let enums::Message::Message(row) = &mut m {
                    row.id = id;
                }
                m
            })
            .collect();
        Reply::Result(page.to_bytes())
    });
    app.client.tick();
    let q = window(None);
    app.client.dispatch(ClientCommand::LoadCalendar(q));
    app.client.tick();
    assert_eq!(
        app.client
            .snapshot_ref()
            .calendar
            .as_ref()
            .expect("first")
            .status,
        CalendarStatus::More(day(3))
    );
    app.client.dispatch(ClientCommand::MoreCalendar(q));
    app.client.tick();
    let page = app.client.snapshot_ref().calendar.as_ref().expect("second");
    assert_eq!(page.days.len(), 1);
    assert_eq!(page.status, CalendarStatus::Complete);
}
