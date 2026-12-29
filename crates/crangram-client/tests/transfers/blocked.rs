//! The account block list through public commands and an in-memory Telegram server.
use std::sync::{Arc, Mutex};

use crangram_client::{
    ChatId, ClientCommand,
    model::{BlockAction, BlockStatus},
};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{
        enums,
        functions::contacts::{Block, GetBlocked, Unblock},
        types,
    },
};

use super::support::{CHAT, Reply, SignedIn, blobs::lock};

fn page(ids: &[i64], count: i32) -> Reply {
    let blocked = ids
        .iter()
        .map(|&user_id| types::PeerBlocked {
            peer_id: enums::Peer::User(types::PeerUser { user_id }),
            date: 1,
        })
        .collect();
    Reply::Result(
        types::contacts::BlockedSlice {
            blocked,
            count,
            users: vec![],
            chats: vec![],
        }
        .to_bytes(),
    )
}

fn send(app: &mut SignedIn, cmd: ClientCommand) {
    app.client.dispatch(cmd);
    app.client.tick();
    assert!(app.tick_until(|c| !c.snapshot_ref().blocked.status.busy()));
}

fn ids(app: &SignedIn) -> Vec<ChatId> {
    app.client
        .snapshot_ref()
        .blocked
        .peers
        .iter()
        .map(|p| p.chat)
        .collect()
}

#[test]
fn confirmed_removal_adjusts_the_next_offset_and_pages_deduplicate() {
    let offsets = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&offsets);
    let mut app = SignedIn::new(move |data| {
        if let Ok(request) = GetBlocked::from_bytes(data) {
            assert!(!request.my_stories_from);
            lock(&seen).push(request.offset);
            return match request.offset {
                0 => page(&[77, 88], 4),
                1 => page(&[88, 99], 3),
                _ => panic!("unexpected offset"),
            };
        }
        if let Ok(request) = Unblock::from_bytes(data) {
            assert!(!request.my_stories_from);
            assert!(matches!(request.id,enums::InputPeer::User(u) if u.user_id==77));
            return Reply::Result(true.to_bytes());
        }
        Reply::Silence
    });
    app.client.dispatch(ClientCommand::LoadBlocked);
    send(&mut app, ClientCommand::LoadBlocked);
    assert_eq!(ids(&app), [CHAT, ChatId::User(88)]);
    assert_eq!(app.client.snapshot_ref().blocked.next, Some(2));
    send(
        &mut app,
        ClientCommand::UpdateUserBlock {
            chat: CHAT,
            action: BlockAction::Unblock,
        },
    );
    assert_eq!(ids(&app), [ChatId::User(88)]);
    send(&mut app, ClientCommand::LoadMoreBlocked);
    send(&mut app, ClientCommand::LoadMoreBlocked);
    assert_eq!(ids(&app), [ChatId::User(88), ChatId::User(99)]);
    assert_eq!(app.client.snapshot_ref().blocked.next, None);
    assert_eq!(*lock(&offsets), [0, 1]);
}

#[test]
fn failed_unblock_keeps_both_the_profile_and_the_block_list_intact() {
    let mut first = true;
    let mut app = SignedIn::new(move |data| {
        if Block::from_bytes(data).is_ok() {
            return Reply::Result(true.to_bytes());
        }
        if Unblock::from_bytes(data).is_ok() {
            if first {
                first = false;
                return Reply::Result(false.to_bytes());
            }
            return Reply::Result(true.to_bytes());
        }
        Reply::Silence
    });
    app.client.dispatch(ClientCommand::OpenChatInfo(CHAT));
    let change = |action| ClientCommand::UpdateUserBlock { chat: CHAT, action };
    let blocked = |app: &SignedIn| {
        app.client
            .snapshot_ref()
            .chat_info
            .as_ref()
            .expect("profile")
            .blocked
    };
    send(&mut app, change(BlockAction::Block));
    assert!(blocked(&app));
    app.client.dispatch(change(BlockAction::Unblock));
    assert!(blocked(&app));
    send(&mut app, change(BlockAction::Unblock));
    assert!(blocked(&app));
    assert_eq!(ids(&app), [CHAT]);
    assert_eq!(
        app.client.snapshot_ref().blocked.status,
        BlockStatus::ChangeFailed
    );
    send(&mut app, change(BlockAction::Unblock));
    assert!(!blocked(&app));
    assert!(ids(&app).is_empty());
}

#[test]
fn a_page_error_keeps_earlier_rows_and_retries_the_same_offset() {
    let mut first = true;
    let mut app = SignedIn::new(move |data| {
        let Ok(request) = GetBlocked::from_bytes(data) else {
            return Reply::Silence;
        };
        if request.offset == 0 {
            return page(&[77], 2);
        }
        assert_eq!(request.offset, 1);
        if first {
            first = false;
            return Reply::Error(500, "INTERNAL".into());
        }
        page(&[88], 2)
    });
    send(&mut app, ClientCommand::LoadBlocked);
    send(&mut app, ClientCommand::LoadMoreBlocked);
    assert_eq!(ids(&app), [CHAT]);
    assert_eq!(
        app.client.snapshot_ref().blocked.status,
        BlockStatus::NextFailed
    );
    send(&mut app, ClientCommand::LoadMoreBlocked);
    assert_eq!(ids(&app), [CHAT, ChatId::User(88)]);
}

#[test]
fn signing_out_drops_cached_peers_and_any_pending_page() {
    let mut app = SignedIn::new(|data| {
        if let Ok(req) = GetBlocked::from_bytes(data) {
            if req.offset == 0 {
                return page(&[77], 2);
            }
            return page(&[88], 2);
        }
        Reply::Silence
    });
    send(&mut app, ClientCommand::LoadBlocked);
    assert_eq!(ids(&app), [CHAT]);
    app.client.dispatch(ClientCommand::LoadMoreBlocked);
    app.client.dispatch(ClientCommand::LogOut);
    app.client.tick();
    let list = &app.client.snapshot_ref().blocked;
    assert!(list.peers.is_empty());
    assert_eq!(list.next, None);
    assert_eq!(list.status, BlockStatus::Ready);
}

#[test]
fn other_devices_change_the_profile_and_block_list_but_story_privacy_is_separate() {
    let mut updates = [(false, true), (true, false), (false, false)].into_iter();
    let mut app = SignedIn::new(move |data| {
        if crangram_tl::api::functions::messages::ToggleDialogPin::from_bytes(data).is_ok() {
            let (blocked, blocked_my_stories_from) = updates.next().expect("device change");
            return Reply::Update(
                types::UpdateShort {
                    update: enums::Update::PeerBlocked(types::UpdatePeerBlocked {
                        blocked,
                        blocked_my_stories_from,
                        peer_id: enums::Peer::User(types::PeerUser { user_id: 77 }),
                    }),
                    date: 1,
                }
                .to_bytes(),
            );
        }
        Reply::Silence
    });
    app.client.dispatch(ClientCommand::OpenChatInfo(CHAT));
    for expected in [false, true, false] {
        super::dialogs::deliver(&mut app);
        let snap = app.client.snapshot_ref();
        assert_eq!(snap.chat_info.as_ref().expect("profile").blocked, expected);
        assert_eq!(ids(&app).contains(&CHAT), expected);
    }
}
