//! Discussion routing and paging against synthetic Telegram wire records.

use crangram_client::{
    Discussion, DiscussionMessage, DiscussionStatus, DiscussionTarget, PostComments,
    client::DiscussionPeer, updates::extract_chat_message,
};
use crangram_tl::{
    TlDeserialize, TlSerialize, TlWriter,
    api::{enums, types},
};

const GROUP: i64 = 91;
const CHANNEL: i64 = 45;

fn message(peer: i64, id: i32, replies: Option<types::MessageReplies>) -> enums::Message {
    let mut data = TlWriter::new();
    data.write_u32(types::Message::CONSTRUCTOR_ID);
    data.write_u32(if replies.is_some() {
        1 << 23 | 1 << 14
    } else {
        0
    });
    data.write_u32(0);
    data.write_i32(id);
    types::PeerChannel { channel_id: peer }.serialize_boxed(&mut data);
    data.write_i32(1);
    data.write_str("Example");
    if let Some(info) = replies {
        info.serialize_boxed(&mut data);
    }
    enums::Message::from_bytes(data.as_slice()).expect("message")
}

fn forward(flags: u32) -> types::messages::DiscussionMessage {
    let mut group = TlWriter::new();
    group.write_u32(types::Channel::CONSTRUCTOR_ID);
    group.write_u32((1 << 8) | (1 << 13) | flags);
    group.write_u32(0);
    group.write_i64(GROUP);
    group.write_i64(123);
    group.write_str("Discussion");
    types::ChatPhotoEmpty.serialize_boxed(&mut group);
    group.write_i32(1);
    types::messages::DiscussionMessage {
        messages: vec![message(GROUP, 47, None), message(GROUP, 32, None)],
        max_id: Some(47),
        read_inbox_max_id: None,
        read_outbox_max_id: None,
        unread_count: 0,
        chats: vec![enums::Chat::from_bytes(group.as_slice()).expect("supergroup")],
        users: vec![],
    }
}

fn post(group_id: Option<i64>) -> Option<PostComments> {
    let post = message(
        CHANNEL,
        9,
        Some(types::MessageReplies {
            comments: group_id.is_some(),
            channel_id: group_id,
            replies: 0,
            replies_pts: 1,
            recent_repliers: None,
            max_id: None,
            read_max_id: None,
        }),
    );
    extract_chat_message(&post, &Default::default(), &Default::default(), 1)
        .expect("post")
        .message
        .comments
}

#[test]
fn ordinary_reply_counts_do_not_enable_comments() {
    assert!(post(None).is_none());
    assert_eq!(
        post(Some(GROUP)),
        Some(PostComments {
            group_id: GROUP,
            count: 0
        })
    );
}

#[test]
fn reading_and_posting_use_the_forward_in_the_linked_group() {
    let info = post(Some(GROUP)).expect("comment section");
    let thread = DiscussionPeer::from_forward(info, &forward(0)).expect("thread");
    let page = thread.replies(Some(44)).expect("replies");
    assert_eq!(page.msg_id, 32);
    assert_eq!(page.offset_id, 44);
    assert!(matches!(
        page.peer,
        enums::InputPeer::Channel(types::InputPeerChannel {
            channel_id: GROUP,
            access_hash: 123
        })
    ));
    let send = thread.send_text(" Comment ", 7).expect("send");
    assert_eq!(send.peer, page.peer);
    assert_eq!(send.message, "Comment");
    assert!(!send.clear_draft);
    let Some(enums::InputReplyTo::Message(header)) = send.reply_to else {
        panic!("missing reply")
    };
    assert_eq!(header.reply_to_msg_id, 32);
    assert_eq!(header.top_msg_id, None);
    assert!(thread.send_text("   ", 8).is_none());
}

#[test]
fn missing_and_mismatched_forwards_are_rejected() {
    let info = post(Some(GROUP)).expect("comment section");
    let mut result = forward(0);
    result.messages = vec![message(CHANNEL, 9, None)];
    assert!(DiscussionPeer::from_forward(info, &result).is_none());
    result.messages.clear();
    assert!(DiscussionPeer::from_forward(info, &result).is_none());
}

#[test]
fn a_group_with_join_to_send_allows_reading_without_posting() {
    let info = post(Some(GROUP)).expect("comment section");
    let thread =
        DiscussionPeer::from_forward(info, &forward((1 << 2) | (1 << 28))).expect("thread");
    assert!(thread.replies(None).is_some());
    assert!(thread.send_text("Comment", 7).is_none());
}

fn row(id: i32) -> DiscussionMessage {
    DiscussionMessage {
        id,
        author: String::new(),
        text: id.to_string(),
        time: String::new(),
        outgoing: false,
    }
}

#[test]
fn older_pages_and_refresh_keep_chronological_unique_rows() {
    let mut view = Discussion {
        target: DiscussionTarget {
            channel_id: CHANNEL,
            post_id: Some(9),
        },
        title: String::new(),
        post: None,
        messages: vec![],
        has_more: false,
        can_send: true,
        status: DiscussionStatus::Loading,
        sent: 0,
    };
    view.merge_page([row(5), row(4), row(4)], None, 4);
    assert!(view.has_more);
    view.merge_page([row(4), row(3), row(2)], Some(4), 4);
    assert!(!view.has_more);
    view.merge_page([row(6), row(4)], None, 4);
    assert_eq!(view.messages, [row(2), row(3), row(4), row(6)]);
    view.merge_page([], None, 0);
    assert!(view.messages.is_empty());
    assert!(!view.has_more);
}

fn reply(group: i64, parent: i32, root: Option<i32>) -> enums::Message {
    let mut comment = message(group, 80, None);
    let enums::Message::Message(item) = &mut comment else {
        panic!("message")
    };
    let mut header = TlWriter::new();
    header.write_u32(types::MessageReplyHeader::CONSTRUCTOR_ID);
    header.write_u32((1 << 4) | if root.is_some() { 1 << 1 } else { 0 });
    header.write_i32(parent);
    if let Some(id) = root {
        header.write_i32(id);
    }
    item.reply_to =
        Some(enums::MessageReplyHeader::from_bytes(header.as_slice()).expect("reply header"));
    comment
}

#[test]
fn incoming_replies_match_both_group_and_thread() {
    let info = post(Some(GROUP)).expect("comment section");
    let thread = DiscussionPeer::from_forward(info, &forward(0)).expect("thread");
    assert!(thread.contains(&reply(GROUP, 32, None)));
    assert!(thread.contains(&reply(GROUP, 47, Some(32))));
    assert!(!thread.contains(&reply(GROUP, 47, Some(18))));
    assert!(!thread.contains(&reply(CHANNEL, 32, None)));
    assert!(!thread.contains(&message(GROUP, 44, None)));
}

#[test]
fn forwarding_respects_protection_on_a_discussion_or_individual_comment() {
    use crangram_client::updates::extract_chat_record;

    for (group_flags, protected, expected_id) in [
        (0, false, Some(47)),
        (1 << 27, false, None),
        (0, true, None),
    ] {
        let mut discussion = forward(group_flags);
        let group = extract_chat_record(&discussion.chats[0]).expect("group");
        let enums::Message::Message(comment) = &mut discussion.messages[0] else {
            panic!("expected comment");
        };
        comment.noforwards = protected;
        let extracted = extract_chat_message(
            &discussion.messages[0],
            &Default::default(),
            &[(GROUP, group)].into(),
            1,
        )
        .expect("comment");
        assert_eq!(extracted.message.forward_id(extracted.chat), expected_id);
    }
}
