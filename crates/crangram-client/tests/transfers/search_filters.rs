//! Check real search requests against an in-memory Telegram data center.

use crangram_client::{ChatId, ChatQuery, ClientCommand, SearchFilters, SearchKind, SearchPhase};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{enums, functions::messages::Search, types},
};

use crate::support::{CHAT, Reply, SignedIn, history, photo};

fn search(query: &ChatQuery) -> ClientCommand {
    ClientCommand::SearchChatMessages {
        chat: CHAT,
        query: query.clone(),
    }
}

fn page(id: i32) -> Reply {
    let data = history(&[(id, photo(id, 512))]);
    let page = types::messages::Messages::from_bytes(&data).expect("messages");
    Reply::Result(
        types::messages::MessagesSlice {
            inexact: false,
            count: 2,
            next_rate: None,
            offset_id_offset: None,
            search_flood: None,
            messages: page.messages,
            topics: vec![],
            chats: vec![],
            users: vec![],
        }
        .to_bytes(),
    )
}

#[test]
fn filtered_pages_restart_for_general_each_topic_and_all_messages() {
    let mut scope = [None, Some(1), Some(42), None]
        .into_iter()
        .flat_map(|thread| [(thread, 0), (thread, 40)]);
    let mut app = SignedIn::new(move |data| {
        let Ok(request) = Search::from_bytes(data) else {
            return Reply::Silence;
        };
        if matches!(
            request.filter,
            enums::MessagesFilter::InputMessagesFilterPinned(_)
        ) {
            return Reply::Silence;
        }
        assert_eq!(request.q, "report");
        assert_eq!(
            (request.min_date, request.max_date),
            (20_600 * 86400 - 1, 20_603 * 86400)
        );
        assert!(matches!(request.from_id, Some(enums::InputPeer::Self_(_))));
        assert!(matches!(
            request.filter,
            enums::MessagesFilter::InputMessagesFilterPhotos(_)
        ));
        assert_eq!(scope.next(), Some((request.top_msg_id, request.offset_id)));
        page(if request.offset_id == 0 { 40 } else { 23 })
    });
    app.client.tick();
    let query = ChatQuery {
        text: "report".into(),
        filters: SearchFilters {
            kind: SearchKind::Photos,
            sender: Some(ChatId::User(5)),
            dates: crangram_client::SearchDates {
                from: crangram_client::HistoryDay::from_unix_days(20_600),
                through: crangram_client::HistoryDay::from_unix_days(20_602),
            },
        },
    };
    app.client.dispatch(search(&query));
    for (index, topic_id) in [None, Some(1), Some(42), None].into_iter().enumerate() {
        if index > 0 {
            app.client.dispatch(ClientCommand::SelectForumTopic {
                chat: CHAT,
                topic_id,
            });
        }
        app.client.tick();
        let first = app
            .client
            .snapshot_ref()
            .in_chat_search
            .as_ref()
            .expect("first page");
        assert_eq!(first.query, query);
        assert_eq!(first.next_offset.map(core::num::NonZeroI32::get), Some(40));
        let stale = ChatQuery {
            filters: SearchFilters {
                dates: crangram_client::SearchDates::default(),
                ..query.filters
            },
            ..query.clone()
        };
        app.client.dispatch(ClientCommand::LoadOlderSearchMatches {
            chat: CHAT,
            query: stale,
        });
        app.client.dispatch(ClientCommand::LoadOlderSearchMatches {
            chat: CHAT,
            query: query.clone(),
        });
        app.client.tick();
        let full = app
            .client
            .snapshot_ref()
            .in_chat_search
            .as_ref()
            .expect("next page");
        assert_eq!(
            full.hits
                .iter()
                .map(|hit| hit.message_id)
                .collect::<Vec<_>>(),
            [40, 23]
        );
        assert_eq!(full.next_offset, None);
    }
}

#[test]
fn switching_authors_drops_the_previous_reply_without_changing_the_keyword() {
    let mut app = SignedIn::new(move |data| {
        let Ok(request) = Search::from_bytes(data) else {
            return Reply::Silence;
        };
        if !matches!(
            request.filter,
            enums::MessagesFilter::InputMessagesFilterPhotos(_)
        ) {
            return Reply::Silence;
        }
        assert!(request.q.is_empty());
        match request.from_id {
            Some(enums::InputPeer::Self_(_)) => page(10),
            Some(enums::InputPeer::User(u)) if u.user_id == 77 => Reply::Silence,
            other => panic!("unexpected sender {other:?}"),
        }
    });
    app.client.tick();
    let mut query = ChatQuery {
        text: String::new(),
        filters: SearchFilters {
            kind: SearchKind::Photos,
            sender: Some(ChatId::User(5)),
            ..SearchFilters::default()
        },
    };
    app.client.dispatch(search(&query));
    query.filters.sender = Some(CHAT);
    app.client.dispatch(search(&query));
    app.client.tick();
    let state = app
        .client
        .snapshot_ref()
        .in_chat_search
        .as_ref()
        .expect("new search");
    assert_eq!(state.query, query);
    assert_eq!(state.phase, SearchPhase::Loading);
    assert!(state.hits.is_empty());
    query.filters.sender = Some(ChatId::User(800));
    app.client.dispatch(search(&query));
    app.client.tick();
    assert_eq!(
        app.client
            .snapshot_ref()
            .in_chat_search
            .as_ref()
            .expect("unavailable author")
            .phase,
        SearchPhase::Failed
    );
}

#[test]
fn secret_chat_type_search_never_leaves_the_device() {
    let mut app = SignedIn::new(move |data| {
        if let Ok(request) = Search::from_bytes(data) {
            assert!(!matches!(
                request.filter,
                enums::MessagesFilter::InputMessagesFilterDocument(_)
            ));
        }
        Reply::Silence
    });
    app.client.tick();
    let chat = ChatId::Secret(3);
    app.client.dispatch(ClientCommand::OpenChat(Some(chat)));
    let query = ChatQuery {
        text: String::new(),
        filters: SearchFilters {
            kind: SearchKind::Files,
            sender: None,
            ..SearchFilters::default()
        },
    };
    app.client
        .dispatch(ClientCommand::SearchChatMessages { chat, query });
    app.client.tick();
    let state = app
        .client
        .snapshot_ref()
        .in_chat_search
        .as_ref()
        .expect("local search");
    assert_eq!(state.phase, SearchPhase::Ready);
    assert_eq!(state.next_offset, None);
}
