//! Draft updates cross the public command and in-memory Telegram boundary.
use crangram_client::{ChatId, ClientCommand, storage};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{enums, functions::messages, types},
};

use super::{
    dialogs::{forum_dialogs, forum_peer},
    forum::FORUM,
    support::{Reply, SignedIn, calls},
};

const CHAT: ChatId = ChatId::Channel(FORUM);

fn incoming(date: i32, text: Option<&str>, topic: Option<i32>) -> types::UpdateDraftMessage {
    let draft = match text {
        None => enums::DraftMessage::Empty(types::DraftMessageEmpty {
            date: Some(date),
            ai_style: None,
        }),
        Some(text) => enums::DraftMessage::DraftMessage(Box::new(types::DraftMessage {
            date,
            message: text.into(),
            invert_media: false,
            no_webpage: false,
            reply_to: None,
            entities: None,
            media: None,
            effect: None,
            suggested_post: None,
            rich_message: None,
            ai_style: None,
        })),
    };
    types::UpdateDraftMessage {
        peer: forum_peer(),
        draft,
        top_msg_id: topic,
        saved_peer_id: None,
    }
}

fn deliver_draft(app: &mut SignedIn, update: types::UpdateDraftMessage) {
    app.deliver(
        types::UpdateShort {
            update: enums::Update::DraftMessage(Box::new(update)),
            date: 10,
        }
        .to_bytes(),
    );
}

fn open(save: Option<bool>) -> SignedIn {
    let mut app = SignedIn::new(move |query| {
        if let Ok(req) = messages::GetDialogs::from_bytes(query)
            && req.folder_id != Some(1)
        {
            let mut dialogs = forum_dialogs();
            if let enums::Dialog::Dialog(chat) = &mut dialogs.dialogs[0] {
                chat.folder_id = None;
            }
            return Reply::Result(dialogs.to_bytes());
        }
        if calls::<messages::SaveDraft>(query) {
            return Reply::Result(save.expect("received draft must never echo").to_bytes());
        }
        Reply::Silence
    });
    app.client.dispatch(ClientCommand::OpenChat(None));
    app.client.tick();
    app
}

fn draft(app: &SignedIn) -> Option<&str> {
    app.client
        .snapshot_ref()
        .dialogs
        .iter()
        .find(|d| d.id == CHAT)
        .expect("forum")
        .draft
        .as_deref()
}

#[test]
fn edits_and_clears_follow_the_addressed_thread_and_ignore_stale_or_saved_peer_updates() {
    let mut saved = incoming(8, Some("different folder"), None);
    saved.saved_peer_id = Some(forum_peer());
    let mut app = open(None);
    let second = Some("second 🦀 ");
    for (update, expected) in [
        (incoming(1, Some("first"), None), Some("first")),
        (incoming(2, second, None), second),
        (incoming(1, None, None), second),
        (saved, second),
        (incoming(3, Some("topic draft"), Some(42)), second),
        (incoming(4, None, None), None),
        (incoming(3, Some("late"), None), None),
    ] {
        deliver_draft(&mut app, update);
        assert_eq!(draft(&app), expected);
    }
    let key = CHAT.stable_key();
    assert!(!storage::load_drafts().expect("chats").contains_key(&key));
    assert_eq!(
        storage::load_topic_drafts().expect("topics")[&(key, 42)],
        "topic draft"
    );
}

#[test]
fn another_device_can_replace_a_confirmed_save_but_cannot_erase_a_rejected_edit() {
    for accepted in [false, true] {
        let mut app = open(Some(accepted));
        app.client.dispatch(ClientCommand::SaveDraft {
            chat: CHAT,
            text: "local".into(),
        });
        app.client.tick();
        deliver_draft(&mut app, incoming(6, Some("newer"), None));
        assert_eq!(draft(&app), Some(if accepted { "newer" } else { "local" }));
    }
}
