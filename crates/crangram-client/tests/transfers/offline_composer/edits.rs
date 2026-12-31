//! A lost edit acknowledgement must never turn into a new message.

use std::sync::{Arc, Mutex};

use crangram_client::{
    ClientCommand, ConnectionStatus, LinkPreview, TelegramClient, client::DispatchFeedback,
    storage::load_drafts,
};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{
        enums,
        functions::messages::{EditMessage, GetHistory, SendMessage},
        types,
    },
};

use super::{super::support::history, CHAT, Reply, SignedIn};

const ORIGINAL: &str = "Lake path";
const ENTRY: &str = "**River** https://example.org";
const PROPOSED: &str = "River https://example.org";

fn page(text: &str, photo: Option<i32>) -> Vec<u8> {
    let media = photo.map_or_else(
        || enums::MessageMedia::Empty(types::MessageMediaEmpty {}),
        |id| super::super::support::photo(id, 4096),
    );
    let bytes = history(&[(7, media)]);
    let mut rows = types::messages::Messages::from_bytes(&bytes).expect("page");
    let enums::Message::Message(row) = &mut rows.messages[0] else {
        panic!("row")
    };
    row.out = true;
    row.message = text.into();
    if text == PROPOSED {
        row.entities = Some(vec![enums::MessageEntity::Bold(types::MessageEntityBold {
            offset: 0,
            length: 5,
        })]);
    }
    rows.to_bytes()
}

fn acknowledgement() -> Reply {
    Reply::Result(
        types::Updates {
            updates: vec![],
            users: vec![],
            chats: vec![],
            date: 2,
            seq: 1,
        }
        .to_bytes(),
    )
}

fn submit() -> ClientCommand {
    ClientCommand::EditMessage {
        chat: CHAT,
        message_id: 7,
        text: ENTRY.into(),
        preview: LinkPreview::Hidden,
    }
}

struct Attempt {
    app: SignedIn,
    requests: Arc<Mutex<Vec<Vec<u8>>>>,
    server_version: Arc<Mutex<&'static str>>,
}

impl Attempt {
    fn lost(next: &'static str) -> Self {
        Self::with_photo(next, None)
    }

    fn with_photo(next: &'static str, photo: Option<i32>) -> Self {
        Self::with_history(next, move |text| page(text, photo))
    }

    fn with_history(
        next: &'static str,
        history_page: impl Fn(&str) -> Vec<u8> + Send + 'static,
    ) -> Self {
        let requests = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&requests);
        let server_version = Arc::new(Mutex::new(next));
        let version = Arc::clone(&server_version);
        let mut app = SignedIn::new(move |wire| {
            assert!(
                SendMessage::from_bytes(wire).is_err(),
                "edits cannot send new messages"
            );
            if GetHistory::from_bytes(wire).is_ok() {
                return Reply::Result(history_page(if log.lock().expect("log").is_empty() {
                    ORIGINAL
                } else {
                    *version.lock().expect("server version")
                }));
            }
            if let Ok(req) = EditMessage::from_bytes(wire) {
                assert_eq!(req.id, 7);
                assert!(req.media.is_none());
                assert!(req.no_webpage);
                assert_eq!(req.message.as_deref(), Some(PROPOSED));
                let mut edits = log.lock().expect("requests");
                edits.push(wire.to_vec());
                return if edits.len() == 1 {
                    Reply::Disconnect
                } else {
                    acknowledgement()
                };
            }
            Reply::Silence
        });
        assert!(app.tick_until(|c| c.snapshot_ref().active_messages.iter().any(|m| m.id == 7)));
        app.client.dispatch(ClientCommand::SaveDraft {
            chat: CHAT,
            text: "Independent draft".into(),
        });
        assert_eq!(
            app.client.dispatch_with_feedback(submit()),
            DispatchFeedback::Handled
        );
        assert!(
            app.tick_until(|c| matches!(c.snapshot_ref().connection, ConnectionStatus::Error(_)))
        );
        assert_eq!(
            app.client.snapshot_ref().interrupted_edits.len(),
            1,
            "the edit vanished on disconnect"
        );
        let mut attempt = Self {
            app,
            requests,
            server_version,
        };
        attempt.restart(next);
        attempt
    }

    fn restart(&mut self, expected: &str) {
        self.app.client = TelegramClient::new();
        assert!(
            self.app
                .tick_until(|c| c.snapshot_ref().connection.can_submit_message())
        );
        self.app
            .client
            .dispatch(ClientCommand::OpenChat(Some(CHAT)));
        assert!(self.app.tick_until(|c| {
            c.snapshot_ref()
                .active_messages
                .iter()
                .any(|m| m.id == 7 && m.text == expected)
        }));
        assert_eq!(
            load_drafts()
                .expect("drafts")
                .get(&CHAT.stable_key())
                .map(String::as_str),
            Some("Independent draft")
        );
    }
}

#[test]
fn a_lost_edit_restores_markdown_and_card_choice_without_replacing_the_chat_draft() {
    let mut attempt = Attempt::lost(ORIGINAL);
    let edit = &attempt.app.client.snapshot_ref().interrupted_edits[0];
    assert_eq!(edit.message_id, 7);
    assert_eq!(&*edit.text, ENTRY);
    assert_eq!(edit.preview, LinkPreview::Hidden);
    assert!(!edit.original_changed);
    assert_eq!(attempt.requests.lock().expect("log").len(), 1);
    attempt.app.client.dispatch(submit());
    assert!(attempt.app.tick_until(|c| {
        c.snapshot_ref()
            .active_messages
            .iter()
            .any(|m| m.text == PROPOSED)
    }));
    assert!(
        attempt
            .app
            .client
            .snapshot_ref()
            .interrupted_edits
            .is_empty()
    );
    attempt.restart(ORIGINAL);
    assert!(
        attempt
            .app
            .client
            .snapshot_ref()
            .interrupted_edits
            .is_empty()
    );
    let log = attempt.requests.lock().expect("log");
    assert_eq!(log.len(), 2);
    assert_eq!(log[0], log[1]);
}

#[test]
fn another_device_edit_is_never_overwritten_and_discard_survives_restart() {
    let mut attempt = Attempt::lost("Newer version");
    assert!(attempt.app.client.snapshot_ref().interrupted_edits[0].original_changed);
    assert_eq!(
        attempt.app.client.dispatch_with_feedback(submit()),
        DispatchFeedback::KeepDraft
    );
    attempt.app.client.dispatch(ClientCommand::DiscardEdit {
        chat: CHAT,
        message_id: 7,
    });
    attempt.app.client.tick();
    attempt.restart("Newer version");
    assert!(
        attempt
            .app
            .client
            .snapshot_ref()
            .interrupted_edits
            .is_empty()
    );
    assert_eq!(attempt.requests.lock().expect("log").len(), 1);
}

#[test]
fn history_that_confirms_the_edit_suppresses_recovery_without_a_second_request() {
    let mut attempt = Attempt::lost(PROPOSED);
    assert!(
        attempt
            .app
            .client
            .snapshot_ref()
            .interrupted_edits
            .is_empty()
    );
    // A later server edit must not resurrect a local copy already confirmed by history.
    *attempt.server_version.lock().expect("server version") = "Another version";
    attempt.restart("Another version");
    assert!(
        attempt
            .app
            .client
            .snapshot_ref()
            .interrupted_edits
            .is_empty()
    );
    assert_eq!(attempt.requests.lock().expect("log").len(), 1);
}

fn server_edit(protected: bool) -> enums::Update {
    let mut page =
        types::messages::Messages::from_bytes(&page(ORIGINAL, None)).expect("server edit");
    let mut message = page.messages.remove(0);
    let enums::Message::Message(row) = &mut message else {
        panic!("edit")
    };
    row.noforwards = protected;
    row.entities = Some(vec![enums::MessageEntity::Italic(
        types::MessageEntityItalic {
            offset: 0,
            length: 4,
        },
    )]);
    enums::Update::EditMessage(types::UpdateEditMessage {
        message,
        pts: 1,
        pts_count: 1,
    })
}

#[test]
fn protection_and_deletion_erase_pending_edits_even_after_reopening_history() {
    for update in [
        server_edit(true),
        enums::Update::DeleteMessages(types::UpdateDeleteMessages {
            messages: vec![7],
            pts: 1,
            pts_count: 1,
        }),
    ] {
        let mut attempt = Attempt::lost(ORIGINAL);
        assert_eq!(attempt.app.client.snapshot_ref().interrupted_edits.len(), 1);
        attempt
            .app
            .deliver(types::UpdateShort { update, date: 10 }.to_bytes());
        assert!(
            attempt
                .app
                .client
                .snapshot_ref()
                .interrupted_edits
                .is_empty()
        );
        attempt.restart(ORIGINAL);
        assert!(
            attempt
                .app
                .client
                .snapshot_ref()
                .interrupted_edits
                .is_empty()
        );
        assert_eq!(attempt.requests.lock().expect("log").len(), 1);
    }
}

#[test]
fn live_formatting_change_blocks_a_stale_retry_even_when_text_matches() {
    let mut attempt = Attempt::lost(ORIGINAL);
    attempt.app.deliver(
        types::UpdateShort {
            update: server_edit(false),
            date: 10,
        }
        .to_bytes(),
    );
    assert!(attempt.app.client.snapshot_ref().interrupted_edits[0].original_changed);
    assert_eq!(
        attempt.app.client.dispatch_with_feedback(submit()),
        DispatchFeedback::KeepDraft
    );
    assert_eq!(attempt.requests.lock().expect("log").len(), 1);
}

#[test]
fn an_earlier_receipt_cannot_remove_a_newer_unconfirmed_edit() {
    let requests = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&requests);
    let mut app = SignedIn::new(move |wire| {
        if GetHistory::from_bytes(wire).is_ok() {
            return Reply::Result(page(ORIGINAL, None));
        }
        if let Ok(req) = EditMessage::from_bytes(wire) {
            let mut sent = log.lock().expect("request log");
            sent.push(req.message.expect("new text"));
            return if sent.len() == 1 {
                acknowledgement()
            } else {
                Reply::Disconnect
            };
        }
        Reply::Silence
    });
    assert!(app.tick_until(|c| c.snapshot_ref().active_messages.iter().any(|m| m.id == 7)));
    assert_eq!(
        app.client.dispatch_with_feedback(submit()),
        DispatchFeedback::Handled
    );
    assert_eq!(
        app.client.dispatch_with_feedback(submit()),
        DispatchFeedback::KeepDraft
    );
    assert_eq!(
        app.client
            .dispatch_with_feedback(ClientCommand::EditMessage {
                chat: CHAT,
                message_id: 7,
                text: "New text".into(),
                preview: LinkPreview::Automatic
            }),
        DispatchFeedback::Handled
    );
    assert!(app.tick_until(|c| matches!(c.snapshot_ref().connection, ConnectionStatus::Error(_))));
    assert_eq!(
        requests.lock().expect("request log").as_slice(),
        [PROPOSED, "New text"]
    );
    assert_eq!(
        &*app.client.snapshot_ref().interrupted_edits[0].text,
        "New text"
    );
}

#[test]
fn a_recovered_photo_caption_belongs_to_the_same_photo_only() {
    let mut retry = Attempt::with_photo(ORIGINAL, Some(17));
    assert!(!retry.app.client.snapshot_ref().interrupted_edits[0].original_changed);
    assert_eq!(
        retry.app.client.dispatch_with_feedback(submit()),
        DispatchFeedback::Handled
    );
    assert!(retry.app.tick_until(|c| {
        c.snapshot_ref()
            .active_messages
            .iter()
            .any(|m| m.text == PROPOSED)
    }));
    let requests = retry.requests.lock().expect("captions");
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0], requests[1]);
    drop(requests);
    drop(retry);

    let mut replaced = Attempt::with_photo(ORIGINAL, Some(17));
    let mut items = types::messages::Messages::from_bytes(&page(ORIGINAL, Some(18)))
        .expect("server replacement");
    replaced.app.deliver(
        types::UpdateShort {
            update: enums::Update::EditMessage(types::UpdateEditMessage {
                message: items.messages.remove(0),
                pts: 1,
                pts_count: 1,
            }),
            date: 11,
        }
        .to_bytes(),
    );
    assert!(replaced.app.client.snapshot_ref().interrupted_edits[0].original_changed);
    assert_eq!(
        replaced.app.client.dispatch_with_feedback(submit()),
        DispatchFeedback::KeepDraft
    );
    assert_eq!(replaced.requests.lock().expect("captions").len(), 1);
}

#[test]
fn accepted_photo_caption_with_hidden_url_preview_is_not_offered_again() {
    let mut attempt = Attempt::with_photo(PROPOSED, Some(17));
    assert!(
        attempt
            .app
            .client
            .snapshot_ref()
            .interrupted_edits
            .is_empty(),
        "a photo is not a link preview"
    );
    *attempt.server_version.lock().expect("server version") = "Another caption";
    attempt.restart("Another caption");
    assert!(
        attempt
            .app
            .client
            .snapshot_ref()
            .interrupted_edits
            .is_empty()
    );
    assert_eq!(attempt.requests.lock().expect("log").len(), 1);
}

#[test]
fn an_interrupted_album_caption_keeps_the_item_id_and_the_original_attachment() {
    let mut attempt = Attempt::with_history(ORIGINAL, |text| {
        let mut rows =
            types::messages::Messages::from_bytes(&page(text, Some(17))).expect("caption");
        let mut album = types::messages::Messages::from_bytes(&history(&[(
            6,
            super::super::support::photo(16, 4096),
        )]))
        .expect("album");
        rows.messages.append(&mut album.messages);
        for item in &mut rows.messages {
            let enums::Message::Message(row) = item else {
                panic!("photo")
            };
            row.out = true;
            row.grouped_id = Some(77);
        }
        rows.to_bytes()
    });
    let recovery = &attempt.app.client.snapshot_ref().interrupted_edits;
    assert_eq!(recovery.len(), 1);
    assert_eq!(recovery[0].message_id, 7);
    assert!(!recovery[0].original_changed);
    attempt.app.client.dispatch(submit());
    assert!(
        attempt
            .app
            .tick_until(|c| c.snapshot_ref().interrupted_edits.is_empty())
    );
    let log = attempt.requests.lock().expect("log");
    assert_eq!(log.len(), 2);
    assert_eq!(log[0], log[1]);
}
