//! Wire-level group choice, permission and confirmation checks through public commands.
use std::sync::{Arc, Mutex};

use crangram_client::{
    TelegramClient,
    discussion_link::{
        DiscussionChange as Change, DiscussionPanel as Panel, DiscussionReview as Review,
        DiscussionSettingAction as Action,
    },
};
use crangram_tl::api::functions::channels::{GetGroupsForDiscussion, SetDiscussionGroup};

use super::{
    ChatId, ClientCommand, GetDialogs, GetFullChannel, MigrateChat, Reply, SignedIn, TlDeserialize,
    TlSerialize, TogglePreHistoryHidden, empty_updates_bytes, enums,
    linked_profile::{COMMENTS, GROUP_CHAT, NEWS, NEWS_CHAT, detail, dialogs},
    lock, sample_basic_chat, sample_channel, types,
};

const BASIC: i64 = 703;

#[derive(Default)]
struct Server {
    linked: bool,
    hidden: bool,
    readonly: bool,
    reject: bool,
    hold_listing: bool,
    lists: usize,
    edits: Vec<Edit>,
}

#[derive(PartialEq, Eq, Debug)]
enum Edit {
    Upgrade(i64),
    History(i64, bool),
    Connect(Option<i64>, Option<i64>),
}

fn channel(input: enums::InputChannel) -> Option<i64> {
    match input {
        enums::InputChannel::InputChannel(value) => {
            assert_eq!(value.access_hash, value.channel_id * 100);
            Some(value.channel_id)
        }
        enums::InputChannel::Empty(_) => None,
        _ => panic!("unexpected reference"),
    }
}

impl Server {
    fn answer(&mut self, data: &[u8]) -> Reply {
        if GetDialogs::from_bytes(data).is_ok_and(|req| req.folder_id != Some(1)) {
            return Reply::Result(dialogs());
        }
        if let Ok(req) = GetFullChannel::from_bytes(data) {
            let id = channel(req.channel).expect("peer");
            let mut reply = detail(
                id,
                self.linked
                    .then_some(if id == NEWS { COMMENTS } else { NEWS }),
            );
            if let enums::ChatFull::ChannelFull(full) = &mut reply.full_chat {
                full.hidden_prehistory = id == COMMENTS && self.hidden;
            }
            if self.readonly
                && let enums::Chat::Channel(ch) = &mut reply.chats[0]
            {
                ch.creator = false;
            }
            return Reply::Result(reply.to_bytes());
        }
        if GetGroupsForDiscussion::from_bytes(data).is_ok() {
            self.lists += 1;
            if self.hold_listing {
                return Reply::Silence;
            }
            let mut inaccessible = sample_channel(705, 70500, "No rights", false, true, None);
            if let enums::Chat::Channel(ch) = &mut inaccessible {
                ch.creator = false;
            }
            let chats = vec![
                sample_channel(COMMENTS, 70100, "Readers", false, true, None),
                sample_basic_chat(BASIC, "Book club"),
                inaccessible,
                sample_channel(704, 70400, "Channel", true, false, None),
            ];
            return Reply::Result(
                enums::messages::Chats::Chats(types::messages::Chats { chats }).to_bytes(),
            );
        }
        if let Ok(req) = MigrateChat::from_bytes(data) {
            self.edits.push(Edit::Upgrade(req.chat_id));
            return Reply::Result(
                enums::Updates::Updates(Box::new(types::Updates {
                    chats: vec![sample_channel(
                        COMMENTS, 70100, "Readers", false, true, None,
                    )],
                    users: vec![],
                    updates: vec![],
                    seq: 1,
                    date: 1,
                }))
                .to_bytes(),
            );
        }
        if let Ok(req) = TogglePreHistoryHidden::from_bytes(data) {
            self.hidden = req.enabled;
            self.edits.push(Edit::History(
                channel(req.channel).expect("group"),
                req.enabled,
            ));
            return Reply::Result(empty_updates_bytes());
        }
        if let Ok(req) = SetDiscussionGroup::from_bytes(data) {
            let broadcast = channel(req.broadcast);
            let group = channel(req.group);
            self.edits.push(Edit::Connect(broadcast, group));
            if self.reject {
                return Reply::Error(400, "CHAT_ADMIN_REQUIRED".into());
            }
            self.linked = broadcast.is_some() && group.is_some();
            return Reply::Result(true.to_bytes());
        }
        Reply::Silence
    }
}

fn open(state: Server, chat: ChatId) -> (SignedIn, Arc<Mutex<Server>>) {
    let server = Arc::new(Mutex::new(state));
    let dc = Arc::clone(&server);
    let mut app = SignedIn::new(move |data| lock(&dc).answer(data));
    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.len() >= 2));
    app.client.dispatch(ClientCommand::OpenChat(Some(chat)));
    app.client.dispatch(ClientCommand::OpenChatInfo(chat));
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .chat_info
            .as_ref()
            .is_some_and(|i| !i.loading)
    }));
    app.client.dispatch(ClientCommand::OpenChatSettings(chat));
    assert!(app.tick_until(|c| c.snapshot_ref().chat_settings.loaded));
    (app, server)
}

fn panel(c: &TelegramClient) -> &Panel {
    &c.snapshot_ref()
        .chat_settings
        .discussion
        .as_ref()
        .expect("discussion controls")
        .panel
}

fn manage(app: &mut SignedIn, action: Action) {
    let chat = app.client.snapshot_ref().chat_settings.chat.expect("open");
    app.client
        .dispatch(ClientCommand::ManageDiscussion { chat, action });
    app.client.tick();
}

fn review(app: &mut SignedIn) -> Review {
    assert!(app.tick_until(|c| !matches!(panel(c), Panel::Loading | Panel::Saving)));
    let Panel::Review(review) = panel(&app.client) else {
        panic!("expected review, got {:?}", panel(&app.client));
    };
    review.clone()
}

fn options(app: &mut SignedIn) {
    manage(app, Action::Open);
    assert!(app.tick_until(|c| !matches!(panel(c), Panel::Loading)));
    let Panel::Groups(groups) = panel(&app.client) else {
        panic!("no groups")
    };
    assert_eq!(
        groups.iter().map(|g| g.chat).collect::<Vec<_>>(),
        [GROUP_CHAT, ChatId::Group(BASIC)]
    );
}

#[test]
fn private_group_requires_history_consent_and_unlink_refreshes_both_surfaces() {
    let (mut app, server) = open(
        Server {
            hidden: true,
            ..Server::default()
        },
        NEWS_CHAT,
    );
    options(&mut app);
    manage(&mut app, Action::Choose(ChatId::Channel(705)));
    assert!(matches!(panel(&app.client), Panel::Groups(_)));
    manage(&mut app, Action::Choose(GROUP_CHAT));
    let pending = review(&mut app);
    assert_eq!(pending.change, Change::RevealHistoryAndLink);
    manage(
        &mut app,
        Action::Confirm(Review {
            change: Change::Link,
            ..pending.clone()
        }),
    );
    manage(&mut app, Action::Cancel);
    manage(&mut app, Action::Confirm(pending));
    assert!(lock(&server).edits.is_empty());
    options(&mut app);
    manage(&mut app, Action::Choose(GROUP_CHAT));
    let change = review(&mut app);
    manage(&mut app, Action::Confirm(change.clone()));
    manage(&mut app, Action::Confirm(change));
    assert!(app.tick_until(|c| c.snapshot_ref().has_discussion));
    assert_eq!(
        lock(&server).edits,
        [
            Edit::History(COMMENTS, false),
            Edit::Connect(Some(NEWS), Some(COMMENTS))
        ]
    );
    assert_eq!(
        app.client
            .snapshot_ref()
            .chat_info
            .as_ref()
            .expect("channel")
            .linked_chat_id,
        Some(GROUP_CHAT)
    );
    manage(&mut app, Action::Open);
    let change = review(&mut app);
    assert_eq!(change.change, Change::Unlink);
    manage(&mut app, Action::Confirm(change));
    assert!(app.tick_until(|c| !c.snapshot_ref().has_discussion));
    assert_eq!(
        lock(&server).edits.last(),
        Some(&Edit::Connect(Some(NEWS), None))
    );
    assert!(
        app.client
            .snapshot_ref()
            .chat_info
            .as_ref()
            .expect("channel")
            .linked_chat_id
            .is_none()
    );
    assert!(matches!(panel(&app.client), Panel::Closed));
}

#[test]
fn a_group_can_unlink_its_broadcast_and_a_reader_cannot_start_management() {
    {
        let (mut app, dc) = open(
            Server {
                linked: true,
                ..Server::default()
            },
            GROUP_CHAT,
        );
        manage(&mut app, Action::Open);
        let change = review(&mut app);
        assert_eq!(change.peer.chat, NEWS_CHAT);
        manage(&mut app, Action::Confirm(change));
        assert!(app.tick_until(|c| c.snapshot_ref().chat_settings.discussion.is_none()));
        assert_eq!(lock(&dc).edits, [Edit::Connect(None, Some(COMMENTS))]);
    }
    let (mut app, dc) = open(
        Server {
            readonly: true,
            ..Server::default()
        },
        NEWS_CHAT,
    );
    manage(&mut app, Action::Open);
    assert!(app.client.snapshot_ref().chat_settings.discussion.is_none());
    assert_eq!(lock(&dc).lists, 0);
}

#[test]
fn an_upgrade_needs_a_second_confirmation_to_link_and_a_failed_link_does_not_change_the_profile() {
    let (mut app, dc) = open(
        Server {
            reject: true,
            ..Server::default()
        },
        NEWS_CHAT,
    );
    options(&mut app);
    manage(&mut app, Action::Choose(ChatId::Group(BASIC)));
    let upgrade = review(&mut app);
    assert_eq!(upgrade.change, Change::Upgrade);
    assert!(lock(&dc).edits.is_empty());
    manage(&mut app, Action::Confirm(upgrade));
    let link = review(&mut app);
    assert_eq!(link.change, Change::Link);
    assert_eq!(lock(&dc).edits, [Edit::Upgrade(BASIC)]);
    manage(&mut app, Action::Confirm(link));
    assert!(app.tick_until(|c| matches!(panel(c), Panel::Failed(_))));
    assert!(
        app.client
            .snapshot_ref()
            .chat_info
            .as_ref()
            .expect("channel")
            .linked_chat_id
            .is_none()
    );
    assert!(!app.client.snapshot_ref().has_discussion);
    assert_eq!(
        lock(&dc).edits,
        [
            Edit::Upgrade(BASIC),
            Edit::Connect(Some(NEWS), Some(COMMENTS))
        ]
    );
}

#[test]
fn closing_an_unanswered_picker_releases_the_request_for_another_attempt() {
    let (mut app, dc) = open(
        Server {
            hold_listing: true,
            ..Server::default()
        },
        NEWS_CHAT,
    );
    manage(&mut app, Action::Open);
    assert!(app.tick_until(|_| lock(&dc).lists == 1));
    assert!(matches!(panel(&app.client), Panel::Loading));
    manage(&mut app, Action::Cancel);
    lock(&dc).hold_listing = false;
    options(&mut app);
    assert_eq!(lock(&dc).lists, 2);
}

#[test]
fn a_failed_link_reports_the_history_change_and_retry_does_not_repeat_it() {
    let (mut app, dc) = open(
        Server {
            hidden: true,
            reject: true,
            ..Server::default()
        },
        NEWS_CHAT,
    );
    options(&mut app);
    manage(&mut app, Action::Choose(GROUP_CHAT));
    let change = review(&mut app);
    manage(&mut app, Action::Confirm(change));
    assert!(app.tick_until(
        |c| matches!(panel(c),Panel::Failed(message) if message.contains("History is now visible"))
    ));
    assert!(!app.client.snapshot_ref().has_discussion);
    lock(&dc).reject = false;
    options(&mut app);
    manage(&mut app, Action::Choose(GROUP_CHAT));
    let retry = review(&mut app);
    assert_eq!(retry.change, Change::Link);
    manage(&mut app, Action::Confirm(retry));
    assert!(app.tick_until(|c| c.snapshot_ref().has_discussion));
    assert_eq!(
        lock(&dc).edits,
        [
            Edit::History(COMMENTS, false),
            Edit::Connect(Some(NEWS), Some(COMMENTS)),
            Edit::Connect(Some(NEWS), Some(COMMENTS))
        ]
    );
}
