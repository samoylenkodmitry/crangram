//! Member lookup through public commands and an offline Telegram data center.
use crangram_client::{ChatId, ChatQuery, ClientCommand, SearchFilters, SearchKind, SearchPhase};
use crangram_tl::{
    TlDeserialize, TlSerialize, TlWriter,
    api::{enums, functions, types},
};

use crate::{
    dialogs::settings,
    forum::FORUM,
    support::{Reply, SignedIn, history},
    topic_actions::forum_with,
};
const ROOM: ChatId = ChatId::Channel(FORUM);
pub(super) fn user(id: i64) -> enums::User {
    let mut data = TlWriter::new();
    data.write_u32(types::User::CONSTRUCTOR_ID);
    data.write_u32(1 | 2 | 8);
    data.write_u32(0);
    data.write_i64(id);
    data.write_i64(900 + id);
    data.write_str("Editor");
    data.write_str(&format!("editor{id}"));
    enums::User::from_bytes(data.as_slice()).expect("member")
}

fn channel_page(ids: &[i64], count: i32) -> Reply {
    Reply::Result(
        types::channels::ChannelParticipants {
            count,
            participants: ids
                .iter()
                .map(|&user_id| {
                    enums::ChannelParticipant::ChannelParticipant(Box::new(
                        types::ChannelParticipant {
                            user_id,
                            date: 1,
                            subscription_until_date: None,
                            rank: None,
                        },
                    ))
                })
                .collect(),
            users: ids.iter().copied().map(user).collect(),
            chats: vec![],
        }
        .to_bytes(),
    )
}

fn lookup(query: &str) -> ClientCommand {
    ClientCommand::SearchMembers {
        chat: ROOM,
        query: query.into(),
    }
}

#[test]
fn forum_members_outside_history_use_their_server_identity_and_page_without_duplicates() {
    let mut app = forum_with(move |data| {
        if let Ok(req) = functions::channels::GetParticipants::from_bytes(data) {
            let enums::ChannelParticipantsFilter::ChannelParticipantsSearch(filter) = req.filter
            else {
                return Reply::Silence;
            };
            assert!(
                matches!(req.channel,enums::InputChannel::InputChannel(c) if c.channel_id==FORUM&&c.access_hash==123)
            );
            return match (filter.q.as_str(), req.offset) {
                ("old", 0) => channel_page(&[40], 1),
                ("editor", 0) => channel_page(&[11, 12], 4),
                ("editor", 2) => channel_page(&[12, 13], 4),
                other => panic!("unexpected lookup {other:?}"),
            };
        }
        if let Ok(req) = functions::messages::Search::from_bytes(data)
            && req.q == "plan"
        {
            assert!(
                matches!(req.from_id,Some(enums::InputPeer::User(u)) if u.user_id==13&&u.access_hash==913)
            );
            return Reply::Result(history(&[]));
        }
        Reply::Silence
    });
    app.client.dispatch(lookup("old"));
    app.client.dispatch(lookup("@editor"));
    app.client.tick();
    let first = app
        .client
        .snapshot_ref()
        .member_directory
        .as_ref()
        .expect("first");
    assert_eq!(first.query, "editor");
    assert_eq!(first.next.map(core::num::NonZeroI32::get), Some(2));
    assert_eq!(first.members.len(), 2);
    for name in ["old", "editor"] {
        app.client.dispatch(ClientCommand::MoreMembers {
            chat: ROOM,
            query: name.into(),
        });
    }
    app.client.tick();
    let full = app
        .client
        .snapshot_ref()
        .member_directory
        .as_ref()
        .expect("next");
    assert_eq!(
        full.members.iter().map(|m| m.user_id).collect::<Vec<_>>(),
        [11, 12, 13]
    );
    assert_eq!(full.next, None);
    assert_eq!(full.members[2].username.as_deref(), Some("editor13"));
    app.client.dispatch(ClientCommand::CloseMemberSearch(ROOM));
    app.client.dispatch(ClientCommand::SearchChatMessages {
        chat: ROOM,
        query: ChatQuery {
            text: "plan".into(),
            filters: SearchFilters {
                kind: SearchKind::All,
                sender: Some(ChatId::User(13)),
                ..SearchFilters::default()
            },
        },
    });
    app.client.tick();
    let state = app.client.snapshot_ref();
    assert!(state.member_directory.is_none());
    assert_eq!(
        state.in_chat_search.as_ref().expect("message search").phase,
        SearchPhase::Ready
    );
}

#[test]
fn malformed_lookup_can_retry_and_cannot_reopen_a_closed_picker() {
    let mut bad = true;
    let mut app = forum_with(move |data| {
        if let Ok(req) = functions::channels::GetParticipants::from_bytes(data)
            && matches!(
                req.filter,
                enums::ChannelParticipantsFilter::ChannelParticipantsSearch(_)
            )
        {
            if std::mem::take(&mut bad) {
                return Reply::Result(history(&[]));
            }
            return channel_page(&[13], 1);
        }
        Reply::Silence
    });
    app.client.dispatch(lookup("editor"));
    app.client.tick();
    assert_eq!(
        app.client
            .snapshot_ref()
            .member_directory
            .as_ref()
            .expect("failure")
            .phase,
        SearchPhase::Failed
    );
    app.client.dispatch(lookup("editor"));
    app.client.tick();
    assert_eq!(
        app.client
            .snapshot_ref()
            .member_directory
            .as_ref()
            .expect("retry")
            .members
            .len(),
        1
    );
    app.client.dispatch(lookup("new"));
    app.client.dispatch(ClientCommand::CloseMemberSearch(ROOM));
    app.client.tick();
    assert!(app.client.snapshot_ref().member_directory.is_none());
}

#[test]
fn basic_groups_use_the_complete_member_list_once_per_picker() {
    let group = ChatId::Group(18);
    let mut called = false;
    let mut app = SignedIn::new(move |data| {
        if let Ok(req) = functions::messages::GetFullChat::from_bytes(data) {
            assert_eq!(req.chat_id, 18);
            assert!(!std::mem::replace(&mut called, true));
            let mut data = TlWriter::new();
            data.write_u32(types::ChatFull::CONSTRUCTOR_ID);
            data.write_u32(0);
            data.write_i64(req.chat_id);
            data.write_str("Group");
            types::ChatParticipants {
                chat_id: req.chat_id,
                version: 1,
                participants: (1..=72)
                    .map(|user_id| {
                        enums::ChatParticipant::ChatParticipant(Box::new(types::ChatParticipant {
                            user_id,
                            inviter_id: 1,
                            date: 1,
                            rank: None,
                        }))
                    })
                    .collect(),
            }
            .serialize_boxed(&mut data);
            settings(0).serialize_boxed(&mut data);
            return Reply::Result(
                types::messages::ChatFull {
                    full_chat: enums::ChatFull::from_bytes(data.as_slice()).expect("group"),
                    users: (1..=72).map(user).collect(),
                    chats: vec![],
                }
                .to_bytes(),
            );
        }
        Reply::Silence
    });
    app.client.dispatch(ClientCommand::OpenChat(Some(group)));
    for text in ["", "editor72"] {
        app.client.dispatch(ClientCommand::SearchMembers {
            chat: group,
            query: text.into(),
        });
        app.client.tick();
        let page = app
            .client
            .snapshot_ref()
            .member_directory
            .as_ref()
            .expect("members");
        assert_eq!(page.members.len(), 72);
        assert_eq!(page.next, None);
    }
    app.client.dispatch(ClientCommand::OpenChat(None));
    app.client.tick();
    assert!(app.client.snapshot_ref().member_directory.is_none());
}

#[test]
fn a_minimal_channel_author_uses_the_post_as_its_peer_reference() {
    let mut app = forum_with(move |data| {
        if let Ok(req) = functions::messages::GetHistory::from_bytes(data)
            && matches!(req.peer,enums::InputPeer::Channel(c) if c.channel_id==FORUM)
        {
            let mut post = crate::forum::message(91, crate::forum::DAY, "status", None);
            if let enums::Message::Message(m) = &mut post {
                m.from_id = Some(enums::Peer::Channel(types::PeerChannel { channel_id: 555 }));
            }
            return Reply::Result(
                types::messages::Messages {
                    messages: vec![post],
                    topics: vec![],
                    users: vec![],
                    chats: vec![],
                }
                .to_bytes(),
            );
        }
        if let Ok(req) = functions::messages::Search::from_bytes(data)
            && req.q == "status"
        {
            let Some(enums::InputPeer::ChannelFromMessage(author)) = req.from_id else {
                panic!("missing author reference");
            };
            assert_eq!((author.channel_id, author.msg_id), (555, 91));
            assert!(matches!(*author.peer,enums::InputPeer::Channel(c) if c.channel_id==FORUM));
            return Reply::Result(history(&[]));
        }
        Reply::Silence
    });
    let sender = Some(ChatId::Channel(555));
    assert!(
        app.client
            .snapshot_ref()
            .active_messages
            .iter()
            .any(|m| m.sender_id == sender)
    );
    app.client.dispatch(ClientCommand::SearchChatMessages {
        chat: ROOM,
        query: ChatQuery {
            text: "status".into(),
            filters: SearchFilters {
                kind: SearchKind::All,
                sender,
                ..SearchFilters::default()
            },
        },
    });
    app.client.tick();
    assert_eq!(
        app.client
            .snapshot_ref()
            .in_chat_search
            .as_ref()
            .expect("channel author")
            .phase,
        SearchPhase::Ready
    );
}

#[test]
fn hidden_participants_keep_the_search_local_and_do_not_raise_an_app_banner() {
    let mut requested = false;
    let mut app = forum_with(move |data| {
        if let Ok(req) = functions::channels::GetParticipants::from_bytes(data)
            && matches!(
                req.filter,
                enums::ChannelParticipantsFilter::ChannelParticipantsSearch(_)
            )
        {
            assert!(!std::mem::replace(&mut requested, true));
            return Reply::Error(400, "CHAT_ADMIN_REQUIRED".into());
        }
        Reply::Silence
    });
    for term in ["design", "designers"] {
        app.client.dispatch(lookup(term));
        app.client.tick();
        let state = app.client.snapshot_ref();
        assert!(
            state
                .member_directory
                .as_ref()
                .expect("member list")
                .restricted
        );
        assert_eq!(state.status_banner, None);
    }
}
