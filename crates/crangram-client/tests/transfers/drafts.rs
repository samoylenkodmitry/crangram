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
    open_with_draft(save, None)
}

fn open_with_draft(save: Option<bool>, initial: Option<enums::DraftMessage>) -> SignedIn {
    let mut app = SignedIn::new(move |query| {
        if let Ok(req) = messages::GetDialogs::from_bytes(query)
            && req.folder_id != Some(1)
        {
            let mut dialogs = forum_dialogs();
            if let enums::Dialog::Dialog(chat) = &mut dialogs.dialogs[0] {
                chat.folder_id = None;
                chat.draft.clone_from(&initial);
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

#[test]
fn a_dialog_page_restores_the_preview_before_live_updates_arrive() {
    let mut update = incoming(1, Some("https://example.org/guide"), None);
    let enums::DraftMessage::DraftMessage(body) = &mut update.draft else {
        panic!("expected text draft")
    };
    body.invert_media = true;
    let mut app = open_with_draft(None, Some(update.draft));
    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.iter().any(|d| d.id == CHAT)));
    assert_eq!(draft(&app), Some("https://example.org/guide"));
    app.client.dispatch(ClientCommand::OpenChat(Some(CHAT)));
    app.client.tick();
    assert_eq!(
        app.client.snapshot_ref().active_draft_preview,
        crangram_client::DraftPreviewPreference::MediaAbove
    );
}

#[test]
fn the_active_chat_publishes_preview_only_updates_without_resaving_them() {
    use crangram_client::DraftPreviewPreference as Preference;

    let mut app = open(None);
    app.client.dispatch(ClientCommand::OpenChat(Some(CHAT)));
    let mut update = incoming(1, Some("https://example.org/guide"), None);
    deliver_draft(&mut app, update.clone());
    assert_eq!(
        app.client.snapshot_ref().active_draft_preview,
        Preference::Automatic
    );
    let enums::DraftMessage::DraftMessage(body) = &mut update.draft else {
        panic!("expected text draft")
    };
    body.date += 1;
    body.no_webpage = true;
    deliver_draft(&mut app, update);
    assert_eq!(
        app.client.snapshot_ref().active_draft_preview,
        Preference::Disabled
    );
    deliver_draft(&mut app, incoming(3, None, None));
    assert_eq!(
        app.client.snapshot_ref().active_draft_preview,
        Preference::Automatic
    );
}

#[test]
fn losing_the_last_link_forgets_the_preview_choice() {
    use crangram_client::{DraftPreviewPreference, client::DraftTarget};

    let mut app = open(Some(true));
    let target = DraftTarget {
        chat: CHAT,
        topic_id: None,
    };
    for replacement in ["Text alone", ""] {
        app.client
            .dispatch(target.command("[guide](https://example.org/guide)".into()));
        app.client
            .dispatch(ClientCommand::SetDraftPreviewPreference {
                target,
                preference: DraftPreviewPreference::Disabled,
            });
        assert_eq!(
            app.client.draft_preview_preference(target),
            DraftPreviewPreference::Disabled
        );
        app.client.dispatch(target.command(replacement.into()));
        assert_eq!(
            app.client.draft_preview_preference(target),
            DraftPreviewPreference::Automatic
        );
    }
}

#[test]
fn rich_draft_entities_and_link_preview_preferences_sync_and_survive_restart() {
    use std::sync::{Arc, Mutex};

    use crangram_client::{DraftPreviewPreference, TelegramClient, client::DraftTarget};

    let recorded = Arc::new(Mutex::new(Vec::<(bool, bool, String, usize)>::new()));
    let seen = Arc::clone(&recorded);
    let mut app = SignedIn::new(move |query| {
        if let Ok(req) = messages::GetDialogs::from_bytes(query) {
            return Reply::Result(if req.folder_id != Some(1) {
                let mut dialogs = forum_dialogs();
                if let enums::Dialog::Dialog(chat) = &mut dialogs.dialogs[0] {
                    chat.folder_id = None;
                }
                dialogs.to_bytes()
            } else {
                types::messages::Dialogs {
                    dialogs: vec![],
                    messages: vec![],
                    chats: vec![],
                    users: vec![],
                    topics: None,
                }
                .to_bytes()
            });
        }
        if let Ok(req) = messages::SaveDraft::from_bytes(query) {
            seen.lock().expect("lock").push((
                req.no_webpage,
                req.invert_media,
                req.message,
                req.entities.as_ref().map_or(0, Vec::len),
            ));
            return Reply::Result(true.to_bytes());
        }
        Reply::Silence
    });
    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.iter().any(|d| d.id == CHAT)));

    let target = DraftTarget {
        chat: CHAT,
        topic_id: None,
    };
    app.client
        .dispatch(ClientCommand::SetDraftPreviewPreference {
            target,
            preference: DraftPreviewPreference::Disabled,
        });
    app.client.dispatch(ClientCommand::SaveDraft {
        chat: CHAT,
        text: "See **bold** and [docs](https://example.org)".into(),
    });
    app.client.tick();

    {
        let calls = recorded.lock().expect("lock");
        let last = calls.last().expect("SaveDraft recorded");
        assert!(last.0, "no_webpage must be true for Disabled preference");
        assert!(
            !last.1,
            "invert_media must be false for Disabled preference"
        );
        assert_eq!(last.2, "See bold and docs");
        assert_eq!(last.3, 2, "bold + link entities must be encoded");
    }

    // Remote device sends a formatted draft with invert_media=true; local client reconstructs Markdown & preference.
    let remote = types::UpdateDraftMessage {
        peer: forum_peer(),
        top_msg_id: None,
        saved_peer_id: None,
        draft: enums::DraftMessage::DraftMessage(Box::new(types::DraftMessage {
            no_webpage: false,
            invert_media: true,
            reply_to: None,
            message: "Hello italic secret".into(),
            entities: Some(vec![
                enums::MessageEntity::Italic(types::MessageEntityItalic {
                    offset: 6,
                    length: 6,
                }),
                enums::MessageEntity::Spoiler(types::MessageEntitySpoiler {
                    offset: 13,
                    length: 6,
                }),
            ]),
            date: 10,
            media: None,
            effect: None,
            suggested_post: None,
            ai_style: None,
            rich_message: None,
        })),
    };
    deliver_draft(&mut app, remote);
    assert_eq!(draft(&app), Some("Hello __italic__ ||secret||"));
    assert_eq!(
        app.client.draft_preview_preference(target),
        DraftPreviewPreference::MediaAbove
    );

    // Restart preserves both the reconstructed Markdown draft and the MediaAbove preference.
    let restarted = TelegramClient::new();
    assert_eq!(
        restarted.draft_preview_preference(target),
        DraftPreviewPreference::MediaAbove
    );
    assert_eq!(
        storage::load_drafts().expect("drafts")[&CHAT.stable_key()],
        "Hello __italic__ ||secret||"
    );
}
