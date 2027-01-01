//! Account-specific private chat permissions through the public client and in-memory server.
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use crangram_client::{
    ClientCommand, ContactPolicy, LinkPreview, SendDeliveryMode, client::DispatchFeedback,
};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{
        enums,
        functions::{
            messages::{ForwardMessages, GetHistory, SendMessage},
            users::GetFullUser,
        },
        types,
    },
};

use super::{
    album_composer::album_ids,
    extended_profile::{other_user, sample_user_full},
    support::{CHAT, Reply, SignedIn, history},
};

fn recipient(price: Option<i64>, premium: bool) -> enums::User {
    let mut u = other_user(77, 7700);
    if let enums::User::User(user) = &mut u {
        user.contact = false;
        user.mutual_contact = false;
        user.send_paid_messages_stars = price;
        user.contact_require_premium = premium;
    }
    u
}

fn page(user: enums::User) -> Reply {
    let item = enums::MessageMedia::Empty(types::MessageMediaEmpty {});
    let mut result =
        types::messages::Messages::from_bytes(&history(&[(7, item)])).expect("history");
    result.users.push(user);
    Reply::Result(result.to_bytes())
}

fn full(id: i64, user: enums::User, price: Option<i64>, premium: bool) -> Reply {
    let mut profile = sample_user_full(id, None, None, None, None, 0);
    profile.send_paid_messages_stars = price;
    profile.contact_require_premium = premium;
    Reply::Result(
        types::users::UserFull {
            full_user: profile,
            users: vec![user],
            chats: vec![],
        }
        .to_bytes(),
    )
}

fn text() -> ClientCommand {
    ClientCommand::SendText {
        chat: CHAT,
        text: "keep draft".into(),
        entities: vec![],
        reply_to_id: None,
        quote: None,
        preview: LinkPreview::Automatic,
        delivery_mode: SendDeliveryMode::Normal,
    }
}

#[test]
fn private_price_blocks_send_and_forward_until_explicit_waiver() {
    let requests = Arc::new(AtomicUsize::new(0));
    let lookups = Arc::clone(&requests);
    let messages = Arc::new(AtomicUsize::new(0));
    let sends = Arc::clone(&messages);
    let mut app = SignedIn::new(move |q| {
        if GetHistory::from_bytes(q).is_ok() {
            return page(recipient(Some(20), false));
        }
        if let Ok(req) = GetFullUser::from_bytes(q) {
            assert!(
                matches!(req.id, enums::InputUser::InputUser(u) if u.user_id == 77 && u.access_hash == 7700)
            );
            let price = if lookups.fetch_add(1, Ordering::SeqCst) == 0 {
                17
            } else {
                0
            };
            return full(77, recipient(Some(17), false), Some(price), false);
        }
        if let Ok(req) = SendMessage::from_bytes(q) {
            assert!(req.allow_paid_stars.is_none());
            sends.fetch_add(1, Ordering::SeqCst);
        }
        assert!(ForwardMessages::from_bytes(q).is_err());
        Reply::Silence
    });
    assert!(app.tick_until(|c| c.snapshot_ref().active_contact_policy == ContactPolicy::Stars(17)));
    assert_eq!(
        app.client.dispatch_with_feedback(text()),
        DispatchFeedback::KeepDraft
    );
    assert_eq!(
        app.client.dispatch_with_feedback(ClientCommand::SendDice {
            chat: CHAT,
            emoticon: "🎲".into(),
            reply_to_id: None,
        }),
        DispatchFeedback::KeepDraft
    );
    app.client.dispatch(ClientCommand::ForwardMessage {
        source: CHAT,
        message_id: 7,
        destination: CHAT,
    });
    app.client.tick();
    assert_eq!(requests.load(Ordering::SeqCst), 1);
    assert_eq!(messages.load(Ordering::SeqCst), 0);
    app.client
        .dispatch(ClientCommand::RefreshContactPolicy(CHAT));
    assert!(app.tick_until(|c| c.snapshot_ref().active_contact_policy == ContactPolicy::Exempt));
    assert_eq!(requests.load(Ordering::SeqCst), 2);
    assert_eq!(
        app.client.dispatch_with_feedback(text()),
        DispatchFeedback::Handled
    );
    assert!(app.tick_until(|_| messages.load(Ordering::SeqCst) == 1));
}

#[test]
fn failed_or_mismatched_private_lookup_retries_without_sending_or_repeating() {
    let mut lookups = 0;
    let mut app = SignedIn::new(move |q| {
        if GetHistory::from_bytes(q).is_ok() {
            return page(recipient(None, true));
        }
        if GetFullUser::from_bytes(q).is_ok() {
            lookups += 1;
            return match lookups {
                1 => Reply::Error(400, "USER_ID_INVALID".into()),
                2 => full(88, recipient(None, true), None, false),
                3 => full(77, recipient(None, true), None, true),
                4 => full(77, recipient(None, true), None, false),
                _ => panic!("duplicate request"),
            };
        }
        assert!(SendMessage::from_bytes(q).is_err());
        Reply::Silence
    });
    assert!(
        app.tick_until(|c| c.snapshot_ref().active_contact_policy == ContactPolicy::Unavailable)
    );
    assert!(app.client.snapshot_ref().status_banner.is_none());
    for policy in [
        ContactPolicy::Unavailable,
        ContactPolicy::Premium,
        ContactPolicy::Free,
    ] {
        app.client
            .dispatch(ClientCommand::RefreshContactPolicy(CHAT));
        app.client
            .dispatch(ClientCommand::RefreshContactPolicy(CHAT));
        assert_eq!(
            app.client.dispatch_with_feedback(text()),
            DispatchFeedback::KeepDraft
        );
        app.client.tick();
        assert!(
            app.tick_until(|c| c.snapshot_ref().active_contact_policy == policy),
            "{policy:?}"
        );
        if !policy.can_send() {
            assert_eq!(
                app.client.dispatch_with_feedback(text()),
                DispatchFeedback::KeepDraft
            );
        }
    }
}

#[test]
fn ordinary_private_history_does_not_fetch_a_full_profile() {
    let mut app = SignedIn::new(move |q| {
        if GetHistory::from_bytes(q).is_ok() {
            return page(recipient(None, false));
        }
        assert!(GetFullUser::from_bytes(q).is_err());
        Reply::Silence
    });
    assert!(app.tick_until(|c| !c.snapshot_ref().active_messages.is_empty()));
    app.client.tick();
    assert_eq!(
        app.client.snapshot_ref().active_contact_policy,
        ContactPolicy::Free
    );
}

#[test]
fn a_new_price_during_lookup_invalidates_the_old_waiver() {
    let mut lookups = 0;
    let mut app = SignedIn::new(move |q| {
        if GetHistory::from_bytes(q).is_ok() {
            return page(recipient(Some(5), false));
        }
        if GetFullUser::from_bytes(q).is_ok() {
            lookups += 1;
            if lookups == 1 {
                let update = types::Updates {
                    updates: vec![],
                    users: vec![recipient(Some(23), false)],
                    chats: vec![],
                    date: 1,
                    seq: 0,
                };
                let Reply::Result(old) = full(77, recipient(Some(5), false), Some(0), false) else {
                    unreachable!()
                };
                return Reply::UpdateAndResult(update.to_bytes(), old);
            }
            assert_eq!(lookups, 2);
            return full(77, recipient(Some(23), false), Some(23), false);
        }
        Reply::Silence
    });
    assert!(app.tick_until(|c| matches!(
        c.snapshot_ref().active_contact_policy,
        ContactPolicy::Stars(_) | ContactPolicy::Exempt
    )));
    assert_eq!(
        app.client.snapshot_ref().active_contact_policy,
        ContactPolicy::Stars(23)
    );
    assert_eq!(
        app.client.dispatch_with_feedback(text()),
        DispatchFeedback::KeepDraft
    );
}

#[test]
fn paid_private_text_needs_fresh_consent_after_a_reprice_and_never_replays() {
    let calls = Arc::new(AtomicUsize::new(0));
    let sends = Arc::clone(&calls);
    let mut prices = [17, 24].into_iter();
    let mut app = SignedIn::new(move |data| {
        if GetHistory::from_bytes(data).is_ok() {
            return page(recipient(Some(20), false));
        }
        if GetFullUser::from_bytes(data).is_ok() {
            let amount = prices.next().expect("no repeated lookup");
            return full(77, recipient(Some(amount), false), Some(amount), false);
        }
        if let Ok(req) = SendMessage::from_bytes(data) {
            let attempt = sends.fetch_add(1, Ordering::SeqCst);
            assert!(matches!(req.peer,enums::InputPeer::User(user) if user.user_id == 77));
            assert_eq!(req.message, "hello");
            assert_eq!(req.entities.as_ref().map(Vec::len), Some(1));
            assert!(!req.clear_draft && req.schedule_date.is_none());
            if attempt == 0 {
                assert_eq!(req.allow_paid_stars, Some(17));
                return Reply::Error(403, "ALLOW_PAYMENT_REQUIRED_24".into());
            }
            assert_eq!(attempt, 1, "no duplicate send");
            assert_eq!(req.allow_paid_stars, Some(24));
            return Reply::Result(
                enums::Updates::UpdateShortSentMessage(Box::new(types::UpdateShortSentMessage {
                    out: true,
                    id: 78,
                    pts: 11,
                    pts_count: 1,
                    date: 1_700_000_050,
                    media: None,
                    entities: None,
                    ttl_period: None,
                }))
                .to_bytes(),
            );
        }
        Reply::Silence
    });
    let send = |quote| ClientCommand::ConfirmPrivateText {
        quote,
        text: "**hello**".into(),
    };
    assert!(app.tick_until(|c| c.snapshot_ref().private_text.quote.is_some()));
    let original = app
        .client
        .snapshot_ref()
        .private_text
        .quote
        .expect("first price");
    assert_eq!(original.stars.get(), 17);
    assert_eq!(
        app.client.dispatch_with_feedback(text()),
        DispatchFeedback::KeepDraft
    );
    let mut wrong = original;
    wrong.recipient = crangram_client::ChatId::User(78);
    assert_eq!(
        app.client.dispatch_with_feedback(send(wrong)),
        DispatchFeedback::KeepDraft
    );
    assert_eq!(
        app.client.dispatch_with_feedback(send(original)),
        DispatchFeedback::Handled
    );
    assert_eq!(
        app.client.dispatch_with_feedback(send(original)),
        DispatchFeedback::KeepDraft
    );
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .private_text
            .quote
            .is_some_and(|q| q.stars.get() == 24)
    }));
    let revised = app
        .client
        .snapshot_ref()
        .private_text
        .quote
        .expect("new price");
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert_eq!(
        app.client.dispatch_with_feedback(send(original)),
        DispatchFeedback::KeepDraft
    );
    assert_eq!(
        app.client.dispatch_with_feedback(send(revised)),
        DispatchFeedback::Handled
    );
    assert!(app.tick_until(|c| c.snapshot_ref().private_text.delivered == Some(revised.revision)));
    assert!(
        app.client
            .snapshot_ref()
            .active_messages
            .iter()
            .any(|m| m.id == 78 && m.outgoing && m.text == "hello")
    );
    assert_eq!(
        app.client.dispatch_with_feedback(send(revised)),
        DispatchFeedback::KeepDraft
    );
    let next = app
        .client
        .snapshot_ref()
        .private_text
        .quote
        .expect("next message");
    app.client.dispatch(ClientCommand::OpenChat(None));
    app.client.dispatch(ClientCommand::OpenChat(Some(CHAT)));
    assert_eq!(
        app.client.dispatch_with_feedback(send(next)),
        DispatchFeedback::KeepDraft
    );
    app.client.tick();
    assert_eq!(calls.load(Ordering::SeqCst), 2);
}

#[test]
fn insufficient_balance_and_unconfirmed_payment_keep_the_draft_until_a_receipt() {
    let attempts = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&attempts);
    let mut app = SignedIn::new(move |data| {
        if GetHistory::from_bytes(data).is_ok() {
            return page(recipient(Some(12), false));
        }
        if GetFullUser::from_bytes(data).is_ok() {
            return full(77, recipient(Some(12), false), Some(12), false);
        }
        if let Ok(req) = SendMessage::from_bytes(data) {
            assert_eq!(req.allow_paid_stars, Some(12));
            let index = counter.fetch_add(1, Ordering::SeqCst);
            if index == 0 {
                return Reply::Error(400, "BALANCE_TOO_LOW".into());
            }
            assert_eq!(index, 1);
            return Reply::Result(
                types::Updates {
                    updates: vec![enums::Update::MessageId(types::UpdateMessageId {
                        id: 91,
                        random_id: req.random_id.wrapping_add(1),
                    })],
                    users: vec![],
                    chats: vec![],
                    date: 1_700_000_501,
                    seq: 0,
                }
                .to_bytes(),
            );
        }
        Reply::Silence
    });
    assert!(app.tick_until(|c| c.snapshot_ref().private_text.quote.is_some()));
    for (index, expected) in ["enough Stars", "did not confirm"].into_iter().enumerate() {
        let quote = app
            .client
            .snapshot_ref()
            .private_text
            .quote
            .expect("fresh review");
        app.client.dispatch(ClientCommand::ConfirmPrivateText {
            quote,
            text: "Question".into(),
        });
        assert!(app.tick_until(|c| {
            c.snapshot_ref()
                .status_banner
                .as_deref()
                .is_some_and(|v| v.contains(expected))
        }));
        let state = app.client.snapshot_ref().private_text;
        assert!(!state.sending);
        assert!(state.delivered.is_none());
        assert!(state.quote.is_some_and(|new| new != quote));
        assert_eq!(attempts.load(Ordering::SeqCst), index + 1);
    }
}

fn paid_photos(app: &mut SignedIn) -> crangram_client::AlbumPayment {
    assert!(app.tick_until(|c| c.snapshot_ref().private_text.quote.is_some()));
    app.client
        .dispatch(ClientCommand::OpenAlbumComposer { chat: CHAT });
    super::album_composer::submit_photos(app, CHAT);
    app.client.tick();
    app.client
        .snapshot_ref()
        .album_composer
        .payment
        .clone()
        .expect("review before any upload")
}

#[test]
fn restarting_an_interrupted_paid_album_never_restores_approval() {
    let mut photo = 100;
    let mut app = SignedIn::new(move |query| {
        if GetHistory::from_bytes(query).is_ok() {
            return page(recipient(Some(7), false));
        }
        if GetFullUser::from_bytes(query).is_ok() {
            return full(77, recipient(Some(7), false), Some(7), false);
        }
        if crangram_tl::api::functions::messages::SendMultiMedia::from_bytes(query).is_ok() {
            return Reply::Disconnect;
        }
        super::album_composer::album_upload(query, &mut photo)
    });
    let first = paid_photos(&mut app);
    app.client
        .dispatch(ClientCommand::ConfirmAlbumPayment(first.id));
    assert!(app.tick_until(|c| c.snapshot_ref().album_composer.paused));
    super::offline_composer::restart(&mut app);
    let state = &app.client.snapshot_ref().album_composer;
    assert!(state.paused && !state.sending && state.payment.is_none());
    assert_eq!(state.items.len(), 2);
    assert!(
        state
            .error
            .as_deref()
            .is_some_and(|msg| msg.contains("paying again"))
    );
    assert!(app.tick_until(|c| c.snapshot_ref().private_text.quote.is_some()));
    app.client
        .dispatch(ClientCommand::ConfirmAlbumPayment(first.id));
    app.client.tick();
    assert!(!app.client.snapshot_ref().album_composer.sending);
    let next = review_photos(&mut app);
    assert_ne!(first.id, next.id);
    assert_eq!(next.amount().as_deref(), Some("14 Stars"));
}

#[test]
fn a_paid_album_needs_one_review_and_a_receipt_per_item() {
    use crangram_tl::api::functions::{messages::SendMultiMedia, upload::SaveFilePart};
    let uploads = Arc::new(AtomicUsize::new(0));
    let parts = Arc::clone(&uploads);
    let attempts = Arc::new(AtomicUsize::new(0));
    let sends = Arc::clone(&attempts);
    let mut photo = 100;
    let mut app = SignedIn::new(move |query| {
        if GetHistory::from_bytes(query).is_ok() {
            return page(recipient(Some(7), false));
        }
        if GetFullUser::from_bytes(query).is_ok() {
            return full(77, recipient(Some(7), false), Some(7), false);
        }
        if SaveFilePart::from_bytes(query).is_ok() {
            parts.fetch_add(1, Ordering::SeqCst);
        }
        if let Ok(req) = SendMultiMedia::from_bytes(query) {
            assert_eq!(req.allow_paid_stars, Some(14));
            assert!(matches!(req.peer,enums::InputPeer::User(u) if u.user_id == 77));
            assert_eq!(req.multi_media.len(), 2);
            assert_eq!(req.multi_media[0].message, "caption");
            assert_ne!(req.multi_media[0].random_id, req.multi_media[1].random_id);
            let n = sends.fetch_add(1, Ordering::SeqCst);
            assert!(n < 2, "no replay");
            return album_ids(req.multi_media.iter().take(n + 1).map(|m| m.random_id));
        }
        super::album_composer::album_upload(query, &mut photo)
    });
    let first = paid_photos(&mut app);
    assert_eq!(first.amount().as_deref(), Some("14 Stars"));
    assert_eq!(first.count, 2);
    assert!(!app.client.snapshot_ref().album_composer.sending);
    app.client
        .dispatch(ClientCommand::CancelAlbumPayment(first.id));
    app.client
        .dispatch(ClientCommand::ConfirmAlbumPayment(first.id));
    app.client.tick();
    assert!(!app.client.snapshot_ref().album_composer.sending);
    app.client.dispatch(ClientCommand::SendAlbum);
    app.client.tick();
    let review = app
        .client
        .snapshot_ref()
        .album_composer
        .payment
        .as_ref()
        .expect("review")
        .id;
    let item_id = app.client.snapshot_ref().album_composer.items[0].id;
    app.client.dispatch(ClientCommand::UpdateAlbumItemCaption {
        item_id,
        caption: "**caption**".into(),
    });
    app.client
        .dispatch(ClientCommand::ConfirmAlbumPayment(review));
    app.client.tick();
    assert!(!app.client.snapshot_ref().album_composer.sending);
    for attempt in 0..2 {
        app.client.dispatch(ClientCommand::SendAlbum);
        app.client.tick();
        let id = app
            .client
            .snapshot_ref()
            .album_composer
            .payment
            .as_ref()
            .expect("new review")
            .id;
        assert_ne!(id, review);
        assert_eq!(uploads.load(Ordering::SeqCst), 2 * attempt);
        app.client.dispatch(ClientCommand::ConfirmAlbumPayment(id));
        app.client.dispatch(ClientCommand::ConfirmAlbumPayment(id));
        app.client.tick();
        assert!(app.client.snapshot_ref().album_composer.sending);
        assert!(app.tick_until(|c| !c.snapshot_ref().album_composer.sending));
        let state = &app.client.snapshot_ref().album_composer;
        assert!(state.payment.is_none());
        if attempt == 0 {
            assert_eq!(state.items.len(), 2);
            assert!(
                state
                    .error
                    .as_deref()
                    .is_some_and(|e| e.contains("confirm every item"))
            );
        } else {
            assert!(state.items.is_empty());
            assert!(state.chat.is_none());
        }
    }
    assert_eq!(attempts.load(Ordering::SeqCst), 2);
}

fn scheduled_photos(at: i32, random_ids: impl Iterator<Item = i64>, attempt: usize) -> Reply {
    let mut updates = Vec::new();
    for (index, random_id) in random_ids.enumerate() {
        let id = 91 + i32::try_from(index).expect("photo index");
        if index == 1 && attempt == 0 {
            continue;
        }
        updates.push(enums::Update::MessageId(types::UpdateMessageId {
            random_id,
            id: if attempt == 1 { id + 10 } else { id },
        }));
        let date = if attempt == 2 { at + 60 } else { at };
        let mut message = super::forum::message(id, date, "Photo", None);
        if let enums::Message::Message(m) = &mut message {
            m.out = true;
            m.peer_id = enums::Peer::User(types::PeerUser { user_id: 77 });
            m.grouped_id = Some(87);
        }
        updates.push(enums::Update::NewScheduledMessage(
            types::UpdateNewScheduledMessage { message },
        ));
    }
    Reply::Result(
        types::Updates {
            updates,
            users: vec![],
            chats: vec![],
            date: at,
            seq: 0,
        }
        .to_bytes(),
    )
}

#[test]
fn scheduled_paid_photos_bind_approval_to_the_time_and_all_returned_ids() {
    use crangram_client::{ScheduleDate, schedule_now};
    use crangram_tl::api::functions::{messages::SendMultiMedia, upload::SaveFilePart};
    let at = i32::try_from(schedule_now() + 3600).expect("future");
    let date = Some(ScheduleDate::At(at));
    let uploads = Arc::new(AtomicUsize::new(0));
    let parts = Arc::clone(&uploads);
    let mut attempt = 0;
    let mut photo = 100;
    let mut app = SignedIn::new(move |query| {
        if GetHistory::from_bytes(query).is_ok() {
            return page(recipient(Some(7), false));
        }
        if GetFullUser::from_bytes(query).is_ok() {
            return full(77, recipient(Some(7), false), Some(7), false);
        }
        if SaveFilePart::from_bytes(query).is_ok() {
            parts.fetch_add(1, Ordering::SeqCst);
        }
        if let Ok(req) = SendMultiMedia::from_bytes(query) {
            assert_eq!(req.schedule_date, Some(at));
            assert_eq!(req.allow_paid_stars, Some(14));
            assert_eq!(req.multi_media.len(), 2);
            let receipt =
                scheduled_photos(at, req.multi_media.iter().map(|m| m.random_id), attempt);
            attempt += 1;
            return receipt;
        }
        super::album_composer::album_upload(query, &mut photo)
    });
    let immediate = paid_photos(&mut app);
    app.client.dispatch(ClientCommand::SetAlbumSchedule {
        chat: CHAT,
        date: Some(ScheduleDate::At(at - 7200)),
    });
    app.client
        .dispatch(ClientCommand::ConfirmAlbumPayment(immediate.id));
    app.client.dispatch(ClientCommand::SendAlbum);
    app.client.tick();
    assert!(app.client.snapshot_ref().album_composer.payment.is_none());
    app.client.dispatch(ClientCommand::SetAlbumSchedule {
        chat: CHAT,
        date: Some(ScheduleDate::At(at + 60)),
    });
    let old = review_photos(&mut app);
    app.client
        .dispatch(ClientCommand::SetAlbumSchedule { chat: CHAT, date });
    app.client
        .dispatch(ClientCommand::ConfirmAlbumPayment(old.id));
    app.client.tick();
    assert!(!app.client.snapshot_ref().album_composer.sending);
    assert_eq!(uploads.load(Ordering::SeqCst), 0);
    for attempt in 0..4 {
        let review = review_photos(&mut app);
        assert_eq!(review.amount().as_deref(), Some("14 Stars"));
        app.client
            .dispatch(ClientCommand::ConfirmAlbumPayment(review.id));
        app.client.tick();
        assert!(app.tick_until(|c| !c.snapshot_ref().album_composer.sending));
        let album = &app.client.snapshot_ref().album_composer;
        assert!(album.payment.is_none());
        if attempt < 3 {
            assert!(
                album
                    .error
                    .as_deref()
                    .is_some_and(|e| e.contains("scheduled messages"))
            );
            assert_eq!(album.schedule, date);
            assert_eq!(album.items.len(), 2);
        } else {
            assert!(album.items.is_empty());
            assert_eq!(
                album.status_message.as_deref(),
                Some("Album scheduled (2 items).")
            );
        }
    }
}

fn review_photos(app: &mut SignedIn) -> crangram_client::AlbumPayment {
    app.client.dispatch(ClientCommand::SendAlbum);
    app.client.tick();
    app.client
        .snapshot_ref()
        .album_composer
        .payment
        .clone()
        .expect("new media approval")
}

#[test]
fn paid_single_photo_rechecks_the_recipient_price_during_upload_and_on_rejection() {
    use crangram_tl::api::functions::messages::{SendMedia, SendMultiMedia};
    let attempts = Arc::new(AtomicUsize::new(0));
    let sends = Arc::clone(&attempts);
    let mut prices = [7, 11, 13].into_iter();
    let mut photo = 200;
    let mut app = SignedIn::new(move |query| {
        if GetHistory::from_bytes(query).is_ok() {
            return page(recipient(Some(7), false));
        }
        if GetFullUser::from_bytes(query).is_ok() {
            let price = prices.next().expect("requested refresh only");
            return full(77, recipient(Some(7), false), Some(price), false);
        }
        assert!(SendMultiMedia::from_bytes(query).is_err());
        if let Ok(req) = SendMedia::from_bytes(query) {
            assert_eq!(req.message, "one photo");
            assert!(matches!(req.peer,enums::InputPeer::User(u) if u.user_id==77));
            assert!(req.silent);
            let n = sends.fetch_add(1, Ordering::SeqCst);
            assert!(n < 2, "no replay");
            if n == 0 {
                assert_eq!(req.allow_paid_stars, Some(11));
                return Reply::Error(403, "ALLOW_PAYMENT_REQUIRED_13".into());
            }
            assert_eq!(req.allow_paid_stars, Some(13));
            return album_ids(std::iter::once(req.random_id));
        }
        super::album_composer::album_upload(query, &mut photo)
    });
    let first = paid_photos(&mut app);
    let [a, b] = app.client.snapshot_ref().album_composer.items.as_slice() else {
        panic!("two photos")
    };
    let (keep, remove) = (a.id, b.id);
    app.client
        .dispatch(ClientCommand::RemoveAlbumItem { item_id: remove });
    app.client.dispatch(ClientCommand::UpdateAlbumItemCaption {
        item_id: keep,
        caption: "one photo".into(),
    });
    app.client.dispatch(ClientCommand::SetAlbumSendSilence(
        crangram_client::AlbumSendSilence::Silent,
    ));
    app.client
        .dispatch(ClientCommand::ConfirmAlbumPayment(first.id));
    let next = review_photos(&mut app);
    assert_eq!(next.total(), Some(7));
    app.client
        .dispatch(ClientCommand::ConfirmAlbumPayment(next.id));
    app.client
        .dispatch(ClientCommand::RefreshContactPolicy(CHAT));
    assert!(app.tick_until(
        |c| c.snapshot_ref().active_contact_policy == ContactPolicy::Stars(11)
            && c.snapshot_ref().album_composer.error.is_some()
    ));
    assert_eq!(attempts.load(Ordering::SeqCst), 0);
    let changed = review_photos(&mut app);
    assert_eq!(changed.total(), Some(11));
    app.client
        .dispatch(ClientCommand::ConfirmAlbumPayment(changed.id));
    assert!(app.tick_until(|c| c.snapshot_ref().active_contact_policy == ContactPolicy::Stars(13)));
    assert_eq!(app.client.snapshot_ref().album_composer.items.len(), 1);
    assert_eq!(attempts.load(Ordering::SeqCst), 1);
    app.client
        .dispatch(ClientCommand::ConfirmAlbumPayment(changed.id));
    let last = review_photos(&mut app);
    assert_eq!(last.total(), Some(13));
    app.client
        .dispatch(ClientCommand::ConfirmAlbumPayment(last.id));
    assert!(app.tick_until(|c| c.snapshot_ref().album_composer.chat.is_none()));
    assert_eq!(attempts.load(Ordering::SeqCst), 2);
}

#[test]
fn an_overflowing_album_price_cannot_authorize_an_upload() {
    let mut app = SignedIn::new(|query| {
        if GetHistory::from_bytes(query).is_ok() {
            return page(recipient(Some(i64::MAX), false));
        }
        if GetFullUser::from_bytes(query).is_ok() {
            return full(77, recipient(Some(i64::MAX), false), Some(i64::MAX), false);
        }
        assert!(crangram_tl::api::functions::upload::SaveFilePart::from_bytes(query).is_err());
        Reply::Silence
    });
    assert!(app.tick_until(|c| c.snapshot_ref().private_text.quote.is_some()));
    app.client
        .dispatch(ClientCommand::OpenAlbumComposer { chat: CHAT });
    super::album_composer::submit_photos(&mut app, CHAT);
    app.client.tick();
    let state = &app.client.snapshot_ref().album_composer;
    assert!(state.error.is_some());
    assert!(state.payment.is_none() && !state.sending);
    assert_eq!(state.items.len(), 2);
}

#[test]
fn paid_original_files_keep_bytes_and_order_and_refuse_mixed_groups() {
    use crangram_client::{AlbumMediaKind, AlbumSpoilerMode};
    use crangram_tl::api::functions::{
        messages::{SendMedia, SendMultiMedia, UploadMedia},
        upload::SaveFilePart,
    };
    let sent = Arc::new(AtomicUsize::new(0));
    let sends = Arc::clone(&sent);
    let mut next = 100;
    let mut app = SignedIn::new(move |q| {
        if GetHistory::from_bytes(q).is_ok() {
            return page(recipient(Some(9), false));
        }
        if GetFullUser::from_bytes(q).is_ok() {
            return full(77, recipient(Some(9), false), Some(9), false);
        }
        if let Ok(part) = SaveFilePart::from_bytes(q) {
            assert!(part.bytes == b"source.jpg" || part.bytes == b"map.pdf");
            return Reply::Result(true.to_bytes());
        }
        if let Ok(upload) = UploadMedia::from_bytes(q) {
            let enums::InputMedia::UploadedDocument(file) = upload.media else {
                panic!("original files require uploaded documents")
            };
            assert!(file.force_file && !file.spoiler);
            assert!(
                matches!(file.attributes.as_slice(), [enums::DocumentAttribute::Filename(f)] if f.file_name=="source.jpg"|| f.file_name=="map.pdf")
            );
            next += 1;
            let mut doc = crate::support::cinema::film_message_of(next, 8);
            if let enums::MessageMedia::Document(d) = &mut doc {
                d.video = false;
                if let Some(enums::Document::Document(item)) = &mut d.document {
                    item.mime_type = file.mime_type;
                    item.attributes = file.attributes;
                }
            }
            return Reply::Result(doc.to_bytes());
        }
        if let Ok(req) = SendMedia::from_bytes(q) {
            assert_eq!(sends.fetch_add(1, Ordering::SeqCst), 0);
            assert_eq!(req.allow_paid_stars, Some(9));
            assert_eq!(req.message, "source.jpg");
            assert!(matches!(req.media, enums::InputMedia::Document(_)));
            return album_ids(std::iter::once(req.random_id));
        }
        if let Ok(req) = SendMultiMedia::from_bytes(q) {
            assert_eq!(sends.fetch_add(1, Ordering::SeqCst), 1);
            assert_eq!(req.allow_paid_stars, Some(18));
            assert!(!req.invert_media);
            assert_eq!(req.multi_media.len(), 2);
            assert!(
                req.multi_media
                    .iter()
                    .all(|item| matches!(&item.media,enums::InputMedia::Document(d) if !d.spoiler))
            );
            assert_eq!(req.multi_media[0].message, "map.pdf");
            assert_eq!(req.multi_media[1].message, "source.jpg");
            return album_ids(req.multi_media.iter().map(|m| m.random_id));
        }
        Reply::Silence
    });
    assert!(app.tick_until(|c| c.snapshot_ref().private_text.quote.is_some()));
    let add = |name: &str, mime: &str| ClientCommand::AddAlbumFile {
        chat: CHAT,
        file_name: name.to_owned(),
        mime_type: mime.to_owned(),
        bytes: name.as_bytes().to_vec(),
        caption: name.to_owned(),
    };
    for count in 1..=2 {
        app.client
            .dispatch(ClientCommand::OpenAlbumComposer { chat: CHAT });
        app.client.dispatch(add("source.jpg", "image/jpeg"));
        app.client.dispatch(ClientCommand::AddAlbumItem {
            chat: CHAT,
            file_name: "mixed.jpg".into(),
            mime_type: "image/jpeg".into(),
            bytes: vec![1],
            caption: String::new(),
            spoiler: AlbumSpoilerMode::Visible,
        });
        app.client.tick();
        let state = &app.client.snapshot_ref().album_composer;
        assert!(state.error.is_some());
        assert_eq!(state.items.len(), 1);
        assert_eq!(state.items[0].kind, AlbumMediaKind::Document);
        if count == 2 {
            app.client.dispatch(add("map.pdf", "application/pdf"));
            app.client.tick();
            let item_id = app.client.snapshot_ref().album_composer.items[1].id;
            app.client.dispatch(ClientCommand::MoveAlbumItem {
                item_id,
                direction: crangram_client::AlbumMoveDirection::Up,
            });
            app.client.dispatch(ClientCommand::SetAlbumItemSpoiler {
                item_id,
                spoiler: AlbumSpoilerMode::Spoiler,
            });
            app.client.dispatch(ClientCommand::SetAlbumCaptionPosition(
                crangram_client::AlbumCaptionPosition::Above,
            ));
        }
        let review = review_photos(&mut app);
        assert_eq!(review.count, count);
        app.client
            .dispatch(ClientCommand::ConfirmAlbumPayment(review.id));
        assert!(app.tick_until(|c| c.snapshot_ref().album_composer.chat.is_none()));
        assert_eq!(sent.load(Ordering::SeqCst), count);
    }
}
