//! Shared-media filters and page boundaries through the public client.
use std::sync::{Arc, Mutex};

use crangram_client::{ClientCommand, SharedMediaTab as Tab};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{enums::MessagesFilter as Filter, functions::messages::Search, types},
};

use super::support::{CHAT, Reply, SignedIn, blobs::lock, history, photo};

fn page(ids: &[i32], count: i32) -> Reply {
    let media: Vec<_> = ids.iter().map(|&id| (id, photo(id, 512))).collect();
    let messages = types::messages::Messages::from_bytes(&history(&media)).expect("page");
    Reply::Result(
        types::messages::MessagesSlice {
            inexact: false,
            count,
            next_rate: None,
            offset_id_offset: None,
            search_flood: None,
            messages: messages.messages,
            topics: vec![],
            chats: vec![],
            users: vec![],
        }
        .to_bytes(),
    )
}

fn settled(app: &mut SignedIn, tab: Tab) {
    app.client.tick();
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .chat_info
            .as_ref()
            .is_some_and(|info| info.active_tab == tab && !info.shared_loading)
    }));
}

#[test]
fn tabs_request_their_own_telegram_filter() {
    let requests = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&requests);
    let mut app = SignedIn::new(move |data| {
        let Ok(search) = Search::from_bytes(data) else {
            return Reply::Silence;
        };
        if matches!(search.filter, Filter::InputMessagesFilterPinned(_)) {
            return Reply::Silence;
        }
        let kind = match search.filter {
            Filter::InputMessagesFilterPhotoVideo(_) => Tab::Media,
            Filter::InputMessagesFilterPhotos(_) => Tab::Photos,
            Filter::InputMessagesFilterVideo(_) => Tab::Videos,
            Filter::InputMessagesFilterVoice(_) => Tab::Voice,
            Filter::InputMessagesFilterRoundVideo(_) => Tab::VideoNotes,
            Filter::InputMessagesFilterGif(_) => Tab::Gifs,
            _ => panic!("wrong search filter"),
        };
        assert_eq!(search.offset_id, 0);
        assert!(search.q.is_empty());
        lock(&seen).push(kind);
        page(&[], 0)
    });
    app.client.dispatch(ClientCommand::OpenChatInfo(CHAT));
    settled(&mut app, Tab::Media);
    let tabs = [
        Tab::Photos,
        Tab::Videos,
        Tab::Voice,
        Tab::VideoNotes,
        Tab::Gifs,
    ];
    for tab in tabs {
        app.client
            .dispatch(ClientCommand::LoadSharedMedia { chat: CHAT, tab });
        settled(&mut app, tab);
    }
    assert_eq!(&lock(&requests)[1..], tabs);
}

#[test]
fn overlapping_pages_keep_one_row_per_message_and_stop_at_the_end() {
    let offsets = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&offsets);
    let mut app = SignedIn::new(move |data| {
        let Ok(search) = Search::from_bytes(data) else {
            return Reply::Silence;
        };
        if matches!(search.filter, Filter::InputMessagesFilterPinned(_)) {
            return Reply::Silence;
        }
        lock(&seen).push(search.offset_id);
        match search.offset_id {
            0 => page(&[90, 80], 3),
            80 => page(&[80, 70], 3),
            _ => panic!("unexpected cursor"),
        }
    });
    app.client.dispatch(ClientCommand::OpenChatInfo(CHAT));
    settled(&mut app, Tab::Media);
    let next = || ClientCommand::LoadOlderSharedMedia {
        chat: CHAT,
        tab: Tab::Media,
    };
    assert_eq!(
        app.client
            .snapshot_ref()
            .chat_info
            .as_ref()
            .expect("profile")
            .shared_older,
        Some(80)
    );
    app.client.dispatch(ClientCommand::LoadOlderSharedMedia {
        chat: CHAT,
        tab: Tab::Photos,
    });
    app.client.dispatch(next());
    app.client.dispatch(next());
    settled(&mut app, Tab::Media);
    app.client.dispatch(next());
    app.client.tick();
    let info = app
        .client
        .snapshot_ref()
        .chat_info
        .as_ref()
        .expect("profile");
    assert_eq!(
        info.shared_items
            .iter()
            .map(|i| i.message_id)
            .collect::<Vec<_>>(),
        [90, 80, 70]
    );
    assert_eq!(info.shared_older, None);
    assert_eq!(*lock(&offsets), [0, 80]);
}

#[test]
fn an_older_page_failure_preserves_the_cursor_for_retry() {
    let mut failed = false;
    let mut app = SignedIn::new(move |data| {
        let Ok(search) = Search::from_bytes(data) else {
            return Reply::Silence;
        };
        if !matches!(search.filter, Filter::InputMessagesFilterPhotoVideo(_)) {
            return Reply::Silence;
        }
        if search.offset_id == 0 {
            return page(&[70], 2);
        }
        assert_eq!(search.offset_id, 70);
        if !failed {
            failed = true;
            return Reply::Error(500, "INTERNAL".into());
        }
        page(&[60], 2)
    });
    app.client.dispatch(ClientCommand::OpenChatInfo(CHAT));
    settled(&mut app, Tab::Media);
    let older = || ClientCommand::LoadOlderSharedMedia {
        chat: CHAT,
        tab: Tab::Media,
    };
    app.client.dispatch(older());
    settled(&mut app, Tab::Media);
    let info = app
        .client
        .snapshot_ref()
        .chat_info
        .as_ref()
        .expect("profile");
    assert_eq!(info.shared_older, Some(70));
    assert_eq!(info.shared_items.len(), 1);
    app.client.dispatch(older());
    settled(&mut app, Tab::Media);
    let info = app
        .client
        .snapshot_ref()
        .chat_info
        .as_ref()
        .expect("profile");
    assert_eq!(info.shared_older, None);
    assert_eq!(info.shared_items.len(), 2);
}

#[test]
fn shared_date_follows_the_older_cursor_and_resets_to_latest() {
    let day = crangram_client::HistoryDay::from_unix_seconds(1_700_000_000).expect("day");
    let end = i32::try_from((day.unix_days() + 1) * 86_400).expect("midnight");
    let requests = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&requests);
    let mut app = SignedIn::new(move |data| {
        let Ok(search) = Search::from_bytes(data) else {
            return Reply::Silence;
        };
        if !matches!(search.filter, Filter::InputMessagesFilterPhotoVideo(_)) {
            return Reply::Silence;
        }
        lock(&seen).push((search.offset_id, search.max_date));
        match (search.offset_id, search.max_date) {
            (0, 0) => page(&[90], 1),
            (0, _) => page(&[70], 2),
            (70, _) => page(&[60], 2),
            _ => panic!("unexpected page"),
        }
    });
    let through = |through| ClientCommand::SharedMediaThrough {
        chat: CHAT,
        tab: Tab::Media,
        through,
    };
    app.client.dispatch(ClientCommand::OpenChatInfo(CHAT));
    settled(&mut app, Tab::Media);
    app.client.dispatch(through(Some(day)));
    settled(&mut app, Tab::Media);
    app.client.dispatch(ClientCommand::LoadOlderSharedMedia {
        chat: CHAT,
        tab: Tab::Media,
    });
    settled(&mut app, Tab::Media);
    let info = app
        .client
        .snapshot_ref()
        .chat_info
        .as_ref()
        .expect("profile");
    assert_eq!(info.shared_through, Some(day));
    assert_eq!(
        info.shared_items
            .iter()
            .map(|i| i.message_id)
            .collect::<Vec<_>>(),
        [70, 60]
    );
    app.client.dispatch(through(None));
    settled(&mut app, Tab::Media);
    let info = app
        .client
        .snapshot_ref()
        .chat_info
        .as_ref()
        .expect("profile");
    assert_eq!(info.shared_through, None);
    assert_eq!(info.shared_items[0].message_id, 90);
    assert_eq!(*lock(&requests), [(0, 0), (0, end), (70, end), (0, 0)]);
}

#[test]
fn a_profile_can_forward_older_media_without_forwarding_protected_rows() {
    use crangram_tl::api::{
        enums::Message,
        functions::messages::{ForwardMessages, GetDialogs},
    };
    let sent = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&sent);
    let mut app = SignedIn::new(move |data| {
        if let Ok(fwd) = ForwardMessages::from_bytes(data) {
            lock(&seen).push(fwd.id);
        }
        if GetDialogs::from_bytes(data).is_ok() {
            return Reply::Result(super::dialogs::forum_dialogs().to_bytes());
        }
        if let Ok(search) = Search::from_bytes(data)
            && matches!(search.filter, Filter::InputMessagesFilterPhotoVideo(_))
        {
            let Reply::Result(bytes) = page(&[90, 80, 70], 3) else {
                panic!("missing page")
            };
            let mut slice = types::messages::MessagesSlice::from_bytes(&bytes).expect("slice");
            if let Message::Message(m) = &mut slice.messages[1] {
                m.noforwards = true;
            }
            return Reply::Result(slice.to_bytes());
        }
        Reply::Silence
    });
    app.client.dispatch(ClientCommand::OpenChatInfo(CHAT));
    settled(&mut app, Tab::Media);
    let info = app
        .client
        .snapshot_ref()
        .chat_info
        .as_ref()
        .expect("profile");
    assert_eq!(
        info.shared_items
            .iter()
            .map(|i| i.forward_id)
            .collect::<Vec<_>>(),
        [Some(90), None, Some(70)]
    );
    let forward = || ClientCommand::ForwardMessages {
        source: CHAT,
        message_ids: vec![90, 80, 70, 70, 100],
        destination: crangram_client::ChatId::Channel(super::forum::FORUM),
    };
    app.client.dispatch(forward());
    app.client.tick();
    assert_eq!(*lock(&sent), [vec![70, 90]]);
    app.client.dispatch(ClientCommand::CloseChatInfo);
    app.client.dispatch(forward());
    app.client.tick();
    assert_eq!(*lock(&sent), [vec![70, 90]]);
}
