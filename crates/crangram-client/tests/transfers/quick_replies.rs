//! Public commands over a simulated Telegram connection.
use std::sync::{Arc, Mutex};

use crangram_client::{
    ChatId, ClientCommand, QuickReplyAction as Action, QuickReplyStatus as Status, ShortcutId,
};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{enums, functions::messages, types},
};

use super::support::{ACCOUNT, CHAT, Reply, SignedIn, blobs::lock, history, photo};

fn request(app: &mut SignedIn, action: Action) {
    app.client.dispatch(ClientCommand::QuickReply(action));
}

fn wait_for(app: &mut SignedIn, status: Status) {
    assert!(
        app.tick_until(|c| c.snapshot_ref().self_extended_profile.quick_replies.status == status)
    );
}

fn list() -> Reply {
    Reply::Result(
        types::messages::QuickReplies {
            quick_replies: vec![types::QuickReply {
                shortcut_id: 9,
                shortcut: "hours".into(),
                top_message: 23,
                count: 2,
            }],
            messages: vec![],
            chats: vec![],
            users: vec![],
        }
        .to_bytes(),
    )
}

fn updates() -> Reply {
    Reply::Result(
        types::Updates {
            updates: vec![],
            users: vec![],
            chats: vec![],
            date: 10,
            seq: 1,
        }
        .to_bytes(),
    )
}

fn parts() -> types::messages::Messages {
    let mut data = types::messages::Messages::from_bytes(&history(&[
        (24, photo(24, 100)),
        (23, photo(23, 100)),
    ]))
    .expect("fixture");
    for item in &mut data.messages {
        if let enums::Message::Message(message) = item {
            message.quick_reply_shortcut_id = Some(9);
            if message.id == 23 {
                message.media = None;
                message.message = "Open today".into();
            } else {
                message.message = "Our entrance".into();
            }
        }
    }
    data
}

#[test]
fn review_sends_the_exact_text_and_photo_to_the_open_private_chat_once() {
    let sent = Arc::new(Mutex::new(Vec::new()));
    let requests = Arc::clone(&sent);
    let mut app = SignedIn::new(move |query| {
        if messages::GetQuickReplies::from_bytes(query).is_ok() {
            return list();
        }
        if let Ok(req) = messages::GetQuickReplyMessages::from_bytes(query) {
            assert_eq!(req.shortcut_id, 9);
            assert_eq!(req.id, None);
            return Reply::Result(parts().to_bytes());
        }
        if let Ok(req) = messages::SendQuickReplyMessages::from_bytes(query) {
            lock(&requests).push(req);
            return updates();
        }
        Reply::Silence
    });
    request(&mut app, Action::Load);
    wait_for(&mut app, Status::Ready);
    request(&mut app, Action::Inspect(ShortcutId(9)));
    assert!(app.tick_until(|c| matches!(
        c.snapshot_ref().self_extended_profile.quick_replies.status,
        Status::Review(_) | Status::RefreshRequired
    )));
    let state = app
        .client
        .snapshot_ref()
        .self_extended_profile
        .quick_replies
        .clone();
    let Status::Review(review) = state.status else {
        panic!("missing review: {:?}", state.status)
    };
    assert_eq!(review.parts[0].text, "Open today");
    assert_eq!(review.parts[1].media.as_deref(), Some("Photo"));
    assert_eq!(review.parts[1].text, "Our entrance");
    for chat in [
        ChatId::Group(1),
        ChatId::User(88),
        ChatId::User(ACCOUNT),
        ChatId::Secret(4),
    ] {
        request(
            &mut app,
            Action::Send {
                chat,
                review: review.clone(),
            },
        );
    }
    let mut changed = review.clone();
    changed.parts = Arc::from([]);
    request(
        &mut app,
        Action::Send {
            chat: CHAT,
            review: changed,
        },
    );
    assert!(lock(&sent).is_empty());
    let send = Action::Send { chat: CHAT, review };
    request(&mut app, send.clone());
    request(&mut app, send);
    wait_for(&mut app, Status::Sent);
    let sent = lock(&sent);
    assert_eq!(sent.len(), 1);
    let req = &sent[0];
    assert!(matches!(&req.peer, enums::InputPeer::User(u) if ChatId::User(u.user_id) == CHAT));
    assert_eq!(req.shortcut_id, 9);
    assert_eq!(req.id, [23, 24]);
    assert_eq!(req.random_id.len(), 2);
    assert_ne!(req.random_id[0], req.random_id[1]);
}

#[test]
fn incomplete_duplicate_and_foreign_parts_require_a_new_review() {
    for case in 0..3 {
        let mut app = SignedIn::new(move |query| {
            if messages::GetQuickReplies::from_bytes(query).is_ok() {
                return list();
            }
            if messages::GetQuickReplyMessages::from_bytes(query).is_ok() {
                let mut data = parts();
                if case == 0 {
                    data.messages.truncate(1);
                } else if let enums::Message::Message(first) = &mut data.messages[0] {
                    if case == 1 {
                        first.id = 23;
                    } else {
                        first.quick_reply_shortcut_id = Some(10);
                    }
                }
                return Reply::Result(data.to_bytes());
            }
            assert!(messages::SendQuickReplyMessages::from_bytes(query).is_err());
            Reply::Silence
        });
        request(&mut app, Action::Load);
        wait_for(&mut app, Status::Ready);
        request(&mut app, Action::Inspect(ShortcutId(9)));
        wait_for(&mut app, Status::RefreshRequired);
    }
}

#[test]
fn creating_and_appending_check_the_name_and_never_clear_a_chat_draft() {
    let captured = Arc::new(Mutex::new(Vec::new()));
    let sent = Arc::clone(&captured);
    let mut app = SignedIn::new(move |query| {
        if messages::GetQuickReplies::from_bytes(query).is_ok() {
            return list();
        }
        if let Ok(check) = messages::CheckQuickReplyShortcut::from_bytes(query) {
            return Reply::Result((check.shortcut != "full").to_bytes());
        }
        if let Ok(req) = messages::SendMessage::from_bytes(query) {
            lock(&sent).push(req);
            return updates();
        }
        Reply::Silence
    });
    request(&mut app, Action::Load);
    wait_for(&mut app, Status::Ready);
    for name in ["returns", "hours", "full"] {
        request(&mut app, Action::Prepare(format!("/{name}")));
        if name == "full" {
            wait_for(&mut app, Status::Unavailable);
            request(
                &mut app,
                Action::Save {
                    name: name.into(),
                    body: "blocked".into(),
                },
            );
            break;
        }
        wait_for(&mut app, Status::Compose(name.into()));
        request(
            &mut app,
            Action::Save {
                name: "wrong".into(),
                body: "blocked".into(),
            },
        );
        let save = Action::Save {
            name: name.into(),
            body: "👋 **Welcome**".into(),
        };
        request(&mut app, save.clone());
        request(&mut app, save);
        wait_for(&mut app, Status::Saved);
    }
    let captured = lock(&captured);
    assert_eq!(captured.len(), 2);
    for req in &*captured {
        assert!(matches!(req.peer, enums::InputPeer::Self_(_)));
        assert!(!req.clear_draft);
        assert_eq!(req.message, "👋 Welcome");
        assert!(
            matches!(req.entities.as_deref(), Some([enums::MessageEntity::Bold(b)]) if b.offset == 3 && b.length == 7)
        );
    }
    assert!(
        matches!(&captured[0].quick_reply_shortcut, Some(enums::InputQuickReplyShortcut::InputQuickReplyShortcut(s)) if s.shortcut == "returns")
    );
    assert!(
        matches!(&captured[1].quick_reply_shortcut, Some(enums::InputQuickReplyShortcut::Id(s)) if s.shortcut_id == 9)
    );
}

#[test]
fn a_remote_deletion_invalidates_the_review_before_send() {
    let mut app = SignedIn::new(|query| {
        if messages::GetQuickReplies::from_bytes(query).is_ok() {
            return list();
        }
        if messages::GetQuickReplyMessages::from_bytes(query).is_ok() {
            return Reply::Result(parts().to_bytes());
        }
        assert!(messages::SendQuickReplyMessages::from_bytes(query).is_err());
        Reply::Silence
    });
    request(&mut app, Action::Load);
    wait_for(&mut app, Status::Ready);
    request(&mut app, Action::Inspect(ShortcutId(9)));
    assert!(app.tick_until(|c| matches!(
        c.snapshot_ref().self_extended_profile.quick_replies.status,
        Status::Review(_)
    )));
    let Status::Review(review) = app
        .client
        .snapshot_ref()
        .self_extended_profile
        .quick_replies
        .status
        .clone()
    else {
        panic!("missing current review");
    };
    app.deliver(
        types::UpdateShort {
            update: enums::Update::DeleteQuickReply(types::UpdateDeleteQuickReply {
                shortcut_id: 9,
            }),
            date: 11,
        }
        .to_bytes(),
    );
    wait_for(&mut app, Status::RefreshRequired);
    request(&mut app, Action::Send { chat: CHAT, review });
    app.client.tick();
    assert_eq!(
        app.client
            .snapshot_ref()
            .self_extended_profile
            .quick_replies
            .status,
        Status::RefreshRequired
    );
}

#[test]
fn subscription_errors_do_not_allow_a_write() {
    let mut app = SignedIn::new(|query| {
        if messages::GetQuickReplies::from_bytes(query).is_ok() {
            return Reply::Error(403, "PREMIUM_ACCOUNT_REQUIRED".into());
        }
        assert!(messages::CheckQuickReplyShortcut::from_bytes(query).is_err());
        assert!(messages::SendMessage::from_bytes(query).is_err());
        Reply::Silence
    });
    request(&mut app, Action::Load);
    wait_for(&mut app, Status::SubscriptionRequired);
    request(&mut app, Action::Prepare("hours".into()));
    request(
        &mut app,
        Action::Save {
            name: "hours".into(),
            body: "Closed".into(),
        },
    );
    app.client.tick();
    assert_eq!(
        app.client
            .snapshot_ref()
            .self_extended_profile
            .quick_replies
            .status,
        Status::SubscriptionRequired
    );
}
fn owner_list() -> Reply {
    Reply::Result(
        types::messages::QuickReplies {
            quick_replies: [(27, "hello"), (9, "hours"), (16, "prices")]
                .into_iter()
                .map(|(shortcut_id, name)| types::QuickReply {
                    shortcut_id,
                    shortcut: name.into(),
                    top_message: 23,
                    count: 2,
                })
                .collect(),
            messages: vec![],
            chats: vec![],
            users: vec![],
        }
        .to_bytes(),
    )
}

#[test]
fn management_uses_the_reviewed_id_and_the_complete_server_order() {
    use crangram_client::ShortcutChange;
    let observed = Arc::new(Mutex::new(Vec::new()));
    let sent = Arc::clone(&observed);
    let mut app = SignedIn::new(move |query| {
        if messages::GetQuickReplies::from_bytes(query).is_ok() {
            return owner_list();
        }
        if messages::GetQuickReplyMessages::from_bytes(query).is_ok() {
            return Reply::Result(parts().to_bytes());
        }
        if let Ok(req) = messages::EditQuickReplyShortcut::from_bytes(query) {
            assert_eq!(req.shortcut_id, 9);
            assert_eq!(req.shortcut, "returns");
            lock(&sent).push("rename");
        } else if let Ok(req) = messages::ReorderQuickReplies::from_bytes(query) {
            let direction = match req.order.as_slice() {
                [9, 27, 16] => "up",
                [27, 16, 9] => "down",
                _ => panic!("incomplete shortcut order"),
            };
            lock(&sent).push(direction);
        } else if let Ok(req) = messages::DeleteQuickReplyShortcut::from_bytes(query) {
            assert_eq!(req.shortcut_id, 9);
            lock(&sent).push("delete");
            return Reply::Result(false.to_bytes());
        } else {
            return Reply::Silence;
        }
        Reply::Result(true.to_bytes())
    });
    request(&mut app, Action::Load);
    wait_for(&mut app, Status::Ready);
    for change in [
        ShortcutChange::Rename("/returns".into()),
        ShortcutChange::MoveEarlier,
        ShortcutChange::MoveLater,
        ShortcutChange::Delete,
    ] {
        request(&mut app, Action::Inspect(ShortcutId(9)));
        assert!(app.tick_until(|c| matches!(
            c.snapshot_ref().self_extended_profile.quick_replies.status,
            Status::Review(_)
        )));
        let Status::Review(review) = app
            .client
            .snapshot_ref()
            .self_extended_profile
            .quick_replies
            .status
            .clone()
        else {
            panic!("missing review");
        };
        let mut stale = review.clone();
        stale.shortcut.count += 1;
        request(
            &mut app,
            Action::Manage {
                review: stale,
                change: ShortcutChange::Delete,
            },
        );
        request(
            &mut app,
            Action::Manage {
                review: review.clone(),
                change: ShortcutChange::Rename("PRICES".into()),
            },
        );
        let deleting = change == ShortcutChange::Delete;
        let action = Action::Manage { review, change };
        request(&mut app, action.clone());
        request(&mut app, action);
        wait_for(
            &mut app,
            if deleting {
                Status::RefreshRequired
            } else {
                Status::Saved
            },
        );
    }
    assert_eq!(
        lock(&observed).as_slice(),
        ["rename", "up", "down", "delete"]
    );
    assert_eq!(
        app.client
            .snapshot_ref()
            .self_extended_profile
            .quick_replies
            .entries
            .len(),
        3
    );
}

mod automatic;

mod files;
