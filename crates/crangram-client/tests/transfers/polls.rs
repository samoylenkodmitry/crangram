//! Exercises Telegram Layer 237 poll and quiz creation, rich text entities,
//! closing polls, refreshing poll results, and paginated public voter lists.

use std::sync::{Arc, Mutex};

use crangram_client::{
    ChatId, ClientCommand, DiscussionAction, DiscussionTarget, MessageAttachment, PollDraft,
    PollMediaDraft, SharedBytes, TextStyleKind,
};
use crangram_tl::{
    TlDeserialize, TlSerialize, TlWriter,
    api::{enums, functions, types},
};

use super::support::{CHAT, Reply, SignedIn, history};

fn user(id: i64, first_name: &str, username: Option<&str>) -> enums::User {
    enums::User::User(Box::new(types::User {
        self_: id == 5,
        contact: false,
        mutual_contact: false,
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
        access_hash: Some(id * 13),
        first_name: Some(first_name.to_owned()),
        last_name: None,
        username: username.map(str::to_owned),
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

fn bold_entity(offset: i32, length: i32) -> enums::MessageEntity {
    enums::MessageEntity::Bold(types::MessageEntityBold { offset, length })
}

fn code_entity(offset: i32, length: i32) -> enums::MessageEntity {
    enums::MessageEntity::Code(types::MessageEntityCode { offset, length })
}

fn sample_poll(
    poll_id: i64,
    closed: bool,
    public_voters: bool,
    quiz: bool,
    creator: bool,
    hash: i64,
) -> types::Poll {
    types::Poll {
        id: poll_id,
        closed,
        public_voters,
        multiple_choice: !quiz,
        quiz,
        open_answers: false,
        revoting_disabled: false,
        shuffle_answers: false,
        hide_results_until_close: false,
        creator,
        subscribers_only: false,
        question: types::TextWithEntities {
            text: "Best crate?".to_owned(),
            entities: vec![bold_entity(0, 4)],
        },
        answers: vec![
            enums::PollAnswer::PollAnswer(Box::new(types::PollAnswer {
                text: types::TextWithEntities {
                    text: "Rust".to_owned(),
                    entities: vec![code_entity(0, 4)],
                },
                option: b"0".to_vec(),
                media: None,
                added_by: None,
                date: None,
            })),
            enums::PollAnswer::PollAnswer(Box::new(types::PollAnswer {
                text: types::TextWithEntities {
                    text: "WGSL".to_owned(),
                    entities: Vec::new(),
                },
                option: b"1".to_vec(),
                media: None,
                added_by: None,
                date: None,
            })),
        ],
        close_period: None,
        close_date: None,
        countries_iso2: None,
        hash,
    }
}

fn sample_results(
    total: i32,
    v0: i32,
    v1: i32,
    solution: Option<(&str, Vec<enums::MessageEntity>)>,
) -> types::PollResults {
    types::PollResults {
        min: false,
        has_unread_votes: false,
        can_view_stats: false,
        results: Some(vec![
            types::PollAnswerVoters {
                chosen: true,
                correct: true,
                option: b"0".to_vec(),
                voters: Some(v0),
                recent_voters: Some(Vec::new()),
            },
            types::PollAnswerVoters {
                chosen: false,
                correct: false,
                option: b"1".to_vec(),
                voters: Some(v1),
                recent_voters: Some(Vec::new()),
            },
        ]),
        total_voters: Some(total),
        recent_voters: None,
        solution: solution.as_ref().map(|(s, _)| (*s).to_owned()),
        solution_entities: solution.map(|(_, e)| e),
        solution_media: None,
    }
}

fn poll_message(
    msg_id: i32,
    out: bool,
    poll: types::Poll,
    results: types::PollResults,
) -> enums::Message {
    enums::Message::Message(Box::new(types::Message {
        out,
        mentioned: false,
        media_unread: false,
        silent: false,
        post: false,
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
        id: msg_id,
        from_id: Some(enums::Peer::User(types::PeerUser {
            user_id: if out { 5 } else { 77 },
        })),
        from_boosts_applied: None,
        from_rank: None,
        peer_id: enums::Peer::User(types::PeerUser { user_id: 77 }),
        saved_peer_id: None,
        fwd_from: None,
        via_bot_id: None,
        via_business_bot_id: None,
        reply_to: None,
        date: 1_700_000_100 + msg_id,
        message: String::new(),
        media: Some(enums::MessageMedia::Poll(Box::new(
            types::MessageMediaPoll {
                poll,
                results: Box::new(results),
                attached_media: None,
            },
        ))),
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
        factcheck: None,
        report_delivery_until_date: None,
        paid_message_stars: None,
        suggested_post: None,
        schedule_repeat_period: None,
        summary_from_language: None,
        guestchat_via_from: None,
        rich_message: None,
    }))
}

fn poll_update_bytes(
    poll_id: i64,
    poll: Option<types::Poll>,
    results: types::PollResults,
) -> Vec<u8> {
    enums::Updates::Updates(Box::new(types::Updates {
        updates: vec![enums::Update::MessagePoll(Box::new(
            types::UpdateMessagePoll {
                peer: None,
                msg_id: None,
                top_msg_id: None,
                poll_id,
                poll,
                results,
            },
        ))],
        users: Vec::new(),
        chats: Vec::new(),
        date: 1_700_000_200,
        seq: 1,
    }))
    .to_bytes()
}

#[test]
fn create_poll_and_quiz_encode_rich_entities_and_validate_guards() {
    let sent_polls = Arc::new(Mutex::new(Vec::<(
        types::InputMediaPoll,
        String,
        Option<Vec<enums::MessageEntity>>,
    )>::new()));
    let sent_polls_dc = Arc::clone(&sent_polls);
    let next_msg_id = Arc::new(Mutex::new(100i32));
    let next_msg_id_dc = Arc::clone(&next_msg_id);

    let mut app = SignedIn::new(move |body| {
        if functions::messages::GetHistory::from_bytes(body).is_ok() {
            return Reply::Result(history(&[]));
        }
        if let Ok(req) = functions::messages::SendMedia::from_bytes(body)
            && let enums::InputMedia::Poll(input_poll) = req.media
        {
            sent_polls_dc.lock().expect("lock").push((
                (*input_poll).clone(),
                req.message.clone(),
                req.entities.clone(),
            ));
            let mut id_guard = next_msg_id_dc.lock().expect("lock");
            *id_guard += 1;
            let msg_id = *id_guard;
            let answers = input_poll
                .poll
                .answers
                .iter()
                .enumerate()
                .map(|(i, a)| {
                    let text = match a {
                        enums::PollAnswer::InputPollAnswer(inp) => inp.text.clone(),
                        enums::PollAnswer::PollAnswer(ans) => ans.text.clone(),
                    };
                    enums::PollAnswer::PollAnswer(Box::new(types::PollAnswer {
                        text,
                        option: format!("{i}").into_bytes(),
                        media: None,
                        added_by: None,
                        date: None,
                    }))
                })
                .collect();
            let poll = types::Poll {
                id: i64::from(msg_id) * 10,
                answers,
                ..input_poll.poll
            };
            let results = types::PollResults {
                min: false,
                has_unread_votes: false,
                can_view_stats: false,
                results: None,
                total_voters: Some(0),
                recent_voters: None,
                solution: input_poll.solution,
                solution_entities: input_poll.solution_entities,
                solution_media: None,
            };
            let msg = poll_message(msg_id, true, poll, results);
            let updates = enums::Updates::Updates(Box::new(types::Updates {
                updates: vec![enums::Update::NewMessage(types::UpdateNewMessage {
                    message: msg,
                    pts: msg_id,
                    pts_count: 1,
                })],
                users: vec![user(5, "Me", Some("me")), user(77, "Peer", Some("peer"))],
                chats: Vec::new(),
                date: 1_700_000_200,
                seq: 1,
            }));
            return Reply::Result(updates.to_bytes());
        }
        Reply::Silence
    });

    assert!(app.tick_until(|c| !c.snapshot().history_loading));

    // Guard: secret chat, invalid quiz without correct option, and out-of-range close timer send zero RPCs.
    app.client
        .dispatch(ClientCommand::CreatePoll(Box::new(PollDraft {
            question: "Secret?".into(),
            options: vec!["A".into(), "B".into()],
            ..PollDraft::new(ChatId::Secret(9), None)
        })));
    app.client.tick();
    assert!(app.client.snapshot().status_banner.is_some());
    assert!(sent_polls.lock().expect("lock").is_empty());

    let mut with_media = PollDraft::new(CHAT, None);
    with_media.question = "Which answer?".into();
    with_media.options = vec!["A".into(), " ".into(), "B".into()];
    with_media.option_media = vec![
        None,
        Some(PollMediaDraft {
            file_name: "answer.png".into(),
            mime_type: "image/png".into(),
            bytes: SharedBytes::from(vec![1u8, 2]),
        }),
    ];
    assert_eq!(
        app.client
            .dispatch_with_feedback(ClientCommand::CreatePoll(Box::new(with_media))),
        crangram_client::client::DispatchFeedback::KeepDraft
    );
    assert!(
        app.client
            .snapshot()
            .status_banner
            .as_deref()
            .is_some_and(|msg| msg.contains("answer 2"))
    );

    app.client
        .dispatch(ClientCommand::CreatePoll(Box::new(PollDraft {
            question: "Quiz missing answer".into(),
            options: vec!["A".into(), "B".into()],
            multiple_choice: true,
            quiz: true,
            ..PollDraft::new(CHAT, None)
        })));
    app.client.tick();
    assert!(sent_polls.lock().expect("lock").is_empty());

    app.client
        .dispatch(ClientCommand::CreatePoll(Box::new(PollDraft {
            question: "Bad timer".into(),
            options: vec!["A".into(), "B".into()],
            close_period_secs: Some(1),
            ..PollDraft::new(CHAT, None)
        })));
    app.client.tick();
    assert!(sent_polls.lock().expect("lock").is_empty());

    // Valid public multi-choice poll with rich Markdown, description, timer, shuffle, lock, open suggestions, and hidden results.
    app.client
        .dispatch(ClientCommand::CreatePoll(Box::new(PollDraft {
            question: "**Best** language?".into(),
            description: "Pick with **care**".into(),
            options: vec!["`Rust`".into(), "__WGSL__".into()],
            anonymous: false,
            multiple_choice: true,
            close_period_secs: Some(300),
            shuffle_answers: true,
            revoting_disabled: true,
            open_answers: true,
            hide_results_until_close: true,
            ..PollDraft::new(CHAT, None)
        })));
    assert!(app.tick_until(|c| c.snapshot().active_messages.iter().any(|m| m.id == 101)));

    // Valid single-answer quiz with correct option & rich explanation (multiple_choice & open_answers forced off).
    app.client
        .dispatch(ClientCommand::CreatePoll(Box::new(PollDraft {
            question: "2 + 2?".into(),
            options: vec!["3".into(), "**4**".into()],
            multiple_choice: true,
            quiz: true,
            correct_options: vec![1],
            solution: "See `math`".into(),
            open_answers: true,
            ..PollDraft::new(CHAT, None)
        })));
    assert!(app.tick_until(|c| c.snapshot().active_messages.iter().any(|m| m.id == 102)));

    // Valid multi-correct quiz encodes all selected correct indices, sets multiple_choice = true,
    // and passes server-governed close periods above 30 days without hardcoding a client upper cap.
    app.client
        .dispatch(ClientCommand::CreatePoll(Box::new(PollDraft {
            question: "Prime numbers?".into(),
            options: vec!["2".into(), "4".into(), "5".into()],
            quiz: true,
            correct_options: vec![0, 2],
            close_period_secs: Some(45 * 86_400),
            ..PollDraft::new(CHAT, None)
        })));
    assert!(app.tick_until(|c| c.snapshot().active_messages.iter().any(|m| m.id == 103)));

    let recorded = sent_polls.lock().expect("lock");
    assert_eq!(recorded.len(), 3);
    assert!(recorded[0].0.poll.public_voters);
    assert!(recorded[0].0.poll.multiple_choice);
    assert!(!recorded[0].0.poll.quiz);
    assert_eq!(recorded[0].0.poll.close_period, Some(300));
    assert!(recorded[0].0.poll.shuffle_answers);
    assert!(recorded[0].0.poll.revoting_disabled);
    assert!(recorded[0].0.poll.open_answers);
    assert!(recorded[0].0.poll.hide_results_until_close);
    assert_eq!(recorded[0].1, "Pick with care");
    assert_eq!(recorded[0].2.as_ref().map(Vec::len), Some(1));
    assert_eq!(recorded[0].0.poll.question.text, "Best language?");
    assert_eq!(recorded[0].0.poll.question.entities.len(), 1);
    assert!(matches!(
        recorded[0].0.poll.answers[0],
        enums::PollAnswer::InputPollAnswer(ref a) if a.text.text == "Rust" && a.text.entities.len() == 1
    ));

    assert!(recorded[1].0.poll.quiz);
    assert!(!recorded[1].0.poll.multiple_choice);
    assert!(!recorded[1].0.poll.open_answers);
    assert!(!recorded[1].0.poll.public_voters);
    assert_eq!(recorded[1].0.correct_answers, Some(vec![1]));
    assert_eq!(recorded[1].0.solution.as_deref(), Some("See math"));
    assert_eq!(
        recorded[1].0.solution_entities.as_ref().map(Vec::len),
        Some(1)
    );

    assert!(recorded[2].0.poll.quiz);
    assert!(recorded[2].0.poll.multiple_choice);
    assert_eq!(recorded[2].0.poll.close_period, Some(45 * 86_400));
    assert_eq!(recorded[2].0.correct_answers, Some(vec![0, 2]));

    let snap = app.client.snapshot();
    let msg101 = snap
        .active_messages
        .iter()
        .find(|m| m.id == 101)
        .expect("poll 101");
    let Some(MessageAttachment::Poll {
        question_entities,
        options,
        public_voters,
        revoting_disabled,
        hide_results_until_close,
        ..
    }) = &msg101.attachment
    else {
        panic!("expected poll attachment");
    };
    assert!(*public_voters);
    assert!(*revoting_disabled);
    assert!(*hide_results_until_close);
    assert!(
        question_entities
            .iter()
            .any(|s| s.kind == TextStyleKind::Bold)
    );
    assert!(
        options[0]
            .entities
            .iter()
            .any(|s| s.kind == TextStyleKind::Code)
    );
    assert!(
        options[1]
            .entities
            .iter()
            .any(|s| s.kind == TextStyleKind::Italic)
    );
}

#[test]
fn close_poll_and_refresh_results_preserve_entities_and_handle_errors() {
    let refresh_hashes = Arc::new(Mutex::new(Vec::<i64>::new()));
    let refresh_hashes_dc = Arc::clone(&refresh_hashes);
    let close_attempts = Arc::new(Mutex::new(0usize));
    let close_attempts_dc = Arc::clone(&close_attempts);
    let edited_polls = Arc::new(Mutex::new(Vec::<types::Poll>::new()));
    let edited_polls_dc = Arc::clone(&edited_polls);

    let mut app = SignedIn::new(move |body| {
        if functions::messages::GetHistory::from_bytes(body).is_ok() {
            let own_poll = sample_poll(501, false, true, true, true, 987_654);
            let other_poll = sample_poll(502, false, true, false, false, 111);
            let page = enums::messages::Messages::Messages(Box::new(types::messages::Messages {
                messages: vec![
                    poll_message(20, true, own_poll, sample_results(2, 1, 1, None)),
                    poll_message(21, false, other_poll, sample_results(1, 1, 0, None)),
                ],
                topics: Vec::new(),
                chats: Vec::new(),
                users: vec![user(5, "Me", Some("me")), user(77, "Peer", Some("peer"))],
            }));
            return Reply::Result(page.to_bytes());
        }
        if let Ok(req) = functions::messages::GetPollResults::from_bytes(body) {
            refresh_hashes_dc.lock().expect("lock").push(req.poll_hash);
            let updated = sample_results(5, 4, 1, Some(("Use Rust!", vec![bold_entity(4, 4)])));
            return Reply::Result(poll_update_bytes(501, None, updated));
        }
        if let Ok(req) = functions::messages::EditMessage::from_bytes(body) {
            let mut count = close_attempts_dc.lock().expect("lock");
            *count += 1;
            if *count == 1 {
                return Reply::Error(400, "CHAT_ADMIN_REQUIRED".to_owned());
            }
            if let Some(enums::InputMedia::Poll(input_poll)) = req.media {
                let closed_poll = input_poll.poll.clone();
                edited_polls_dc
                    .lock()
                    .expect("lock")
                    .push(closed_poll.clone());
                let updated = sample_results(5, 4, 1, None);
                return Reply::Result(poll_update_bytes(501, Some(closed_poll), updated));
            }
        }
        Reply::Silence
    });

    assert!(app.tick_until(|c| c.snapshot().active_messages.len() >= 2));

    // Refresh poll results passes poll_hash and applies rich solution update.
    app.client.dispatch(ClientCommand::RefreshPollResults {
        chat: CHAT,
        message_id: 20,
    });
    assert!(app.tick_until(|c| {
        c.snapshot().active_messages.iter().any(|m| {
            m.id == 20
                && matches!(
                    &m.attachment,
                    Some(MessageAttachment::Poll {
                        total_voters: 5,
                        solution: Some(sol),
                        solution_entities,
                        ..
                    }) if sol == "Use Rust!" && !solution_entities.is_empty()
                )
        })
    }));
    assert_eq!(*refresh_hashes.lock().expect("lock"), vec![987_654]);

    // Guard: closing someone else's non-creator poll refuses locally with zero RPCs.
    app.client.dispatch(ClientCommand::ClosePoll {
        chat: CHAT,
        message_id: 21,
    });
    app.client.tick();
    assert_eq!(*close_attempts.lock().expect("lock"), 0);
    assert!(
        app.client
            .snapshot()
            .status_banner
            .as_deref()
            .is_some_and(|b| b.contains("permission"))
    );

    // First close attempt fails via RPC -> poll remains open and error surfaces.
    app.client.dispatch(ClientCommand::ClosePoll {
        chat: CHAT,
        message_id: 20,
    });
    assert!(app.tick_until(|c| {
        c.snapshot()
            .status_banner
            .as_deref()
            .is_some_and(|b| b.contains("CHAT_ADMIN_REQUIRED"))
    }));
    let still_open = app
        .client
        .snapshot()
        .active_messages
        .iter()
        .find(|m| m.id == 20)
        .is_some_and(|m| {
            matches!(
                m.attachment,
                Some(MessageAttachment::Poll { closed: false, .. })
            )
        });
    assert!(still_open);

    // Second close attempt succeeds and preserves poll id, option tokens, and rich entities.
    app.client.dispatch(ClientCommand::ClosePoll {
        chat: CHAT,
        message_id: 20,
    });
    assert!(app.tick_until(|c| {
        c.snapshot().active_messages.iter().any(|m| {
            m.id == 20
                && matches!(
                    m.attachment,
                    Some(MessageAttachment::Poll { closed: true, .. })
                )
        })
    }));
    let edits = edited_polls.lock().expect("lock");
    assert_eq!(edits.len(), 1);
    assert!(edits[0].closed);
    assert_eq!(edits[0].id, 501);
    assert_eq!(edits[0].question.entities.len(), 1);
    assert!(matches!(
        edits[0].answers[0],
        enums::PollAnswer::PollAnswer(ref a) if a.option == b"0" && a.text.entities.len() == 1
    ));
}

#[test]
fn public_poll_voters_filter_paginate_and_refuse_anonymous_polls() {
    let vote_reqs = Arc::new(Mutex::new(Vec::<(Option<Vec<u8>>, Option<String>)>::new()));
    let vote_reqs_dc = Arc::clone(&vote_reqs);
    let fail_page2_once = Arc::new(Mutex::new(true));
    let fail_page2_dc = Arc::clone(&fail_page2_once);

    let mut app = SignedIn::new(move |body| {
        if functions::messages::GetHistory::from_bytes(body).is_ok() {
            let public_poll = sample_poll(601, false, true, false, true, 10);
            let anon_poll = sample_poll(602, false, false, false, true, 11);
            let page = enums::messages::Messages::Messages(Box::new(types::messages::Messages {
                messages: vec![
                    poll_message(30, true, public_poll, sample_results(3, 2, 1, None)),
                    poll_message(31, true, anon_poll, sample_results(2, 1, 1, None)),
                ],
                topics: Vec::new(),
                chats: Vec::new(),
                users: vec![user(5, "Me", Some("me")), user(77, "Peer", Some("peer"))],
            }));
            return Reply::Result(page.to_bytes());
        }
        if let Ok(req) = functions::messages::GetPollVotes::from_bytes(body) {
            vote_reqs_dc
                .lock()
                .expect("lock")
                .push((req.option.clone(), req.offset.clone()));
            if req.option.as_deref() == Some(b"1".as_slice()) {
                let list = types::messages::VotesList {
                    count: 1,
                    votes: vec![enums::MessagePeerVote::MessagePeerVote(
                        types::MessagePeerVote {
                            peer: enums::Peer::User(types::PeerUser { user_id: 202 }),
                            option: b"1".to_vec(),
                            date: 1_700_000_500,
                        },
                    )],
                    chats: Vec::new(),
                    users: vec![user(202, "Bob", Some("bob"))],
                    next_offset: None,
                };
                return Reply::Result(list.to_bytes());
            }
            if req.offset.as_deref() == Some("page-2") {
                let mut fail = fail_page2_dc.lock().expect("lock");
                if *fail {
                    *fail = false;
                    return Reply::Error(500, "TEMP_UNAVAILABLE".to_owned());
                }
                let list = types::messages::VotesList {
                    count: 3,
                    votes: vec![
                        enums::MessagePeerVote::MessagePeerVote(types::MessagePeerVote {
                            peer: enums::Peer::User(types::PeerUser { user_id: 201 }),
                            option: b"0".to_vec(),
                            date: 1_700_000_400,
                        }),
                        enums::MessagePeerVote::MessagePeerVote(types::MessagePeerVote {
                            peer: enums::Peer::User(types::PeerUser { user_id: 203 }),
                            option: b"0".to_vec(),
                            date: 1_700_000_600,
                        }),
                    ],
                    chats: Vec::new(),
                    users: vec![user(201, "Alice", Some("alice")), user(203, "Carol", None)],
                    next_offset: None,
                };
                return Reply::Result(list.to_bytes());
            }
            let list = types::messages::VotesList {
                count: 3,
                votes: vec![
                    enums::MessagePeerVote::MessagePeerVote(types::MessagePeerVote {
                        peer: enums::Peer::User(types::PeerUser { user_id: 201 }),
                        option: b"0".to_vec(),
                        date: 1_700_000_400,
                    }),
                    enums::MessagePeerVote::Multiple(types::MessagePeerVoteMultiple {
                        peer: enums::Peer::User(types::PeerUser { user_id: 202 }),
                        options: vec![b"0".to_vec(), b"1".to_vec()],
                        date: 1_700_000_500,
                    }),
                ],
                chats: Vec::new(),
                users: vec![
                    user(201, "Alice", Some("alice")),
                    user(202, "Bob", Some("bob")),
                ],
                next_offset: Some("page-2".to_owned()),
            };
            return Reply::Result(list.to_bytes());
        }
        Reply::Silence
    });

    assert!(app.tick_until(|c| c.snapshot().active_messages.len() >= 2));

    // Guard: anonymous poll refuses voter inspection with zero RPCs.
    app.client.dispatch(ClientCommand::OpenPollVoters {
        chat: CHAT,
        message_id: 31,
        option: None,
    });
    app.client.tick();
    assert!(app.client.snapshot().poll_voters.is_none());
    assert!(vote_reqs.lock().expect("lock").is_empty());

    // Public poll page 1 loads Alice + Bob (multi-option labels).
    app.client.dispatch(ClientCommand::OpenPollVoters {
        chat: CHAT,
        message_id: 30,
        option: None,
    });
    assert!(app.tick_until(|c| {
        c.snapshot()
            .poll_voters
            .as_ref()
            .is_some_and(|v| !v.loading && v.voters.len() == 2)
    }));
    {
        let st = app.client.snapshot().poll_voters.expect("voters");
        assert_eq!(st.total_count, 3);
        assert_eq!(st.next_offset.as_deref(), Some("page-2"));
        assert_eq!(st.voters[0].name, "Alice");
        assert_eq!(st.voters[0].username.as_deref(), Some("alice"));
        assert_eq!(st.voters[1].option_labels, vec!["Rust", "WGSL"]);
    }

    // Page 2 fails once -> keeps page 1 voters and exposes error.
    app.client.dispatch(ClientCommand::LoadMorePollVoters);
    assert!(app.tick_until(|c| {
        c.snapshot()
            .poll_voters
            .as_ref()
            .is_some_and(|v| !v.loading && v.error.is_some())
    }));
    assert_eq!(
        app.client
            .snapshot()
            .poll_voters
            .as_ref()
            .expect("voters")
            .voters
            .len(),
        2
    );

    // Retry page 2 appends Carol and deduplicates Alice.
    app.client.dispatch(ClientCommand::LoadMorePollVoters);
    assert!(app.tick_until(|c| {
        c.snapshot()
            .poll_voters
            .as_ref()
            .is_some_and(|v| !v.loading && v.voters.len() == 3)
    }));
    let snap = app.client.snapshot();
    let names: Vec<_> = snap
        .poll_voters
        .as_ref()
        .expect("voters")
        .voters
        .iter()
        .map(|v| v.name.as_str())
        .collect();
    assert_eq!(names, vec!["Alice", "Bob", "Carol"]);

    // Filter to option "1" replaces voter list cleanly.
    app.client.dispatch(ClientCommand::OpenPollVoters {
        chat: CHAT,
        message_id: 30,
        option: Some(b"1".to_vec()),
    });
    assert!(app.tick_until(|c| {
        c.snapshot()
            .poll_voters
            .as_ref()
            .is_some_and(|v| !v.loading && v.selected_option.as_deref() == Some(b"1".as_slice()))
    }));
    assert_eq!(
        app.client
            .snapshot()
            .poll_voters
            .as_ref()
            .expect("voters")
            .voters
            .len(),
        1
    );

    app.client.dispatch(ClientCommand::ClosePollVoters);
    app.client.tick();
    assert!(app.client.snapshot().poll_voters.is_none());
}

fn discussion_channel_chat(id: i64, title: &str, kind: u32) -> enums::Chat {
    let mut wire = TlWriter::new();
    wire.write_u32(types::Channel::CONSTRUCTOR_ID);
    wire.write_u32(1 << 13 | kind);
    wire.write_u32(0);
    wire.write_i64(id);
    wire.write_i64(123);
    wire.write_str(title);
    types::ChatPhotoEmpty.serialize_boxed(&mut wire);
    wire.write_i32(1);
    enums::Chat::from_bytes(wire.as_slice()).expect("channel chat")
}

fn plain_text_message(peer: enums::Peer, id: i32, text: &str) -> enums::Message {
    enums::Message::Message(Box::new(types::Message {
        out: true,
        mentioned: false,
        media_unread: false,
        silent: false,
        post: false,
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
        from_id: Some(enums::Peer::User(types::PeerUser { user_id: 5 })),
        from_boosts_applied: None,
        from_rank: None,
        peer_id: peer,
        saved_peer_id: None,
        fwd_from: None,
        via_bot_id: None,
        via_business_bot_id: None,
        reply_to: None,
        date: 1_700_000_100 + id,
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
        factcheck: None,
        report_delivery_until_date: None,
        paid_message_stars: None,
        suggested_post: None,
        schedule_repeat_period: None,
        summary_from_language: None,
        guestchat_via_from: None,
        rich_message: None,
    }))
}

#[test]
fn poll_actions_reject_other_chat_discussion_ids_and_non_poll_targets() {
    const CHANNEL_ID: i64 = 800;
    const GROUP_ID: i64 = 801;
    let group_chat = ChatId::Channel(GROUP_ID);
    let votes_sent = Arc::new(Mutex::new(Vec::<i32>::new()));
    let closes_sent = Arc::new(Mutex::new(Vec::<i32>::new()));
    let refreshes_sent = Arc::new(Mutex::new(Vec::<i32>::new()));
    let votes_dc = Arc::clone(&votes_sent);
    let closes_dc = Arc::clone(&closes_sent);
    let refreshes_dc = Arc::clone(&refreshes_sent);

    let channel_chats = vec![
        discussion_channel_chat(CHANNEL_ID, "News", 1 << 5),
        discussion_channel_chat(GROUP_ID, "Comments", 1 << 8),
    ];

    let mut app = SignedIn::new(move |body| {
        if let Ok(req) = functions::messages::GetHistory::from_bytes(body) {
            if matches!(req.peer, enums::InputPeer::Channel(_)) {
                let mut post = plain_text_message(
                    enums::Peer::Channel(types::PeerChannel {
                        channel_id: CHANNEL_ID,
                    }),
                    9,
                    "Channel post",
                );
                if let enums::Message::Message(inner) = &mut post {
                    inner.post = true;
                    inner.replies = Some(types::MessageReplies {
                        comments: true,
                        channel_id: Some(GROUP_ID),
                        replies: 2,
                        replies_pts: 1,
                        recent_repliers: None,
                        max_id: None,
                        read_max_id: None,
                    });
                }
                return Reply::Result(
                    types::messages::ChannelMessages {
                        inexact: false,
                        pts: 1,
                        count: 1,
                        offset_id_offset: None,
                        messages: vec![post],
                        topics: Vec::new(),
                        chats: channel_chats.clone(),
                        users: Vec::new(),
                    }
                    .to_bytes(),
                );
            }
            return Reply::Result(
                types::messages::Messages {
                    messages: vec![plain_text_message(
                        enums::Peer::User(types::PeerUser { user_id: 77 }),
                        50,
                        "Plain message sharing numeric id 50",
                    )],
                    topics: Vec::new(),
                    chats: channel_chats.clone(),
                    users: Vec::new(),
                }
                .to_bytes(),
            );
        }
        if functions::messages::GetDiscussionMessage::from_bytes(body).is_ok() {
            return Reply::Result(
                types::messages::DiscussionMessage {
                    messages: vec![plain_text_message(
                        enums::Peer::Channel(types::PeerChannel {
                            channel_id: GROUP_ID,
                        }),
                        32,
                        "Discussion root",
                    )],
                    max_id: None,
                    read_inbox_max_id: None,
                    read_outbox_max_id: None,
                    unread_count: 0,
                    chats: channel_chats.clone(),
                    users: Vec::new(),
                }
                .to_bytes(),
            );
        }
        if functions::messages::GetReplies::from_bytes(body).is_ok() {
            let mut p50 = poll_message(
                50,
                true,
                sample_poll(5050, false, true, false, true, 500),
                sample_results(2, 1, 1, None),
            );
            let mut p99 = poll_message(
                99,
                true,
                sample_poll(5099, false, true, false, true, 990),
                sample_results(2, 1, 1, None),
            );
            for msg in [&mut p50, &mut p99] {
                if let enums::Message::Message(inner) = msg {
                    inner.peer_id = enums::Peer::Channel(types::PeerChannel {
                        channel_id: GROUP_ID,
                    });
                }
            }
            return Reply::Result(
                types::messages::ChannelMessages {
                    inexact: false,
                    pts: 1,
                    count: 2,
                    offset_id_offset: None,
                    messages: vec![p99, p50],
                    topics: Vec::new(),
                    chats: channel_chats.clone(),
                    users: Vec::new(),
                }
                .to_bytes(),
            );
        }
        if let Ok(req) = functions::messages::GetPollVotes::from_bytes(body) {
            votes_dc.lock().expect("lock").push(req.id);
            return Reply::Result(
                types::messages::VotesList {
                    count: 0,
                    votes: Vec::new(),
                    chats: Vec::new(),
                    users: Vec::new(),
                    next_offset: None,
                }
                .to_bytes(),
            );
        }
        if let Ok(req) = functions::messages::EditMessage::from_bytes(body) {
            closes_dc.lock().expect("lock").push(req.id);
            return Reply::Silence;
        }
        if let Ok(req) = functions::messages::GetPollResults::from_bytes(body) {
            refreshes_dc.lock().expect("lock").push(req.msg_id);
            return Reply::Silence;
        }
        Reply::Silence
    });

    assert!(app.tick_until(|c| c.snapshot().active_messages.len() == 1));
    app.client
        .dispatch(ClientCommand::OpenChat(Some(ChatId::Channel(CHANNEL_ID))));
    assert!(app.tick_until(|c| {
        c.snapshot().active_chat == Some(ChatId::Channel(CHANNEL_ID))
            && c.snapshot().active_messages.len() == 1
    }));
    app.client.dispatch(ClientCommand::Discussion(
        DiscussionTarget {
            channel_id: CHANNEL_ID,
            post_id: Some(9),
        },
        DiscussionAction::Open,
    ));
    assert!(app.tick_until(|c| {
        c.snapshot()
            .discussion
            .as_ref()
            .is_some_and(|d| d.messages.len() == 2)
    }));

    // Wrong chat (CHAT) targeting id 99 (exists only in GROUP's active discussion)
    // and id 50 (plain non-poll in CHAT, poll in GROUP's active discussion) must all be rejected.
    for msg_id in [99, 50] {
        app.client.dispatch(ClientCommand::OpenPollVoters {
            chat: CHAT,
            message_id: msg_id,
            option: None,
        });
        app.client.dispatch(ClientCommand::ClosePoll {
            chat: CHAT,
            message_id: msg_id,
        });
        app.client.dispatch(ClientCommand::RefreshPollResults {
            chat: CHAT,
            message_id: msg_id,
        });
    }
    for _ in 0..4 {
        app.client.tick();
    }
    assert!(app.client.snapshot().poll_voters.is_none());
    assert!(votes_sent.lock().expect("lock").is_empty());
    assert!(closes_sent.lock().expect("lock").is_empty());
    assert!(refreshes_sent.lock().expect("lock").is_empty());

    // Targeting the matching discussion group chat itself still resolves and dispatches.
    app.client.dispatch(ClientCommand::RefreshPollResults {
        chat: group_chat,
        message_id: 99,
    });
    app.client.dispatch(ClientCommand::OpenPollVoters {
        chat: group_chat,
        message_id: 99,
        option: None,
    });
    assert!(app.tick_until(|c| {
        c.snapshot()
            .poll_voters
            .as_ref()
            .is_some_and(|v| !v.loading)
    }));
    assert_eq!(*refreshes_sent.lock().expect("lock"), vec![99]);
    assert_eq!(*votes_sent.lock().expect("lock"), vec![99]);
}

#[test]
fn poll_media_uploads_question_answer_and_solution_attachments_and_decodes_incoming() {
    let uploaded_media_count = Arc::new(Mutex::new(0usize));
    let sent_poll = Arc::new(Mutex::new(None::<types::InputMediaPoll>));

    let uploaded_log = Arc::clone(&uploaded_media_count);
    let sent_log = Arc::clone(&sent_poll);

    let mut app = SignedIn::new(move |body| {
        if functions::messages::GetHistory::from_bytes(body).is_ok() {
            return Reply::Result(history(&[]));
        }
        if functions::upload::SaveFilePart::from_bytes(body).is_ok() {
            return Reply::Result(true.to_bytes());
        }
        if let Ok(req) = functions::messages::UploadMedia::from_bytes(body) {
            let idx = {
                let mut count = uploaded_log.lock().expect("lock");
                *count += 1;
                *count as i64
            };
            let reply_media = match req.media {
                enums::InputMedia::UploadedPhoto(_) => {
                    enums::MessageMedia::Photo(types::MessageMediaPhoto {
                        spoiler: false,
                        live_photo: false,
                        photo: Some(enums::Photo::Photo(Box::new(types::Photo {
                            has_stickers: false,
                            id: 9_000 + idx,
                            access_hash: 777 + idx,
                            file_reference: vec![1, 2, 3],
                            date: 1_770_000_000,
                            sizes: vec![enums::PhotoSize::PhotoSize(Box::new(types::PhotoSize {
                                r#type: "m".into(),
                                w: 320,
                                h: 240,
                                size: 4_096,
                            }))],
                            video_sizes: None,
                            dc_id: 2,
                        }))),
                        ttl_seconds: None,
                        video: None,
                    })
                }
                enums::InputMedia::UploadedDocument(doc) => {
                    assert!(doc.attributes.iter().any(|attribute| matches!(attribute,
                        enums::DocumentAttribute::Video(video) if video.duration > 0.0 && video.w == 64 && video.h == 64
                    )));
                    enums::MessageMedia::Document(Box::new(types::MessageMediaDocument {
                        nopremium: false,
                        spoiler: false,
                        video: doc.mime_type.starts_with("video/"),
                        round: false,
                        voice: false,
                        document: Some(enums::Document::Document(Box::new(types::Document {
                            id: 8_000 + idx,
                            access_hash: 555 + idx,
                            file_reference: vec![4, 5, 6],
                            date: 1_770_000_000,
                            mime_type: doc.mime_type,
                            size: 128,
                            thumbs: None,
                            video_thumbs: None,
                            dc_id: 2,
                            attributes: doc.attributes,
                        }))),
                        alt_documents: None,
                        video_cover: None,
                        video_timestamp: None,
                        ttl_seconds: None,
                    }))
                }
                other => panic!("unexpected uploadMedia payload: {other:?}"),
            };
            return Reply::Result(reply_media.to_bytes());
        }
        if let Ok(req) = functions::messages::SendMedia::from_bytes(body)
            && let enums::InputMedia::Poll(poll_media) = req.media
        {
            *sent_log.lock().expect("lock") = Some((*poll_media).clone());

            let answer_photo = enums::MessageMedia::Photo(types::MessageMediaPhoto {
                spoiler: false,
                live_photo: false,
                photo: Some(enums::Photo::Photo(Box::new(types::Photo {
                    has_stickers: false,
                    id: 9_001,
                    access_hash: 778,
                    file_reference: vec![1, 2, 3],
                    date: 1_770_000_000,
                    sizes: vec![enums::PhotoSize::PhotoSize(Box::new(types::PhotoSize {
                        r#type: "m".into(),
                        w: 640,
                        h: 480,
                        size: 4_096,
                    }))],
                    video_sizes: None,
                    dc_id: 2,
                }))),
                ttl_seconds: None,
                video: None,
            });
            let answer_doc = enums::MessageMedia::Document(Box::new(types::MessageMediaDocument {
                nopremium: false,
                spoiler: false,
                video: true,
                round: false,
                voice: false,
                document: Some(enums::Document::Document(Box::new(types::Document {
                    id: 8_002,
                    access_hash: 557,
                    file_reference: vec![4, 5, 6],
                    date: 1_770_000_000,
                    mime_type: "video/mp4".into(),
                    size: 128,
                    thumbs: None,
                    video_thumbs: None,
                    dc_id: 2,
                    attributes: vec![
                        enums::DocumentAttribute::Filename(types::DocumentAttributeFilename {
                            file_name: "option-clip.mp4".into(),
                        }),
                        enums::DocumentAttribute::Video(Box::new(types::DocumentAttributeVideo {
                            round_message: false,
                            supports_streaming: true,
                            nosound: false,
                            duration: 3.0,
                            w: 320,
                            h: 240,
                            preload_prefix_size: None,
                            video_start_ts: None,
                            video_codec: None,
                        })),
                    ],
                }))),
                alt_documents: None,
                video_cover: None,
                video_timestamp: None,
                ttl_seconds: None,
            }));

            let echoed_answers = poll_media
                .poll
                .answers
                .iter()
                .enumerate()
                .map(|(i, ans)| {
                    let text = match ans {
                        enums::PollAnswer::InputPollAnswer(a) => a.text.clone(),
                        enums::PollAnswer::PollAnswer(a) => a.text.clone(),
                    };
                    enums::PollAnswer::PollAnswer(Box::new(types::PollAnswer {
                        text,
                        option: vec![b'0' + i as u8],
                        media: (i == 0).then(|| answer_doc.clone()),
                        added_by: None,
                        date: None,
                    }))
                })
                .collect();
            let echoed_poll = types::Poll {
                id: 88_888,
                answers: echoed_answers,
                ..poll_media.poll
            };
            let results = types::PollResults {
                min: false,
                has_unread_votes: false,
                can_view_stats: false,
                results: None,
                total_voters: Some(0),
                recent_voters: None,
                solution: poll_media.solution,
                solution_entities: poll_media.solution_entities,
                solution_media: Some(Box::new(answer_photo.clone())),
            };
            let mut msg = poll_message(250, true, echoed_poll, results);
            if let enums::Message::Message(ref mut m) = msg
                && let Some(enums::MessageMedia::Poll(ref mut p)) = m.media
            {
                p.attached_media = Some(Box::new(answer_photo));
            }
            let updates = enums::Updates::Updates(Box::new(types::Updates {
                updates: vec![enums::Update::NewMessage(types::UpdateNewMessage {
                    message: msg,
                    pts: 10,
                    pts_count: 1,
                })],
                users: vec![],
                chats: vec![],
                date: 1_770_000_050,
                seq: 1,
            }));
            return Reply::Result(updates.to_bytes());
        }
        Reply::Silence
    });

    assert!(app.tick_until(|c| !c.snapshot().history_loading));

    app.client
        .dispatch(ClientCommand::CreatePoll(Box::new(PollDraft {
            question: "Identify this diagram".into(),
            options: vec!["Clip A".into(), "Option B".into()],
            quiz: true,
            correct_options: vec![0],
            solution: "Clip A matches the chart.".into(),
            question_media: Some(PollMediaDraft {
                file_name: "diagram.png".into(),
                mime_type: "image/png".into(),
                bytes: SharedBytes::from(vec![0x89, b'P', b'N', b'G', 1, 2, 3, 4]),
            }),
            option_media: vec![
                Some(PollMediaDraft {
                    file_name: "option-clip.mp4".into(),
                    mime_type: "video/mp4".into(),
                    bytes: {
                        let frames = [0, 500, 1000].map(|ms| {
                            crangram_client::CapturedRgbaFrame::new(
                                64,
                                64,
                                vec![(ms / 10) as u8; 64 * 64 * 4],
                                ms,
                            )
                            .expect("frame")
                        });
                        SharedBytes::from(
                            crangram_client::recompress_rgba_video(
                                &frames,
                                crangram_client::MediaQuality::Original,
                            )
                            .expect("encode poll video"),
                        )
                    },
                }),
                None,
            ],
            solution_media: Some(PollMediaDraft {
                file_name: "answer.jpg".into(),
                mime_type: "image/jpeg".into(),
                bytes: SharedBytes::from(vec![0xFF, 0xD8, 0xFF, 0xD9]),
            }),
            ..PollDraft::new(CHAT, None)
        })));

    assert!(
        app.tick_until(|c| c.snapshot().active_messages.iter().any(|m| m.id == 250)),
        "expected poll with media to upload and send"
    );

    assert_eq!(*uploaded_media_count.lock().expect("lock"), 3);
    let sent = sent_poll
        .lock()
        .expect("lock")
        .clone()
        .expect("recorded InputMediaPoll");
    assert!(matches!(
        sent.attached_media.as_deref(),
        Some(enums::InputMedia::Photo(_))
    ));
    assert!(matches!(
        sent.solution_media.as_deref(),
        Some(enums::InputMedia::Photo(_))
    ));
    assert_eq!(sent.poll.answers.len(), 2);
    match &sent.poll.answers[0] {
        enums::PollAnswer::InputPollAnswer(a) => {
            assert!(matches!(a.media, Some(enums::InputMedia::Document(_))));
        }
        _ => panic!("expected InputPollAnswer"),
    }
    match &sent.poll.answers[1] {
        enums::PollAnswer::InputPollAnswer(a) => assert!(a.media.is_none()),
        _ => panic!("expected InputPollAnswer"),
    }

    let snap = app.client.snapshot();
    let msg = snap
        .active_messages
        .iter()
        .find(|m| m.id == 250)
        .expect("echoed poll message");
    let Some(MessageAttachment::Poll {
        attached_media,
        options,
        solution_media,
        ..
    }) = &msg.attachment
    else {
        panic!("expected MessageAttachment::Poll");
    };
    assert_eq!(
        attached_media.as_ref().map(|m| m.kind_label.as_str()),
        Some("Photo")
    );
    assert_eq!(
        options[0]
            .media
            .as_ref()
            .and_then(|m| m.file_name.as_deref()),
        Some("option-clip.mp4")
    );
    assert!(options[1].media.is_none());
    assert_eq!(
        solution_media.as_ref().map(|m| m.kind_label.as_str()),
        Some("Photo")
    );
}

#[test]
fn add_poll_answer_sends_input_poll_answer_and_guards_locked_polls() {
    let seen_added = Arc::new(Mutex::new(Vec::<(i32, String)>::new()));
    let added_slot = Arc::clone(&seen_added);

    let mut open_poll = sample_poll(9901, false, false, false, true, 77);
    open_poll.open_answers = true;
    let locked_poll = sample_poll(9902, false, false, false, true, 88);

    let mut app = SignedIn::new(move |body| {
        if functions::messages::GetHistory::from_bytes(body).is_ok() {
            let open_media = enums::MessageMedia::Poll(Box::new(types::MessageMediaPoll {
                poll: open_poll.clone(),
                results: Box::new(sample_results(0, 0, 0, None)),
                attached_media: None,
            }));
            let locked_media = enums::MessageMedia::Poll(Box::new(types::MessageMediaPoll {
                poll: locked_poll.clone(),
                results: Box::new(sample_results(0, 0, 0, None)),
                attached_media: None,
            }));
            return Reply::Result(history(&[(301, open_media), (302, locked_media)]));
        }
        if let Ok(req) = functions::messages::AddPollAnswer::from_bytes(body) {
            let added_text = match req.answer {
                enums::PollAnswer::InputPollAnswer(ans) => ans.text.text,
                enums::PollAnswer::PollAnswer(ans) => ans.text.text,
            };
            added_slot
                .lock()
                .expect("lock")
                .push((req.msg_id, added_text.clone()));
            let mut updated = open_poll.clone();
            updated
                .answers
                .push(enums::PollAnswer::PollAnswer(Box::new(types::PollAnswer {
                    text: types::TextWithEntities {
                        text: added_text,
                        entities: vec![],
                    },
                    option: b"2".to_vec(),
                    media: None,
                    added_by: None,
                    date: None,
                })));
            return Reply::Result(poll_update_bytes(
                updated.id,
                Some(updated),
                sample_results(0, 0, 0, None),
            ));
        }
        Reply::Silence
    });

    assert!(app.tick_until(|c| !c.snapshot().history_loading));
    app.client.dispatch(ClientCommand::OpenChat(Some(CHAT)));
    assert!(app.tick_until(|c| c.snapshot().active_messages.len() == 2));

    // Locked poll (open_answers = false) rejects new choices locally with zero RPCs.
    app.client.dispatch(ClientCommand::AddPollAnswer {
        chat: CHAT,
        message_id: 302,
        text: "Rejected choice".into(),
    });
    app.client.tick();
    assert!(seen_added.lock().expect("lock").is_empty());

    // Open-answers poll sends messages.addPollAnswer and appends the returned option.
    app.client.dispatch(ClientCommand::AddPollAnswer {
        chat: CHAT,
        message_id: 301,
        text: "Go **Rust**".into(),
    });
    assert!(app.tick_until(|c| {
        c.snapshot()
            .active_messages
            .iter()
            .find(|m| m.id == 301)
            .is_some_and(|m| {
                matches!(
                    &m.attachment,
                    Some(MessageAttachment::Poll { options, .. }) if options.len() == 3
                )
            })
    }));
    let calls = seen_added.lock().expect("lock");
    assert_eq!(calls.as_slice(), &[(301, "Go Rust".to_owned())]);
}
