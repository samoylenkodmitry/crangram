//! A text submission before the primary link is ready must leave the draft intact.
mod media;
mod media_effect;

use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use crangram_client::{
    ClientCommand, ConnectionStatus, DeliveryState, LinkPreview, MessageRecovery, SendDeliveryMode,
    TelegramClient, client::DispatchFeedback, storage::load_drafts,
};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{
        functions::messages::{EditMessage, SendMessage},
        types,
    },
};
use cranpose_services::{
    ClockProvider, clear_platform_clock, set_platform_clock, unix_time_ms, unix_time_secs,
};

use super::support::{CHAT, Reply, SignedIn, calls};

#[test]
fn offline_submission_keeps_the_draft_until_a_real_retry() {
    let sent = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&sent);
    let mut app = SignedIn::new(move |query| {
        assert!(
            !calls::<EditMessage>(query),
            "the offline edit should never be sent"
        );
        if calls::<SendMessage>(query) {
            seen.fetch_add(1, Ordering::SeqCst);
        }
        Reply::Silence
    });
    let text = "Ready to send";
    app.client.dispatch(ClientCommand::SaveDraft {
        chat: CHAT,
        text: text.into(),
    });
    let saved = || {
        load_drafts()
            .expect("stored drafts")
            .remove(&CHAT.stable_key())
    };
    assert_eq!(saved().as_deref(), Some(text));
    app.client = TelegramClient::new();
    let send = || ClientCommand::SendText {
        chat: CHAT,
        text: text.into(),
        entities: vec![],
        reply_to_id: Some(7),
        quote: None,
        delivery_mode: SendDeliveryMode::Normal,
        preview: LinkPreview::Automatic,
    };
    assert_eq!(
        app.client.dispatch_with_feedback(send()),
        DispatchFeedback::KeepDraft
    );
    assert_eq!(saved().as_deref(), Some(text));
    assert_eq!(
        app.client
            .dispatch_with_feedback(ClientCommand::EditMessage {
                chat: CHAT,
                message_id: 7,
                text: "Correction".into(),
                preview: LinkPreview::Automatic,
            }),
        DispatchFeedback::KeepDraft
    );
    assert!(app.tick_until(|client| client.snapshot_ref().connection.can_submit_message()));
    assert_eq!(saved().as_deref(), Some(text));
    assert_eq!(sent.load(Ordering::SeqCst), 0);
    assert_eq!(
        app.client.dispatch_with_feedback(send()),
        DispatchFeedback::Handled
    );
    assert_eq!(saved(), None);
    assert!(app.tick_until(|_| sent.load(Ordering::SeqCst) > 0));
    assert_eq!(sent.load(Ordering::SeqCst), 1);
}

fn submit_reply() -> ClientCommand {
    ClientCommand::SendText {
        chat: CHAT,
        text: "Message with a lost receipt".into(),
        entities: vec![],
        reply_to_id: Some(7),
        quote: None,
        delivery_mode: SendDeliveryMode::Silent,
        preview: LinkPreview::Hidden,
    }
}

// Install after SignedIn has acquired exclusive use of the process services.
struct AfterReconnect;

impl AfterReconnect {
    fn advance() -> Self {
        let now = unix_time_ms() + 60_000;
        set_platform_clock(Arc::new(ResumedClock(now)));
        Self
    }
}

impl Drop for AfterReconnect {
    fn drop(&mut self) {
        clear_platform_clock();
    }
}

struct ResumedClock(u64);
impl ClockProvider for ResumedClock {
    fn unix_time_ms(&self) -> u64 {
        self.0
    }

    fn monotonic_nanos(&self) -> u64 {
        self.0 * 1_000_000
    }
}

fn accepted() -> Reply {
    Reply::Result(
        types::UpdateShortSentMessage {
            out: true,
            id: 91,
            pts: 1,
            pts_count: 1,
            date: unix_time_secs() as i32,
            media: None,
            entities: None,
            ttl_period: None,
        }
        .to_bytes(),
    )
}

#[test]
fn lost_receipt_allows_manual_retry_without_changing_the_original_request_id() {
    let sent = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&sent);
    let mut expected = None;
    let mut app = SignedIn::new(move |query| {
        let Ok(mut request) = SendMessage::from_bytes(query) else {
            return Reply::Silence;
        };
        match seen.fetch_add(1, Ordering::SeqCst) {
            0 => {
                assert!(request.clear_draft && request.silent && request.no_webpage);
                assert!(request.reply_to.is_some());
                request.clear_draft = false;
                expected = Some(request.to_bytes());
                Reply::Disconnect
            }
            1 => {
                assert_eq!(Some(query), expected.as_deref());
                accepted()
            }
            _ => panic!("duplicate submission"),
        }
    });
    app.client.dispatch(submit_reply());
    assert!(app.tick_until(|client| matches!(
        client.snapshot_ref().connection,
        ConnectionStatus::Error(_)
    )));
    let row = &app.client.snapshot_ref().active_messages[0];
    assert_eq!(row.delivery, DeliveryState::Unconfirmed);
    let random_id = row.id;
    let retry = || ClientCommand::RecoverMessage {
        action: MessageRecovery::Retry,
        chat: CHAT,
        random_id,
    };
    app.client.dispatch(retry());
    assert_eq!(
        app.client.snapshot().active_messages[0].delivery,
        DeliveryState::Unconfirmed
    );
    let _clock = AfterReconnect::advance();
    assert!(app.tick_until(|client| client.snapshot_ref().connection.can_submit_message()));
    app.client.dispatch(ClientCommand::SaveDraft {
        chat: CHAT,
        text: "New draft".into(),
    });
    app.client.dispatch(ClientCommand::RecoverMessage {
        action: MessageRecovery::Retry,
        chat: crangram_client::ChatId::Group(9),
        random_id,
    });
    app.client.tick();
    assert_eq!(sent.load(Ordering::SeqCst), 1);
    assert_eq!(
        app.client.snapshot_ref().active_messages[0].delivery,
        DeliveryState::Unconfirmed
    );
    app.client.dispatch(retry());
    app.client.dispatch(retry());
    assert!(app.tick_until(|client| {
        client
            .snapshot_ref()
            .active_messages
            .iter()
            .any(|m| m.id == 91)
    }));
    app.client.dispatch(retry());
    app.client.tick();
    let [row] = app.client.snapshot_ref().active_messages.as_slice() else {
        panic!("one bubble")
    };
    assert_eq!(
        (row.id, row.reply_to_id, row.delivery),
        (91, Some(7), DeliveryState::Sent)
    );
    assert_eq!(sent.load(Ordering::SeqCst), 2);
    assert_eq!(
        load_drafts()
            .expect("drafts")
            .get(&CHAT.stable_key())
            .map(String::as_str),
        Some("New draft")
    );
}

#[test]
fn lost_receipt_does_not_make_an_explicit_rejection_retryable() {
    let mut app = SignedIn::new(|query| {
        if calls::<SendMessage>(query) {
            Reply::Error(403, "CHAT_WRITE_FORBIDDEN".into())
        } else {
            Reply::Silence
        }
    });
    app.client.dispatch(submit_reply());
    assert!(app.tick_until(|client| {
        client
            .snapshot_ref()
            .active_messages
            .first()
            .is_some_and(|m| m.delivery == DeliveryState::Failed)
    }));
    let random_id = app.client.snapshot_ref().active_messages[0].id;
    app.client.dispatch(ClientCommand::RecoverMessage {
        action: MessageRecovery::Retry,
        chat: CHAT,
        random_id,
    });
    app.client.tick();
    assert_eq!(
        app.client.snapshot_ref().active_messages[0].delivery,
        DeliveryState::Failed
    );
}

#[test]
fn lost_receipt_can_still_be_confirmed_by_a_late_telegram_update() {
    use crangram_tl::api::{enums, functions::messages::ToggleDialogPin};
    let mut request = None;
    let mut app = SignedIn::new(move |query| {
        if let Ok(req) = SendMessage::from_bytes(query) {
            assert!(request.replace(req.random_id).is_none(), "duplicate send");
            return Reply::Result(types::UpdatesTooLong.to_bytes());
        }
        if calls::<ToggleDialogPin>(query) {
            return Reply::Update(
                types::UpdateShort {
                    update: enums::Update::MessageId(types::UpdateMessageId {
                        random_id: request.expect("original send"),
                        id: 92,
                    }),
                    date: unix_time_secs() as i32,
                }
                .to_bytes(),
            );
        }
        Reply::Silence
    });
    app.client.dispatch(submit_reply());
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .active_messages
            .first()
            .is_some_and(|m| m.delivery == DeliveryState::Unconfirmed)
    }));
    let random_id = app.client.snapshot_ref().active_messages[0].id;
    app.client.dispatch(ClientCommand::PinDialog {
        chat: CHAT,
        pinned: true,
    });
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .active_messages
            .first()
            .is_some_and(|m| m.id == 92 && m.delivery == DeliveryState::Sent)
    }));
    app.client.dispatch(ClientCommand::RecoverMessage {
        action: MessageRecovery::Retry,
        chat: CHAT,
        random_id,
    });
    app.client.tick();
    assert_eq!(app.client.snapshot_ref().active_messages.len(), 1);
}

#[test]
fn lost_receipt_replays_a_selected_link_card_with_its_reply_and_formatting() {
    use crangram_client::{PreviewLayout, PreviewSize, parse_markdown};
    use crangram_tl::api::functions::messages::SendMedia;
    let mut expected = None;
    let mut app = SignedIn::new(move |query| {
        let Ok(mut req) = SendMedia::from_bytes(query) else {
            return Reply::Silence;
        };
        if let Some(bytes) = &expected {
            assert_eq!(query, bytes);
            return accepted();
        }
        assert!(req.invert_media && req.silent && req.clear_draft);
        assert!(req.reply_to.is_some() && req.entities.is_some());
        req.clear_draft = false;
        expected = Some(req.to_bytes());
        Reply::Result(Vec::from(0_u32.to_le_bytes()))
    });
    let text = parse_markdown("**Details** https://guide.example/path");
    app.client.dispatch(ClientCommand::SendText {
        chat: CHAT,
        text: text.text,
        entities: text.entities,
        reply_to_id: Some(9),
        quote: None,
        delivery_mode: SendDeliveryMode::Silent,
        preview: LinkPreview::Selected {
            url: "https://guide.example/path".into(),
            layout: PreviewLayout {
                above: true,
                size: PreviewSize::Small,
            },
        },
    });
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .active_messages
            .first()
            .is_some_and(|m| m.delivery == DeliveryState::Unconfirmed)
    }));
    let random_id = app.client.snapshot_ref().active_messages[0].id;
    app.client.dispatch(ClientCommand::RecoverMessage {
        action: MessageRecovery::Retry,
        chat: CHAT,
        random_id,
    });
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .active_messages
            .first()
            .is_some_and(|m| m.id == 91 && m.delivery == DeliveryState::Sent)
    }));
    assert_eq!(app.client.snapshot_ref().active_messages.len(), 1);
}

#[test]
fn lost_receipt_dismissal_only_removes_the_local_copy_and_invalidates_retry() {
    use crangram_tl::api::functions::{channels, messages};
    let mut submitted = false;
    let mut app = SignedIn::new(move |query| {
        assert!(
            !calls::<messages::DeleteMessages>(query) && !calls::<channels::DeleteMessages>(query)
        );
        if calls::<SendMessage>(query) {
            assert!(!submitted, "stale retry after dismissal");
            submitted = true;
            return Reply::Result(types::UpdatesTooLong.to_bytes());
        }
        Reply::Silence
    });
    app.client.dispatch(submit_reply());
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .active_messages
            .first()
            .is_some_and(|m| m.delivery == DeliveryState::Unconfirmed)
    }));
    let random_id = app.client.snapshot_ref().active_messages[0].id;
    app.client.dispatch(ClientCommand::SaveDraft {
        chat: CHAT,
        text: "Keep this draft".into(),
    });
    for action in [MessageRecovery::Dismiss, MessageRecovery::Retry] {
        app.client.dispatch(ClientCommand::RecoverMessage {
            chat: CHAT,
            random_id,
            action,
        });
    }
    app.client.tick();
    let snapshot = app.client.snapshot_ref();
    assert!(snapshot.active_messages.is_empty());
    let dialog = snapshot
        .dialogs
        .iter()
        .find(|d| d.id == CHAT)
        .expect("dialog");
    assert!(dialog.preview.is_empty());
    assert_eq!(dialog.draft.as_deref(), Some("Keep this draft"));
}

#[test]
fn clearing_cloud_history_preserves_a_retry_whose_receipt_was_lost() {
    use crangram_tl::api::functions::messages::DeleteHistory;

    let mut first = true;
    let mut app = SignedIn::new(move |query| {
        if calls::<SendMessage>(query) {
            if std::mem::take(&mut first) {
                return Reply::Disconnect;
            }
            return accepted();
        }
        if let Ok(req) = DeleteHistory::from_bytes(query) {
            assert_eq!(req.max_id, 0, "local random IDs never bound cloud history");
            return Reply::Result(
                types::messages::AffectedHistory {
                    pts: 1,
                    pts_count: 1,
                    offset: 0,
                }
                .to_bytes(),
            );
        }
        Reply::Silence
    });
    app.client.dispatch(submit_reply());
    assert!(app.tick_until(|client| matches!(
        client.snapshot_ref().connection,
        ConnectionStatus::Error(_)
    )));
    let random_id = app.client.snapshot_ref().active_messages[0].id;
    let _clock = AfterReconnect::advance();
    assert!(app.tick_until(|client| client.snapshot_ref().connection.can_submit_message()));
    app.client.dispatch(ClientCommand::ClearChatHistory(CHAT));
    assert!(app.tick_until(
        |client| client.snapshot_ref().status_banner.as_deref() == Some("Chat history cleared")
    ));
    let state = app.client.snapshot_ref();
    assert_eq!(state.active_messages.len(), 1);
    assert_eq!(state.active_messages[0].id, random_id);
    assert_eq!(
        state.active_messages[0].delivery,
        DeliveryState::Unconfirmed
    );
    app.client.dispatch(ClientCommand::RecoverMessage {
        action: MessageRecovery::Retry,
        chat: CHAT,
        random_id,
    });
    assert!(app.tick_until(|client| {
        client
            .snapshot_ref()
            .active_messages
            .iter()
            .any(|row| row.id == 91 && row.delivery == DeliveryState::Sent)
    }));
}
