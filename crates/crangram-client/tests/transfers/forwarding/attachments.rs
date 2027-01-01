//! Quoted uploads keep the source peer separate from the destination.
use std::sync::{Arc, Mutex};

use crangram_client::{
    AttachmentKind, ClientCommand, DeliveryState, MessageRecovery, SendDeliveryMode,
};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{
        enums,
        functions::{messages::SendMedia, upload::SaveFilePart},
        types,
    },
};

use super::{
    CHAT, DEST_A, Reply, SignedIn, empty_updates, input_peer_user_id, quote_server,
    restore_external_quote, selected_passage,
};

fn picker_result(
    target: crangram_client::client::DraftTarget,
    kind: AttachmentKind,
) -> ClientCommand {
    ClientCommand::SendQuotedAttachment {
        target,
        selection: selected_passage(),
        kind,
        delivery: SendDeliveryMode::Silent,
        file_name: "cover.jpg".into(),
        mime_type: "image/jpeg".into(),
        bytes: b"original bytes".to_vec(),
    }
}

fn server() -> (SignedIn, Arc<Mutex<Vec<SendMedia>>>) {
    let requests = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&requests);
    let app = quote_server(move |body| {
        if let Ok(part) = SaveFilePart::from_bytes(body) {
            assert_eq!(part.bytes, b"original bytes");
            return Reply::Result(true.to_bytes());
        }
        if let Ok(sent) = SendMedia::from_bytes(body) {
            log.lock().expect("requests").push(sent);
            return Reply::Result(empty_updates());
        }
        Reply::Silence
    });
    (app, requests)
}

#[test]
fn photo_and_file_quote_the_original_formatted_passage_without_consuming_the_draft() {
    for kind in [AttachmentKind::File, AttachmentKind::Media] {
        let (mut app, requests) = server();
        let target = match kind {
            AttachmentKind::Media => {
                app.client.dispatch(compose());
                app.client.tick();
                assert_eq!(
                    app.client.snapshot_ref().active_draft_external,
                    Some(selected_passage())
                );
                crangram_client::client::DraftTarget {
                    chat: DEST_A,
                    topic_id: None,
                }
            }
            AttachmentKind::File => restore_external_quote(&mut app),
        };
        let command = picker_result(target, kind);
        app.client.dispatch(command);
        assert!(app.tick_until(|_| !requests.lock().expect("requests").is_empty()));
        let sent = requests.lock().expect("requests");
        let [request] = sent.as_slice() else {
            panic!("one quoted upload")
        };
        assert_eq!(input_peer_user_id(&request.peer), Some(88));
        assert!(request.silent);
        assert!(!request.clear_draft);
        assert!(matches!(
            (&request.media, kind),
            (enums::InputMedia::UploadedDocument(_), AttachmentKind::File)
                | (enums::InputMedia::UploadedPhoto(_), AttachmentKind::Media)
        ));
        assert_passage(request.reply_to.as_ref());
        let snapshot = app.client.snapshot_ref();
        assert_eq!(snapshot.active_draft_external, Some(selected_passage()));
        let row = snapshot
            .active_messages
            .iter()
            .find(|row| row.id == request.random_id)
            .expect("optimistic row");
        assert_eq!(row.reply_to_id, None);
        let source = row
            .reply_preview
            .as_ref()
            .and_then(|excerpt| excerpt.source.as_ref())
            .expect("original source");
        assert_eq!((source.chat, source.message_id), (CHAT, Some(42)));
    }
}

#[test]
fn a_quoted_photo_survives_a_lost_part_and_a_lost_receipt_without_sending_automatically() {
    use crangram_client::{ConnectionStatus, TelegramClient};
    let log = Arc::new(Mutex::new(Vec::new()));
    let sent = Arc::clone(&log);
    let mut interrupted = false;
    let mut app = quote_server(move |body| {
        if let Ok(part) = SaveFilePart::from_bytes(body) {
            assert_eq!(part.bytes, b"original bytes");
            if !interrupted {
                interrupted = true;
                return Reply::Disconnect;
            }
            return Reply::Result(true.to_bytes());
        }
        if let Ok(request) = SendMedia::from_bytes(body) {
            let mut requests = sent.lock().expect("requests");
            assert_passage(request.reply_to.as_ref());
            assert!(request.silent);
            requests.push(request.to_bytes());
            return if requests.len() == 1 {
                Reply::Disconnect
            } else {
                crate::offline_composer::accepted()
            };
        }
        Reply::Silence
    });
    let target = restore_external_quote(&mut app);
    app.client
        .dispatch(picker_result(target, AttachmentKind::Media));
    assert!(app.tick_until(|c| matches!(c.snapshot_ref().connection, ConnectionStatus::Error(_))));
    let random_id = app
        .client
        .snapshot_ref()
        .active_messages
        .iter()
        .find(|m| m.outgoing && m.attachment.is_some())
        .expect("outgoing photo")
        .id;
    for (count, stage) in [DeliveryState::UploadPaused, DeliveryState::Unconfirmed]
        .into_iter()
        .enumerate()
    {
        app.client = TelegramClient::new();
        assert!(
            app.tick_until(|c| c.snapshot_ref().connection.can_submit_message()
                && c.snapshot_ref().dialogs.len() >= 3)
        );
        app.client.dispatch(ClientCommand::OpenChat(Some(DEST_A)));
        app.client.tick();
        assert!(
            app.client
                .snapshot_ref()
                .active_messages
                .iter()
                .any(|row| row.id == random_id
                    && row.delivery == stage
                    && row.reply_to_id.is_none())
        );
        app.client.dispatch(ClientCommand::OpenQuotedMessage {
            chat: DEST_A,
            message_id: random_id,
        });
        assert!(app.tick_until(|c| {
            let s = c.snapshot_ref();
            s.active_chat == Some(CHAT) && s.active_messages.iter().any(|m| m.id == 42)
        }));
        app.client.dispatch(ClientCommand::OpenChat(Some(DEST_A)));
        app.client.tick();
        assert_eq!(log.lock().expect("requests").len(), count);
        app.client.dispatch(ClientCommand::RecoverMessage {
            chat: DEST_A,
            random_id,
            action: MessageRecovery::Retry,
        });
        if stage == DeliveryState::UploadPaused {
            assert!(
                app.tick_until(|c| matches!(
                    c.snapshot_ref().connection,
                    ConnectionStatus::Error(_)
                ))
            );
        }
    }
    assert!(app.tick_until(|c| c.snapshot_ref().active_messages.iter().any(|m| m.id == 91)));
    let requests = log.lock().expect("requests");
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0], requests[1]);
}

fn delete_original(app: &mut SignedIn) {
    app.deliver(
        types::UpdateShort {
            update: enums::Update::DeleteMessages(types::UpdateDeleteMessages {
                messages: vec![42],
                pts: 1,
                pts_count: 1,
            }),
            date: 10,
        }
        .to_bytes(),
    );
}

#[test]
fn deleting_the_original_while_the_picker_is_open_prevents_any_upload() {
    let mut app = quote_server(|body| {
        assert!(SaveFilePart::from_bytes(body).is_err());
        assert!(SendMedia::from_bytes(body).is_err());
        Reply::Silence
    });
    let command = picker_result(restore_external_quote(&mut app), AttachmentKind::File);
    delete_original(&mut app);
    app.client.dispatch(command);
    app.client.tick();
    let snap = app.client.snapshot_ref();
    assert!(
        snap.status_banner
            .as_deref()
            .is_some_and(|text| text.contains("quote"))
    );
    assert!(!snap.active_messages.iter().any(|row| row.outgoing));
}

#[test]
fn a_missing_receipt_does_not_let_retry_send_a_deleted_quote() {
    let (mut app, requests) = server();
    let command = picker_result(restore_external_quote(&mut app), AttachmentKind::File);
    app.client.dispatch(command);
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .active_messages
            .iter()
            .any(|row| row.delivery == DeliveryState::Unconfirmed)
    }));
    let random_id = requests.lock().expect("requests")[0].random_id;
    delete_original(&mut app);
    app.client.dispatch(ClientCommand::RecoverMessage {
        chat: DEST_A,
        random_id,
        action: MessageRecovery::Retry,
    });
    app.client.tick();
    assert_eq!(requests.lock().expect("requests").len(), 1);
    assert!(
        app.client
            .snapshot_ref()
            .status_banner
            .as_deref()
            .is_some_and(|text| text.contains("original"))
    );
}

#[test]
fn an_entity_edit_while_a_part_is_in_flight_prevents_submission() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let held = Arc::new(AtomicBool::new(false));
    let part = Arc::clone(&held);
    let mut app = quote_server(move |body| {
        if SaveFilePart::from_bytes(body).is_ok() {
            part.store(true, Ordering::SeqCst);
            return Reply::Hold;
        }
        if crangram_tl::api::functions::messages::SetTyping::from_bytes(body).is_ok()
            && part.swap(false, Ordering::SeqCst)
        {
            return Reply::FlushOldestHeldResult(true.to_bytes());
        }
        assert!(
            SendMedia::from_bytes(body).is_err(),
            "the selection lost its bold formatting"
        );
        Reply::Silence
    });
    let command = picker_result(restore_external_quote(&mut app), AttachmentKind::Media);
    app.client.dispatch(command);
    assert!(app.tick_until(|_| held.load(Ordering::SeqCst)));
    app.deliver(
        types::UpdateShort {
            update: enums::Update::EditMessage(types::UpdateEditMessage {
                message: super::make_message(42, "🦀 цитата цитата", None, None),
                pts: 1,
                pts_count: 1,
            }),
            date: 10,
        }
        .to_bytes(),
    );
    app.client.dispatch(ClientCommand::SendTyping(DEST_A));
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .active_messages
            .iter()
            .any(|row| row.delivery == DeliveryState::Failed)
    }));
    assert!(!held.load(Ordering::SeqCst));
    assert!(
        app.client
            .snapshot_ref()
            .status_banner
            .as_deref()
            .is_some_and(|text| text.contains("quote"))
    );
}

fn compose() -> ClientCommand {
    ClientCommand::ComposeQuotedReply {
        selection: selected_passage(),
        destination: DEST_A,
    }
}

#[test]
fn composing_a_cross_chat_reply_saves_only_the_draft_with_the_source_and_prior_text() {
    use crangram_tl::api::functions::messages::{SaveDraft, SendMessage};
    let saved = Arc::new(Mutex::new(None));
    let record = Arc::clone(&saved);
    let mut app = quote_server(move |body| {
        assert!(SendMessage::from_bytes(body).is_err());
        assert!(SendMedia::from_bytes(body).is_err());
        if let Ok(request) = SaveDraft::from_bytes(body) {
            if request.reply_to.is_some() {
                *record.lock().expect("draft") = Some(request);
            }
            return Reply::Result(true.to_bytes());
        }
        Reply::Silence
    });
    for (chat, text) in [(DEST_A, "Existing draft"), (CHAT, "Keep me")] {
        app.client.dispatch(ClientCommand::OpenChat(Some(chat)));
        app.client.dispatch(ClientCommand::SaveDraft {
            chat,
            text: text.into(),
        });
    }
    app.client.dispatch(compose());
    assert!(app.tick_until(|_| saved.lock().expect("draft").is_some()));
    let request = saved.lock().expect("draft").take().expect("saved");
    assert_eq!(request.message, "Existing draft");
    assert_eq!(input_peer_user_id(&request.peer), Some(88));
    let Some(enums::InputReplyTo::Message(header)) = request.reply_to else {
        panic!("missing reply")
    };
    assert_eq!(
        header
            .reply_to_peer_id
            .as_ref()
            .and_then(input_peer_user_id),
        Some(77)
    );
    assert_eq!(header.quote_offset, Some(10));
    let snapshot = app.client.snapshot_ref();
    assert_eq!(snapshot.active_chat, Some(DEST_A));
    assert_eq!(snapshot.active_draft_external, Some(selected_passage()));
    assert_eq!(
        snapshot
            .dialogs
            .iter()
            .find(|dialog| dialog.id == CHAT)
            .and_then(|dialog| dialog.draft.as_deref()),
        Some("Keep me")
    );
}

#[test]
fn an_existing_reply_in_the_other_chat_stays_intact() {
    let (mut app, _) = server();
    app.client.dispatch(ClientCommand::OpenChat(Some(DEST_A)));
    let reply = crangram_client::AttachmentReply {
        message_id: 123,
        quote: None,
    };
    app.client.dispatch(ClientCommand::SetDraftReply {
        target: crangram_client::client::DraftTarget {
            chat: DEST_A,
            topic_id: None,
        },
        reply: Some(reply.clone()),
    });
    app.client.dispatch(ClientCommand::OpenChat(Some(CHAT)));
    assert_eq!(
        app.client.dispatch_with_feedback(compose()),
        crangram_client::client::DispatchFeedback::KeepDraft
    );
    app.client.tick();
    assert_eq!(app.client.snapshot_ref().active_chat, Some(CHAT));
    app.client.dispatch(ClientCommand::OpenChat(Some(DEST_A)));
    app.client.tick();
    assert_eq!(app.client.snapshot_ref().active_draft_reply, Some(reply));
}

fn assert_passage(reply: Option<&enums::InputReplyTo>) {
    let Some(enums::InputReplyTo::Message(header)) = reply else {
        panic!("missing quoted reply")
    };
    assert_eq!(
        header
            .reply_to_peer_id
            .as_ref()
            .and_then(input_peer_user_id),
        Some(77)
    );
    assert_eq!(header.reply_to_msg_id, 42);
    assert_eq!(header.quote_offset, Some(10));
    assert_eq!(header.quote_text.as_deref(), Some("цитата"));
    assert!(
        matches!(header.quote_entities.as_deref(), Some([enums::MessageEntity::Bold(span)]) if span.offset == 0 && span.length == 6)
    );
}

mod edited_and_albums;
