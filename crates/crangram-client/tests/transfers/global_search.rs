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

#[test]
fn saved_messages_opens_the_account_before_its_dialog_page_arrives() {
    let mut app = SignedIn::new(|_| Reply::Silence);
    let me = ChatId::User(crate::support::ACCOUNT);
    app.client.dispatch(ClientCommand::SearchScoped {
        query: "Saved Messages".into(),
        filters: GlobalFilters {
            peers: SearchPeers::Channels,
            ..GlobalFilters::default()
        },
    });
    app.client.tick();
    assert!(
        !app.client
            .snapshot_ref()
            .search_results
            .iter()
            .any(|d| d.id == me)
    );
    app.client
        .dispatch(ClientCommand::Search("  sAvEd Messages ".into()));
    app.client.tick();
    let results = &app.client.snapshot_ref().search_results;
    assert_eq!(results.iter().filter(|d| d.id == me).count(), 1);
    let saved = results.first().expect("self chat");
    assert_eq!(saved.id, me);
    assert!(saved.is_saved_messages() && !saved.supports_calls);
    app.client.dispatch(ClientCommand::OpenSearchChat(me));
    app.client.tick();
    assert_eq!(app.client.snapshot_ref().active_chat, Some(me));
}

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
        assert!(crangram_tl::api::functions::contacts::Search::from_bytes(wire).is_err());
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

#[test]
fn only_chosen_peers_enter_recents_and_the_last_pick_wins() {
    let mut app = SignedIn::new(|query| {
        if SearchGlobal::from_bytes(query).is_ok() {
            return page(&[(77, 9), (88, 9), (77, 10)], None, 3);
        }
        Reply::Silence
    });
    app.client.dispatch(ClientCommand::Search("Comet".into()));
    assert!(app.tick_until(|c| c.snapshot_ref().dialog_search.hits.len() == 3));
    let ids = |app: &SignedIn| {
        app.client
            .snapshot_ref()
            .recent_searches
            .iter()
            .map(|p| p.id)
            .collect::<Vec<_>>()
    };
    assert!(ids(&app).is_empty());
    let other = ChatId::User(88);
    let open = |chat, message_id| ClientCommand::OpenGlobalHit { chat, message_id };
    for action in [
        open(CHAT, 9),
        open(other, 9),
        open(CHAT, 10),
        open(other, 99),
    ] {
        app.client.dispatch(action);
        app.client.tick();
    }
    assert_eq!(ids(&app), [CHAT, other]);
    app.client.dispatch(ClientCommand::Search(String::new()));
    app.client.dispatch(ClientCommand::OpenSearchChat(other));
    app.client.tick();
    assert_eq!(ids(&app), [other, CHAT]);
    assert_eq!(app.client.snapshot_ref().active_chat, Some(other));
    app.client
        .dispatch(ClientCommand::ForgetRecentSearch(other));
    app.client.dispatch(open(other, 9));
    app.client.tick();
    assert_eq!(ids(&app), [CHAT]);
    app.client.dispatch(ClientCommand::ClearRecentSearches);
    app.client.tick();
    assert!(ids(&app).is_empty());
    assert_eq!(app.client.snapshot_ref().active_chat, Some(other));
}

#[test]
fn recent_peers_survive_restart_only_for_the_same_account_until_logout() {
    use crangram_client::{
        TelegramClient,
        storage::{load_session, save_session},
    };
    use crangram_tl::api::functions::messages::GetDialogs;

    use crate::{dialogs::forum_dialogs, forum::FORUM};
    let forum = ChatId::Channel(FORUM);
    let mut app = SignedIn::new(|query| {
        if let Ok(req) = GetDialogs::from_bytes(query)
            && req.folder_id != Some(1)
        {
            let mut page = forum_dialogs();
            if let enums::Dialog::Dialog(dialog) = &mut page.dialogs[0] {
                dialog.folder_id = None;
            }
            return Reply::Result(page.to_bytes());
        }
        Reply::Silence
    });
    let ready = |app: &mut SignedIn| {
        assert!(app.tick_until(|c| c.snapshot_ref().dialogs.iter().any(|d| d.id == forum)));
    };
    ready(&mut app);
    app.client.dispatch(ClientCommand::OpenChat(Some(forum)));
    app.client.tick();
    assert!(app.client.snapshot_ref().recent_searches.is_empty());
    app.client.dispatch(ClientCommand::OpenSearchChat(forum));
    app.client.tick();
    assert_eq!(app.client.snapshot_ref().recent_searches[0].id, forum);
    let mut account = load_session().expect("storage").expect("signed in");
    let owner = account.user_id;
    account.user_id = owner.map(|id| id + 1);
    save_session(&account).expect("switch account");
    app.client = TelegramClient::new();
    ready(&mut app);
    assert!(app.client.snapshot_ref().recent_searches.is_empty());
    account.user_id = owner;
    save_session(&account).expect("restore account");
    app.client = TelegramClient::new();
    ready(&mut app);
    assert_eq!(app.client.snapshot_ref().recent_searches[0].id, forum);
    app.client.dispatch(ClientCommand::LogOut);
    app.client.tick();
    assert!(app.client.snapshot_ref().recent_searches.is_empty());
    save_session(&account).expect("sign in again");
    app.client = TelegramClient::new();
    ready(&mut app);
    assert!(app.client.snapshot_ref().recent_searches.is_empty());
}

fn posts(query: &str) -> ClientCommand {
    ClientCommand::SearchScoped {
        query: query.into(),
        filters: GlobalFilters::public_posts(),
    }
}

fn allowance(free: bool, remaining: i32) -> Reply {
    Reply::Result(
        types::SearchPostsFlood {
            query_is_free: free,
            total_daily: 3,
            remains: remaining,
            wait_till: (remaining == 0).then_some(DATE),
            stars_amount: 25,
        }
        .to_bytes(),
    )
}

fn channel_page(id: i32) -> Reply {
    let mut channel = crate::dialogs::forum_dialogs();
    let mut post = channel.messages.remove(0);
    if let enums::Message::Message(m) = &mut post {
        m.id = id;
        m.message = format!("Comet post {id}");
        m.date = DATE;
    }
    Reply::Result(
        types::messages::MessagesSlice {
            inexact: false,
            count: 2,
            next_rate: Some(17),
            offset_id_offset: None,
            search_flood: None,
            messages: vec![post],
            topics: vec![],
            chats: channel.chats,
            users: vec![],
        }
        .to_bytes(),
    )
}

#[test]
fn hashtag_search_uses_the_bare_tag_and_opens_the_chosen_channel_post() {
    use crangram_tl::api::functions::channels::{CheckSearchPostsFlood, SearchPosts};
    let mut app = SignedIn::new(|query| {
        assert!(CheckSearchPostsFlood::from_bytes(query).is_err());
        assert!(SearchGlobal::from_bytes(query).is_err());
        if let Ok(req) = SearchPosts::from_bytes(query) {
            assert_eq!(req.hashtag.as_deref(), Some("Комета_1"));
            assert_eq!(req.query, None);
            assert_eq!(req.allow_paid_stars, None);
            if req.offset_id == 0 {
                assert!(matches!(req.offset_peer, enums::InputPeer::Empty(_)));
                return channel_page(41);
            }
            assert_eq!(req.offset_id, 41);
            assert_eq!(req.offset_rate, 17);
            assert!(
                matches!(req.offset_peer,enums::InputPeer::Channel(peer) if peer.channel_id==crate::forum::FORUM)
            );
            return channel_page(40);
        }
        Reply::Silence
    });
    app.client.dispatch(posts(" #Комета_1 "));
    assert!(app.tick_until(|c| c.snapshot_ref().dialog_search.next.is_some()));
    let cursor = app
        .client
        .snapshot_ref()
        .dialog_search
        .next
        .expect("page cursor");
    app.client.dispatch(ClientCommand::LoadMoreGlobal(cursor));
    assert!(app.tick_until(|c| c.snapshot_ref().dialog_search.hits.len() == 2));
    assert!(app.client.snapshot_ref().dialog_search.next.is_none());
    let chat = ChatId::Channel(crate::forum::FORUM);
    app.client.dispatch(ClientCommand::OpenGlobalHit {
        chat,
        message_id: 40,
    });
    app.client.tick();
    assert_eq!(app.client.snapshot_ref().active_chat, Some(chat));
}

#[test]
fn paid_requests_are_never_authorized_and_a_free_slot_needs_confirmation() {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    use crangram_client::PublicPostPrompt;
    use crangram_tl::api::functions::channels::{CheckSearchPostsFlood, SearchPosts};
    let requests = Arc::new(AtomicUsize::new(0));
    let sent = Arc::clone(&requests);
    let mut app = SignedIn::new(move |query| {
        if let Ok(req) = CheckSearchPostsFlood::from_bytes(query) {
            return match req.query.as_deref() {
                Some("Comet") => allowance(false, 2),
                Some("Exhausted") => allowance(false, 0),
                Some("Cached") => allowance(true, 0),
                Some("Premium") => Reply::Error(403, "PREMIUM_ACCOUNT_REQUIRED".into()),
                _ => panic!("unexpected check"),
            };
        }
        if let Ok(req) = SearchPosts::from_bytes(query) {
            assert!(req.hashtag.is_none());
            assert!(req.allow_paid_stars.is_none());
            let n = sent.fetch_add(1, Ordering::SeqCst);
            assert_eq!(req.query.as_deref(), Some(["Comet", "Cached"][n]));
            return channel_page(42);
        }
        Reply::Silence
    });
    app.client.dispatch(posts("Comet"));
    assert!(
        app.tick_until(|c| c.snapshot_ref().dialog_search.public_prompt
            == Some(PublicPostPrompt::UseSlot {
                remaining: 2,
                total: 3
            }))
    );
    let confirm = |q: &str| ClientCommand::ConfirmPublicPostSearch(q.into());
    app.client.dispatch(confirm("Other"));
    app.client.tick();
    assert_eq!(requests.load(Ordering::SeqCst), 0);
    app.client.dispatch(confirm("Comet"));
    app.client.dispatch(confirm("Comet"));
    assert!(app.tick_until(|c| c.snapshot_ref().dialog_search.hits.len() == 1));
    app.client.dispatch(posts("Exhausted"));
    assert!(
        app.tick_until(|c| c.snapshot_ref().dialog_search.public_prompt
            == Some(PublicPostPrompt::Limit {
                wait_till: Some(DATE)
            }))
    );
    app.client.dispatch(confirm("Exhausted"));
    app.client.tick();
    assert_eq!(requests.load(Ordering::SeqCst), 1);
    app.client.dispatch(posts("Premium"));
    assert!(
        app.tick_until(|c| c.snapshot_ref().dialog_search.public_prompt
            == Some(PublicPostPrompt::PremiumRequired))
    );
    app.client.dispatch(posts("Cached"));
    assert!(app.tick_until(|c| c.snapshot_ref().dialog_search.hits.len() == 1));
    assert_eq!(requests.load(Ordering::SeqCst), 2);
}

#[test]
fn global_search_includes_remote_channels_and_bots_without_history() {
    use crangram_tl::api::functions::contacts::Search;

    use super::{
        bot_interactions::sample_bot_user,
        support::channel::{ChannelKind, channel},
    };
    let mut app = SignedIn::new(|wire| {
        if let Ok(search) = Search::from_bytes(wire) {
            assert_eq!(search.q, "studio");
            let bot = enums::Peer::User(types::PeerUser { user_id: 888 });
            let news = enums::Peer::Channel(types::PeerChannel { channel_id: 222 });
            return Reply::Result(
                types::contacts::Found {
                    my_results: vec![bot.clone()],
                    results: vec![news, bot],
                    chats: vec![channel(222, "Studio news", ChannelKind::Broadcast)],
                    users: vec![sample_bot_user(888, 12, "Studio assistant", "studio_bot")],
                }
                .to_bytes(),
            );
        }
        if SearchGlobal::from_bytes(wire).is_ok() {
            return page(&[], None, 0);
        }
        Reply::Silence
    });
    app.client.dispatch(ClientCommand::Search("@studio".into()));
    assert!(
        app.tick_until(|c| {
            let s = c.snapshot_ref();
            s.dialog_search.phase == SearchPhase::Ready && s.search_results.len() == 2
        }),
        "contacts.search peers should survive an empty messages.searchGlobal page"
    );
    let s = app.client.snapshot_ref();
    let peers = &s.search_results;
    assert_eq!(peers[0].id, ChatId::User(888));
    assert_eq!(peers[0].username.as_deref(), Some("studio_bot"));
    assert_eq!(peers[1].id, ChatId::Channel(222));
    assert_eq!(peers[1].title, "Studio news");
    assert!(peers[1].is_channel);
    assert!(!s.dialogs.iter().any(|peer| peer.id == ChatId::Channel(222)));
    app.client
        .dispatch(ClientCommand::OpenSearchChat(ChatId::Channel(222)));
    assert!(app.tick_until(|c| c.snapshot_ref().active_chat == Some(ChatId::Channel(222))));
    assert!(
        app.client
            .snapshot_ref()
            .recent_searches
            .iter()
            .any(|peer| peer.id == ChatId::Channel(222))
    );
}

#[test]
fn a_late_directory_result_cannot_replace_the_current_channel_search() {
    use crangram_tl::api::functions::contacts::Search;

    use super::support::channel::{ChannelKind, channel};
    let found = |id, name| {
        types::contacts::Found {
            my_results: vec![],
            results: vec![enums::Peer::Channel(types::PeerChannel { channel_id: id })],
            chats: vec![channel(id, name, ChannelKind::Broadcast)],
            users: vec![],
        }
        .to_bytes()
    };
    let mut app = SignedIn::new(move |wire| {
        if let Ok(search) = Search::from_bytes(wire) {
            if search.q == "earlier" {
                return Reply::Hold;
            }
            assert!(search.broadcasts);
            return Reply::Result(found(222, "Now"));
        }
        if let Ok(search) = SearchGlobal::from_bytes(wire) {
            if search.q == "now" {
                return Reply::FlushOldestHeldResult(found(111, "Earlier"));
            }
            return page(&[], None, 0);
        }
        Reply::Silence
    });
    app.client.dispatch(ClientCommand::Search("earlier".into()));
    assert!(app.tick_until(|c| {
        let search = &c.snapshot_ref().dialog_search;
        search.query == "earlier" && search.phase == SearchPhase::Ready
    }));
    assert_eq!(
        app.client.snapshot_ref().dialog_search.directory,
        Some(SearchPhase::Loading)
    );
    app.client.dispatch(ClientCommand::SearchScoped {
        query: "now".into(),
        filters: GlobalFilters {
            peers: SearchPeers::Channels,
            ..GlobalFilters::default()
        },
    });
    assert!(
        app.tick_until(|c| c.snapshot_ref().dialog_search.directory == Some(SearchPhase::Ready))
    );
    let s = app.client.snapshot_ref();
    assert_eq!(s.search_results.len(), 1);
    assert_eq!(s.search_results[0].id, ChatId::Channel(222));
    app.client
        .dispatch(ClientCommand::OpenSearchChat(ChatId::Channel(111)));
    app.client.tick();
    assert_ne!(
        app.client.snapshot_ref().active_chat,
        Some(ChatId::Channel(111))
    );
}

#[test]
fn a_saved_contact_without_a_chat_stays_available_when_directory_lookup_fails() {
    use crangram_tl::api::functions::contacts::{GetContacts, Search};
    let mut app = SignedIn::new(|wire| {
        if GetContacts::from_bytes(wire).is_ok() {
            let mut friend = super::bot_interactions::sample_bot_user(333, 12, "Kai", "kayaker");
            if let enums::User::User(person) = &mut friend {
                person.bot = false;
                person.contact = true;
                person.bot_info_version = None;
            }
            return Reply::Result(
                types::contacts::Contacts {
                    contacts: vec![types::Contact {
                        user_id: 333,
                        mutual: true,
                    }],
                    saved_count: 1,
                    users: vec![friend],
                }
                .to_bytes(),
            );
        }
        if Search::from_bytes(wire).is_ok() {
            return Reply::Error(500, "INTERNAL".into());
        }
        if SearchGlobal::from_bytes(wire).is_ok() {
            return page(&[], None, 0);
        }
        Reply::Silence
    });
    app.client.dispatch(ClientCommand::RefreshDialogs);
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .contacts
            .iter()
            .any(|row| row.user_id == 333)
    }));
    app.client.dispatch(ClientCommand::Search("@KAY".into()));
    app.client.tick();
    assert_eq!(app.client.snapshot_ref().search_results.len(), 1);
    assert!(app.tick_until(|c| {
        let search = &c.snapshot_ref().dialog_search;
        search.phase == SearchPhase::Ready && search.directory == Some(SearchPhase::Failed)
    }));
    let s = app.client.snapshot_ref();
    assert_eq!(s.search_results[0].id, ChatId::User(333));
    assert_eq!(s.search_results[0].preview, "@kayaker");
    assert!(s.recent_searches.is_empty());
    app.client
        .dispatch(ClientCommand::OpenSearchChat(ChatId::User(333)));
    assert!(app.tick_until(|c| c.snapshot_ref().active_chat == Some(ChatId::User(333))));
}

fn peer_search(wire: &[u8]) -> Option<Reply> {
    use crangram_tl::api::functions::contacts::{GetSponsoredPeers, Search};

    use super::{
        bot_interactions::sample_bot_user,
        support::channel::{ChannelKind, channel},
    };
    let named = |id| enums::Peer::Channel(types::PeerChannel { channel_id: id });
    if let Ok(query) = GetSponsoredPeers::from_bytes(wire) {
        assert_eq!(query.q, "studio");
        return Some(Reply::Result(
            types::contacts::SponsoredPeers {
                peers: vec![
                    types::SponsoredPeer {
                        random_id: vec![1],
                        peer: enums::Peer::User(types::PeerUser { user_id: 777 }),
                        sponsor_info: None,
                        additional_info: None,
                    },
                    types::SponsoredPeer {
                        random_id: vec![0, 12],
                        peer: named(222),
                        sponsor_info: Some("Exhibitors".into()),
                        additional_info: Some("Weekend".into()),
                    },
                ],
                chats: vec![channel(222, "Studio Fair", ChannelKind::Broadcast)],
                users: vec![],
            }
            .to_bytes(),
        ));
    }
    if Search::from_bytes(wire).is_ok() {
        return Some(Reply::Result(
            types::contacts::Found {
                my_results: vec![enums::Peer::User(types::PeerUser { user_id: 777 })],
                results: vec![named(111), named(222)],
                chats: vec![
                    channel(111, "Studio News", ChannelKind::Broadcast),
                    channel(222, "Studio Fair", ChannelKind::Broadcast),
                ],
                users: vec![sample_bot_user(777, 10, "My Studio", "mystudio")],
            }
            .to_bytes(),
        ));
    }
    if SearchGlobal::from_bytes(wire).is_ok() {
        return Some(page(&[], None, 0));
    }
    None
}

#[test]
fn a_search_placement_follows_personal_results_and_never_duplicates_a_public_peer() {
    let mut app = SignedIn::new(|wire| peer_search(wire).unwrap_or(Reply::Silence));
    app.client.dispatch(ClientCommand::Search("@studio".into()));
    assert!(app.tick_until(|c| {
        let s = c.snapshot_ref();
        s.dialog_search.phase == SearchPhase::Ready
            && s.dialog_search.directory == Some(SearchPhase::Ready)
    }));
    let s = app.client.snapshot_ref();
    let ids: Vec<_> = s.search_results.iter().map(|row| row.id).collect();
    assert_eq!(
        ids,
        [
            ChatId::User(777),
            ChatId::Channel(222),
            ChatId::Channel(111)
        ]
    );
}

#[test]
fn search_views_clicks_and_reports_use_the_placement_id_without_a_conversation() {
    use crangram_client::{ReportStep, SponsoredAction as Action, SponsoredTarget};
    use crangram_tl::api::functions::messages;

    use super::sponsored::{at, choose, options};
    let mut views = 0;
    let mut clicks = 0;
    let mut app = SignedIn::new(move |wire| {
        if let Some(reply) = peer_search(wire) {
            return reply;
        }
        if let Ok(view) = messages::ViewSponsoredMessage::from_bytes(wire) {
            assert_eq!(view.random_id, [0, 12]);
            views += 1;
        }
        if let Ok(click) = messages::ClickSponsoredMessage::from_bytes(wire) {
            assert_eq!(click.random_id, [0, 12]);
            assert!(!click.media && !click.fullscreen);
            clicks += 1;
        }
        if let Ok(report) = messages::ReportSponsoredMessage::from_bytes(wire) {
            assert_eq!((views, clicks), (1, 1));
            assert_eq!(report.random_id, [0, 12]);
            if report.option.is_empty() {
                return options("Search result", 10);
            }
            assert_eq!(report.option, [0, 10]);
            return Reply::Result(types::channels::SponsoredMessageReportResultReported.to_bytes());
        }
        Reply::Silence
    });
    app.client.dispatch(ClientCommand::OpenChat(None));
    app.client.dispatch(ClientCommand::Search("studio".into()));
    assert!(app.tick_until(|c| !c.snapshot_ref().dialog_search.placements.is_empty()));
    let placements = &app.client.snapshot_ref().dialog_search.placements;
    assert_eq!(placements.len(), 1);
    let placement = &placements[0];
    assert_eq!(placement.sponsor.as_deref(), Some("Exhibitors"));
    assert_eq!(placement.additional.as_deref(), Some("Weekend"));
    let key = placement.key.clone();
    for action in [
        Action::Viewed,
        Action::Viewed,
        Action::Open(SponsoredTarget::Media),
        Action::Open(SponsoredTarget::Link),
        Action::Report,
    ] {
        app.client
            .dispatch(ClientCommand::Sponsored(key.clone(), action));
    }
    at(&mut app, "Search result");
    app.client.dispatch(choose(11));
    app.client.dispatch(choose(10));
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .report_flow
            .as_ref()
            .is_some_and(|r| matches!(r.step, ReportStep::Submitted { .. }))
    }));
    let s = app.client.snapshot_ref();
    assert!(s.dialog_search.placements.is_empty());
    assert_eq!(s.search_results.len(), 2);
    assert!(s.search_results.iter().all(|d| d.id != key.chat));
    assert!(s.active_chat.is_none());
    app.client.dispatch(ClientCommand::CloseReport);
    app.client
        .dispatch(ClientCommand::Sponsored(key, Action::Report));
    app.client.tick();
    assert!(app.client.snapshot_ref().report_flow.is_none());
}

#[test]
fn placements_from_a_previous_query_cannot_relabel_an_ordinary_result() {
    use crangram_tl::api::functions::contacts::GetSponsoredPeers;
    let mut earlier = None;
    let mut app = SignedIn::new(move |wire| {
        if let Ok(search) = GetSponsoredPeers::from_bytes(wire) {
            if search.q == "studio" {
                earlier = peer_search(wire);
                return Reply::Hold;
            }
            return Reply::Result(types::contacts::SponsoredPeersEmpty.to_bytes());
        }
        if let Ok(search) = SearchGlobal::from_bytes(wire)
            && search.q == "fair"
        {
            let Some(Reply::Result(bytes)) = earlier.take() else {
                panic!("first placement request was never sent");
            };
            return Reply::FlushOldestHeldResult(bytes);
        }
        peer_search(wire).unwrap_or(Reply::Silence)
    });
    app.client.dispatch(ClientCommand::Search("studio".into()));
    assert!(
        app.tick_until(|c| c.snapshot_ref().dialog_search.directory == Some(SearchPhase::Ready))
    );
    app.client.dispatch(ClientCommand::Search("fair".into()));
    assert!(app.tick_until(|c| {
        let search = &c.snapshot_ref().dialog_search;
        search.query == "fair" && search.directory == Some(SearchPhase::Ready)
    }));
    let s = app.client.snapshot_ref();
    assert!(s.dialog_search.placements.is_empty());
    assert_eq!(s.search_results[1].id, ChatId::Channel(111));
    assert_eq!(s.search_results[2].id, ChatId::Channel(222));
}
