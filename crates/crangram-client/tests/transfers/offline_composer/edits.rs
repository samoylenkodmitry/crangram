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

fn page(text: &str) -> Vec<u8> {
    let bytes = history(&[(7, enums::MessageMedia::Empty(types::MessageMediaEmpty {}))]);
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
                return Reply::Result(page(if log.lock().expect("log").is_empty() {
                    ORIGINAL
                } else {
                    *version.lock().expect("server version")
                }));
            }
            if let Ok(req) = EditMessage::from_bytes(wire) {
                assert_eq!(req.id, 7);
                assert!(req.no_webpage);
                assert_eq!(req.message.as_deref(), Some(PROPOSED));
                let mut edits = log.lock().expect("requests");
                edits.push(wire.to_vec());
                return if edits.len() == 1 {
                    Reply::Disconnect
                } else {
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
    let mut page = types::messages::Messages::from_bytes(&page(ORIGINAL)).expect("server edit");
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
