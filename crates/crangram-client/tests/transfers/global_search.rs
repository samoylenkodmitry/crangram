//! Global search against an in-memory Telegram data center.
use crangram_client::{
    ChatId, ClientCommand, GlobalFilters, HistoryDay, SearchFolder, SearchKind, SearchPeers,
    SearchPhase,
};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{
        enums,
        functions::messages::{GetHistory, SearchGlobal},
        types,
    },
};

use crate::support::{CHAT, Reply, SignedIn, history, photo};

const DATE: i32 = 1_780_000_000;

fn page(rows: &[(i64, i32)], next_rate: Option<i32>, count: i32) -> Reply {
    let mut messages = Vec::new();
    for &(user_id, id) in rows {
        let data = history(&[(id, photo(id, 512))]);
        let mut result = types::messages::Messages::from_bytes(&data).expect("messages");
        if let enums::Message::Message(m) = &mut result.messages[0] {
            m.peer_id = enums::Peer::User(types::PeerUser { user_id });
            m.date = DATE - id;
            m.message = format!("Observations\nCOMET {id}");
        }
        messages.extend(result.messages);
    }
    Reply::Result(
        types::messages::MessagesSlice {
            inexact: false,
            count,
            next_rate,
            offset_id_offset: None,
            search_flood: None,
            messages,
            topics: vec![],
            chats: vec![],
            users: vec![],
        }
        .to_bytes(),
    )
}

fn matching() -> ClientCommand {
    ClientCommand::SearchScoped {
        query: "  Comet ".into(),
        filters: GlobalFilters {
            peers: SearchPeers::People,
            folder: SearchFolder::Archive,
            kind: SearchKind::Photos,
            dates: crangram_client::SearchDates {
                from: HistoryDay::from_unix_days(20_600),
                through: HistoryDay::from_unix_days(20_610),
            },
        },
    }
}

#[test]
fn pages_keep_each_message_scope_and_rank_then_fall_back_to_the_last_date() {
    let mut step = 0;
    let mut app = SignedIn::new(move |wire| {
        let Ok(req) = SearchGlobal::from_bytes(wire) else {
            return Reply::Silence;
        };
        assert_eq!(req.q, "Comet");
        assert_eq!(req.folder_id, Some(1));
        assert!(req.users_only && !req.groups_only && !req.broadcasts_only);
        assert!(matches!(
            req.filter,
            enums::MessagesFilter::InputMessagesFilterPhotos(_)
        ));
        assert_eq!(
            (req.min_date, req.max_date),
            (20_600 * 86400 - 1, 20_611 * 86400)
        );
        step += 1;
        match step {
            1 => {
                assert!(matches!(req.offset_peer, enums::InputPeer::Empty(_)));
                assert_eq!((req.offset_rate, req.offset_id), (0, 0));
                page(&[(77, 18), (77, 12), (81, 12)], Some(919), 5)
            }
            2 | 3 => {
                assert!(matches!(req.offset_peer,enums::InputPeer::User(u) if u.user_id==81));
                assert_eq!((req.offset_rate, req.offset_id), (919, 12));
                if step == 2 {
                    Reply::Error(400, "SEARCH_QUERY_EMPTY".into())
                } else {
                    page(&[(81, 12), (77, 8)], None, 5)
                }
            }
            4 => {
                assert!(matches!(req.offset_peer,enums::InputPeer::User(u) if u.user_id==77));
                assert_eq!((req.offset_rate, req.offset_id), (DATE - 8, 8));
                page(&[(77, 6)], None, 5)
            }
            _ => panic!("unexpected page"),
        }
    });
    app.client.tick();
    app.client.dispatch(matching());
    assert!(app.tick_until(|c| c.snapshot_ref().dialog_search.next.is_some()));
    let result = app.client.snapshot().dialog_search;
    assert_eq!(
        result
            .hits
            .iter()
            .map(|h| (h.dialog.id, h.message_id))
            .collect::<Vec<_>>(),
        [(CHAT, 18), (CHAT, 12), (ChatId::User(81), 12)]
    );
    assert_eq!(result.hits[0].dialog.preview, "COMET 18");
    assert_eq!(result.hits[0].dialog.folder_id, 1);
    let first = result.next.expect("first continuation");
    app.client.dispatch(ClientCommand::LoadMoreGlobal(first));
    app.client.dispatch(ClientCommand::LoadMoreGlobal(first));
    assert!(app.tick_until(|c| c.snapshot_ref().dialog_search.phase == SearchPhase::Failed));
    assert_eq!(app.client.snapshot_ref().dialog_search.hits, result.hits);
    app.client.dispatch(ClientCommand::LoadMoreGlobal(first));
    assert!(app.tick_until(|c| c.snapshot_ref().dialog_search.hits.len() == 4));
    let second = app
        .client
        .snapshot_ref()
        .dialog_search
        .next
        .expect("timestamp fallback");
    app.client.dispatch(ClientCommand::LoadMoreGlobal(first));
    app.client.dispatch(ClientCommand::LoadMoreGlobal(second));
    assert!(app.tick_until(|c| c.snapshot_ref().dialog_search.hits.len() == 5));
    assert!(app.client.snapshot_ref().dialog_search.next.is_none());
}

#[test]
fn opening_an_exact_result_leaves_an_unrelated_topic_and_stale_taps_do_nothing() {
    let mut app = SignedIn::new(move |wire| {
        if let Ok(req) = SearchGlobal::from_bytes(wire) {
            assert_eq!(req.q, "Comet");
            return page(&[(77, 12), (77, 9)], None, 2);
        }
        if let Ok(req) = GetHistory::from_bytes(wire) {
            if req.offset_id == 0 {
                return Reply::Result(history(&[]));
            }
            assert_eq!(req.offset_id, 10);
            return Reply::Result(history(&[(9, photo(9, 512))]));
        }
        Reply::Silence
    });
    app.client.tick();
    app.client.dispatch(ClientCommand::SelectForumTopic {
        chat: CHAT,
        topic_id: Some(42),
    });
    app.client.dispatch(ClientCommand::Search("Comet".into()));
    assert!(app.tick_until(|c| c.snapshot_ref().dialog_search.hits.len() == 2));
    let open = || ClientCommand::OpenGlobalHit {
        chat: CHAT,
        message_id: 9,
    };
    app.client.dispatch(open());
    assert!(app.tick_until(|c| c.snapshot_ref().jump_target_message_id == Some(9)));
    assert_eq!(app.client.snapshot_ref().active_forum_topic_id, None);
    app.client.dispatch(ClientCommand::OpenChat(None));
    app.client.dispatch(ClientCommand::Search(String::new()));
    app.client.dispatch(open());
    app.client.tick();
    assert!(app.client.snapshot_ref().active_chat.is_none());
    assert!(app.client.snapshot_ref().dialog_search.hits.is_empty());
}

#[test]
fn a_repeated_page_ends_search_even_when_the_reported_total_is_larger() {
    let mut app = SignedIn::new(move |wire| {
        if SearchGlobal::from_bytes(wire).is_ok() {
            return page(&[(77, 12)], Some(30), 99);
        }
        Reply::Silence
    });
    app.client.tick();
    app.client.dispatch(ClientCommand::Search("Comet".into()));
    assert!(app.tick_until(|c| c.snapshot_ref().dialog_search.next.is_some()));
    let next = app
        .client
        .snapshot_ref()
        .dialog_search
        .next
        .expect("continuation");
    app.client.dispatch(ClientCommand::LoadMoreGlobal(next));
    assert!(app.tick_until(|c| c.snapshot_ref().dialog_search.next.is_none()));
    assert_eq!(app.client.snapshot_ref().dialog_search.hits.len(), 1);
}
