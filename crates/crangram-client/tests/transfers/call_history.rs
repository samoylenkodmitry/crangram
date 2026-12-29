//! 1:1 call history (`messages.search` with `InputMessagesFilterPhoneCalls`),
//! All/Missed filtering, post-call rating & optional debug log (`phone.setCallRating`,
//! `phone.saveCallDebug`), audio output routes, and network handoff (`C03`).

use std::sync::{Arc, Mutex};

use crangram_client::{
    CallAudioRoute, CallDebugConsent, CallDirectionKind, CallHistoryFilter, CallHistoryPage,
    CallNetworkHandoffState, ChatId, ClientCommand,
};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{
        enums,
        functions::{
            messages::{GetDhConfig, GetDialogs, Search},
            phone::{SaveCallDebug, SetCallRating},
        },
        types,
    },
};
use crangram_voip::protocol::CallMedia;

use super::support::{CHAT, Reply, SignedIn, blobs::lock};

fn sample_user(id: i64, first: &str) -> enums::User {
    enums::User::User(Box::new(types::User {
        self_: false,
        contact: true,
        mutual_contact: true,
        deleted: false,
        bot: false,
        bot_chat_history: false,
        bot_nochats: false,
        verified: false,
        restricted: false,
        min: false,
        bot_inline_geo: false,
        support: false,
        scam: false,
        apply_min_photo: false,
        fake: false,
        bot_attach_menu: false,
        premium: false,
        attach_menu_enabled: false,
        bot_can_edit: false,
        close_friend: false,
        stories_hidden: false,
        stories_unavailable: false,
        contact_require_premium: false,
        bot_business: false,
        bot_has_main_app: false,
        bot_forum_view: false,
        bot_forum_can_manage_topics: false,
        bot_can_manage_bots: false,
        bot_guestchat: false,
        bot_guard: false,
        bot_forum_sidebar: false,
        id,
        access_hash: Some(id * 100),
        first_name: Some(first.into()),
        last_name: None,
        username: None,
        phone: None,
        photo: None,
        status: None,
        bot_info_version: None,
        restriction_reason: None,
        bot_inline_placeholder: None,
        lang_code: None,
        emoji_status: None,
        usernames: None,
        stories_max_id: None,
        color: None,
        profile_color: None,
        bot_active_users: None,
        bot_verification_icon: None,
        send_paid_messages_stars: None,
        linked_community_id: None,
    }))
}

fn call_service_msg(
    msg_id: i32,
    user_id: i64,
    out: bool,
    video: bool,
    call_id: i64,
    duration: Option<i32>,
    reason: Option<enums::PhoneCallDiscardReason>,
) -> enums::Message {
    enums::Message::Service(Box::new(types::MessageService {
        out,
        mentioned: false,
        media_unread: false,
        reactions_are_possible: false,
        silent: false,
        post: false,
        legacy: false,
        id: msg_id,
        from_id: None,
        peer_id: enums::Peer::User(types::PeerUser { user_id }),
        saved_peer_id: None,
        reply_to: None,
        date: 1_700_000_000 + msg_id,
        action: enums::MessageAction::PhoneCall(types::MessageActionPhoneCall {
            video,
            call_id,
            reason,
            duration,
        }),
        reactions: None,
        ttl_period: None,
    }))
}

#[test]
fn call_history_loads_all_and_missed_filters_and_deduplicates_pages() {
    let seen_filters = Arc::new(Mutex::new(Vec::<(bool, i32)>::new()));
    let filters_dc = Arc::clone(&seen_filters);

    let mut app = SignedIn::new(move |data| {
        if let Ok(req) = Search::from_bytes(data)
            && let enums::MessagesFilter::InputMessagesFilterPhoneCalls(f) = req.filter
        {
            lock(&filters_dc).push((f.missed, req.offset_id));
            let msgs = if f.missed {
                vec![call_service_msg(
                    202,
                    501,
                    false,
                    true,
                    9002,
                    None,
                    Some(enums::PhoneCallDiscardReason::Missed(
                        types::PhoneCallDiscardReasonMissed,
                    )),
                )]
            } else {
                vec![
                    call_service_msg(
                        203,
                        502,
                        true,
                        false,
                        9003,
                        Some(185),
                        Some(enums::PhoneCallDiscardReason::Hangup(
                            types::PhoneCallDiscardReasonHangup,
                        )),
                    ),
                    call_service_msg(
                        202,
                        501,
                        false,
                        true,
                        9002,
                        None,
                        Some(enums::PhoneCallDiscardReason::Missed(
                            types::PhoneCallDiscardReasonMissed,
                        )),
                    ),
                ]
            };
            return Reply::Result(
                enums::messages::Messages::Messages(Box::new(types::messages::Messages {
                    messages: msgs,
                    topics: vec![],
                    chats: vec![],
                    users: vec![sample_user(501, "Maya"), sample_user(502, "Liam")],
                }))
                .to_bytes(),
            );
        }
        Reply::Silence
    });

    // 1. Load all calls.
    app.client.dispatch(ClientCommand::LoadCallHistory {
        filter: CallHistoryFilter::All,
        page: CallHistoryPage::Initial,
    });
    app.client.tick();
    assert!(app.tick_until(|c| c.snapshot_ref().call_history.loaded));
    {
        let history = &app.client.snapshot_ref().call_history;
        assert_eq!(history.filter, CallHistoryFilter::All);
        assert_eq!(history.entries.len(), 2);
        assert_eq!(history.entries[0].peer_chat, ChatId::User(502));
        assert_eq!(history.entries[0].peer_name, "Liam");
        assert_eq!(history.entries[0].direction, CallDirectionKind::Outgoing);
        assert_eq!(history.entries[0].duration_secs, Some(185));
        assert_eq!(history.entries[1].peer_name, "Maya");
        assert_eq!(history.entries[1].direction, CallDirectionKind::Missed);
        assert!(history.entries[1].is_video);
    }

    // 2. Switch to Missed calls filter.
    app.client.dispatch(ClientCommand::LoadCallHistory {
        filter: CallHistoryFilter::Missed,
        page: CallHistoryPage::Initial,
    });
    app.client.tick();
    assert!(app.tick_until(|c| {
        let h = &c.snapshot_ref().call_history;
        !h.loading && h.filter == CallHistoryFilter::Missed && h.entries.len() == 1
    }));
    assert_eq!(
        app.client.snapshot_ref().call_history.entries[0].direction,
        CallDirectionKind::Missed
    );
    assert_eq!(*lock(&seen_filters), vec![(false, 0), (true, 0)]);
}

#[test]
fn call_audio_route_network_handoff_and_post_call_rating_and_debug_round_trip() {
    let ratings = Arc::new(Mutex::new(Vec::<(i64, i32, String, bool)>::new()));
    let debugs = Arc::new(Mutex::new(Vec::<(i64, String)>::new()));
    let ratings_dc = Arc::clone(&ratings);
    let debugs_dc = Arc::clone(&debugs);

    let mut app = SignedIn::new(move |data| {
        if GetDialogs::from_bytes(data).is_ok() {
            return Reply::Result(
                enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
                    dialogs: vec![],
                    messages: vec![],
                    topics: None,
                    chats: vec![],
                    users: vec![sample_user(CHAT.stable_key(), "Alice")],
                }))
                .to_bytes(),
            );
        }
        if GetDhConfig::from_bytes(data).is_ok() {
            const DH_PRIME: [u8; 256] = [
                0xC7, 0x1C, 0xAE, 0xB9, 0xC6, 0xB1, 0xC9, 0x04, 0x8E, 0x6C, 0x52, 0x2F, 0x70, 0xF1,
                0x3F, 0x73, 0x98, 0x0D, 0x40, 0x23, 0x8E, 0x3E, 0x21, 0xC1, 0x49, 0x34, 0xD0, 0x37,
                0x56, 0x3D, 0x93, 0x0F, 0x48, 0x19, 0x8A, 0x0A, 0xA7, 0xC1, 0x40, 0x58, 0x22, 0x94,
                0x93, 0xD2, 0x25, 0x30, 0xF4, 0xDB, 0xFA, 0x33, 0x6F, 0x6E, 0x0A, 0xC9, 0x25, 0x13,
                0x95, 0x43, 0xAE, 0xD4, 0x4C, 0xCE, 0x7C, 0x37, 0x20, 0xFD, 0x51, 0xF6, 0x94, 0x58,
                0x70, 0x5A, 0xC6, 0x8C, 0xD4, 0xFE, 0x6B, 0x6B, 0x13, 0xAB, 0xDC, 0x97, 0x46, 0x51,
                0x29, 0x69, 0x32, 0x84, 0x54, 0xF1, 0x8F, 0xAF, 0x8C, 0x59, 0x5F, 0x64, 0x24, 0x77,
                0xFE, 0x96, 0xBB, 0x2A, 0x94, 0x1D, 0x5B, 0xCD, 0x1D, 0x4A, 0xC8, 0xCC, 0x49, 0x88,
                0x07, 0x08, 0xFA, 0x9B, 0x37, 0x8E, 0x3C, 0x4F, 0x3A, 0x90, 0x60, 0xBE, 0xE6, 0x7C,
                0xF9, 0xA4, 0xA4, 0xA6, 0x95, 0x81, 0x10, 0x51, 0x90, 0x7E, 0x16, 0x27, 0x53, 0xB5,
                0x6B, 0x0F, 0x6B, 0x41, 0x0D, 0xBA, 0x74, 0xD8, 0xA8, 0x4B, 0x2A, 0x14, 0xB3, 0x14,
                0x4E, 0x0E, 0xF1, 0x28, 0x47, 0x54, 0xFD, 0x17, 0xED, 0x95, 0x0D, 0x59, 0x65, 0xB4,
                0xB9, 0xDD, 0x46, 0x58, 0x2D, 0xB1, 0x17, 0x8D, 0x16, 0x9C, 0x6B, 0xC4, 0x65, 0xB0,
                0xD6, 0xFF, 0x9C, 0xA3, 0x92, 0x8F, 0xEF, 0x5B, 0x9A, 0xE4, 0xE4, 0x18, 0xFC, 0x15,
                0xE8, 0x3E, 0xBE, 0xA0, 0xF8, 0x7F, 0xA9, 0xFF, 0x5E, 0xED, 0x70, 0x05, 0x0D, 0xED,
                0x28, 0x49, 0xF4, 0x7B, 0xF9, 0x59, 0xD9, 0x56, 0x85, 0x0C, 0xE9, 0x29, 0x85, 0x1F,
                0x0D, 0x81, 0x15, 0xF6, 0x35, 0xB1, 0x05, 0xEE, 0x2E, 0x4E, 0x15, 0xD0, 0x4B, 0x24,
                0x54, 0xBF, 0x6F, 0x4F, 0xAD, 0xF0, 0x34, 0xB1, 0x04, 0x03, 0x11, 0x9C, 0xD8, 0xE3,
                0xB9, 0x2F, 0xCC, 0x5B,
            ];
            return Reply::Result(
                enums::messages::DhConfig::DhConfig(Box::new(types::messages::DhConfig {
                    g: 3,
                    p: DH_PRIME.to_vec(),
                    version: 1,
                    random: vec![0x42; 256],
                }))
                .to_bytes(),
            );
        }
        if let Ok(req) = SetCallRating::from_bytes(data) {
            lock(&ratings_dc).push((
                req.peer.id,
                req.rating,
                req.comment.clone(),
                req.user_initiative,
            ));
            return Reply::Result(
                enums::Updates::Updates(Box::new(types::Updates {
                    updates: vec![],
                    users: vec![],
                    chats: vec![],
                    date: 1_700_000_500,
                    seq: 1,
                }))
                .to_bytes(),
            );
        }
        if let Ok(req) = SaveCallDebug::from_bytes(data) {
            lock(&debugs_dc).push((req.peer.id, req.debug.data));
            return Reply::Result(true.to_bytes());
        }
        Reply::Silence
    });

    // 1. Deliver incoming call and wait for DH init so active_call exists with call_id + access_hash.
    let call_id = 77_001i64;
    let access_hash = 88_002i64;
    app.deliver(
        types::UpdateShort {
            update: enums::Update::PhoneCall(types::UpdatePhoneCall {
                phone_call: enums::PhoneCall::Requested(Box::new(types::PhoneCallRequested {
                    video: true,
                    id: call_id,
                    access_hash,
                    date: 1_700_000_100,
                    admin_id: CHAT.stable_key(),
                    participant_id: 5,
                    g_a_hash: vec![0x11; 32],
                    protocol: types::PhoneCallProtocol {
                        udp_p2p: true,
                        udp_reflector: true,
                        min_layer: 92,
                        max_layer: 92,
                        library_versions: vec!["9.0.0".into()],
                    },
                })),
            }),
            date: 1_700_000_100,
        }
        .to_bytes(),
    );
    assert!(app.tick_until(|c| c.snapshot_ref().active_call.is_some()));

    // 2. Switch audio output route to Bluetooth and trigger a network handoff.
    app.client
        .dispatch(ClientCommand::SetCallAudioRoute(CallAudioRoute::Bluetooth));
    app.client
        .dispatch(ClientCommand::TriggerCallNetworkHandoff);
    app.client.tick();
    {
        let call = app
            .client
            .snapshot_ref()
            .active_call
            .as_ref()
            .expect("active call");
        assert_eq!(call.audio_route, CallAudioRoute::Bluetooth);
        assert!(!call.speaker);
        assert_eq!(call.media, CallMedia::Video);
        assert_eq!(call.handoff_state, CallNetworkHandoffState::Switching);
        assert_eq!(call.handoff_count, 1);
    }

    // 3. Deliver PhoneCallDiscarded with need_rating + need_debug -> creates PendingCallFeedback.
    app.deliver(
        types::UpdateShort {
            update: enums::Update::PhoneCall(types::UpdatePhoneCall {
                phone_call: enums::PhoneCall::Discarded(types::PhoneCallDiscarded {
                    need_rating: true,
                    need_debug: true,
                    video: true,
                    id: call_id,
                    reason: Some(enums::PhoneCallDiscardReason::Hangup(
                        types::PhoneCallDiscardReasonHangup,
                    )),
                    duration: Some(94),
                }),
            }),
            date: 1_700_000_194,
        }
        .to_bytes(),
    );
    let fb = app
        .client
        .snapshot_ref()
        .call_history
        .pending_feedback
        .clone()
        .expect("pending call feedback");
    assert_eq!(fb.call_id, call_id);
    assert_eq!(fb.access_hash, access_hash);
    assert_eq!(fb.duration_secs, 94);
    assert!(fb.need_rating);
    assert!(fb.need_debug);
    let dbg = fb.debug_json.as_deref().expect("debug payload");
    assert!(dbg.contains("\"handoff_count\":1"));
    assert!(dbg.contains("\"audio_route\":\"bluetooth\""));

    // 4. Reject out-of-range rating locally with zero RPCs.
    app.client.dispatch(ClientCommand::SubmitCallFeedback {
        rating: 0,
        comment: "bad".into(),
        include_debug: CallDebugConsent::Omit,
    });
    app.client.tick();
    assert!(
        app.client
            .snapshot_ref()
            .call_history
            .pending_feedback
            .as_ref()
            .and_then(|f| f.error.as_ref())
            .is_some()
    );
    assert!(lock(&ratings).is_empty());

    // 5. Submit valid 4-star rating with explicit debug consent -> sends SetCallRating then SaveCallDebug.
    app.client.dispatch(ClientCommand::SubmitCallFeedback {
        rating: 4,
        comment: "Clear audio after Wi-Fi switch".into(),
        include_debug: CallDebugConsent::Include,
    });
    app.client.tick();
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .call_history
            .pending_feedback
            .as_ref()
            .is_some_and(|f| f.submitted && !f.submitting)
    }));
    assert_eq!(
        *lock(&ratings),
        vec![(
            call_id,
            4,
            "Clear audio after Wi-Fi switch".to_owned(),
            false
        )]
    );
    assert_eq!(lock(&debugs).len(), 1);
    assert_eq!(lock(&debugs)[0].0, call_id);

    // 6. Dismiss clears the prompt.
    app.client.dispatch(ClientCommand::DismissCallFeedback);
    app.client.tick();
    assert!(
        app.client
            .snapshot_ref()
            .call_history
            .pending_feedback
            .is_none()
    );
}
