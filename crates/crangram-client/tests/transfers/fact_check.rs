//! Exercises Telegram fact-check display, on-demand refresh via `messages.getFactCheck`,
//! error fallback keeping the original message readable, and cache preservation (`B10`).

use std::sync::{Arc, Mutex};

use crangram_client::{ChatId, ClientCommand, TextStyleKind};
use crangram_tl::{
    TlDeserialize, TlSerialize, TlWriter,
    api::{enums, functions, types},
};

use super::support::{CHAT, Reply, SignedIn};

fn message_with_factcheck(
    peer: enums::Peer,
    id: i32,
    text: &str,
    factcheck: Option<types::FactCheck>,
) -> enums::Message {
    enums::Message::Message(Box::new(types::Message {
        out: false,
        mentioned: false,
        media_unread: false,
        silent: false,
        post: true,
        from_scheduled: false,
        legacy: false,
        edit_hide: false,
        pinned: false,
        noforwards: false,
        invert_media: false,
        offline: false,
        video_processing_pending: false,
        paid_suggested_post_stars: false,
        paid_suggested_post_ton: false,
        id,
        from_id: None,
        from_boosts_applied: None,
        from_rank: None,
        peer_id: peer,
        saved_peer_id: None,
        fwd_from: None,
        via_bot_id: None,
        via_business_bot_id: None,
        reply_to: None,
        date: 1_700_000_200,
        message: text.to_owned(),
        media: None,
        reply_markup: None,
        entities: None,
        views: None,
        forwards: None,
        replies: None,
        edit_date: None,
        post_author: None,
        grouped_id: None,
        reactions: None,
        restriction_reason: None,
        ttl_period: None,
        quick_reply_shortcut_id: None,
        effect: None,
        factcheck,
        report_delivery_until_date: None,
        paid_message_stars: None,
        suggested_post: None,
        schedule_repeat_period: None,
        summary_from_language: None,
        guestchat_via_from: None,
        rich_message: None,
    }))
}

fn serialize_factchecks(items: &[types::FactCheck]) -> Vec<u8> {
    let mut w = TlWriter::new();
    w.write_vector(items);
    w.into_bytes()
}

#[test]
fn fact_check_refreshes_on_demand_and_keeps_source_message_readable_on_failure() {
    let peer = enums::Peer::User(types::PeerUser { user_id: 77 });
    let lookup_attempt = Arc::new(Mutex::new(0u32));
    let attempt_dc = Arc::clone(&lookup_attempt);
    let requested_ids = Arc::new(Mutex::new(Vec::<Vec<i32>>::new()));
    let ids_dc = Arc::clone(&requested_ids);

    let mut app = SignedIn::new(move |body| {
        if functions::messages::GetHistory::from_bytes(body).is_ok() {
            return Reply::Result(
                types::messages::Messages {
                    messages: vec![
                        message_with_factcheck(
                            peer.clone(),
                            20,
                            "Claim needing verification",
                            Some(types::FactCheck {
                                need_check: true,
                                country: None,
                                text: None,
                                hash: 88_001,
                            }),
                        ),
                        message_with_factcheck(
                            peer.clone(),
                            10,
                            "Already checked post",
                            Some(types::FactCheck {
                                need_check: false,
                                country: Some("us".to_owned()),
                                text: Some(types::TextWithEntities {
                                    text: "Confirmed by source".to_owned(),
                                    entities: vec![enums::MessageEntity::TextUrl(
                                        types::MessageEntityTextUrl {
                                            offset: 13,
                                            length: 6,
                                            url: "https://example.org/fact".to_owned(),
                                        },
                                    )],
                                }),
                                hash: 88_000,
                            }),
                        ),
                    ],
                    topics: Vec::new(),
                    chats: Vec::new(),
                    users: Vec::new(),
                }
                .to_bytes(),
            );
        }
        if let Ok(req) = functions::messages::GetFactCheck::from_bytes(body) {
            ids_dc.lock().expect("lock").push(req.msg_id);
            let mut n = attempt_dc.lock().expect("lock");
            *n += 1;
            if *n == 1 {
                return Reply::Error(500, "FACTCHECK_UNAVAILABLE".to_owned());
            }
            if *n == 2 {
                return Reply::Result(true.to_bytes());
            }
            return Reply::Result(serialize_factchecks(&[types::FactCheck {
                need_check: false,
                country: Some("de".to_owned()),
                text: Some(types::TextWithEntities {
                    text: "Context: quote came from 2021.".to_owned(),
                    entities: vec![enums::MessageEntity::Bold(types::MessageEntityBold {
                        offset: 0,
                        length: 8,
                    })],
                }),
                hash: 88_001,
            }]));
        }
        Reply::Silence
    });

    assert!(app.tick_until(|c| c.snapshot().active_messages.len() == 2));

    // Message 10 already carries a complete fact check with normalized country and entities.
    let msgs = app.client.snapshot().active_messages;
    let complete = msgs.iter().find(|m| m.id == 10).expect("msg 10");
    assert_eq!(complete.text, "Already checked post");
    let fc10 = complete.fact_check.as_ref().expect("fact check 10");
    assert_eq!(fc10.country.as_deref(), Some("US"));
    assert_eq!(fc10.text, "Confirmed by source");
    assert!(fc10.entities.iter().any(|e| matches!(
        &e.kind,
        TextStyleKind::Link(url) if url == "https://example.org/fact"
    )));
    assert!(!fc10.can_refresh());

    // Message 20 starts incomplete (need_check=true, text empty) while source text stays readable.
    let incomplete = msgs.iter().find(|m| m.id == 20).expect("msg 20");
    assert_eq!(incomplete.text, "Claim needing verification");
    assert!(
        incomplete
            .fact_check
            .as_ref()
            .is_some_and(|fc| fc.need_check && fc.text.is_empty() && fc.can_refresh())
    );

    // Attempt 1: RPC error keeps original message intact and reports non-blocking error.
    app.client.dispatch(ClientCommand::RefreshFactCheck {
        chat: CHAT,
        message_id: 20,
    });
    assert!(app.tick_until(|c| {
        c.snapshot()
            .active_messages
            .iter()
            .find(|m| m.id == 20)
            .and_then(|m| m.fact_check.as_ref())
            .is_some_and(|fc| !fc.loading && fc.error.is_some())
    }));
    let after_err = app
        .client
        .snapshot()
        .active_messages
        .into_iter()
        .find(|m| m.id == 20)
        .expect("msg 20");
    assert_eq!(after_err.text, "Claim needing verification");

    // Attempt 2: malformed wire response keeps original message readable and reports error.
    app.client.dispatch(ClientCommand::RefreshFactCheck {
        chat: CHAT,
        message_id: 20,
    });
    assert!(app.tick_until(|c| {
        c.snapshot()
            .active_messages
            .iter()
            .find(|m| m.id == 20)
            .and_then(|m| m.fact_check.as_ref())
            .is_some_and(|fc| {
                !fc.loading
                    && fc
                        .error
                        .as_deref()
                        .is_some_and(|e| e.contains("unexpected"))
            })
    }));

    // Attempt 3: valid GetFactCheck populates country, rich text, and clears error/need_check.
    app.client.dispatch(ClientCommand::RefreshFactCheck {
        chat: CHAT,
        message_id: 20,
    });
    assert!(app.tick_until(|c| {
        c.snapshot()
            .active_messages
            .iter()
            .find(|m| m.id == 20)
            .and_then(|m| m.fact_check.as_ref())
            .is_some_and(|fc| {
                !fc.loading
                    && !fc.need_check
                    && fc.error.is_none()
                    && fc.country.as_deref() == Some("DE")
                    && fc.text == "Context: quote came from 2021."
            })
    }));
    let resolved = app
        .client
        .snapshot()
        .active_messages
        .into_iter()
        .find(|m| m.id == 20)
        .expect("msg 20");
    assert_eq!(resolved.text, "Claim needing verification");
    assert!(
        resolved
            .fact_check
            .as_ref()
            .expect("resolved fc")
            .entities
            .iter()
            .any(|e| e.kind == TextStyleKind::Bold)
    );
    assert_eq!(
        *requested_ids.lock().expect("lock"),
        vec![vec![20], vec![20], vec![20]]
    );

    // Re-opening chat (re-fetching history with need_check=true & same hash=88_001) keeps resolved text.
    app.client
        .dispatch(ClientCommand::OpenChat(Some(ChatId::User(77))));
    app.client.tick();
    let kept = app
        .client
        .snapshot()
        .active_messages
        .into_iter()
        .find(|m| m.id == 20)
        .expect("msg 20");
    assert_eq!(
        kept.fact_check.as_ref().expect("kept fc").text,
        "Context: quote came from 2021."
    );
}
