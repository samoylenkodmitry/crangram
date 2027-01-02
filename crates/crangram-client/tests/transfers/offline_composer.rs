//! A text submission before the primary link is ready must leave the draft intact.
mod document;
mod edits;
mod media;
mod media_effect;
mod quoted;
mod repair;
mod resume;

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
pub(super) struct AfterReconnect;

impl AfterReconnect {
    pub(super) fn advance() -> Self {
        let clock = Self;
        clock.elapse(std::time::Duration::from_secs(60));
        clock
    }

    pub(super) fn elapse(&self, elapsed: std::time::Duration) {
        let now = unix_time_ms() + u64::try_from(elapsed.as_millis()).expect("test duration");
        set_platform_clock(Arc::new(ResumedClock(now)));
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

pub(super) fn accepted() -> Reply {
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
fn a_group_wait_preserves_immediate_drafts_and_expires_without_resending() {
    use std::time::Duration;

    use crangram_client::ChatId;
    use crangram_tl::api::functions::messages::GetDialogs;

    use super::{dialogs::forum_dialogs, forum::FORUM};
    let sent = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&sent);
    let mut app = SignedIn::new(move |data| {
        if calls::<GetDialogs>(data) {
            return Reply::Result(forum_dialogs().to_bytes());
        }
        if let Ok(message) = SendMessage::from_bytes(data) {
            let index = seen.fetch_add(1, Ordering::SeqCst);
            if index == 0 {
                return Reply::Error(420, "SLOWMODE_WAIT_12".into());
            }
            assert_eq!(message.schedule_date.is_some(), index == 1);
        }
        Reply::Silence
    });
    let group = ChatId::Channel(FORUM);
    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.iter().any(|row| row.id == group)));
    app.client.dispatch(ClientCommand::OpenChat(Some(group)));
    app.client.tick();
    let clock = AfterReconnect;
    clock.elapse(Duration::ZERO);
    let submit = |delivery_mode| ClientCommand::SendText {
        chat: group,
        text: "Keep the draft".into(),
        entities: vec![],
        reply_to_id: None,
        quote: None,
        delivery_mode,
        preview: LinkPreview::Automatic,
    };
    app.client.dispatch(submit(SendDeliveryMode::Normal));
    assert!(app.tick_until(|c| c.slow_mode_until_ms(group).is_some()));
    assert_eq!(app.client.slow_mode_until_ms(CHAT), None);
    assert_eq!(
        app.client.slow_mode_until_ms(group),
        Some(unix_time_ms() + 12_000)
    );
    assert_eq!(
        app.client
            .dispatch_with_feedback(submit(SendDeliveryMode::Silent)),
        DispatchFeedback::KeepDraft
    );
    let at = unix_time_secs() as i32 + 600;
    app.client.dispatch(submit(SendDeliveryMode::Scheduled(at)));
    assert!(app.tick_until(|_| sent.load(Ordering::SeqCst) == 2));
    clock.elapse(Duration::from_secs(12));
    app.client.tick();
    assert_eq!(app.client.slow_mode_until_ms(group), None);
    assert_eq!(sent.load(Ordering::SeqCst), 2);
    app.client.dispatch(submit(SendDeliveryMode::Normal));
    assert!(app.tick_until(|_| sent.load(Ordering::SeqCst) == 3));
}

#[test]
fn lost_receipt_allows_manual_retry_without_changing_the_original_request_id() {
    let (mut app, sent, random_id) = interrupted_reply();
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
    restart(&mut app);
    assert!(app.client.snapshot_ref().active_messages.is_empty());
}

#[test]
fn lost_receipt_can_still_be_confirmed_by_a_late_telegram_update() {
    late_confirmation(false);
}

#[test]
fn late_confirmation_after_restart() {
    late_confirmation(true);
}

fn late_confirmation(relaunch: bool) {
    use crangram_tl::api::enums;
    let request = Arc::new(std::sync::OnceLock::new());
    let seen = Arc::clone(&request);
    let mut app = SignedIn::new(move |query| {
        if let Ok(req) = SendMessage::from_bytes(query) {
            seen.set(req.random_id).expect("duplicate send");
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
    if relaunch {
        restart(&mut app);
        assert!(
            app.client
                .snapshot_ref()
                .active_messages
                .iter()
                .any(|m| m.id == random_id && m.delivery == DeliveryState::Unconfirmed)
        );
    }
    app.deliver(
        types::UpdateShort {
            update: enums::Update::MessageId(types::UpdateMessageId {
                random_id: *request.get().expect("original send"),
                id: 92,
            }),
            date: unix_time_secs() as i32,
        }
        .to_bytes(),
    );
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
    if relaunch {
        restart(&mut app);
        assert!(app.client.snapshot_ref().active_messages.is_empty());
    }
}

#[test]
fn lost_receipt_replays_a_selected_link_card_with_its_reply_and_formatting() {
    retry_link_card(false);
}

#[test]
fn retry_link_card_after_restart() {
    retry_link_card(true);
}

fn retry_link_card(relaunch: bool) {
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
    if relaunch {
        restart(&mut app);
        assert!(
            app.client
                .snapshot_ref()
                .active_messages
                .iter()
                .any(|m| m.id == random_id && m.delivery == DeliveryState::Unconfirmed)
        );
    }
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
    if relaunch {
        restart(&mut app);
        assert!(app.client.snapshot_ref().active_messages.is_empty());
    }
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

fn interrupted_reply() -> (SignedIn, Arc<AtomicUsize>, i64) {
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
    (app, sent, random_id)
}

pub(super) fn restart(app: &mut SignedIn) {
    app.client = TelegramClient::new();
    assert!(app.tick_until(|c| c.snapshot_ref().connection.can_submit_message()));
    app.client.dispatch(ClientCommand::OpenChat(Some(CHAT)));
    app.client.tick();
}

#[test]
fn an_unconfirmed_reply_survives_restart_until_a_manual_retry() {
    let (mut app, sent, random_id) = interrupted_reply();
    app.client.dispatch(ClientCommand::SaveDraft {
        chat: CHAT,
        text: "Separate draft".into(),
    });
    restart(&mut app);
    assert_eq!(
        sent.load(Ordering::SeqCst),
        1,
        "restart must not repeat a send"
    );
    let restored = app
        .client
        .snapshot_ref()
        .active_messages
        .iter()
        .find(|m| m.id == random_id)
        .expect("lost receipt row after restart");
    assert_eq!(restored.delivery, DeliveryState::Unconfirmed);
    assert_eq!(restored.reply_to_id, Some(7));
    assert_eq!(restored.text, "Message with a lost receipt");
    for _ in 0..2 {
        app.client.dispatch(ClientCommand::RecoverMessage {
            action: MessageRecovery::Retry,
            chat: CHAT,
            random_id,
        });
    }
    assert!(app.tick_until(|c| c.snapshot_ref().active_messages.iter().any(|m| m.id == 91)));
    assert_eq!(sent.load(Ordering::SeqCst), 2);
    restart(&mut app);
    assert!(
        !app.client
            .snapshot_ref()
            .active_messages
            .iter()
            .any(|m| m.id == random_id)
    );
    assert_eq!(
        load_drafts()
            .expect("drafts")
            .get(&CHAT.stable_key())
            .map(String::as_str),
        Some("Separate draft")
    );
}

#[test]
fn dismissal_after_restart_forgets_only_the_chosen_unconfirmed_send() {
    let mut app = SignedIn::new(|_| Reply::Silence);
    for _ in 0..2 {
        app.client.dispatch(submit_reply());
    }
    restart(&mut app);
    let rows = &app.client.snapshot_ref().active_messages;
    assert_eq!(rows.len(), 2, "both in-flight requests should survive");
    let (one, two) = (rows[0].id, rows[1].id);
    app.client.dispatch(ClientCommand::RecoverMessage {
        action: MessageRecovery::Dismiss,
        chat: CHAT,
        random_id: one,
    });
    restart(&mut app);
    let rows = &app.client.snapshot_ref().active_messages;
    assert_eq!(rows.len(), 1);
    assert_eq!(
        (rows[0].id, rows[0].delivery),
        (two, DeliveryState::Unconfirmed)
    );
}

#[test]
fn pending_text_is_isolated_by_account_and_removed_at_logout() {
    use crangram_client::storage::{load_session, save_account_session, save_session};
    let (mut app, _, random_id) = interrupted_reply();
    let original = load_session().expect("read").expect("owner");
    let mut other = original.clone();
    other.user_id = Some(8001);
    save_account_session(other.account_key().expect("second account"), &other).expect("save");
    save_session(&other).expect("activate");
    restart(&mut app);
    assert_eq!(
        app.client.snapshot_ref().accounts.active_account,
        other.account_key()
    );
    assert!(app.client.snapshot_ref().active_messages.is_empty());
    save_session(&original).expect("return");
    restart(&mut app);
    assert!(
        app.client
            .snapshot_ref()
            .active_messages
            .iter()
            .any(|row| row.id == random_id)
    );
    app.client.dispatch(ClientCommand::LogOut);
    assert!(app.tick_until(|c| c.snapshot_ref().accounts.active_account != original.account_key()));
    save_account_session(original.account_key().expect("original account"), &original)
        .expect("save");
    save_session(&original).expect("sign in again");
    restart(&mut app);
    assert_eq!(
        app.client.snapshot_ref().accounts.active_account,
        original.account_key()
    );
    assert!(app.client.snapshot_ref().active_messages.is_empty());
}

#[test]
fn an_unconfirmed_forum_reply_reopens_only_in_its_original_topic_and_all_messages() {
    use crangram_client::{ChatId, TopicHistory};
    use crangram_tl::api::{enums, functions::messages::GetDialogs};

    use super::{dialogs::forum_dialogs, forum::FORUM};
    let chat = ChatId::Channel(FORUM);
    let mut expected = None;
    let mut app = SignedIn::new(move |query| {
        if GetDialogs::from_bytes(query).is_ok_and(|request| request.folder_id != Some(1)) {
            let mut dialogs = forum_dialogs();
            if let enums::Dialog::Dialog(chat) = &mut dialogs.dialogs[0] {
                chat.folder_id = None;
            }
            return Reply::Result(dialogs.to_bytes());
        }
        if let Ok(req) = SendMessage::from_bytes(query) {
            if let Some(original) = &expected {
                assert_eq!(&req.to_bytes(), original);
                return accepted();
            }
            expected = Some(req.to_bytes());
            return Reply::Result(types::UpdatesTooLong.to_bytes());
        }
        Reply::Silence
    });
    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.iter().any(|d| d.id == chat)));
    app.client.dispatch(ClientCommand::SendPopoutText {
        chat,
        topic_id: Some(42),
        text: "forum reply".into(),
    });
    app.client.tick();
    app.client = TelegramClient::new();
    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.iter().any(|d| d.id == chat)));
    app.client.dispatch(ClientCommand::OpenChat(Some(chat)));
    app.client.tick();
    let row = app
        .client
        .snapshot_ref()
        .active_messages
        .iter()
        .find(|m| m.text == "forum reply")
        .expect("All messages");
    let random_id = row.id;
    for (topic_id, visible) in [
        (Some(TopicHistory::GENERAL), false),
        (Some(42), true),
        (Some(93), false),
        (Some(42), true),
    ] {
        app.client
            .dispatch(ClientCommand::SelectForumTopic { chat, topic_id });
        app.client.tick();
        assert_eq!(
            app.client
                .snapshot_ref()
                .active_messages
                .iter()
                .any(|m| m.id == random_id),
            visible
        );
        if !visible {
            app.client.dispatch(ClientCommand::RecoverMessage {
                chat,
                random_id,
                action: MessageRecovery::Dismiss,
            });
        }
    }
    app.client.dispatch(ClientCommand::RecoverMessage {
        chat,
        random_id,
        action: MessageRecovery::Retry,
    });
    assert!(app.tick_until(|c| c.snapshot_ref().active_messages.iter().any(|m| m.id == 91)));
}
