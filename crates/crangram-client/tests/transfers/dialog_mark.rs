//! Telegram's manual unread mark does not change a message read position.
use std::sync::{Arc, Mutex};

use crangram_client::{ChatId, ClientCommand};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{enums, functions, types},
};

use super::{
    dialogs::{forum_dialogs, forum_peer},
    forum::FORUM,
    support::{Reply, SignedIn, blobs::lock, calls},
};

const CHAT: ChatId = ChatId::Channel(FORUM);

fn dialogs(mark: bool) -> Vec<u8> {
    let mut page = forum_dialogs();
    let enums::Dialog::Dialog(dialog) = &mut page.dialogs[0] else {
        panic!("forum")
    };
    dialog.unread_mark = mark;
    dialog.unread_count = 0;
    dialog.read_inbox_max_id = dialog.top_message;
    dialog.folder_id = None;
    page.to_bytes()
}

fn unread_folder() -> Vec<u8> {
    let filter = types::DialogFilter {
        id: 2,
        title: types::TextWithEntities {
            text: "Unread".into(),
            entities: vec![],
        },
        contacts: false,
        non_contacts: false,
        groups: true,
        broadcasts: true,
        bots: false,
        exclude_muted: false,
        exclude_read: true,
        exclude_archived: true,
        title_noanimate: false,
        emoticon: None,
        color: None,
        pinned_peers: vec![],
        include_peers: vec![],
        exclude_peers: vec![],
    };
    types::messages::DialogFilters {
        tags_enabled: false,
        filters: vec![enums::DialogFilter::DialogFilter(Box::new(filter))],
    }
    .to_bytes()
}

fn open(mark: bool, mut answer: impl FnMut(&[u8]) -> Reply + Send + 'static) -> SignedIn {
    let mut app = SignedIn::new(move |query| {
        if calls::<functions::messages::GetDialogFilters>(query) {
            return Reply::Result(unread_folder());
        }
        if let Ok(req) = functions::messages::GetDialogs::from_bytes(query)
            && req.folder_id != Some(1)
        {
            return Reply::Result(dialogs(mark));
        }
        assert!(
            !calls::<functions::channels::ReadHistory>(query),
            "a reminder must not send a read receipt"
        );
        answer(query)
    });
    app.client.dispatch(ClientCommand::OpenChat(None));
    app.client.tick();
    check(&app, mark);
    app
}

fn check(app: &SignedIn, marked: bool) {
    let state = app.client.snapshot_ref();
    let row = state.dialogs.iter().find(|d| d.id == CHAT).expect("chat");
    assert_eq!(row.unread_mark, marked);
    assert_eq!(row.unread_count, 0);
    assert_eq!(state.folders[0].unread_count, u32::from(marked));
    assert!(state.first_unread_id.is_none());
    let folder = state
        .folder_pages
        .iter()
        .find(|page| page.folder_id == 2)
        .expect("Unread filter");
    assert_eq!(folder.dialogs.iter().any(|d| d.id == CHAT), marked);
    assert_eq!(
        state
            .folders
            .iter()
            .find(|tab| tab.id == 2)
            .expect("tab")
            .unread_count,
        u32::from(marked)
    );
}

#[test]
fn marking_a_read_chat_then_opening_it_uses_the_same_cloud_peer() {
    let sent = Arc::new(Mutex::new(Vec::new()));
    let recorded = Arc::clone(&sent);
    let mut app = open(false, move |query| {
        if let Ok(request) = functions::messages::MarkDialogUnread::from_bytes(query) {
            assert!(request.parent_peer.is_none());
            let enums::InputDialogPeer::InputDialogPeer(dialog) = request.peer else {
                panic!("dialog")
            };
            assert!(
                matches!(dialog.peer,enums::InputPeer::Channel(channel) if channel.channel_id==FORUM && channel.access_hash==123)
            );
            lock(&recorded).push(request.unread);
            return Reply::Result(true.to_bytes());
        }
        Reply::Silence
    });
    app.client.dispatch(ClientCommand::MarkDialogUnread(CHAT));
    app.client.tick();
    check(&app, true);
    app.client.dispatch(ClientCommand::OpenChat(Some(CHAT)));
    app.client.tick();
    check(&app, false);
    assert_eq!(*lock(&sent), [true, false]);
}

#[test]
fn opening_before_confirmation_clears_the_mark_after_telegram_accepts_it() {
    let sent = Arc::new(Mutex::new(Vec::new()));
    let recorded = Arc::clone(&sent);
    let mut app = open(false, move |query| {
        if let Ok(req) = functions::messages::MarkDialogUnread::from_bytes(query) {
            lock(&recorded).push(req.unread);
            return Reply::Result(true.to_bytes());
        }
        Reply::Silence
    });
    app.client.dispatch(ClientCommand::MarkDialogUnread(CHAT));
    app.client.dispatch(ClientCommand::OpenChat(Some(CHAT)));
    app.client.tick();
    check(&app, false);
    app.client.tick();
    check(&app, false);
    assert_eq!(*lock(&sent), [true, false]);
}

#[test]
fn a_rejected_clear_restores_the_downloaded_mark_and_folder_badge() {
    let mut app = open(true, |query| {
        if let Ok(req) = functions::messages::MarkDialogUnread::from_bytes(query) {
            assert!(!req.unread);
            return Reply::Error(400, "PEER_ID_INVALID".to_owned());
        }
        Reply::Silence
    });
    app.client.dispatch(ClientCommand::MarkDialogRead(CHAT));
    app.client.tick();
    check(&app, true);
    assert!(app.client.snapshot_ref().status_banner.is_some());
}

#[test]
fn other_devices_update_the_dialog_but_saved_message_marks_are_separate() {
    let mut changes = [(true, None), (false, Some(forum_peer())), (false, None)].into_iter();
    let mut app = open(false, |_| Reply::Silence);
    for expected in [true, true, false] {
        let (unread, saved_peer_id) = changes.next().expect("device event");
        app.deliver(
            types::UpdateShort {
                update: enums::Update::DialogUnreadMark(types::UpdateDialogUnreadMark {
                    unread,
                    saved_peer_id,
                    peer: enums::DialogPeer::DialogPeer(types::DialogPeer { peer: forum_peer() }),
                }),
                date: 1,
            }
            .to_bytes(),
        );
        check(&app, expected);
    }
}

#[test]
fn stale_refresh_cannot_undo_a_pending_unread_mark() {
    let mut app = open(false, |_| Reply::Silence);
    app.client.dispatch(ClientCommand::MarkDialogUnread(CHAT));
    app.client.dispatch(ClientCommand::RefreshDialogs);
    app.client.tick();
    check(&app, true);
}

#[test]
fn peek_chat_loads_recent_messages_without_marking_read_or_changing_active_chat() {
    let history_calls = Arc::new(Mutex::new(0usize));
    let history_srv = Arc::clone(&history_calls);
    let mut app = SignedIn::new(move |query| {
        if calls::<functions::messages::GetDialogFilters>(query) {
            return Reply::Result(unread_folder());
        }
        if let Ok(req) = functions::messages::GetDialogs::from_bytes(query)
            && req.folder_id != Some(1)
        {
            let mut page = forum_dialogs();
            if let enums::Dialog::Dialog(dialog) = &mut page.dialogs[0] {
                dialog.unread_count = 3;
                dialog.unread_mark = false;
                dialog.read_inbox_max_id = 1;
                dialog.top_message = 4;
                dialog.folder_id = None;
            }
            return Reply::Result(page.to_bytes());
        }
        assert!(
            !calls::<functions::channels::ReadHistory>(query)
                && !calls::<functions::messages::ReadHistory>(query),
            "peeking a chat must never send ReadHistory"
        );
        if functions::messages::GetHistory::from_bytes(query).is_ok() {
            *lock(&history_srv) += 1;
            let resp = enums::messages::Messages::ChannelMessages(Box::new(
                types::messages::ChannelMessages {
                    inexact: false,
                    pts: 10,
                    count: 2,
                    offset_id_offset: None,
                    messages: vec![enums::Message::Message(Box::new(types::Message {
                        out: false,
                        mentioned: false,
                        media_unread: false,
                        silent: false,
                        post: false,
                        from_scheduled: false,
                        legacy: false,
                        edit_hide: false,
                        pinned: false,
                        noforwards: false,
                        invert_media: false,
                        offline: false,
                        video_processing_pending: false,
                        paid_suggested_post_stars: false,
                        paid_suggested_post_ton: false,
                        id: 4,
                        from_id: Some(forum_peer()),
                        guestchat_via_from: None,
                        from_boosts_applied: None,
                        from_rank: None,
                        peer_id: forum_peer(),
                        saved_peer_id: None,
                        fwd_from: None,
                        via_bot_id: None,
                        via_business_bot_id: None,
                        reply_to: None,
                        date: 1_700_000_004,
                        message: "Unread preview message".into(),
                        media: None,
                        reply_markup: None,
                        entities: None,
                        views: None,
                        forwards: None,
                        replies: None,
                        edit_date: None,
                        post_author: None,
                        grouped_id: None,
                        reactions: None,
                        restriction_reason: None,
                        ttl_period: None,
                        quick_reply_shortcut_id: None,
                        effect: None,
                        factcheck: None,
                        report_delivery_until_date: None,
                        paid_message_stars: None,
                        suggested_post: None,
                        schedule_repeat_period: None,
                        summary_from_language: None,
                        rich_message: None,
                    }))],
                    topics: vec![],
                    chats: vec![],
                    users: vec![],
                },
            ));
            return Reply::Result(resp.to_bytes());
        }
        Reply::Silence
    });

    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.iter().any(|d| d.id == CHAT)));
    app.client.dispatch(ClientCommand::OpenChat(None));
    app.client.tick();
    assert_eq!(app.client.snapshot_ref().active_chat, None);

    let history_before = *lock(&history_calls);
    app.client.dispatch(ClientCommand::PeekChat(Some(CHAT)));
    assert!(app.tick_until(|c| {
        c.snapshot_ref().chat_peek.as_ref().is_some_and(|peek| {
            peek.chat == CHAT
                && !peek.loading
                && peek
                    .messages
                    .iter()
                    .any(|m| m.text == "Unread preview message")
        })
    }));
    assert_eq!(*lock(&history_calls), history_before + 1);
    assert_eq!(app.client.snapshot_ref().active_chat, None);
    let row = app
        .client
        .snapshot_ref()
        .dialogs
        .iter()
        .find(|d| d.id == CHAT)
        .expect("chat");
    assert_eq!(row.unread_count, 3);

    app.client.dispatch(ClientCommand::PeekChat(None));
    app.client.tick();
    assert!(app.client.snapshot_ref().chat_peek.is_none());
}
