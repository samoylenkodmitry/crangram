//! A reply in another chat can lose its delivery receipt before the next launch.

use std::sync::{Arc, Mutex};

use crangram_client::{
    ClientCommand, ConnectionStatus, DeliveryState, MessageRecovery, TelegramClient,
    client::DispatchFeedback, storage::STORE_NAMESPACE,
};
use crangram_tl::{
    TlSerialize,
    api::{enums, types},
};
use cranpose_services::BlobStore;

use super::{
    super::offline_composer::accepted, CHAT, DEST_A, Reply, SignedIn, cross_chat_reply,
    quoted_history, quoted_message,
};

struct Interrupted {
    app: SignedIn,
    sent: Arc<Mutex<Vec<Vec<u8>>>>,
    id: i64,
    key: String,
}

impl Interrupted {
    fn restart() -> Self {
        let sent = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&sent);
        let mut app = quoted_history(move |request| {
            let mut requests = log.lock().expect("requests");
            requests.push(request.to_bytes());
            if requests.len() == 1 {
                Reply::Disconnect
            } else {
                accepted()
            }
        });
        assert_eq!(
            app.client.dispatch_with_feedback(cross_chat_reply(DEST_A)),
            DispatchFeedback::Handled
        );
        assert!(
            app.tick_until(|c| matches!(c.snapshot_ref().connection, ConnectionStatus::Error(_)))
        );
        app.client.dispatch(ClientCommand::OpenChat(Some(DEST_A)));
        app.client.tick();
        let id = app
            .client
            .snapshot_ref()
            .active_messages
            .iter()
            .find(|m| m.delivery == DeliveryState::Unconfirmed && m.outgoing && m.text == "Answer")
            .expect("pending before restart")
            .id;
        app.client = TelegramClient::new();
        assert!(
            app.tick_until(|c| c.snapshot_ref().connection.can_submit_message()
                && c.snapshot_ref().dialogs.len() >= 3)
        );
        app.client.dispatch(ClientCommand::OpenChat(Some(DEST_A)));
        app.client.tick();
        assert!(
            app.client.snapshot_ref().active_messages.iter().any(|m| {
                m.id == id
                    && m.delivery == DeliveryState::Unconfirmed
                    && m.outgoing
                    && m.text == "Answer"
            }),
            "the unconfirmed reply disappeared after restart"
        );
        assert_eq!(sent.lock().expect("requests").len(), 1);
        let key = app
            .blobs
            .list_keys(STORE_NAMESPACE)
            .expect("keys")
            .into_iter()
            .find(|k| k.ends_with(&format!("_{id}")))
            .expect("saved reply");
        let data = app
            .blobs
            .read(STORE_NAMESPACE, &key)
            .expect("read")
            .expect("record");
        let selected = "цитата".as_bytes();
        assert!(!data.windows(selected.len()).any(|text| text == selected));
        Self { app, sent, id, key }
    }

    fn recover(&mut self, action: MessageRecovery) {
        self.app.client.dispatch(ClientCommand::RecoverMessage {
            chat: DEST_A,
            random_id: self.id,
            action,
        });
        self.app.client.tick();
    }

    fn assert_removed(&self) {
        assert!(
            self.app
                .blobs
                .read(STORE_NAMESPACE, &self.key)
                .expect("read")
                .is_none()
        );
    }

    fn open_original(&mut self) {
        self.app.client.dispatch(ClientCommand::OpenQuotedMessage {
            chat: DEST_A,
            message_id: self.id,
        });
        assert!(
            self.app.tick_until(|c| {
                let s = c.snapshot_ref();
                s.active_chat == Some(CHAT) && s.active_messages.iter().any(|m| m.id == 42)
            }),
            "the restored source link must lead to the original"
        );
    }

    fn return_to_reply(&mut self) {
        self.app
            .client
            .dispatch(ClientCommand::OpenChat(Some(DEST_A)));
        self.app.client.tick();
    }
}

#[test]
fn a_restored_reply_links_to_its_original_and_retries_the_exact_request_once() {
    let mut pending = Interrupted::restart();
    pending.open_original();
    pending.return_to_reply();
    pending.recover(MessageRecovery::Retry);
    assert!(
        pending
            .app
            .tick_until(|c| c.snapshot_ref().active_messages.iter().any(|m| m.id == 91))
    );
    let requests = pending.sent.lock().expect("requests");
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0], requests[1]);
    let row = pending
        .app
        .client
        .snapshot_ref()
        .active_messages
        .iter()
        .find(|m| m.id == 91)
        .expect("sent");
    assert_eq!(row.reply_to_id, None);
    let preview = row.reply_preview.as_ref().expect("excerpt");
    assert_eq!(&*preview.text, "цитата");
    let source = preview.source.as_ref().expect("attribution");
    assert_eq!(source.chat, CHAT);
    assert_eq!(source.message_id, Some(42));
    assert_eq!(source.author, "Source");
    pending.assert_removed();
}

#[test]
fn a_protected_or_reformatted_source_keeps_the_pending_response_local() {
    for protected in [false, true] {
        let mut pending = Interrupted::restart();
        pending.open_original();
        let mut original = quoted_message();
        let enums::Message::Message(row) = &mut original else {
            panic!("source")
        };
        if protected {
            row.noforwards = true;
        } else {
            row.entities = None;
        }
        pending.app.deliver(
            types::UpdateShort {
                update: enums::Update::EditMessage(types::UpdateEditMessage {
                    message: original,
                    pts: 1,
                    pts_count: 1,
                }),
                date: 10,
            }
            .to_bytes(),
        );
        pending.return_to_reply();
        pending.recover(MessageRecovery::Retry);
        assert_eq!(pending.sent.lock().expect("requests").len(), 1);
        let state = pending.app.client.snapshot_ref();
        assert!(state.status_banner.is_some());
        assert!(state.active_messages.iter().any(|m| m.id == pending.id
            && m.delivery == DeliveryState::Unconfirmed
            && m.reply_preview.as_deref() != Some("цитата")));
        pending.recover(MessageRecovery::Dismiss);
        pending.assert_removed();
    }
}
