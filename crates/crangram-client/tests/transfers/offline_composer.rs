//! A text submission before the primary link is ready must leave the draft intact.

use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use crangram_client::{
    ClientCommand, LinkPreview, SendDeliveryMode, TelegramClient, client::DispatchFeedback,
    storage::load_drafts,
};
use crangram_tl::api::functions::messages::{EditMessage, SendMessage};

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
    assert!(app.tick_until(|client| client.snapshot_ref().connection.can_submit_text()));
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
