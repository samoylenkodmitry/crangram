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
        // Telegram marks the discussion group as both megagroup and has_link.
        chat(GROUP, "Study group", (1 << 8) | (1 << 20)),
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

fn comment(id: i32, root: i32) -> enums::Message {
    let mut raw = message(GROUP, id, None);
    let mut header = TlWriter::new();
    header.write_u32(types::MessageReplyHeader::CONSTRUCTOR_ID);
    header.write_u32(1 << 4);
    header.write_i32(root);
    if let enums::Message::Message(m) = &mut raw {
        m.reply_to = Some(enums::MessageReplyHeader::from_bytes(header.as_slice()).expect("reply"));
    }
    raw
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
        picked.iter().map(|id| comment(*id, ROOT)).collect(),
        COMMENTS,
    )
}

#[derive(Default)]
struct Thread {
    searches: Mutex<Vec<(String, i32)>>,
    forwards: Mutex<Vec<Vec<i32>>>,
    sent: Mutex<Vec<functions::messages::SendMessage>>,
    send_result: Mutex<Option<Vec<u8>>>,
    pages: Mutex<Vec<(i32, i32)>>,
    card: Mutex<Option<functions::messages::SendMedia>>,
    album: Mutex<Option<functions::messages::SendMultiMedia>>,
}

fn open_channel(thread: &Arc<Thread>, answers: bool) -> SignedIn {
    let log = Arc::clone(thread);
    let mut photo_id = 0;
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
        if let Ok(request) = functions::messages::SendMessage::from_bytes(query) {
            lock(&log.sent).push(request);
            return lock(&log.send_result)
                .take()
                .map_or(Reply::Silence, Reply::Result);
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
        if let Ok(req) = functions::messages::SendMultiMedia::from_bytes(query) {
            let result = super::album_composer::receipt(&req.multi_media);
            *lock(&log.album) = Some(req);
            return result;
        }
        if calls::<functions::upload::SaveFilePart>(query)
            || calls::<functions::messages::UploadMedia>(query)
        {
            return super::album_composer::album_upload(query, &mut photo_id);
        }
        if let Ok(req) = functions::messages::SendMedia::from_bytes(query) {
            *lock(&log.card) = Some(req);
            return Reply::Silence;
        }
        if calls::<functions::messages::Search>(query) {
            let search = functions::messages::Search::from_bytes(query).expect("search");
            if search.top_msg_id.is_none() {
                return Reply::Silence;
            }
            assert!(
                matches!(search.peer, enums::InputPeer::Channel(peer) if peer.channel_id == GROUP)
            );
            assert_eq!(search.top_msg_id, Some(ROOT));
            lock(&log.searches).push((search.q.clone(), search.offset_id));
            if search.q == "hold" {
                return Reply::Silence;
            }
            return match search.offset_id {
                0 => page(
                    vec![
                        comment(99, ROOT),
                        comment(98, ROOT + 1),
                        message(CHANNEL, POST, None),
                    ],
                    2,
                ),
                99 => page(vec![comment(99, ROOT), comment(49, ROOT)], 2),
                _ => panic!("unexpected search offset"),
            };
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
fn a_comment_requires_the_selected_source_and_a_send_receipt() {
    use crangram_client::{LinkPreview, MessageQuote, SendDeliveryMode, client::DispatchFeedback};
    let log = Arc::new(Thread::default());
    let mut app = open_channel(&log, true);
    assert!(app.tick_until(|client| view(client).messages.len() == PAGE as usize));
    let first = i64::from(ROOT + 1);
    let original = format!("Text {first}");
    let send = |parent| {
        ClientCommand::Discussion(
            THREAD,
            DiscussionAction::SendRich {
                text: "Keep this comment".to_owned(),
                entities: Vec::new(),
                reply_to_id: parent,
                quote: MessageQuote::selected(&original, &[], 0, original.len()),
                preview: LinkPreview::Automatic,
                delivery_mode: SendDeliveryMode::Normal,
            },
        )
    };
    for wrong in [None, Some(first + 1)] {
        assert_eq!(
            app.client.dispatch_with_feedback(send(wrong)),
            DispatchFeedback::KeepDraft
        );
        app.client.tick();
        assert!(matches!(
            view(&app.client).status,
            DiscussionStatus::Failed(_)
        ));
    }
    assert!(lock(&log.sent).is_empty());
    *lock(&log.send_result) = Some(
        types::Updates {
            updates: vec![],
            users: vec![],
            chats: vec![],
            date: 1,
            seq: 1,
        }
        .to_bytes(),
    );
    assert_eq!(
        app.client.dispatch_with_feedback(send(Some(first))),
        DispatchFeedback::Handled
    );
    assert_eq!(
        app.client.dispatch_with_feedback(send(Some(first))),
        DispatchFeedback::KeepDraft
    );
    assert!(
        app.tick_until(|c| matches!(view(c).status, DiscussionStatus::Failed(_))
            && !lock(&log.sent).is_empty())
    );
    assert_eq!(view(&app.client).sent, 0);
    let Reply::Result(receipt) = super::offline_composer::accepted() else {
        panic!("receipt")
    };
    *lock(&log.send_result) = Some(receipt);
    assert_eq!(
        app.client.dispatch_with_feedback(send(Some(first))),
        DispatchFeedback::Handled
    );
    assert!(app.tick_until(|c| view(c).sent == 1));
    let sent = lock(&log.sent);
    assert_eq!(sent.len(), 2);
    assert!(sent.iter().all(|rpc| matches!(&rpc.reply_to, Some(enums::InputReplyTo::Message(h))
        if i64::from(h.reply_to_msg_id) == first && h.top_msg_id == Some(ROOT) && h.quote_text.as_deref() == Some(original.as_str()))));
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

const DESTINATION: ChatId = ChatId::Channel(super::forum::FORUM);

fn draft_comment(thread: &Arc<Thread>) -> (SignedIn, crangram_client::SelectedQuote) {
    use crangram_client::client::DispatchFeedback;
    let mut app = open_channel(thread, true);
    assert!(app.tick_until(|client| !view(client).messages.is_empty()));
    let discussion = view(&app.client);
    let row = &discussion.messages[0];
    let selection = crangram_client::SelectedQuote {
        source: ChatId::Channel(GROUP),
        message_id: i32::try_from(row.id).expect("comment"),
        excerpt: crangram_client::MessageQuote::selected(
            &row.text,
            &[],
            "Text ".len(),
            row.text.len(),
        )
        .expect("number in comment"),
    };
    let compose = |selection| ClientCommand::ComposeQuotedReply {
        destination: DESTINATION,
        selection,
    };
    let mut stale = selection.clone();
    stale.message_id = ROOT - 1;
    assert_eq!(
        app.client.dispatch_with_feedback(compose(stale)),
        DispatchFeedback::KeepDraft
    );
    assert_eq!(view(&app.client).target, THREAD);
    assert_eq!(
        app.client
            .dispatch_with_feedback(compose(selection.clone())),
        DispatchFeedback::Handled
    );
    app.client.tick();
    let snapshot = app.client.snapshot_ref();
    assert!(snapshot.discussion.is_none());
    assert_eq!(snapshot.active_chat, Some(DESTINATION));
    assert_eq!(snapshot.active_draft_external.as_ref(), Some(&selection));
    assert!(
        !snapshot
            .dialogs
            .iter()
            .any(|chat| chat.id == selection.source)
    );
    assert!(lock(&thread.sent).is_empty());
    (app, selection)
}

#[test]
fn a_comment_quote_survives_closing_the_thread_until_submit() {
    let thread = Arc::new(Thread::default());
    let (mut app, selection) = draft_comment(&thread);
    app.client.dispatch(ClientCommand::SendDraftQuote {
        target: crangram_client::client::DraftTarget {
            chat: DESTINATION,
            topic_id: None,
        },
        selection: selection.clone(),
        response: crangram_client::parse_markdown("Answer"),
        preview: crangram_client::LinkPreview::Hidden,
        delivery_mode: crangram_client::SendDeliveryMode::Normal,
    });
    assert!(app.tick_until(|_| !lock(&thread.sent).is_empty()));
    let sent = lock(&thread.sent);
    let [request] = sent.as_slice() else {
        panic!("one response")
    };
    assert!(request.clear_draft);
    assert_eq!(request.message, "Answer");
    let Some(enums::InputReplyTo::Message(header)) = &request.reply_to else {
        panic!("missing source")
    };
    assert!(
        matches!(&header.reply_to_peer_id, Some(enums::InputPeer::Channel(peer)) if peer.channel_id == GROUP)
    );
    assert_eq!(header.reply_to_msg_id, selection.message_id);
    assert_eq!(header.quote_offset, Some(5));
    assert_eq!(header.quote_text.as_deref(), Some(selection.excerpt.text()));
}

#[test]
fn only_deletion_in_the_original_group_forgets_the_comment_quote() {
    let (mut app, selection) = draft_comment(&Arc::default());
    for channel_id in [CHANNEL, GROUP] {
        app.deliver(
            types::UpdateShort {
                update: enums::Update::DeleteChannelMessages(
                    types::UpdateDeleteChannelMessages {
                        channel_id,
                        messages: vec![selection.message_id],
                        pts: 1,
                        pts_count: 1,
                    }
                    .into(),
                ),
                date: 1,
            }
            .to_bytes(),
        );
        app.client.tick();
        assert_eq!(
            app.client.snapshot_ref().active_draft_external.as_ref(),
            (channel_id != GROUP).then_some(&selection)
        );
    }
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

#[test]
fn comment_search_uses_the_group_root_and_opens_a_remote_hit_with_context() {
    use crangram_client::{ChatQuery, model::SearchPhase};
    let log = Arc::new(Thread::default());
    let mut app = open_channel(&log, true);
    assert!(app.tick_until(|c| view(c).status == DiscussionStatus::Ready));
    let command = |action| ClientCommand::Discussion(THREAD, action);
    let query = ChatQuery::from("Text");
    app.client
        .dispatch(command(DiscussionAction::Search(query.clone())));
    assert!(app.tick_until(|c| {
        view(c)
            .search
            .as_ref()
            .is_some_and(|s| s.phase == SearchPhase::Ready)
    }));
    let first = view(&app.client);
    let result = first.search.as_ref().expect("search");
    assert_eq!(result.hits.len(), 1);
    assert_eq!(result.hits[0].message_id, 99);
    assert_eq!(result.next_offset.map(core::num::NonZeroI32::get), Some(99));
    assert_eq!(ids(&first), comments(1..=PAGE));
    app.client
        .dispatch(command(DiscussionAction::MoreMatches(ChatQuery::from(
            "old",
        ))));
    app.client
        .dispatch(command(DiscussionAction::MoreMatches(query)));
    assert!(app.tick_until(|c| view(c).search.as_ref().is_some_and(|s| s.hits.len() == 2)));
    assert_eq!(
        *lock(&log.searches),
        [("Text".into(), 0), ("Text".into(), 99)]
    );
    app.client
        .dispatch(command(DiscussionAction::ShowMatch(98)));
    app.client
        .dispatch(command(DiscussionAction::ShowMatch(99)));
    assert!(app.tick_until(|c| view(c).search_focus == Some(99)));
    let loaded = view(&app.client);
    assert!(loaded.has_older && loaded.has_newer);
    assert_eq!(loaded.total, COMMENTS as usize);
    assert!(ids(&loaded).windows(3).any(|w| w == [98, 99, 100]));
    assert_eq!(lock(&log.pages).len(), 2);
    assert_eq!(
        app.client.snapshot_ref().active_chat,
        Some(ChatId::Channel(CHANNEL))
    );
    assert!(app.client.snapshot_ref().in_chat_search.is_none());
    app.client
        .dispatch(command(DiscussionAction::Search(ChatQuery::default())));
    app.client.tick();
    let closed = view(&app.client);
    assert!(closed.search.is_none() && closed.search_focus.is_none());
    assert_eq!(ids(&closed), ids(&loaded));
}

#[test]
fn an_unanswered_search_cannot_block_a_new_query_or_leave_results_after_back() {
    let log = Arc::new(Thread::default());
    let mut app = open_channel(&log, true);
    assert!(app.tick_until(|c| view(c).status == DiscussionStatus::Ready));
    let search = |q: &str| ClientCommand::Discussion(THREAD, DiscussionAction::Search(q.into()));
    app.client.dispatch(search("hold"));
    assert!(app.tick_until(|_| !lock(&log.searches).is_empty()));
    app.client.dispatch(search("Text"));
    assert!(app.tick_until(|c| {
        view(c)
            .search
            .as_ref()
            .is_some_and(|s| s.query.text == "Text" && s.hits.len() == 1)
    }));
    app.client.dispatch(ClientCommand::Discussion(
        THREAD,
        DiscussionAction::ShowMatch(99),
    ));
    app.client
        .dispatch(ClientCommand::Discussion(THREAD, DiscussionAction::Close));
    app.client
        .dispatch(ClientCommand::Discussion(THREAD, DiscussionAction::Open));
    app.client.tick();
    assert!(app.tick_until(|c| view(c).status == DiscussionStatus::Ready));
    let fresh = view(&app.client);
    assert_eq!(ids(&fresh), comments(1..=PAGE));
    assert!(fresh.search.is_none() && fresh.search_focus.is_none());
}

#[test]
fn a_deleted_remote_match_disappears_before_the_reader_fetches_its_page() {
    let log = Arc::new(Thread::default());
    let mut app = open_channel(&log, true);
    assert!(app.tick_until(|c| view(c).status == DiscussionStatus::Ready));
    let command = |action| ClientCommand::Discussion(THREAD, action);
    app.client
        .dispatch(command(DiscussionAction::Search("Text".into())));
    assert!(app.tick_until(|c| view(c).search.as_ref().is_some_and(|s| s.hits.len() == 1)));
    let before = view(&app.client);
    app.deliver(
        types::UpdateShort {
            update: enums::Update::DeleteChannelMessages(
                types::UpdateDeleteChannelMessages {
                    channel_id: GROUP,
                    messages: vec![99],
                    pts: 1,
                    pts_count: 1,
                }
                .into(),
            ),
            date: 1,
        }
        .to_bytes(),
    );
    app.client.tick();
    let after = view(&app.client);
    let search = after.search.as_ref().expect("the query stays open");
    assert!(search.hits.is_empty(), "deleted comment remained in search");
    assert_eq!(search.total_count, 1);
    assert_eq!(ids(&before), ids(&after));
    app.client
        .dispatch(command(DiscussionAction::ShowMatch(99)));
    app.client.tick();
    assert_eq!(lock(&log.pages).len(), 1);

    // The in-memory server still returns 99 in its last page and search.
    app.client.dispatch(command(DiscussionAction::Latest));
    assert!(app.tick_until(|c| ids(&view(c)).contains(&i64::from(ROOT + COMMENTS))));
    let latest = view(&app.client);
    assert!(!ids(&latest).contains(&99));
    assert_eq!(latest.total, COMMENTS as usize - 1);
    app.client
        .dispatch(command(DiscussionAction::Search("Text again".into())));
    assert!(app.tick_until(|c| {
        view(c)
            .search
            .as_ref()
            .is_some_and(|search| search.phase == crangram_client::model::SearchPhase::Ready)
    }));
    assert!(
        view(&app.client)
            .search
            .as_ref()
            .is_some_and(|search| search.hits.is_empty())
    );

    // A pending composer must not silently send to the thread root instead.
    app.client.dispatch(command(DiscussionAction::SendRich {
        text: "Unsent reply".into(),
        entities: Vec::new(),
        reply_to_id: Some(99),
        quote: None,
        preview: crangram_client::LinkPreview::Automatic,
        delivery_mode: crangram_client::SendDeliveryMode::Normal,
    }));
    app.client.tick();
    assert!(
        matches!(&view(&app.client).status, DiscussionStatus::Failed(reason)
        if reason.contains("unavailable"))
    );
    assert!(lock(&log.card).is_none());
}

fn deliver_comment(app: &mut SignedIn, id: i32, root: i32) {
    deliver_post(app, id, comment(id, root));
}

fn deliver_post(app: &mut SignedIn, id: i32, message: enums::Message) {
    app.deliver(
        types::UpdateShort {
            update: enums::Update::NewChannelMessage(types::UpdateNewChannelMessage {
                message,
                pts: id,
                pts_count: 1,
            }),
            date: 1_700_000_000 + id,
        }
        .to_bytes(),
    );
}

fn remove_discussion_root(app: &mut SignedIn, root: i32, pts: i32) {
    app.deliver(
        types::UpdateShort {
            update: enums::Update::DeleteChannelMessages(
                types::UpdateDeleteChannelMessages {
                    channel_id: GROUP,
                    messages: vec![root],
                    pts,
                    pts_count: 1,
                }
                .into(),
            ),
            date: 1_700_000_000 + pts,
        }
        .to_bytes(),
    );
}

fn react_to_own_comment(app: &mut SignedIn, id: i32, root: i32) {
    let mut outgoing = comment(id, root);
    if let enums::Message::Message(row) = &mut outgoing {
        row.out = true;
    }
    deliver_post(app, id, outgoing);
    let date = 1_700_000_000 + id;
    let reaction = types::MessagePeerReaction {
        big: false,
        unread: true,
        my: false,
        peer_id: enums::Peer::User(types::PeerUser {
            user_id: super::support::CHAT.stable_key(),
        }),
        date,
        reaction: enums::Reaction::Emoji(types::ReactionEmoji {
            emoticon: "👍".into(),
        }),
    };
    app.deliver(
        types::UpdateShort {
            update: enums::Update::MessageReactions(Box::new(types::UpdateMessageReactions {
                peer: enums::Peer::Channel(types::PeerChannel { channel_id: GROUP }),
                msg_id: id,
                top_msg_id: Some(root),
                saved_peer_id: None,
                reactions: types::MessageReactions {
                    min: false,
                    can_see_list: false,
                    reactions_as_tags: false,
                    results: vec![],
                    recent_reactions: Some(vec![reaction]),
                    top_reactors: None,
                },
            })),
            date,
        }
        .to_bytes(),
    );
}

#[test]
fn deleting_a_thread_withdraws_its_reactions_before_and_after_settings_arrive() {
    use crangram_client::NotifyCategory;

    use super::notifications::{Alerts, NotificationHost};
    let mut app = SignedIn::new(|query| {
        if calls::<functions::messages::GetDialogs>(query) {
            let mut page = super::dialogs::forum_dialogs();
            page.chats.extend(chats());
            return Reply::Result(page.to_bytes());
        }
        if calls::<functions::account::GetReactionsNotifySettings>(query) {
            return Reply::Hold;
        }
        if let Ok(req) = functions::account::GetNotifySettings::from_bytes(query) {
            if matches!(req.peer, enums::InputNotifyPeer::InputNotifyPeer(_)) {
                return Reply::FlushOldestHeldResult(
                    types::ReactionsNotifySettings {
                        messages_notify_from: Some(enums::ReactionNotificationsFrom::All(
                            types::ReactionNotificationsFromAll,
                        )),
                        stories_notify_from: None,
                        poll_votes_notify_from: None,
                        sound: enums::NotificationSound::Default(types::NotificationSoundDefault),
                        show_previews: false,
                    }
                    .to_bytes(),
                );
            }
            return Reply::Result(super::dialogs::settings(0).to_bytes());
        }
        Reply::Silence
    });
    let alerts = Arc::new(Alerts::default());
    cranpose_services::set_platform_notifier(Arc::<Alerts>::clone(&alerts));
    let _guard = NotificationHost;
    app.client
        .dispatch(ClientCommand::LoadNotifyCategory(NotifyCategory::Chats));
    app.client
        .dispatch(ClientCommand::LoadReactionsNotifySettings);
    assert!(app.tick_until(|c| {
        let settings = &c.snapshot_ref().notify_settings;
        settings.category(NotifyCategory::Chats).loaded
            && settings.reactions_loading
            && !c.snapshot_ref().dialogs.is_empty()
    }));
    react_to_own_comment(&mut app, ROOT + 10, ROOT);
    react_to_own_comment(&mut app, ROOT + 11, ROOT + 1);
    remove_discussion_root(&mut app, ROOT, ROOT + 12);
    assert!(lock(&alerts.0).is_empty());
    app.client
        .dispatch(ClientCommand::LoadPeerNotifySettings(super::support::CHAT));
    assert!(app.tick_until(|c| c.snapshot_ref().notify_settings.reactions_loaded));
    {
        let received = lock(&alerts.0);
        assert_eq!(received.len(), 1);
        assert!(received[0].id.starts_with("reaction:"));
        assert!(received[0].id.ends_with(&format!("/reply/{}", ROOT + 1)));
    }
    remove_discussion_root(&mut app, ROOT + 1, ROOT + 13);
    assert!(lock(&alerts.0).is_empty());
}

#[test]
fn a_visible_reply_is_quiet_but_replies_to_other_posts_still_notify() {
    use super::notifications::{Alerts, NotificationHost};
    let log = Arc::new(Thread::default());
    let mut app = open_channel(&log, true);
    assert!(app.tick_until(|c| view(c).status == DiscussionStatus::Ready));
    let alerts = Arc::new(Alerts::default());
    cranpose_services::set_platform_notifier(Arc::<Alerts>::clone(&alerts));
    let _guard = NotificationHost;
    let last = ROOT + COMMENTS;
    // A comment outside the open history window still needs an alert.
    deliver_comment(&mut app, last + 1, ROOT);
    assert_eq!(lock(&alerts.0).len(), 1);
    assert!(!ids(&view(&app.client)).contains(&i64::from(last + 1)));
    app.client
        .dispatch(ClientCommand::Discussion(THREAD, DiscussionAction::Latest));
    assert!(app.tick_until(|c| !view(c).has_newer));
    deliver_comment(&mut app, last + 2, ROOT);
    assert!(ids(&view(&app.client)).contains(&i64::from(last + 2)));
    assert_eq!(
        lock(&alerts.0).len(),
        1,
        "a visible comment made a second alert"
    );
    deliver_comment(&mut app, last + 3, ROOT + 1);
    assert_eq!(lock(&alerts.0).len(), 2);
    assert!(!ids(&view(&app.client)).contains(&i64::from(last + 3)));
    app.client
        .dispatch(ClientCommand::Discussion(THREAD, DiscussionAction::Close));
    deliver_comment(&mut app, last + 4, ROOT);
    assert_eq!(lock(&alerts.0).len(), 3);
    deliver_comment(&mut app, last + 4, ROOT);
    assert_eq!(lock(&alerts.0).len(), 3);
    remove_discussion_root(&mut app, ROOT, last + 5);
    let remaining = lock(&alerts.0);
    assert_eq!(remaining.len(), 1);
    assert!(remaining[0].id.ends_with(&format!("/reply/{}", ROOT + 1)));
}

#[test]
fn a_new_channel_post_behind_the_discussion_is_not_treated_as_visible() {
    use super::notifications::{Alerts, NotificationHost};
    let log = Arc::new(Thread::default());
    let mut app = open_channel(&log, true);
    assert!(app.tick_until(|c| view(c).status == DiscussionStatus::Ready));
    let alerts = Arc::new(Alerts::default());
    cranpose_services::set_platform_notifier(Arc::<Alerts>::clone(&alerts));
    let _guard = NotificationHost;
    // The group and the channel can have the same numeric message ID.
    let id = ROOT + 1;
    assert!(ids(&view(&app.client)).contains(&i64::from(id)));
    deliver_post(&mut app, id, message(CHANNEL, id, None));
    assert_eq!(lock(&alerts.0).len(), 1);
    app.client
        .dispatch(ClientCommand::Discussion(THREAD, DiscussionAction::Close));
    deliver_post(&mut app, id + 1, message(CHANNEL, id + 1, None));
    assert_eq!(lock(&alerts.0).len(), 1);
}

#[test]
fn a_comment_album_is_addressed_to_the_linked_group_and_the_forwarded_post() {
    let log = Arc::new(Thread::default());
    let mut app = open_channel(&log, true);
    assert!(app.tick_until(|c| !view(c).messages.is_empty()));
    app.client.dispatch(ClientCommand::Discussion(
        THREAD,
        DiscussionAction::OpenAlbum { reply: None },
    ));
    app.client.tick();
    assert_eq!(
        app.client.snapshot_ref().album_composer.chat,
        Some(ChatId::Channel(GROUP))
    );
    super::album_composer::submit_photos(&mut app, ChatId::Channel(GROUP));
    assert!(app.tick_until(|_| lock(&log.album).is_some()));
    let req = lock(&log.album).take().expect("a sent album");
    assert!(matches!(req.peer,enums::InputPeer::Channel(p) if p.channel_id==GROUP));
    let Some(enums::InputReplyTo::Message(parent)) = req.reply_to else {
        panic!("lost comment root")
    };
    assert_eq!(parent.reply_to_msg_id, ROOT);
    assert_eq!(parent.top_msg_id, None);
    assert!(!req.clear_draft);
}

#[test]
fn a_remote_reply_opens_only_its_thread_and_keeps_the_last_page_on_failure() {
    let log = Arc::new(Thread::default());
    let mut app = open_channel(&log, true);
    assert!(app.tick_until(|c| view(c).status == DiscussionStatus::Ready));
    let open = |id| ClientCommand::Discussion(THREAD, DiscussionAction::ShowReply(id));
    app.client.dispatch(open(-1));
    app.client.dispatch(open(i64::MAX));
    app.client.dispatch(open(i64::from(ROOT + 2)));
    app.client.dispatch(open(99));
    assert!(app.tick_until(|c| ids(&view(c)).contains(&99)));
    let loaded = view(&app.client);
    assert!(loaded.has_older && loaded.has_newer);
    assert!(loaded.search.is_none() && loaded.search_focus.is_none());
    assert_eq!(lock(&log.pages).len(), 2);
    assert_eq!(lock(&log.pages)[1], (99, -PAGE / 2));
    assert!(lock(&log.searches).is_empty());
    app.client.dispatch(open(200));
    assert!(app.tick_until(|c| matches!(view(c).status, DiscussionStatus::Failed(_))));
    assert_eq!(ids(&view(&app.client)), ids(&loaded));
    app.client.dispatch(open(i64::from(ROOT + 2)));
    assert!(app.tick_until(|c| ids(&view(c)).contains(&i64::from(ROOT + 2))));
    assert_eq!(
        app.client.snapshot_ref().active_chat,
        Some(ChatId::Channel(CHANNEL))
    );
}
