//! The comments of a channel post through the public client and the in-memory data center.

use std::sync::{Arc, Mutex};

use crangram_client::{
    ChatId, ClientCommand, Discussion, DiscussionAction, DiscussionStatus, DiscussionTarget,
    Posting, TelegramClient,
};
use crangram_tl::{
    TlDeserialize, TlSerialize, TlWriter,
    api::{enums, functions, types},
};

use super::support::{Reply, SignedIn, blobs::lock, calls};

const CHANNEL: i64 = 45;
const GROUP: i64 = 91;
const POST: i32 = 9;
const ROOT: i32 = 32;
const COMMENTS: i32 = 90;
const PAGE: i32 = 40;
const THREAD: DiscussionTarget = DiscussionTarget {
    channel_id: CHANNEL,
    post_id: Some(POST),
};

fn message(peer: i64, id: i32, replies: Option<types::MessageReplies>) -> enums::Message {
    let mut wire = TlWriter::new();
    wire.write_u32(types::Message::CONSTRUCTOR_ID);
    wire.write_u32(replies.as_ref().map_or(0, |_| 1 << 23 | 1 << 14));
    wire.write_u32(0);
    wire.write_i32(id);
    types::PeerChannel { channel_id: peer }.serialize_boxed(&mut wire);
    wire.write_i32(1_700_000_000 + id);
    wire.write_str(&format!("Text {id}"));
    if let Some(info) = replies {
        info.serialize_boxed(&mut wire);
    }
    enums::Message::from_bytes(wire.as_slice()).expect("a message")
}

fn chat(id: i64, title: &str, kind: u32) -> enums::Chat {
    let mut wire = TlWriter::new();
    wire.write_u32(types::Channel::CONSTRUCTOR_ID);
    wire.write_u32(1 << 13 | kind);
    wire.write_u32(0);
    wire.write_i64(id);
    wire.write_i64(123);
    wire.write_str(title);
    types::ChatPhotoEmpty.serialize_boxed(&mut wire);
    wire.write_i32(1);
    enums::Chat::from_bytes(wire.as_slice()).expect("a chat")
}

fn chats() -> Vec<enums::Chat> {
    vec![
        chat(CHANNEL, "News", 1 << 5),
        chat(GROUP, "Study group", 1 << 8),
    ]
}

fn page(messages: Vec<enums::Message>, count: i32) -> Reply {
    Reply::Result(
        types::messages::ChannelMessages {
            inexact: false,
            pts: 1,
            count,
            offset_id_offset: None,
            messages,
            topics: vec![],
            chats: chats(),
            users: vec![],
        }
        .to_bytes(),
    )
}

/// The comments that Telegram gives for an ID and a shift from it. It counts from the newest one.
fn replies(query: &functions::messages::GetReplies) -> Reply {
    let ids: Vec<i32> = (ROOT + 1..=ROOT + COMMENTS).rev().collect();
    let start = match query.offset_id {
        0 => 0,
        id => ids.iter().take_while(|other| **other >= id).count() as i32,
    };
    let first = (start + query.add_offset).max(0) as usize;
    let last = (start + query.add_offset + query.limit).max(0) as usize;
    let picked = &ids[first.min(ids.len())..last.min(ids.len())];
    page(
        picked.iter().map(|id| message(GROUP, *id, None)).collect(),
        COMMENTS,
    )
}

#[derive(Default)]
struct Thread {
    forwards: Mutex<Vec<Vec<i32>>>,
    pages: Mutex<Vec<(i32, i32)>>,
    card: Mutex<Option<functions::messages::SendMedia>>,
}

fn open_channel(thread: &Arc<Thread>, answers: bool) -> SignedIn {
    let log = Arc::clone(thread);
    let mut app = SignedIn::new(move |query| {
        if calls::<functions::messages::SendReaction>(query) {
            return Reply::Result(
                types::Updates {
                    updates: vec![],
                    users: vec![],
                    chats: vec![],
                    date: 1,
                    seq: 1,
                }
                .to_bytes(),
            );
        }
        if let Ok(forward) = functions::messages::ForwardMessages::from_bytes(query) {
            lock(&log.forwards).push(forward.id);
            return Reply::Silence;
        }
        if calls::<functions::messages::GetDialogs>(query) {
            return Reply::Result(super::dialogs::forum_dialogs().to_bytes());
        }
        if calls::<functions::messages::GetHistory>(query) {
            let info = types::MessageReplies {
                comments: true,
                channel_id: Some(GROUP),
                replies: COMMENTS,
                replies_pts: 1,
                recent_repliers: None,
                max_id: None,
                read_max_id: None,
            };
            return page(vec![message(CHANNEL, POST, Some(info))], 1);
        }
        if !answers {
            return Reply::Silence;
        }
        if calls::<functions::messages::GetDiscussionMessage>(query) {
            return Reply::Result(
                types::messages::DiscussionMessage {
                    messages: vec![message(GROUP, ROOT, None)],
                    max_id: None,
                    read_inbox_max_id: None,
                    read_outbox_max_id: None,
                    unread_count: 0,
                    chats: chats(),
                    users: vec![],
                }
                .to_bytes(),
            );
        }
        if let Ok(req) = functions::messages::SendMedia::from_bytes(query) {
            *lock(&log.card) = Some(req);
            return Reply::Silence;
        }
        if calls::<functions::messages::GetReplies>(query) {
            let query = functions::messages::GetReplies::from_bytes(query).expect("a query");
            lock(&log.pages).push((query.offset_id, query.add_offset));
            return replies(&query);
        }
        Reply::unknown()
    });
    let channel = ChatId::Channel(CHANNEL);
    app.client.dispatch(ClientCommand::OpenChat(Some(channel)));
    assert!(app.tick_until(|client| !client.snapshot().active_messages.is_empty()));
    app.client
        .dispatch(ClientCommand::Discussion(THREAD, DiscussionAction::Open));
    app.client.tick();
    app
}

fn view(client: &TelegramClient) -> Arc<Discussion> {
    client.snapshot().discussion.expect("an open thread")
}

fn ids(view: &Discussion) -> Vec<i64> {
    view.messages.iter().map(|comment| comment.id).collect()
}

fn comments(range: std::ops::RangeInclusive<i32>) -> Vec<i64> {
    range.map(|at| i64::from(ROOT + at)).collect()
}

#[test]
fn returning_to_the_original_post_uses_the_channel_id_even_during_resolution() {
    for answers in [true, false] {
        let mut app = open_channel(&Arc::default(), answers);
        if answers {
            assert!(app.tick_until(|client| view(client).root_id == Some(ROOT)));
        }
        let jump = |target| ClientCommand::Discussion(target, DiscussionAction::ShowOriginalPost);
        app.client.dispatch(jump(DiscussionTarget {
            post_id: Some(POST + 1),
            ..THREAD
        }));
        app.client.tick();
        assert_eq!(view(&app.client).target, THREAD);
        assert!(app.client.snapshot_ref().jump_target_message_id.is_none());
        app.client.dispatch(jump(THREAD));
        app.client.tick();
        let snapshot = app.client.snapshot_ref();
        assert!(snapshot.discussion.is_none());
        assert_eq!(snapshot.active_chat, Some(ChatId::Channel(CHANNEL)));
        assert_eq!(snapshot.jump_target_message_id, Some(i64::from(POST)));
    }
}

#[test]
fn an_opened_thread_shows_what_the_channel_told_before_any_answer() {
    let app = open_channel(&Arc::default(), false);
    let view = view(&app.client);
    assert_eq!(view.group_chat, Some(ChatId::Channel(GROUP)));
    assert_eq!(view.title, "Study group");
    assert_eq!(view.total, COMMENTS as usize);
    assert_eq!(view.root_messages[0].text, format!("Text {POST}"));
    assert_eq!(view.posting, Posting::Unknown);
    assert_eq!(view.status, DiscussionStatus::Loading);
}

#[test]
fn a_thread_loads_from_its_first_comment_and_goes_on_without_a_gap() {
    let thread = Arc::new(Thread::default());
    let mut app = open_channel(&thread, true);
    let mut read = |action: Option<DiscussionAction>, last: i32| {
        if let Some(action) = action {
            app.client
                .dispatch(ClientCommand::Discussion(THREAD, action));
        }
        let end = i64::from(ROOT + last);
        assert!(
            app.tick_until(|client| view(client).messages.last().map(|m| m.id) == Some(end)),
            "comment {last} never came: {:?}",
            view(&app.client).status
        );
        view(&app.client)
    };
    let first = read(None, PAGE);
    assert_eq!(ids(&first), comments(1..=PAGE));
    assert_eq!((first.has_older, first.has_newer), (false, true));
    assert_eq!(first.posting, Posting::Allowed);

    let second = read(Some(DiscussionAction::Newer), 2 * PAGE);
    assert_eq!(ids(&second), comments(1..=2 * PAGE));
    let all = read(Some(DiscussionAction::Newer), COMMENTS);
    assert_eq!(ids(&all), comments(1..=COMMENTS));
    assert_eq!((all.has_older, all.has_newer), (false, false));
    assert_eq!(
        *lock(&thread.pages),
        [
            (ROOT + 1, -PAGE),
            (ROOT + PAGE + 1, -PAGE),
            (ROOT + 2 * PAGE + 1, -PAGE)
        ]
    );
}

#[test]
fn the_newest_page_replaces_a_run_that_does_not_reach_it() {
    let mut app = open_channel(&Arc::default(), true);
    let loaded = |app: &mut SignedIn, count: usize, last: i32| {
        let end = i64::from(ROOT + last);
        app.tick_until(|client| {
            let view = view(client);
            view.messages.len() == count && view.messages.last().map(|m| m.id) == Some(end)
        })
    };
    assert!(loaded(&mut app, PAGE as usize, PAGE));
    let act = |app: &mut SignedIn, action| {
        app.client
            .dispatch(ClientCommand::Discussion(THREAD, action));
    };
    act(&mut app, DiscussionAction::Latest);
    assert!(loaded(&mut app, PAGE as usize, COMMENTS));
    let newest = view(&app.client);
    assert_eq!(ids(&newest), comments(COMMENTS - PAGE + 1..=COMMENTS));
    assert_eq!((newest.has_older, newest.has_newer), (true, false));
    act(&mut app, DiscussionAction::Older);
    assert!(loaded(&mut app, 2 * PAGE as usize, COMMENTS));
    assert_eq!(
        ids(&view(&app.client)),
        comments(COMMENTS - 2 * PAGE + 1..=COMMENTS)
    );
}

#[test]
fn a_comment_with_a_chosen_preview_still_replies_to_the_group_root() {
    use crangram_client::{LinkPreview, PreviewLayout, PreviewSize, SendDeliveryMode};
    let thread = Arc::new(Thread::default());
    let mut app = open_channel(&thread, true);
    assert!(app.tick_until(|client| view(client).messages.len() == PAGE as usize));
    let url = "https://guide.example/post";
    app.client.dispatch(ClientCommand::Discussion(
        THREAD,
        DiscussionAction::SendRich {
            text: format!("See {url}"),
            entities: vec![],
            reply_to_id: None,
            quote: None,
            preview: LinkPreview::Selected {
                url: url.into(),
                layout: PreviewLayout {
                    above: false,
                    size: PreviewSize::Large,
                },
            },
            delivery_mode: SendDeliveryMode::Normal,
        },
    ));
    assert!(app.tick_until(|_| lock(&thread.card).is_some()));
    let rpc = lock(&thread.card).take().expect("web card");
    assert!(!rpc.clear_draft && !rpc.invert_media);
    assert!(matches!(rpc.peer,enums::InputPeer::Channel(peer) if peer.channel_id==GROUP));
    assert!(
        matches!(rpc.reply_to,Some(enums::InputReplyTo::Message(reply)) if reply.reply_to_msg_id==ROOT)
    );
    assert!(
        matches!(rpc.media,enums::InputMedia::WebPage(page) if page.force_large_media && !page.force_small_media && page.url==url)
    );
}

#[test]
fn forwards_resolve_only_comments_from_the_open_group() {
    let thread = Arc::new(Thread::default());
    let mut app = open_channel(&thread, true);
    assert!(app.tick_until(|client| !view(client).messages.is_empty()));
    let comment = i32::try_from(view(&app.client).messages[0].id).expect("comment id");
    let request = || ClientCommand::ForwardMessages {
        source: ChatId::Channel(GROUP),
        message_ids: vec![POST, comment],
        destination: ChatId::Channel(super::forum::FORUM),
    };
    app.client.dispatch(request());
    app.client.tick();
    assert_eq!(*lock(&thread.forwards), [vec![comment]]);
    app.client
        .dispatch(ClientCommand::Discussion(THREAD, DiscussionAction::Close));
    app.client.tick();
    app.client.dispatch(request());
    app.client.tick();
    assert_eq!(*lock(&thread.forwards), [vec![comment]]);
}

#[test]
fn a_group_reaction_cannot_modify_the_channel_post_with_the_same_id() {
    let mut app = open_channel(&Arc::default(), true);
    assert!(app.tick_until(|client| !view(client).messages.is_empty()));
    for (peer, emoji) in [(GROUP, "🔥"), (CHANNEL, "👍")] {
        app.client.dispatch(ClientCommand::ToggleReaction {
            chat: ChatId::Channel(peer),
            message_id: i64::from(POST),
            reaction: crangram_client::ReactionKind::emoji(emoji),
        });
        app.client.tick();
    }
    assert!(app.tick_until(|client| {
        view(client).root_messages[0]
            .reactions
            .iter()
            .any(|r| r.emoji == "👍")
    }));
    let thread = view(&app.client);
    let reactions = &thread.root_messages[0].reactions;
    assert_eq!(reactions.len(), 1);
    assert_eq!(reactions[0].emoji, "👍");
}
