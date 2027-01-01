//! A reply can outlive its connection. The source text belongs to chat history.

use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use crangram_client::{
    ClientCommand, ConnectionStatus, DeliveryState, MessageQuote, MessageRecovery, TextSpan,
    TextStyleKind, storage::STORE_NAMESPACE,
};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{
        enums,
        functions::messages::{GetHistory, SendMessage},
        types,
    },
};
use cranpose_services::BlobStore;

use super::{super::support::history, CHAT, Reply, SignedIn, accepted, restart, submit_reply};

const SOURCE: &str = "🧭 Lake path, Lake path";
const SELECTED: &str = "Lake path";

#[derive(Clone, Copy)]
enum Source {
    Original,
    Missing,
    Changed,
    Unstyled,
    Protected,
}

fn page(source: Source) -> Vec<u8> {
    if matches!(source, Source::Missing) {
        return history(&[]);
    }
    let media = enums::MessageMedia::Empty(types::MessageMediaEmpty {});
    let mut page = types::messages::Messages::from_bytes(&history(&[(7, media)])).expect("history");
    let enums::Message::Message(post) = &mut page.messages[0] else {
        panic!("expected a message");
    };
    post.message = if matches!(source, Source::Changed) {
        "🧭 Lake path, Lake walk"
    } else {
        SOURCE
    }
    .into();
    post.noforwards = matches!(source, Source::Protected);
    if !matches!(source, Source::Unstyled) {
        post.entities = Some(vec![enums::MessageEntity::Bold(types::MessageEntityBold {
            offset: 14,
            length: 9,
        })]);
    }
    page.to_bytes()
}

fn quoted_reply() -> ClientCommand {
    let mut reply = submit_reply();
    let start = SOURCE.rfind(SELECTED).expect("second occurrence");
    let span = TextSpan {
        start,
        end: SOURCE.len(),
        kind: TextStyleKind::Bold,
    };
    let ClientCommand::SendText { quote, .. } = &mut reply else {
        panic!("text command");
    };
    *quote = MessageQuote::selected(SOURCE, &[span], SOURCE.len(), start);
    reply
}

#[test]
fn an_upload_masks_the_quoted_spoiler_in_the_pending_bubble() {
    let mut app = SignedIn::new(|query| {
        if GetHistory::from_bytes(query).is_err() {
            return Reply::Silence;
        }
        let mut page =
            types::messages::Messages::from_bytes(&page(Source::Original)).expect("page");
        let enums::Message::Message(post) = &mut page.messages[0] else {
            panic!("post")
        };
        post.entities = Some(vec![enums::MessageEntity::Spoiler(
            types::MessageEntitySpoiler {
                offset: 14,
                length: 9,
            },
        )]);
        Reply::Result(page.to_bytes())
    });
    assert!(app.tick_until(|c| c.snapshot_ref().active_messages.iter().any(|m| m.id == 7)));
    let mut command = super::media::send_document();
    let ClientCommand::SendAttachment { options, .. } = &mut command else {
        panic!("attachment")
    };
    let row = &app.client.snapshot_ref().active_messages[0];
    let start = SOURCE.rfind(SELECTED).expect("second occurrence");
    let quote =
        MessageQuote::selected(&row.text, &row.entities, start, row.text.len()).expect("selection");
    let preview = quote.preview().into_owned();
    assert!(!preview.contains(SELECTED));
    options.reply = Some(crangram_client::AttachmentReply {
        message_id: row.id,
        quote: Some(quote),
    });
    app.client.dispatch(command);
    assert!(app.tick_until(
        |c| c.snapshot_ref().active_messages.iter().any(|m| m.outgoing
            && m.reply_to_id == Some(7)
            && m.reply_preview.as_deref() == Some(preview.as_str()))
    ));
}

#[test]
fn a_changed_local_quote_keeps_the_draft_before_the_first_send() {
    use crangram_client::{SendDeliveryMode, client::DispatchFeedback, storage::load_drafts};
    for source in [Source::Changed, Source::Protected, Source::Unstyled] {
        let mut app = SignedIn::new(move |query| {
            assert!(
                SendMessage::from_bytes(query).is_err(),
                "stale quote submitted"
            );
            if GetHistory::from_bytes(query).is_ok() {
                return Reply::Result(page(source));
            }
            Reply::Silence
        });
        assert!(app.tick_until(|c| c.snapshot_ref().active_messages.iter().any(|m| m.id == 7)));
        app.client.dispatch(ClientCommand::SaveDraft {
            chat: CHAT,
            text: "Keep my reply".into(),
        });
        for mode in [
            SendDeliveryMode::Normal,
            SendDeliveryMode::Scheduled(cranpose_services::unix_time_secs() as i32 + 3600),
        ] {
            let mut command = quoted_reply();
            let ClientCommand::SendText { delivery_mode, .. } = &mut command else {
                panic!("reply")
            };
            *delivery_mode = mode;
            assert_eq!(
                app.client.dispatch_with_feedback(command),
                DispatchFeedback::KeepDraft
            );
            app.client.tick();
            assert_eq!(
                load_drafts()
                    .expect("drafts")
                    .get(&CHAT.stable_key())
                    .map(String::as_str),
                Some("Keep my reply")
            );
            assert!(
                app.client
                    .snapshot_ref()
                    .active_messages
                    .iter()
                    .all(|m| !m.outgoing)
            );
        }
    }
}

fn run(source: Source) {
    let sent = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&sent);
    let mut expected = None;
    let mut app = SignedIn::new(move |query| {
        if GetHistory::from_bytes(query).is_ok() {
            return Reply::Result(page(if expected.is_none() {
                Source::Original
            } else {
                source
            }));
        }
        let Ok(mut request) = SendMessage::from_bytes(query) else {
            return Reply::Silence;
        };
        counter.fetch_add(1, Ordering::SeqCst);
        if let Some(original) = &expected {
            assert!(
                matches!(source, Source::Original),
                "unavailable quote was sent"
            );
            assert_eq!(original, query);
            return accepted();
        }
        let Some(enums::InputReplyTo::Message(header)) = &request.reply_to else {
            panic!("missing quote");
        };
        assert_eq!(header.quote_text.as_deref(), Some(SELECTED));
        assert_eq!(header.quote_offset, Some(14));
        assert!(header.quote_entities.is_some());
        request.clear_draft = false;
        expected = Some(request.to_bytes());
        Reply::Disconnect
    });
    assert!(app.tick_until(|c| c.snapshot_ref().active_messages.iter().any(|m| m.id == 7)));
    app.client.dispatch(quoted_reply());
    assert!(app.tick_until(|c| matches!(c.snapshot_ref().connection, ConnectionStatus::Error(_))));
    let id = app
        .client
        .snapshot_ref()
        .active_messages
        .iter()
        .find(|m| m.outgoing)
        .expect("pending")
        .id;
    let keys = app.blobs.list_keys(STORE_NAMESPACE).expect("keys");
    let key = keys
        .iter()
        .find(|k| k.ends_with(&format!("_{id}")))
        .expect("pending reply survives restart");
    let record = app
        .blobs
        .read(STORE_NAMESPACE, key)
        .expect("load")
        .expect("outbox");
    assert!(
        !record
            .windows(SELECTED.len())
            .any(|w| w == SELECTED.as_bytes())
    );
    restart(&mut app);
    if !matches!(source, Source::Missing) {
        assert!(app.tick_until(|c| c.snapshot_ref().active_messages.iter().any(|m| m.id == 7)));
    }
    assert_eq!(sent.load(Ordering::SeqCst), 1);
    let row = app
        .client
        .snapshot_ref()
        .active_messages
        .iter()
        .find(|m| m.id == id)
        .expect("restored reply");
    assert_eq!(row.delivery, DeliveryState::Unconfirmed);
    assert_eq!(row.reply_to_id, Some(7));
    let expected_preview = if matches!(source, Source::Original) {
        SELECTED
    } else {
        "Quote unavailable"
    };
    assert_eq!(row.reply_preview.as_deref(), Some(expected_preview));
    app.client.dispatch(ClientCommand::RecoverMessage {
        chat: CHAT,
        random_id: id,
        action: MessageRecovery::Retry,
    });
    app.client.tick();
    if matches!(source, Source::Original) {
        assert!(app.tick_until(|c| c.snapshot_ref().active_messages.iter().any(|m| m.id == 91)));
        assert_eq!(sent.load(Ordering::SeqCst), 2);
        let sent_row = app
            .client
            .snapshot_ref()
            .active_messages
            .iter()
            .find(|m| m.id == 91)
            .expect("receipt");
        assert_eq!(sent_row.reply_preview.as_deref(), Some(SELECTED));
    } else {
        assert_eq!(sent.load(Ordering::SeqCst), 1);
        assert!(
            app.client
                .snapshot_ref()
                .active_messages
                .iter()
                .any(|m| m.id == id && m.delivery == DeliveryState::Unconfirmed)
        );
        assert!(
            app.client
                .snapshot_ref()
                .status_banner
                .as_deref()
                .is_some_and(|s| s.contains("quote"))
        );
        app.client.dispatch(ClientCommand::RecoverMessage {
            chat: CHAT,
            random_id: id,
            action: MessageRecovery::Dismiss,
        });
        app.client.tick();
    }
    assert!(
        app.blobs
            .read(STORE_NAMESPACE, key)
            .expect("read")
            .is_none()
    );
}

#[test]
fn a_manual_retry_after_restart_keeps_the_formatted_second_occurrence() {
    run(Source::Original);
}

#[test]
fn a_missing_edited_or_protected_quote_cannot_be_sent_as_an_ordinary_reply() {
    for source in [
        Source::Missing,
        Source::Changed,
        Source::Unstyled,
        Source::Protected,
    ] {
        run(source);
    }
}
