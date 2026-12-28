//! The topic rows of a forum: what Telegram sends, what a new message changes and what is read.

use std::collections::HashMap;

use crangram_client::{
    ChatMessage, ForumList, ForumPaging, ForumRequest, ForumTopicSummary, TopicHistory,
    forum::{TopicNews, read_topic, receive_message, topic_of, topic_rows},
    updates::extract_chat_message,
};
use crangram_tl::{
    TlDeserialize, TlSerialize, TlWriter,
    api::{enums, types},
};

const FORUM: i64 = 700;
const DAY: i32 = 86_400;

fn message(id: i32, date: i32, text: &str, topic: Option<i32>) -> enums::Message {
    let mut wire = TlWriter::new();
    wire.write_u32(types::Message::CONSTRUCTOR_ID);
    wire.write_u32(if topic.is_some() { 1 << 3 } else { 0 });
    wire.write_u32(0);
    wire.write_i32(id);
    types::PeerChannel { channel_id: FORUM }.serialize_boxed(&mut wire);
    if let Some(topic) = topic {
        wire.write_u32(types::MessageReplyHeader::CONSTRUCTOR_ID);
        wire.write_u32((1 << 3) | (1 << 4));
        wire.write_i32(topic);
    }
    wire.write_i32(date);
    wire.write_str(text);
    enums::Message::from_bytes(wire.as_slice()).expect("message")
}

fn chat_message(id: i32, date: i32, text: &str, topic: i32) -> (enums::Message, ChatMessage) {
    let raw = message(id, date, text, Some(topic));
    let mut shown = extract_chat_message(&raw, &HashMap::new(), &HashMap::new(), date)
        .expect("chat message")
        .message;
    shown.sender_name = "Alice Smith".into();
    (raw, shown)
}

fn topic(id: i32, title: &str, last: i32, flags: u32) -> enums::ForumTopic {
    let mut wire = TlWriter::new();
    wire.write_u32(types::ForumTopic::CONSTRUCTOR_ID);
    wire.write_u32(flags);
    wire.write_i32(id);
    wire.write_i32(DAY);
    types::PeerChannel { channel_id: FORUM }.serialize_boxed(&mut wire);
    wire.write_str(title);
    wire.write_i32(0x6F_B9_F0);
    wire.write_i32(last);
    wire.write_i32(last - 2);
    wire.write_i32(0);
    wire.write_i32(2);
    wire.write_i32(0);
    wire.write_i32(0);
    wire.write_i32(0);
    types::PeerUser { user_id: 5 }.serialize_boxed(&mut wire);
    wire.write_u32(types::PeerNotifySettings::CONSTRUCTOR_ID);
    wire.write_u32(0);
    enums::ForumTopic::from_bytes(wire.as_slice()).expect("topic")
}

const PINNED: u32 = 1 << 3;
const HIDDEN: u32 = 1 << 6;

fn rows() -> Vec<ForumTopicSummary> {
    let response = types::messages::ForumTopics {
        order_by_create_date: false,
        top_icons: None,
        count: 4,
        topics: vec![
            topic(TopicHistory::GENERAL, "General", 90, HIDDEN),
            topic(42, "Rules", 60, PINNED),
            topic(61, "Questions", 80, 0),
            topic(77, "Releases", 70, 0),
        ],
        messages: vec![message(80, 3 * DAY, "How do I start?\nThanks", Some(61))],
        chats: vec![],
        users: vec![],
        pts: 1,
    };
    topic_rows(response, &HashMap::new(), &HashMap::new(), 3 * DAY + 60)
}

fn ids(rows: &[ForumTopicSummary]) -> Vec<i32> {
    rows.iter().map(|row| row.id).collect()
}

#[test]
fn a_row_previews_the_last_message_and_a_hidden_topic_has_no_row() {
    let rows = rows();
    assert_eq!(ids(&rows), [42, 61, 77]);
    let asked = &rows[1];
    assert!(asked.preview.ends_with("How do I start?"), "{asked:?}");
    assert_eq!(asked.time_label, "00:00");
    assert_eq!((asked.unread_count, asked.read_max_id), (2, 78));
    assert_eq!(asked.colour, 0x6F_B9_F0);
    assert!(rows[0].pinned && !asked.pinned);
}

#[test]
fn a_new_message_moves_its_topic_under_the_pinned_ones() {
    let mut rows = rows();
    let (raw, shown) = chat_message(91, 3 * DAY, "0.34 is out", 77);
    assert_eq!(topic_of(&raw), 77);
    let news = receive_message(&mut rows, &shown, 77, 3 * DAY + 60);
    assert_eq!(news, TopicNews::Shown);
    assert_eq!(ids(&rows), [42, 77, 61]);
    assert_eq!(rows[1].preview, "Alice: 0.34 is out");
    assert_eq!((rows[1].unread_count, rows[1].top_message), (3, 91));

    // An older message that comes late changes nothing.
    let (_, late) = chat_message(65, 2 * DAY, "late", 77);
    receive_message(&mut rows, &late, 77, 3 * DAY + 60);
    assert_eq!(rows[1].preview, "Alice: 0.34 is out");
    assert_eq!(
        receive_message(&mut rows, &shown, 500, 3 * DAY + 60),
        TopicNews::UnknownTopic
    );
}

#[test]
fn a_topic_is_read_once_and_only_its_own_messages_leave_the_count() {
    let mut rows = rows();
    assert_eq!(read_topic(&mut rows, 61, 79), Some(0));
    assert_eq!(rows[1].unread_count, 2);
    assert_eq!(read_topic(&mut rows, 61, 80), Some(2));
    assert_eq!(read_topic(&mut rows, 61, 80), None);
    assert_eq!(rows.iter().map(|row| row.unread_count).sum::<u32>(), 4);
}

#[test]
fn a_message_without_a_topic_belongs_to_the_general_one() {
    assert_eq!(
        topic_of(&message(9, DAY, "hello", None)),
        TopicHistory::GENERAL
    );
}

fn forum_peer() -> enums::InputPeer {
    enums::InputPeer::Channel(types::InputPeerChannel {
        channel_id: FORUM,
        access_hash: 0,
    })
}

fn page(count: i32, topics: Vec<enums::ForumTopic>) -> types::messages::ForumTopics {
    let messages = topics
        .iter()
        .filter_map(|item| match item {
            enums::ForumTopic::ForumTopic(t) => Some(message(
                t.top_message,
                DAY + t.top_message,
                "preview",
                Some(t.id),
            )),
            enums::ForumTopic::Deleted(_) => None,
        })
        .collect();
    types::messages::ForumTopics {
        order_by_create_date: false,
        top_icons: None,
        count,
        topics,
        messages,
        chats: vec![],
        users: vec![],
        pts: 1,
    }
}

fn apply(list: &mut ForumList, response: types::messages::ForumTopics) {
    list.apply_page(response, &HashMap::new(), &HashMap::new(), 2 * DAY, |id| {
        (id == 77).then(|| "Local draft".to_owned())
    });
}

#[test]
fn short_pages_use_the_server_order_even_when_general_is_hidden() {
    let mut list = ForumList::default();
    let first = list
        .request(forum_peer(), ForumRequest::Refresh)
        .expect("first page");
    assert_eq!(
        (first.offset_date, first.offset_id, first.offset_topic),
        (0, 0, 0)
    );
    assert_eq!(list.paging(), ForumPaging::Loading);
    assert!(list.request(forum_peer(), ForumRequest::Continue).is_none());
    apply(
        &mut list,
        page(
            5,
            vec![
                topic(42, "Rules", 60, PINNED),
                topic(61, "Releases", 81, 0),
                topic(TopicHistory::GENERAL, "General", 79, HIDDEN),
            ],
        ),
    );
    assert_eq!(ids(list.rows()), [42, 61]);
    let second = list
        .request(forum_peer(), ForumRequest::Continue)
        .expect("short page continues");
    assert_eq!(
        (second.offset_date, second.offset_id, second.offset_topic),
        (DAY + 79, 79, TopicHistory::GENERAL)
    );
    apply(
        &mut list,
        page(
            5,
            vec![
                topic(61, "Releases", 81, 0),
                topic(77, "Photos", 78, 0),
                topic(70, "Questions", 77, 0),
            ],
        ),
    );
    assert_eq!(ids(list.rows()), [42, 61, 77, 70]);
    assert_eq!(list.rows()[2].draft.as_deref(), Some("Local draft"));
    assert_eq!(list.paging(), ForumPaging::Complete);
    assert!(list.request(forum_peer(), ForumRequest::Continue).is_none());
}

#[test]
fn a_failed_page_retries_the_same_cursor_and_a_repeat_stops_paging() {
    let mut list = ForumList::default();
    list.request(forum_peer(), ForumRequest::Refresh)
        .expect("first page");
    let mut created = page(5, vec![topic(61, "Questions", 80, 0)]);
    created.order_by_create_date = true;
    apply(&mut list, created);
    let next = list
        .request(forum_peer(), ForumRequest::Continue)
        .expect("second page");
    assert_eq!(next.offset_date, DAY);
    list.fail();
    assert_eq!(list.paging(), ForumPaging::Retry);
    assert_eq!(ids(list.rows()), [61]);
    let retry = list
        .request(forum_peer(), ForumRequest::Continue)
        .expect("retry");
    assert_eq!(
        (retry.offset_date, retry.offset_id, retry.offset_topic),
        (DAY, 80, 61)
    );
    apply(&mut list, page(5, vec![topic(61, "Questions", 80, 0)]));
    assert_eq!(ids(list.rows()), [61]);
    assert_eq!(list.paging(), ForumPaging::Complete);
}

#[test]
fn refreshing_the_front_preserves_the_cached_tail_and_removes_deleted_topics() {
    let mut list = ForumList::default();
    list.request(forum_peer(), ForumRequest::Refresh)
        .expect("first page");
    apply(
        &mut list,
        page(
            4,
            vec![
                topic(42, "Rules", 70, PINNED),
                topic(61, "Chat", 80, 0),
                topic(77, "Photos", 75, 0),
                topic(88, "Archive", 50, 0),
            ],
        ),
    );
    list.request(forum_peer(), ForumRequest::Refresh)
        .expect("refresh");
    apply(
        &mut list,
        page(
            4,
            vec![topic(42, "Rules", 90, PINNED), topic(91, "New", 89, 0)],
        ),
    );
    assert_eq!(ids(list.rows()), [42, 91, 61, 77, 88]);
    list.request(forum_peer(), ForumRequest::Continue)
        .expect("continue");
    apply(
        &mut list,
        page(
            4,
            vec![
                topic(61, "Chat", 80, 0),
                topic(77, "Photos", 75, 0),
                enums::ForumTopic::Deleted(types::ForumTopicDeleted { id: 88 }),
            ],
        ),
    );
    assert_eq!(ids(list.rows()), [42, 91, 61, 77]);
    assert_eq!(list.rows()[3].draft.as_deref(), Some("Local draft"));
    assert_eq!(list.paging(), ForumPaging::Complete);
}

#[test]
fn a_page_boundary_does_not_limit_a_forum_to_forty_topics() {
    let mut list = ForumList::default();
    let first = list
        .request(forum_peer(), ForumRequest::Refresh)
        .expect("first request");
    let last = first.limit + 1;
    apply(
        &mut list,
        page(
            first.limit + 1,
            (2..=last)
                .map(|id| topic(id, "Thread", 500 - id, 0))
                .collect(),
        ),
    );
    let next = list
        .request(forum_peer(), ForumRequest::Continue)
        .expect("one more");
    assert_eq!((next.offset_topic, next.offset_id), (last, 500 - last));
    apply(
        &mut list,
        page(first.limit + 1, vec![topic(last + 1, "Last", 400, 0)]),
    );
    assert_eq!(list.rows().last().map(|t| t.title.as_str()), Some("Last"));
    assert_eq!(list.paging(), ForumPaging::Complete);
}

#[test]
fn an_update_during_refresh_keeps_its_preview_and_position_below_pins() {
    let mut list = ForumList::default();
    let original = || {
        page(
            4,
            vec![
                topic(42, "Rules", 70, PINNED),
                topic(61, "Chat", 80, 0),
                topic(77, "Photos", 75, 0),
            ],
        )
    };
    list.request(forum_peer(), ForumRequest::Refresh)
        .expect("first page");
    apply(&mut list, original());
    list.request(forum_peer(), ForumRequest::Refresh)
        .expect("refresh");
    let (_, message) = chat_message(88, DAY + 88, "Live preview", 77);
    assert_eq!(list.observe(&message, 77, DAY + 90), TopicNews::Shown);
    apply(&mut list, original());
    assert_eq!(ids(list.rows()), [42, 77, 61]);
    let row = &list.rows()[1];
    assert_eq!(row.unread_count, 3);
    assert!(row.preview.contains("Live preview"));
    let next = list
        .request(forum_peer(), ForumRequest::Continue)
        .expect("more");
    assert_eq!((next.offset_topic, next.offset_id), (77, 75));
    apply(&mut list, page(4, vec![topic(89, "Archive", 73, 0)]));
    assert_eq!(ids(list.rows()), [42, 77, 61, 89]);

    // A later request can reflect a deletion of the latest message on the server.
    list.request(forum_peer(), ForumRequest::Refresh)
        .expect("later request");
    apply(&mut list, original());
    assert_eq!(list.rows()[2].top_message, 75);
}
