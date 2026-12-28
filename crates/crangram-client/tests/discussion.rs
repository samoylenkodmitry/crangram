//! Discussion routing and paging against synthetic Telegram wire records.

use crangram_client::{
    ChatId, ChatMessage, DeliveryState, Discussion, DiscussionStatus, DiscussionTarget,
    PostComments, SendDeliveryMode, TextSpan, TextStyleKind, client::DiscussionPeer,
    updates::extract_chat_message,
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
fn nested_comment_replies_set_both_reply_to_and_top_msg_id_with_entities() {
    let info = post(Some(GROUP)).expect("comment section");
    let thread = DiscussionPeer::from_forward(info, &forward(0)).expect("thread");
    let rpc = thread
        .send_rich_text(
            "Nice fix",
            vec![TextSpan {
                start: 0,
                end: 4,
                kind: TextStyleKind::Bold,
            }],
            Some(47),
            SendDeliveryMode::Silent,
            99,
        )
        .expect("rich send");
    assert!(rpc.silent);
    assert!(!rpc.clear_draft);
    assert_eq!(rpc.entities.as_ref().map(Vec::len), Some(1));
    let Some(enums::InputReplyTo::Message(header)) = rpc.reply_to else {
        panic!("missing nested reply header")
    };
    assert_eq!(header.reply_to_msg_id, 47);
    assert_eq!(header.top_msg_id, Some(32));
    assert_eq!(thread.upload_reply_ids(Some(47)), (Some(47), Some(32)));
    assert_eq!(thread.upload_reply_ids(None), (Some(32), None));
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
    assert!(thread.needs_join());
    assert!(thread.replies(None).is_some());
    assert!(thread.send_text("Comment", 7).is_none());
}

fn row(id: i64, reply_to_id: Option<i64>) -> ChatMessage {
    ChatMessage {
        id,
        sender_id: Some(ChatId::User(501)),
        sender_name: "Alex".into(),
        outgoing: false,
        text: format!("msg {id}"),
        entities: Vec::new(),
        date: 1_700_000_000 + id as i32,
        time_label: "12:00".into(),
        edited: false,
        pinned: false,
        protected: false,
        comments: None,
        forwarded_from: None,
        forwarded_from_chat: None,
        reply_to_id,
        reply_preview: None,
        delivery: DeliveryState::Read,
        reactions: Vec::new(),
        attachment: None,
        ttl_seconds: 0,
        ttl_remaining_secs: None,
        is_service: false,
        views: None,
        post_author: None,
        grouped_id: None,
    }
}

#[test]
fn older_pages_and_refresh_keep_chronological_unique_rows() {
    let mut view = Discussion {
        target: DiscussionTarget {
            channel_id: CHANNEL,
            post_id: Some(9),
        },
        group_chat: Some(ChatId::Channel(GROUP)),
        root_chat: Some(ChatId::Channel(CHANNEL)),
        root_id: Some(32),
        title: String::new(),
        avatar_bytes: None,
        post: None,
        root_messages: vec![],
        messages: vec![],
        has_more: false,
        can_send: true,
        needs_join: false,
        status: DiscussionStatus::Loading,
        sent: 0,
    };
    view.merge_page(
        [row(5, Some(4)), row(4, Some(32)), row(4, Some(32))],
        None,
        4,
    );
    assert!(view.has_more);
    assert_eq!(view.messages[0].reply_to_id, None);
    assert_eq!(view.messages[1].reply_to_id, Some(4));
    assert_eq!(view.messages[1].reply_preview.as_deref(), Some("msg 4"));
    view.merge_page([row(4, None), row(3, None), row(2, None)], Some(4), 4);
    assert!(!view.has_more);
    view.merge_page([row(6, None), row(4, None)], None, 4);
    let ids: Vec<i64> = view.messages.iter().map(|m| m.id).collect();
    assert_eq!(ids, [2, 3, 4, 6]);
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

#[test]
fn a_reverse_selection_quotes_the_correct_occurrence_inside_a_thread() {
    use crangram_client::MessageQuote;

    let thread = DiscussionPeer::from_forward(post(Some(GROUP)).expect("post"), &forward(0))
        .expect("thread");
    let text = "🦀 раз\nраз здесь";
    let start = text.rfind("раз").expect("repeat");
    let end = start + "раз".len();
    let style = TextSpan {
        start: 0,
        end: text.len(),
        kind: TextStyleKind::Bold,
    };
    let quote = MessageQuote::selected(text, &[style], end, start).expect("quote");
    assert_eq!(quote.text(), "раз");
    assert_eq!(quote.offset(), 7);
    let rpc = thread
        .send_reply(
            "answer",
            Vec::new(),
            Some(47),
            Some(quote),
            SendDeliveryMode::Normal,
            99,
        )
        .expect("reply");
    let Some(enums::InputReplyTo::Message(header)) = rpc.reply_to else {
        panic!("reply header")
    };
    assert_eq!(header.reply_to_msg_id, 47);
    assert_eq!(header.top_msg_id, Some(32));
    assert_eq!(header.quote_text.as_deref(), Some("раз"));
    assert_eq!(header.quote_offset, Some(7));
    let spans = header.quote_entities.expect("formatting");
    let [enums::MessageEntity::Bold(bold)] = spans.as_slice() else {
        panic!("expected bold")
    };
    assert_eq!((bold.offset, bold.length), (0, 3));
    for (a, b) in [(0, 0), (0, 1), (end, end + 1), (0, text.len() + 1)] {
        assert!(MessageQuote::selected(text, &[], a, b).is_none());
    }
}

#[test]
fn the_gallery_uses_the_largest_offered_photo_even_if_an_x_size_comes_first() {
    use crangram_client::{MessageAttachment, media::DownloadTarget};
    let mut wire = message(GROUP, 81, None);
    let enums::Message::Message(msg) = &mut wire else {
        panic!("message")
    };
    msg.media = Some(enums::MessageMedia::Photo(types::MessageMediaPhoto {
        spoiler: false,
        live_photo: false,
        ttl_seconds: None,
        video: None,
        photo: Some(enums::Photo::Photo(Box::new(types::Photo {
            id: 83,
            access_hash: 0,
            file_reference: Vec::new(),
            date: 1,
            has_stickers: false,
            dc_id: 2,
            video_sizes: None,
            sizes: vec![
                enums::PhotoSize::PhotoSize(Box::new(types::PhotoSize {
                    r#type: "x".into(),
                    w: 800,
                    h: 600,
                    size: 40000,
                })),
                enums::PhotoSize::Progressive(Box::new(types::PhotoSizeProgressive {
                    r#type: "w".into(),
                    w: 2560,
                    h: 1920,
                    sizes: vec![5000, 110000],
                })),
                enums::PhotoSize::PhotoSize(Box::new(types::PhotoSize {
                    r#type: "y".into(),
                    w: 1280,
                    h: 960,
                    size: 80000,
                })),
            ],
        }))),
    }));
    let row = extract_chat_message(
        &wire,
        &std::collections::HashMap::new(),
        &std::collections::HashMap::new(),
        10,
    )
    .expect("photo");
    let original = row.auto_download.expect("largest variant");
    let mut smaller = original.clone();
    let DownloadTarget::CloudPhoto { thumb_size, .. } = &mut smaller else {
        panic!("photo")
    };
    assert_eq!(thumb_size, "w");
    *thumb_size = "x".into();
    assert_ne!(original.photo_cache_key(), smaller.photo_cache_key());
    assert_ne!(
        original.photo_cache_key().expect("cache key"),
        crangram_client::storage::message_media_cache_key(row.chat, row.message.id)
    );
    assert!(matches!(
        row.message.attachment,
        Some(MessageAttachment::Photo {
            width: 2560,
            height: 1920,
            ..
        })
    ));
}

#[test]
fn a_min_channel_hash_is_not_a_full_history_access_hash() {
    use crangram_client::updates::extract_chat_record;
    let partial = forward(1 << 12);
    let full = forward(0);
    assert_eq!(
        extract_chat_record(&full.chats[0])
            .expect("full")
            .access_hash,
        123
    );
    assert_eq!(
        extract_chat_record(&partial.chats[0])
            .expect("min")
            .access_hash,
        0
    );
}

#[test]
fn a_channel_failure_has_a_readable_message() {
    for code in ["CHANNEL_INVALID", "CHANNEL_PRIVATE"] {
        let error = crangram_mtproto::RpcErrorInfo {
            code: 400,
            message: code.to_owned(),
        };
        assert_eq!(
            crangram_client::updates::format_rpc_error(&error),
            "Channel unavailable"
        );
    }
}
