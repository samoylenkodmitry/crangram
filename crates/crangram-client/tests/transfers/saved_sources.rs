//! Offline Saved Messages contract against a scripted Telegram data center.
use crangram_client::{ChatId, ClientCommand, SavedAction, SavedBrowser, SearchPhase};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{enums, functions::messages, types},
};

use super::{
    member_directory::user,
    support::{CHAT, Reply, SignedIn, history, photo},
};

const ME: ChatId = ChatId::User(5);
const SOURCE: ChatId = ChatId::User(71);
const DATE: i32 = 1_750_000_000;

fn peer(user_id: i64) -> enums::Peer {
    enums::Peer::User(types::PeerUser { user_id })
}

fn message(id: i32, origin: i64) -> enums::Message {
    let body = history(&[(id, photo(id, 512))]);
    let mut page = types::messages::Messages::from_bytes(&body).expect("sample");
    let mut msg = page.messages.remove(0);
    if let enums::Message::Message(m) = &mut msg {
        m.peer_id = peer(5);
        m.saved_peer_id = Some(peer(origin));
        m.date = DATE + id;
        m.message = format!("Plan {id}");
    }
    msg
}

fn sources(rows: &[(i64, i32)], count: i32) -> Reply {
    Reply::Result(
        types::messages::SavedDialogsSlice {
            count,
            dialogs: rows
                .iter()
                .map(|&(uid, id)| {
                    enums::SavedDialog::SavedDialog(types::SavedDialog {
                        pinned: false,
                        peer: peer(uid),
                        top_message: id,
                    })
                })
                .collect(),
            messages: rows.iter().map(|&(uid, id)| message(id, uid)).collect(),
            users: vec![user(71)],
            chats: vec![],
        }
        .to_bytes(),
    )
}

fn page(rows: &[(i64, i32)], count: i32) -> Reply {
    Reply::Result(
        types::messages::MessagesSlice {
            inexact: false,
            count,
            next_rate: None,
            offset_id_offset: None,
            search_flood: None,
            messages: rows.iter().map(|&(uid, id)| message(id, uid)).collect(),
            chats: vec![],
            users: vec![],
            topics: vec![],
        }
        .to_bytes(),
    )
}

fn source_peer(peer: &enums::InputPeer) {
    assert!(matches!(peer,enums::InputPeer::User(u) if u.user_id==71 && u.access_hash==971));
}

fn send(app: &mut SignedIn, action: SavedAction) -> &SavedBrowser {
    app.client.dispatch(ClientCommand::Saved(action));
    app.client.tick();
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .saved_browser
            .as_ref()
            .is_some_and(|s| s.phase != SearchPhase::Loading)
    }));
    app.client
        .snapshot_ref()
        .saved_browser
        .as_ref()
        .expect("browser")
}

fn open(app: &mut SignedIn) -> &SavedBrowser {
    app.client.dispatch(ClientCommand::OpenChat(Some(ME)));
    send(app, SavedAction::Browse)
}

#[test]
fn source_pages_keep_offsets_and_history_jumps_only_to_the_accounts_own_copy() {
    let mut app = SignedIn::new(move |wire| {
        if let Ok(r) = messages::GetSavedDialogs::from_bytes(wire) {
            assert!(r.parent_peer.is_none());
            if r.offset_id == 0 {
                assert!(!r.exclude_pinned);
                assert!(matches!(r.offset_peer, enums::InputPeer::Empty(_)));
                return sources(&[(71, 80)], 2);
            }
            source_peer(&r.offset_peer);
            assert!(r.exclude_pinned);
            assert_eq!((r.offset_id, r.offset_date), (80, DATE + 80));
            return sources(&[(71, 80), (5, 30)], 2);
        }
        if let Ok(r) = messages::GetSavedHistory::from_bytes(wire) {
            assert!(r.parent_peer.is_none());
            if matches!(r.peer, enums::InputPeer::Self_(_)) {
                return page(&[(5, 30)], 1);
            }
            source_peer(&r.peer);
            return match r.offset_id {
                0 => page(&[(71, 80), (5, 76)], 2),
                80 => page(&[(71, 80), (71, 63)], 2),
                _ => panic!("bad history cursor"),
            };
        }
        if let Ok(r) = messages::GetHistory::from_bytes(wire)
            && r.offset_id == 64
        {
            assert!(matches!(r.peer, enums::InputPeer::Self_(_)));
            return page(&[(71, 63)], 1);
        }
        Reply::Silence
    });
    app.client
        .dispatch(ClientCommand::Saved(SavedAction::Browse));
    app.client.tick();
    assert!(app.client.snapshot_ref().saved_browser.is_none());
    let b = open(&mut app);
    assert_eq!(b.sources[0].name, "Editor");
    assert_eq!(b.next.expect("offset").id, 80);
    let b = send(&mut app, SavedAction::More);
    assert_eq!(b.sources.len(), 2);
    assert!(b.next.is_none());
    assert_eq!(b.sources[1].name, "My Notes");
    let notes = send(&mut app, SavedAction::Select(ME))
        .history
        .as_ref()
        .expect("notes");
    assert_eq!(notes.rows[0].message_id, 30);
    assert!(send(&mut app, SavedAction::Back).history.is_none());
    let first = send(&mut app, SavedAction::Select(SOURCE))
        .history
        .as_ref()
        .expect("history");
    assert_eq!(first.rows.len(), 1);
    assert_eq!(first.next.expect("cursor").get(), 80);
    let all = send(&mut app, SavedAction::More)
        .history
        .as_ref()
        .expect("history");
    assert_eq!(
        all.rows.iter().map(|r| r.message_id).collect::<Vec<_>>(),
        [80, 63]
    );
    assert!(all.next.is_none());
    app.client
        .dispatch(ClientCommand::Saved(SavedAction::Jump(76)));
    app.client.tick();
    assert!(app.client.snapshot_ref().saved_browser.is_some());
    app.client
        .dispatch(ClientCommand::Saved(SavedAction::Jump(63)));
    assert!(app.tick_until(|c| c.snapshot_ref().jump_target_message_id == Some(63)));
    assert!(app.client.snapshot_ref().saved_browser.is_none());
    assert_eq!(app.client.snapshot_ref().active_chat, Some(ME));
}

#[test]
fn source_pins_wait_for_confirmation_and_leave_the_regular_dialog_alone() {
    let mut pins = 0;
    let mut app = SignedIn::new(move |wire| {
        assert!(messages::ToggleDialogPin::from_bytes(wire).is_err());
        if messages::GetSavedDialogs::from_bytes(wire).is_ok() {
            return sources(&[(5, 99), (71, 60)], 2);
        }
        if let Ok(r) = messages::ToggleSavedDialogPin::from_bytes(wire) {
            let enums::InputDialogPeer::InputDialogPeer(p) = r.peer else {
                panic!("source")
            };
            source_peer(&p.peer);
            pins += 1;
            assert_eq!(r.pinned, pins < 3);
            return Reply::Result((pins > 1).to_bytes());
        }
        Reply::Silence
    });
    open(&mut app);
    let pin = SavedAction::Pin {
        peer: SOURCE,
        pinned: true,
    };
    app.client.dispatch(ClientCommand::Saved(pin.clone()));
    let rejected = send(&mut app, pin.clone());
    assert!(rejected.pin_failed);
    assert!(!rejected.sources[1].pinned);
    let confirmed = send(&mut app, pin);
    assert_eq!(confirmed.sources[0].peer, SOURCE);
    assert!(confirmed.sources[0].pinned);
    assert!(!confirmed.pin_failed);
    let unpinned = send(
        &mut app,
        SavedAction::Pin {
            peer: SOURCE,
            pinned: false,
        },
    );
    assert_eq!(unpinned.sources[1].peer, SOURCE);
    assert!(!unpinned.sources[1].pinned);
    app.client.dispatch(ClientCommand::OpenChat(Some(CHAT)));
    app.client.tick();
    assert!(app.client.snapshot_ref().saved_browser.is_none());
}

#[test]
fn failed_pages_retry_in_place_and_back_cancels_unanswered_history() {
    let mut first = true;
    let mut app = SignedIn::new(move |wire| {
        if messages::GetSavedDialogs::from_bytes(wire).is_ok() {
            if first {
                first = false;
                return Reply::Error(400, "REQUEST_FAILED".into());
            }
            return sources(&[(71, 20)], 1);
        }
        Reply::Silence
    });
    assert_eq!(open(&mut app).phase, SearchPhase::Failed);
    assert_eq!(send(&mut app, SavedAction::More).sources.len(), 1);
    app.client
        .dispatch(ClientCommand::Saved(SavedAction::Select(SOURCE)));
    app.client.tick();
    let list = send(&mut app, SavedAction::Back);
    assert_eq!(list.phase, SearchPhase::Ready);
    assert!(list.history.is_none());
    assert_eq!(list.sources.len(), 1);
    app.client
        .dispatch(ClientCommand::Saved(SavedAction::Close));
    app.client.tick();
    assert!(app.client.snapshot_ref().saved_browser.is_none());
}

#[test]
fn tag_search_keeps_the_custom_emoji_and_self_peer_across_pages() {
    use crangram_client::SavedReaction;
    let mut app = SignedIn::new(move |wire| {
        if messages::GetSavedDialogs::from_bytes(wire).is_ok() {
            return sources(&[(71, 80)], 1);
        }
        if let Ok(r) = messages::GetSavedReactionTags::from_bytes(wire) {
            assert!(r.peer.is_none());
            return Reply::Result(
                types::messages::SavedReactionTags {
                    tags: vec![
                        types::SavedReactionTag {
                            reaction: enums::Reaction::Emoji(types::ReactionEmoji {
                                emoticon: "⭐".into(),
                            }),
                            title: None,
                            count: 1,
                        },
                        types::SavedReactionTag {
                            reaction: enums::Reaction::CustomEmoji(types::ReactionCustomEmoji {
                                document_id: 987,
                            }),
                            title: Some("Reading".into()),
                            count: 2,
                        },
                    ],
                    hash: 1,
                }
                .to_bytes(),
            );
        }
        if let Ok(r) = messages::Search::from_bytes(wire)
            && let Some(tags) = r.saved_reaction
        {
            assert!(matches!(r.peer, enums::InputPeer::Self_(_)));
            assert!(r.saved_peer_id.is_none() && r.q.is_empty());
            assert_eq!(tags.len(), 1);
            return match &tags[0] {
                enums::Reaction::CustomEmoji(e) => {
                    assert_eq!(e.document_id, 987);
                    match r.offset_id {
                        0 => page(&[(71, 80)], 2),
                        80 => page(&[(5, 42)], 2),
                        _ => panic!("bad page"),
                    }
                }
                enums::Reaction::Emoji(e) => {
                    assert_eq!(e.emoticon, "⭐");
                    assert_eq!(r.offset_id, 0);
                    page(&[(71, 73)], 1)
                }
                _ => panic!("unexpected tag"),
            };
        }
        Reply::Silence
    });
    open(&mut app);
    let tags = send(&mut app, SavedAction::Tags)
        .tags
        .as_ref()
        .expect("tags");
    assert_eq!(tags.len(), 2);
    assert_eq!(tags[1].title.as_deref(), Some("Reading"));
    assert_eq!(tags[1].count, 2);
    assert!(
        send(&mut app, SavedAction::ViewTag(SavedReaction::Custom(1)))
            .history
            .is_none()
    );
    let action = SavedAction::ViewTag(SavedReaction::Custom(987));
    let first = send(&mut app, action).history.as_ref().expect("results");
    assert_eq!(first.rows.len(), 1);
    let second = send(&mut app, SavedAction::More)
        .history
        .as_ref()
        .expect("results");
    assert_eq!(second.rows[1].message_id, 42);
    assert!(second.next.is_none());
    let b = send(&mut app, SavedAction::Back);
    assert!(b.tags.is_some() && b.history.is_none());
    let normal = send(
        &mut app,
        SavedAction::ViewTag(SavedReaction::Emoji("⭐".into())),
    );
    assert_eq!(
        normal.history.as_ref().expect("rows").rows[0].message_id,
        73
    );
    send(&mut app, SavedAction::Back);
    let b = send(&mut app, SavedAction::Back);
    assert!(b.tags.is_none() && b.history.is_none());
    assert_eq!(b.sources.len(), 1);
}

fn custom() -> enums::Reaction {
    enums::Reaction::CustomEmoji(types::ReactionCustomEmoji { document_id: 987 })
}

fn star() -> enums::Reaction {
    enums::Reaction::Emoji(types::ReactionEmoji {
        emoticon: "⭐".into(),
    })
}

fn tagged(with_star: bool) -> types::MessageReactions {
    let mut results = vec![types::ReactionCount {
        reaction: custom(),
        count: 1,
        chosen_order: Some(0),
    }];
    if with_star {
        results.push(types::ReactionCount {
            reaction: star(),
            count: 1,
            chosen_order: Some(1),
        });
    }
    types::MessageReactions {
        min: false,
        can_see_list: false,
        reactions_as_tags: true,
        results,
        recent_reactions: None,
        top_reactors: None,
    }
}

#[test]
fn toggling_a_saved_tag_retains_an_existing_custom_tag_and_uses_server_updates() {
    let mut present = false;
    let mut app = SignedIn::new(move |wire| {
        if let Ok(r) = messages::GetHistory::from_bytes(wire)
            && matches!(r.peer, enums::InputPeer::Self_(_))
        {
            return page(&[(71, 80)], 1);
        }
        if let Ok(r) = messages::GetMessages::from_bytes(wire) {
            assert!(matches!(r.id.as_slice(),[enums::InputMessage::Id(v)] if v.id==80));
            let mut msg = message(80, 71);
            if let enums::Message::Message(m) = &mut msg {
                m.reactions = Some(tagged(present));
            }
            return Reply::Result(
                types::messages::Messages {
                    messages: vec![msg],
                    topics: vec![],
                    users: vec![],
                    chats: vec![],
                }
                .to_bytes(),
            );
        }
        if let Ok(r) = messages::SendReaction::from_bytes(wire) {
            assert!(matches!(r.peer, enums::InputPeer::Self_(_)));
            assert_eq!(r.msg_id, 80);
            let tags = r.reaction.expect("tags");
            assert_eq!(tags.len(), if present { 1 } else { 2 });
            assert!(matches!(&tags[0],enums::Reaction::CustomEmoji(e) if e.document_id==987));
            if !present {
                assert!(matches!(&tags[1],enums::Reaction::Emoji(e) if e.emoticon=="⭐"));
            }
            present = !present;
            let update = types::UpdateMessageReactions {
                peer: peer(5),
                msg_id: 80,
                top_msg_id: None,
                saved_peer_id: Some(peer(71)),
                reactions: tagged(present),
            };
            return Reply::Result(
                types::Updates {
                    updates: vec![enums::Update::MessageReactions(Box::new(update))],
                    users: vec![],
                    chats: vec![],
                    date: DATE,
                    seq: 1,
                }
                .to_bytes(),
            );
        }
        Reply::Silence
    });
    app.client.dispatch(ClientCommand::OpenChat(Some(ME)));
    assert!(app.tick_until(|c| c.snapshot_ref().active_messages.iter().any(|m| m.id == 80)));
    for chosen in [true, false] {
        app.client.dispatch(ClientCommand::ToggleReaction {
            chat: ME,
            message_id: 80,
            reaction: crangram_client::ReactionKind::Emoji("⭐".into()),
        });
        assert!(
            app.tick_until(|c| c
                .snapshot_ref()
                .active_messages
                .iter()
                .any(|m| m.id == 80
                    && m.reactions.iter().any(|r| r.chosen && r.emoji == "⭐") == chosen))
        );
    }
}

#[test]
fn naming_and_clearing_a_saved_tag_round_trip_unicode_without_changing_its_identity() {
    let mut title = None;
    let mut app = SignedIn::new(move |wire| {
        if messages::GetSavedDialogs::from_bytes(wire).is_ok() {
            return sources(&[(71, 80)], 1);
        }
        if messages::GetSavedReactionTags::from_bytes(wire).is_ok() {
            return Reply::Result(
                types::messages::SavedReactionTags {
                    tags: vec![types::SavedReactionTag {
                        reaction: custom(),
                        title: title.clone(),
                        count: 2,
                    }],
                    hash: 1,
                }
                .to_bytes(),
            );
        }
        if let Ok(req) = messages::UpdateSavedReactionTag::from_bytes(wire) {
            assert!(matches!(req.reaction,enums::Reaction::CustomEmoji(v) if v.document_id==987));
            assert!(req.title.is_none() || req.title.as_deref() == Some("Заметки"));
            title = req.title;
            return Reply::Result(true.to_bytes());
        }
        Reply::Silence
    });
    open(&mut app);
    send(&mut app, SavedAction::Tags);
    for (name, expected) in [
        ("  Заметки ", Some("Заметки")),
        ("1234567890123", Some("Заметки")),
        (" ", None),
    ] {
        let result = send(
            &mut app,
            SavedAction::Rename {
                reaction: crangram_client::SavedReaction::Custom(987),
                name: name.to_owned(),
            },
        );
        assert_eq!(
            result.tags.as_ref().expect("tags")[0].title.as_deref(),
            expected
        );
    }
}
