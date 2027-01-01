//! Offline integration tests for Secret Chat self-destruct expiry across restarts
//! and offline periods, cached media cleanup, out-of-order decryption with resend
//! requests, duplicate replay tolerance, and remote device-change discard (`A14`).

use std::sync::{
    Arc, Mutex,
    atomic::{AtomicUsize, Ordering},
};

use crangram_client::{
    ChatId, ChatMessage, ClientCommand, DeliveryState, MessageAttachment, TelegramClient,
    storage::{
        StoredSecretMessage, load_media, load_secret_messages, save_media, save_secret_messages,
        save_secrets,
    },
};
use crangram_secret::{DhConfig, SecretChat, SecretChatId, SecretMessage};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{enums, functions, types},
};
use cranpose_services::{unix_time_ms, unix_time_secs};

use crate::support::{Reply, SignedIn};

const SECRET_CHAT_ID: i32 = 7_700;
const SECRET_ACCESS_HASH: i64 = 99_112_233;
const PEER_USER_ID: i64 = 777;

const TELEGRAM_DH_PRIME: [u8; 256] = [
    0xC7, 0x1C, 0xAE, 0xB9, 0xC6, 0xB1, 0xC9, 0x04, 0x8E, 0x6C, 0x52, 0x2F, 0x70, 0xF1, 0x3F, 0x73,
    0x98, 0x0D, 0x40, 0x23, 0x8E, 0x3E, 0x21, 0xC1, 0x49, 0x34, 0xD0, 0x37, 0x56, 0x3D, 0x93, 0x0F,
    0x48, 0x19, 0x8A, 0x0A, 0xA7, 0xC1, 0x40, 0x58, 0x22, 0x94, 0x93, 0xD2, 0x25, 0x30, 0xF4, 0xDB,
    0xFA, 0x33, 0x6F, 0x6E, 0x0A, 0xC9, 0x25, 0x13, 0x95, 0x43, 0xAE, 0xD4, 0x4C, 0xCE, 0x7C, 0x37,
    0x20, 0xFD, 0x51, 0xF6, 0x94, 0x58, 0x70, 0x5A, 0xC6, 0x8C, 0xD4, 0xFE, 0x6B, 0x6B, 0x13, 0xAB,
    0xDC, 0x97, 0x46, 0x51, 0x29, 0x69, 0x32, 0x84, 0x54, 0xF1, 0x8F, 0xAF, 0x8C, 0x59, 0x5F, 0x64,
    0x24, 0x77, 0xFE, 0x96, 0xBB, 0x2A, 0x94, 0x1D, 0x5B, 0xCD, 0x1D, 0x4A, 0xC8, 0xCC, 0x49, 0x88,
    0x07, 0x08, 0xFA, 0x9B, 0x37, 0x8E, 0x3C, 0x4F, 0x3A, 0x90, 0x60, 0xBE, 0xE6, 0x7C, 0xF9, 0xA4,
    0xA4, 0xA6, 0x95, 0x81, 0x10, 0x51, 0x90, 0x7E, 0x16, 0x27, 0x53, 0xB5, 0x6B, 0x0F, 0x6B, 0x41,
    0x0D, 0xBA, 0x74, 0xD8, 0xA8, 0x4B, 0x2A, 0x14, 0xB3, 0x14, 0x4E, 0x0E, 0xF1, 0x28, 0x47, 0x54,
    0xFD, 0x17, 0xED, 0x95, 0x0D, 0x59, 0x65, 0xB4, 0xB9, 0xDD, 0x46, 0x58, 0x2D, 0xB1, 0x17, 0x8D,
    0x16, 0x9C, 0x6B, 0xC4, 0x65, 0xB0, 0xD6, 0xFF, 0x9C, 0xA3, 0x92, 0x8F, 0xEF, 0x5B, 0x9A, 0xE4,
    0xE4, 0x18, 0xFC, 0x15, 0xE8, 0x3E, 0xBE, 0xA0, 0xF8, 0x7F, 0xA9, 0xFF, 0x5E, 0xED, 0x70, 0x05,
    0x0D, 0xED, 0x28, 0x49, 0xF4, 0x7B, 0xF9, 0x59, 0xD9, 0x56, 0x85, 0x0C, 0xE9, 0x29, 0x85, 0x1F,
    0x0D, 0x81, 0x15, 0xF6, 0x35, 0xB1, 0x05, 0xEE, 0x2E, 0x4E, 0x15, 0xD0, 0x4B, 0x24, 0x54, 0xBF,
    0x6F, 0x4F, 0xAD, 0xF0, 0x34, 0xB1, 0x04, 0x03, 0x11, 0x9C, 0xD8, 0xE3, 0xB9, 0x2F, 0xCC, 0x5B,
];

fn active_pair() -> (SecretChat, SecretChat) {
    let dh = DhConfig {
        p: &TELEGRAM_DH_PRIME,
        g: 3,
    };
    let priv_a = [0x33u8; 256];
    let priv_b = [0x55u8; 256];
    let now = unix_time_secs() as i32;
    let (mut local, g_a) = SecretChat::new_outgoing(
        SecretChatId(SECRET_CHAT_ID),
        SECRET_ACCESS_HASH,
        PEER_USER_ID,
        dh,
        &priv_a,
        now,
    )
    .expect("originator handshake");
    let (peer, g_b, fp) = SecretChat::accept_incoming(
        SecretChatId(SECRET_CHAT_ID),
        SECRET_ACCESS_HASH,
        5,
        dh,
        &g_a,
        &priv_b,
        now,
    )
    .expect("peer accept");
    local
        .complete_outgoing(&g_b, fp, now)
        .expect("complete handshake");
    (local, peer)
}

fn secret_photo_msg(id: i64, text: &str, ttl: i32) -> ChatMessage {
    ChatMessage {
        protected: true,
        comments: None,
        id,
        sender_id: Some(ChatId::User(PEER_USER_ID)),
        sender_name: "Peer".into(),
        outgoing: false,
        text: text.into(),
        entities: vec![],
        date: unix_time_secs() as i32,
        time_label: "12:00".into(),
        edited: false,
        pinned: false,
        forwarded_from: None,
        forwarded_from_chat: None,
        reply_to_id: None,
        reply_preview: None,
        delivery: DeliveryState::Read,
        reactions: vec![],
        attachment: Some(MessageAttachment::Photo {
            bytes: None,
            width: 320,
            height: 240,
            caption: text.into(),
            still: crangram_client::PhotoStill::Preview,
            spoiler: false,
        }),
        ttl_seconds: ttl,
        ttl_remaining_secs: Some(ttl as u32),
        is_service: false,
        views: None,
        post_author: None,
        grouped_id: None,
        fact_check: None,
    }
}

fn encrypted_update(random_id: i64, bytes: Vec<u8>, qts: i32) -> Vec<u8> {
    enums::Updates::Updates(Box::new(types::Updates {
        updates: vec![enums::Update::NewEncryptedMessage(
            types::UpdateNewEncryptedMessage {
                message: enums::EncryptedMessage::EncryptedMessage(Box::new(
                    types::EncryptedMessage {
                        random_id,
                        chat_id: SECRET_CHAT_ID,
                        date: unix_time_secs() as i32,
                        bytes,
                        file: enums::EncryptedFile::Empty(types::EncryptedFileEmpty),
                    },
                )),
                qts,
            },
        )],
        users: vec![],
        chats: vec![],
        date: unix_time_secs() as i32,
        seq: 0,
    }))
    .to_bytes()
}

fn discarded_update(history_deleted: bool) -> Vec<u8> {
    enums::Updates::Updates(Box::new(types::Updates {
        updates: vec![enums::Update::Encryption(types::UpdateEncryption {
            chat: enums::EncryptedChat::Discarded(types::EncryptedChatDiscarded {
                history_deleted,
                id: SECRET_CHAT_ID,
            }),
            date: unix_time_secs() as i32,
        })],
        users: vec![],
        chats: vec![],
        date: unix_time_secs() as i32,
        seq: 0,
    }))
    .to_bytes()
}

#[test]
fn secret_ttl_expires_across_restart_and_cleans_media_and_handles_out_of_order_and_device_discard()
{
    let resend_requests = Arc::new(AtomicUsize::new(0));
    let resend_counter = Arc::clone(&resend_requests);

    let mut app = SignedIn::new(move |data| {
        if functions::messages::SendEncryptedService::from_bytes(data).is_ok() {
            resend_counter.fetch_add(1, Ordering::AcqRel);
            return Reply::Result(
                enums::messages::SentEncryptedMessage::SentEncryptedMessage(
                    types::messages::SentEncryptedMessage {
                        date: unix_time_secs() as i32,
                    },
                )
                .to_bytes(),
            );
        }
        Reply::Silence
    });

    let (local_chat, mut peer_chat) = active_pair();
    save_secrets(&[local_chat]).expect("persist active secret chat");

    let now_ms = unix_time_ms();
    let expired_id = 10_001;
    let active_id = 10_002;
    let expired_media_key = format!("sec_{SECRET_CHAT_ID}_{expired_id}");
    let active_media_key = format!("sec_{SECRET_CHAT_ID}_{active_id}");
    save_media(&expired_media_key, b"expired-secret-photo").expect("cache expired media");
    save_media(&active_media_key, b"live-secret-photo").expect("cache live media");
    save_secret_messages(
        SECRET_CHAT_ID,
        &[
            StoredSecretMessage {
                message: secret_photo_msg(expired_id, "Expired offline", 10),
                expires_at_ms: Some(now_ms.saturating_sub(5_000)),
            },
            StoredSecretMessage {
                message: secret_photo_msg(active_id, "Still alive", 120),
                expires_at_ms: Some(now_ms.saturating_add(120_000)),
            },
        ],
    )
    .expect("persist secret messages");

    // 1. Restart after offline period: expired message AND its cached media must be purged immediately.
    app.client = TelegramClient::new();
    app.client
        .dispatch(ClientCommand::OpenChat(Some(ChatId::Secret(
            SECRET_CHAT_ID,
        ))));
    app.client.tick();

    {
        let snap = app.client.snapshot_ref();
        assert_eq!(snap.active_messages.len(), 1);
        assert_eq!(snap.active_messages[0].id, active_id);
        let rem = snap.active_messages[0]
            .ttl_remaining_secs
            .expect("live TTL remaining");
        assert!(rem > 100 && rem <= 120);
    }
    assert!(
        load_media(&expired_media_key)
            .expect("read expired media")
            .is_none(),
        "expired secret media blob must be deleted during restart restoration"
    );
    assert!(
        load_media(&active_media_key)
            .expect("read live media")
            .is_some(),
        "unexpired secret media blob must remain cached"
    );

    // 2. Out-of-order delivery from synthetic peer: deliver message #2 before #1.
    let now_secs = unix_time_secs() as i32;
    let entropy_1 = [0x11u8; 64];
    let entropy_2 = [0x22u8; 64];
    let first_id = 20_001;
    let second_id = 20_002;
    let enc_1 = peer_chat
        .encrypt_message(
            SecretMessage {
                random_id: first_id,
                text: "First in sequence".into(),
                ttl: 0,
                media: None,
                entities: None,
                reply_to_random_id: None,
                grouped_id: None,
                silent: false,
                no_webpage: false,
            },
            &entropy_1,
            now_secs,
        )
        .expect("encrypt msg 1");
    let enc_2 = peer_chat
        .encrypt_message(
            SecretMessage {
                random_id: second_id,
                text: "Second arrived early".into(),
                ttl: 0,
                media: None,
                entities: None,
                reply_to_random_id: None,
                grouped_id: None,
                silent: false,
                no_webpage: false,
            },
            &entropy_2,
            now_secs,
        )
        .expect("encrypt msg 2");

    // Deliver #2 early: buffered, resend requested, no premature message displayed.
    app.deliver(encrypted_update(second_id, enc_2, 1));
    assert!(
        app.tick_until(|_| resend_requests.load(Ordering::Acquire) >= 1),
        "out-of-order gap must trigger DecryptedMessageAction::Resend"
    );
    assert_eq!(
        app.client.snapshot_ref().active_messages.len(),
        1,
        "out-of-order future message must stay buffered until earlier sequence arrives"
    );

    // Deliver #1: both #1 and buffered #2 drain in strict sequence order.
    app.deliver(encrypted_update(first_id, enc_1.clone(), 2));
    {
        let msgs = &app.client.snapshot_ref().active_messages;
        assert_eq!(msgs.len(), 3);
        assert_eq!(msgs[1].id, first_id);
        assert_eq!(msgs[1].text, "First in sequence");
        assert_eq!(msgs[2].id, second_id);
        assert_eq!(msgs[2].text, "Second arrived early");
    }

    // Replaying #1 (stale duplicate seq) must be ignored cleanly with no duplicate or error banner.
    app.deliver(encrypted_update(first_id, enc_1, 3));
    assert_eq!(app.client.snapshot_ref().active_messages.len(), 3);
    assert!(app.client.snapshot_ref().status_banner.is_none());

    // 3. Remote device change / discard with history_deleted=true clears messages, media, and persists across restart.
    app.deliver(discarded_update(true));
    assert!(app.client.snapshot_ref().active_messages.is_empty());
    assert!(
        load_media(&active_media_key)
            .expect("read discarded media")
            .is_none(),
        "discarded secret chat with history_deleted=true must remove cached media"
    );
    assert!(
        load_secret_messages(SECRET_CHAT_ID)
            .expect("read cleared log")
            .is_empty()
    );
    let restarted = TelegramClient::new();
    let dialog = restarted
        .snapshot_ref()
        .dialogs
        .iter()
        .find(|d| d.id == ChatId::Secret(SECRET_CHAT_ID))
        .expect("discarded secret dialog retained");
    assert_eq!(dialog.secret_status.as_deref(), Some("Discarded"));
    assert!(!dialog.can_post);
}

#[test]
fn secret_chat_screenshot_reports_outgoing_and_decodes_incoming_notices() {
    let sent_service = Arc::new(Mutex::new(Vec::<Vec<u8>>::new()));
    let sent_slot = Arc::clone(&sent_service);

    let mut app = SignedIn::new(move |data| {
        if let Ok(req) = functions::messages::SendEncryptedService::from_bytes(data) {
            sent_slot.lock().expect("lock").push(req.data);
            return Reply::Result(
                enums::messages::SentEncryptedMessage::SentEncryptedMessage(
                    types::messages::SentEncryptedMessage {
                        date: unix_time_secs() as i32,
                    },
                )
                .to_bytes(),
            );
        }
        Reply::Silence
    });

    let (local_chat, mut peer_chat) = active_pair();
    save_secrets(&[local_chat]).expect("persist active secret chat");
    let mut msg = secret_photo_msg(55_001, "Confidential", 0);
    msg.outgoing = true;
    save_secret_messages(
        SECRET_CHAT_ID,
        &[StoredSecretMessage {
            message: msg,
            expires_at_ms: None,
        }],
    )
    .expect("persist secret message");

    app.client = TelegramClient::new();
    app.client
        .dispatch(ClientCommand::OpenChat(Some(ChatId::Secret(
            SECRET_CHAT_ID,
        ))));
    app.client.tick();

    // 1. Outgoing screenshot alert encrypts ScreenshotMessages and appends local service notice.
    let prior_service = sent_service.lock().expect("lock").len();
    app.client.dispatch(ClientCommand::ReportScreenshot {
        chat: ChatId::Secret(SECRET_CHAT_ID),
    });
    assert!(
        app.tick_until(|_| sent_service.lock().expect("lock").len() > prior_service),
        "ReportScreenshot must send messages.sendEncryptedService"
    );
    let mut all_events = Vec::new();
    for blob in sent_service.lock().expect("lock").drain(..) {
        all_events.extend(
            peer_chat
                .decrypt_payload(&blob, unix_time_secs() as i32)
                .expect("peer decrypts outgoing secret service payload"),
        );
    }
    let has_screenshot_action = all_events.iter().any(|ev| {
        matches!(
            ev,
            crangram_secret::IncomingSecretEvent::Screenshot(ids) if ids.contains(&55_001)
        )
    });
    assert!(
        has_screenshot_action,
        "peer must decrypt Screenshot action referencing visible secret message, got {all_events:?}"
    );
    assert!(
        app.client
            .snapshot_ref()
            .active_messages
            .iter()
            .any(|m| m.is_service && m.text.contains("took a screenshot")),
        "local timeline must record outgoing screenshot notice"
    );

    // 2. Incoming encrypted ScreenshotMessages notice from peer decodes into a service notice.
    let peer_action = crangram_tl::secret::enums::DecryptedMessageAction::ScreenshotMessages(
        crangram_tl::secret::types::DecryptedMessageActionScreenshotMessages {
            random_ids: vec![55_001],
        },
    );
    let incoming_blob = peer_chat
        .encrypt_action(peer_action, 88_001, &[0x77u8; 64], unix_time_secs() as i32)
        .expect("peer encrypts screenshot notice");
    app.deliver(encrypted_update(88_001, incoming_blob, 1));
    assert!(
        app.client
            .snapshot_ref()
            .active_messages
            .iter()
            .any(|m| m.is_service && m.text.to_lowercase().contains("screenshot")),
        "incoming ScreenshotMessages must display a service notice"
    );
}
