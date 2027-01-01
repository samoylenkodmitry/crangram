//! End-to-end client tests for multi-photo/video album composition, reordering,
//! per-item Markdown captions, `messages.uploadMedia`, and `messages.sendMultiMedia` (`M01`).

use std::sync::{Arc, Mutex};

use crangram_client::{
    AlbumCaptionPosition, AlbumMoveDirection, AlbumSendSilence, AlbumSpoilerMode, ChatId,
    ClientCommand, MAX_ALBUM_ITEMS,
};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{enums, functions, types},
};

use crate::support::{CHAT, Reply, SignedIn, effect_catalog::media_effects};

pub(super) fn album_ids(ids: impl Iterator<Item = i64>) -> Reply {
    let updates = ids
        .enumerate()
        .map(|(index, random_id)| {
            enums::Update::MessageId(types::UpdateMessageId {
                random_id,
                id: 91 + i32::try_from(index).expect("item index"),
            })
        })
        .collect();
    Reply::Result(
        types::Updates {
            updates,
            users: vec![],
            chats: vec![],
            date: 1_700_000_501,
            seq: 0,
        }
        .to_bytes(),
    )
}

pub(super) fn receipt(items: &[types::InputSingleMedia]) -> Reply {
    album_ids(items.iter().map(|m| m.random_id))
}

struct SeenMultiMedia {
    silent: bool,
    invert_media: bool,
    items: Vec<(bool, String, bool, bool)>, // (is_photo, caption, has_bold, spoiler)
}

#[test]
fn album_uploads_reordered_photo_and_video_with_per_item_captions_and_options() {
    let seen = Arc::new(Mutex::new(None::<SeenMultiMedia>));
    let slot = Arc::clone(&seen);

    let mut app = SignedIn::new(move |data| {
        if functions::upload::SaveFilePart::from_bytes(data).is_ok()
            || functions::upload::SaveBigFilePart::from_bytes(data).is_ok()
        {
            return Reply::Result(true.to_bytes());
        }
        if let Ok(req) = functions::messages::UploadMedia::from_bytes(data) {
            return match req.media {
                enums::InputMedia::UploadedPhoto(p) => Reply::Result(
                    enums::MessageMedia::Photo(types::MessageMediaPhoto {
                        spoiler: p.spoiler,
                        live_photo: false,
                        photo: Some(enums::Photo::Photo(Box::new(types::Photo {
                            has_stickers: false,
                            id: 1001,
                            access_hash: 2001,
                            file_reference: vec![1, 2, 3],
                            date: 1_760_000_000,
                            sizes: vec![],
                            video_sizes: None,
                            dc_id: 2,
                        }))),
                        ttl_seconds: None,
                        video: None,
                    })
                    .to_bytes(),
                ),
                enums::InputMedia::UploadedDocument(d) => Reply::Result(
                    enums::MessageMedia::Document(Box::new(types::MessageMediaDocument {
                        nopremium: false,
                        spoiler: d.spoiler,
                        video: true,
                        round: false,
                        voice: false,
                        document: Some(enums::Document::Document(Box::new(types::Document {
                            id: 1002,
                            access_hash: 2002,
                            file_reference: vec![4, 5, 6],
                            date: 1_760_000_000,
                            mime_type: d.mime_type,
                            size: 16,
                            thumbs: None,
                            video_thumbs: None,
                            dc_id: 2,
                            attributes: vec![],
                        }))),
                        alt_documents: None,
                        video_cover: None,
                        video_timestamp: None,
                        ttl_seconds: None,
                    }))
                    .to_bytes(),
                ),
                _ => Reply::Silence,
            };
        }
        if let Ok(req) = functions::messages::SendMultiMedia::from_bytes(data) {
            assert_eq!(req.effect, None);
            let confirmation = receipt(&req.multi_media);
            let items = req
                .multi_media
                .into_iter()
                .map(|m| {
                    let (is_photo, spoiler) = match m.media {
                        enums::InputMedia::Photo(p) => (true, p.spoiler),
                        enums::InputMedia::Document(d) => (false, d.spoiler),
                        _ => (false, false),
                    };
                    let has_bold = m.entities.as_ref().is_some_and(|ents| {
                        ents.iter()
                            .any(|e| matches!(e, enums::MessageEntity::Bold(_)))
                    });
                    (is_photo, m.message, has_bold, spoiler)
                })
                .collect();
            *slot.lock().expect("lock") = Some(SeenMultiMedia {
                silent: req.silent,
                invert_media: req.invert_media,
                items,
            });
            return confirmation;
        }
        Reply::Silence
    });

    app.client
        .dispatch(ClientCommand::OpenAlbumComposer { chat: CHAT });
    app.client.dispatch(ClientCommand::AddAlbumItem {
        chat: CHAT,
        file_name: "sunset.jpg".into(),
        mime_type: "image/jpeg".into(),
        bytes: vec![0xFF, 0xD8, 0xFF, 0xD9],
        caption: String::new(),
        spoiler: AlbumSpoilerMode::Visible,
    });
    app.client.dispatch(ClientCommand::AddAlbumItem {
        chat: CHAT,
        file_name: "clip.mp4".into(),
        mime_type: "video/mp4".into(),
        bytes: vec![0, 0, 0, 24, b'f', b't', b'y', b'p'],
        caption: "Clip first".into(),
        spoiler: AlbumSpoilerMode::Visible,
    });
    app.client.tick();
    assert_eq!(app.client.snapshot().album_composer.items.len(), 2);
    let photo_id = app.client.snapshot().album_composer.items[0].id;
    let video_id = app.client.snapshot().album_composer.items[1].id;

    // Move video up to slot #1, set bold caption + spoiler on photo (#2), set Above + Silent.
    app.client.dispatch(ClientCommand::MoveAlbumItem {
        item_id: video_id,
        direction: AlbumMoveDirection::Up,
    });
    app.client.dispatch(ClientCommand::UpdateAlbumItemCaption {
        item_id: photo_id,
        caption: "**Sunset** view".into(),
    });
    app.client.dispatch(ClientCommand::SetAlbumItemSpoiler {
        item_id: photo_id,
        spoiler: AlbumSpoilerMode::Spoiler,
    });
    app.client.dispatch(ClientCommand::SetAlbumCaptionPosition(
        AlbumCaptionPosition::Above,
    ));
    app.client
        .dispatch(ClientCommand::SetAlbumSendSilence(AlbumSendSilence::Silent));
    app.client.dispatch(ClientCommand::SendAlbum);
    app.client.tick();

    assert!(app.tick_until(
        |c| !c.snapshot().album_composer.sending && c.snapshot().album_composer.chat.is_none()
    ));
    let captured = seen
        .lock()
        .expect("lock")
        .take()
        .expect("sendMultiMedia sent");
    assert!(captured.silent);
    assert!(captured.invert_media);
    assert_eq!(captured.items.len(), 2);
    // Slot 0: Video ("Clip first")
    assert_eq!(
        captured.items[0],
        (false, "Clip first".into(), false, false)
    );
    // Slot 1: Photo ("Sunset view" with Bold entity + Spoiler)
    assert_eq!(captured.items[1], (true, "Sunset view".into(), true, true));
}

#[test]
fn album_rejects_secret_chat_unsupported_mime_and_item_limit() {
    let mut app = SignedIn::new(|_| Reply::Silence);

    app.client.dispatch(ClientCommand::OpenAlbumComposer {
        chat: ChatId::Secret(99),
    });
    app.client.tick();
    assert!(app.client.snapshot().album_composer.chat.is_none());
    assert!(
        app.client
            .snapshot()
            .album_composer
            .error
            .as_deref()
            .is_some_and(|e| e.contains("secret"))
    );

    app.client
        .dispatch(ClientCommand::OpenAlbumComposer { chat: CHAT });
    app.client.dispatch(ClientCommand::AddAlbumItem {
        chat: CHAT,
        file_name: "notes.pdf".into(),
        mime_type: "application/pdf".into(),
        bytes: vec![1, 2, 3],
        caption: String::new(),
        spoiler: AlbumSpoilerMode::Visible,
    });
    app.client.tick();
    assert!(app.client.snapshot().album_composer.items.is_empty());
    assert!(app.client.snapshot().album_composer.error.is_some());

    for i in 0..=MAX_ALBUM_ITEMS {
        app.client.dispatch(ClientCommand::AddAlbumItem {
            chat: CHAT,
            file_name: format!("p{i}.jpg"),
            mime_type: "image/jpeg".into(),
            bytes: vec![0xFF, 0xD8],
            caption: String::new(),
            spoiler: AlbumSpoilerMode::Visible,
        });
    }
    app.client.tick();
    assert_eq!(
        app.client.snapshot().album_composer.items.len(),
        MAX_ALBUM_ITEMS
    );
    assert!(
        app.client
            .snapshot()
            .album_composer
            .error
            .as_deref()
            .is_some_and(|e| e.contains("10"))
    );
}

fn load_album(app: &mut SignedIn) {
    app.client.dispatch(ClientCommand::LoadMessageEffects);
    assert!(app.tick_until(|c| c.snapshot_ref().effects_dice_emoji.available_effects.len() == 3));
    app.client
        .dispatch(ClientCommand::OpenAlbumComposer { chat: CHAT });
    for name in ["one.jpg", "two.jpg"] {
        app.client.dispatch(ClientCommand::AddAlbumItem {
            chat: CHAT,
            file_name: name.into(),
            mime_type: "image/jpeg".into(),
            bytes: vec![0xff, 0xd8, 0xff, 0xd9],
            caption: String::new(),
            spoiler: AlbumSpoilerMode::Visible,
        });
    }
    app.client.tick();
}

#[test]
fn a_private_album_keeps_its_own_effect_across_upload_failure_and_retry() {
    let mut attempt = 0;
    let mut photo_id = 0;
    let mut app = SignedIn::new(move |data| {
        if functions::messages::GetAvailableEffects::from_bytes(data).is_ok() {
            return media_effects();
        }
        if let Ok(req) = functions::messages::SendMultiMedia::from_bytes(data) {
            assert_eq!(req.effect, Some(46));
            assert_eq!(req.multi_media.len(), 2);
            assert!(!req.clear_draft);
            attempt += 1;
            if attempt == 1 {
                return Reply::Error(400, "MEDIA_INVALID".into());
            }
            return receipt(&req.multi_media);
        }
        album_upload(data, &mut photo_id)
    });
    load_album(&mut app);
    app.client
        .dispatch(ClientCommand::SelectMessageEffect(Some(31)));
    app.client.dispatch(ClientCommand::SetAlbumEffect {
        chat: CHAT,
        effect_id: Some(46),
    });
    app.client.dispatch(ClientCommand::SendAlbum);
    app.client.dispatch(ClientCommand::SetAlbumEffect {
        chat: CHAT,
        effect_id: None,
    });
    assert!(app.tick_until(|c| c.snapshot_ref().album_composer.error.is_some()));
    let snap = app.client.snapshot_ref();
    assert_eq!(snap.album_composer.effect_id, Some(46));
    assert_eq!(snap.effects_dice_emoji.selected_effect_id, Some(31));
    assert_eq!(snap.album_composer.items.len(), 2);
    app.client.dispatch(ClientCommand::SendAlbum);
    assert!(app.tick_until(|c| c.snapshot_ref().album_composer.chat.is_none()));
    let snap = app.client.snapshot_ref();
    assert!(snap.album_composer.effect_id.is_none());
    assert_eq!(snap.effects_dice_emoji.selected_effect_id, Some(31));
}

#[test]
fn album_effects_reject_locked_unknown_and_stale_choices_and_clear_on_close() {
    let mut app = SignedIn::new(|data| {
        if functions::messages::GetAvailableEffects::from_bytes(data).is_ok() {
            return media_effects();
        }
        Reply::Silence
    });
    load_album(&mut app);
    let choose = |chat, effect_id| ClientCommand::SetAlbumEffect { chat, effect_id };
    app.client.dispatch(choose(CHAT, Some(46)));
    for (id, reason) in [(77, "Premium"), (99, "no longer available")] {
        app.client.dispatch(choose(CHAT, Some(id)));
        app.client.tick();
        let album = &app.client.snapshot_ref().album_composer;
        assert_eq!(album.effect_id, Some(46));
        assert!(
            album
                .error
                .as_deref()
                .is_some_and(|err| err.contains(reason))
        );
    }
    app.client.dispatch(choose(CHAT, None));
    app.client.tick();
    assert!(app.client.snapshot_ref().album_composer.effect_id.is_none());
    assert!(app.client.snapshot_ref().album_composer.error.is_none());
    app.client.dispatch(choose(CHAT, Some(31)));
    app.client.dispatch(ClientCommand::CloseAlbumComposer);
    for chat in [ChatId::User(21), ChatId::Group(42), ChatId::Channel(68)] {
        app.client
            .dispatch(ClientCommand::OpenAlbumComposer { chat });
        app.client.dispatch(choose(CHAT, Some(31)));
        if !matches!(chat, ChatId::User(_)) {
            app.client.dispatch(choose(chat, Some(46)));
        }
        app.client.tick();
        assert!(app.client.snapshot_ref().album_composer.effect_id.is_none());
    }
}

pub(super) fn submit_photos(app: &mut SignedIn, chat: ChatId) {
    for name in ["first.jpg", "second.jpg"] {
        app.client.dispatch(ClientCommand::AddAlbumItem {
            chat,
            file_name: name.into(),
            mime_type: "image/jpeg".into(),
            bytes: vec![0xff, 0xd8, 0xff, 0xd9],
            caption: String::new(),
            spoiler: AlbumSpoilerMode::Visible,
        });
    }
    app.client.dispatch(ClientCommand::SendAlbum);
}

pub(super) fn album_upload(query: &[u8], photo_id: &mut i32) -> Reply {
    if functions::upload::SaveFilePart::from_bytes(query).is_ok() {
        return Reply::Result(true.to_bytes());
    }
    if functions::messages::UploadMedia::from_bytes(query).is_ok() {
        *photo_id += 1;
        return Reply::Result(crate::support::photo(*photo_id, 4).to_bytes());
    }
    Reply::Silence
}

#[test]
fn an_album_with_a_lost_receipt_reuses_each_message_id_on_manual_retry() {
    retry_album(None, false);
}

#[test]
fn losing_the_connection_before_album_submission_still_offers_upload_retry() {
    let mut app = SignedIn::new(|query| {
        assert!(functions::messages::SendMultiMedia::from_bytes(query).is_err());
        if functions::upload::SaveFilePart::from_bytes(query).is_ok() {
            return Reply::Disconnect;
        }
        Reply::Silence
    });
    app.client
        .dispatch(ClientCommand::OpenAlbumComposer { chat: CHAT });
    submit_photos(&mut app, CHAT);
    assert!(app.tick_until(|c| c.snapshot_ref().album_composer.error.is_some()));
    let draft = &app.client.snapshot_ref().album_composer;
    assert_eq!(
        draft.error.as_deref(),
        Some("Connection lost while uploading album. Tap Send to retry.")
    );
    assert_eq!(draft.items.len(), 2);
}

#[test]
fn a_partial_receipt_keeps_every_photo_after_restart() {
    let mut photo_id = 0;
    let mut app = SignedIn::new(move |query| {
        if let Ok(req) = functions::messages::SendMultiMedia::from_bytes(query) {
            return receipt(&req.multi_media[..1]);
        }
        album_upload(query, &mut photo_id)
    });
    app.client
        .dispatch(ClientCommand::OpenAlbumComposer { chat: CHAT });
    submit_photos(&mut app, CHAT);
    assert!(app.tick_until(|c| c.snapshot_ref().album_composer.error.is_some()));
    let album = &app.client.snapshot_ref().album_composer;
    assert!(album.paused && album.status_message.is_none());
    assert_eq!(album.items.len(), 2);
    super::offline_composer::restart(&mut app);
    let restored = &app.client.snapshot_ref().album_composer;
    assert!(restored.paused && !restored.sending);
    assert_eq!(restored.items.len(), 2);
}

#[test]
fn a_paused_album_keeps_the_order_and_original_files_until_explicit_discard() {
    use crangram_client::storage::STORE_NAMESPACE;
    use cranpose_services::BlobStore;

    use super::offline_composer::restart;
    let mut app = SignedIn::new(|query| {
        assert!(functions::messages::SendMultiMedia::from_bytes(query).is_err());
        Reply::Silence
    });
    app.client
        .dispatch(ClientCommand::OpenAlbumComposer { chat: CHAT });
    for (n, name) in [(1, "one.jpg"), (2, "two.jpg")] {
        app.client.dispatch(ClientCommand::AddAlbumItem {
            chat: CHAT,
            file_name: name.into(),
            mime_type: "image/jpeg".into(),
            bytes: vec![0xff, 0xd8, n, 0xff, 0xd9],
            caption: name.into(),
            spoiler: AlbumSpoilerMode::Spoiler,
        });
    }
    app.client.tick();
    let id = app.client.snapshot_ref().album_composer.items[1].id;
    app.client.dispatch(ClientCommand::MoveAlbumItem {
        item_id: id,
        direction: AlbumMoveDirection::Up,
    });
    app.client.dispatch(ClientCommand::SetAlbumCaptionPosition(
        AlbumCaptionPosition::Above,
    ));
    app.client
        .dispatch(ClientCommand::SetAlbumSendSilence(AlbumSendSilence::Silent));
    app.client.dispatch(ClientCommand::SendAlbum);
    app.client.tick();
    assert!(app.client.snapshot_ref().album_composer.sending);
    restart(&mut app);
    let originals: Vec<_> = app
        .blobs
        .list_keys(STORE_NAMESPACE)
        .expect("saved album")
        .into_iter()
        .filter(|key| {
            app.blobs
                .read(STORE_NAMESPACE, key)
                .expect("read file")
                .is_some_and(|data| matches!(data.as_slice(), [0xff, 0xd8, 1 | 2, 0xff, 0xd9]))
        })
        .collect();
    assert_eq!(originals.len(), 2);
    let restored = &app.client.snapshot_ref().album_composer;
    assert!(restored.paused && !restored.sending);
    assert_eq!(restored.caption_position, AlbumCaptionPosition::Above);
    assert_eq!(restored.silence, AlbumSendSilence::Silent);
    assert_eq!(restored.items.len(), 2);
    for (item, (n, name)) in restored.items.iter().zip([(2, "two.jpg"), (1, "one.jpg")]) {
        assert_eq!(item.file_name, name);
        assert_eq!(item.caption, name);
        assert_eq!(item.spoiler, AlbumSpoilerMode::Spoiler);
        assert_eq!(
            item.preview_bytes.as_deref(),
            Some(&[0xff, 0xd8, n, 0xff, 0xd9][..])
        );
    }
    app.client.dispatch(ClientCommand::UpdateAlbumItemCaption {
        item_id: id,
        caption: "Keep this edit".into(),
    });
    super::support::blobs::lock(&app.blobs.flushed).clear();
    app.client.dispatch(ClientCommand::KeepAlbumForLater);
    app.client.tick();
    assert!(app.client.snapshot_ref().album_composer.chat.is_none());
    restart(&mut app);
    assert_eq!(
        app.client.snapshot_ref().album_composer.items[0].caption,
        "Keep this edit"
    );
    assert!(
        super::support::blobs::lock(&app.blobs.flushed)
            .iter()
            .all(|key| !originals.contains(key))
    );
    app.client.dispatch(ClientCommand::CloseAlbumComposer);
    app.client.tick();
    for key in originals {
        assert!(
            app.blobs
                .read(STORE_NAMESPACE, &key)
                .expect("discard")
                .is_none()
        );
    }
    restart(&mut app);
    assert!(app.client.snapshot_ref().album_composer.chat.is_none());
}

#[test]
fn a_pending_album_is_private_to_its_account_and_logout_removes_the_original() {
    use crangram_client::storage::{
        STORE_NAMESPACE, load_session, save_account_session, save_session,
    };
    use cranpose_services::BlobStore;

    use super::offline_composer::restart;

    let mut app = SignedIn::new(|_| Reply::Silence);
    let original = load_session().expect("read").expect("owner");
    app.client
        .dispatch(ClientCommand::OpenAlbumComposer { chat: CHAT });
    submit_photos(&mut app, CHAT);
    app.client.tick();
    let has_photo = |app: &SignedIn| {
        app.blobs
            .list_keys(STORE_NAMESPACE)
            .expect("stored files")
            .iter()
            .any(|key| {
                app.blobs
                    .read(STORE_NAMESPACE, key)
                    .expect("file")
                    .as_deref()
                    == Some(&[0xff, 0xd8, 0xff, 0xd9][..])
            })
    };
    assert!(has_photo(&app));
    let mut other = original.clone();
    other.user_id = Some(8001);
    save_account_session(other.account_key().expect("second account"), &other).expect("save");
    save_session(&other).expect("activate");
    restart(&mut app);
    assert!(app.client.snapshot_ref().album_composer.chat.is_none());
    save_session(&original).expect("return");
    restart(&mut app);
    assert_eq!(app.client.snapshot_ref().album_composer.items.len(), 2);
    app.client.dispatch(ClientCommand::LogOut);
    assert!(app.tick_until(|c| c.snapshot_ref().accounts.active_account != original.account_key()));
    assert!(!has_photo(&app));
}

#[test]
fn losing_one_local_file_never_restores_a_partial_album() {
    use crangram_client::storage::STORE_NAMESPACE;
    use cranpose_services::BlobStore;
    let mut app = SignedIn::new(|_| Reply::Silence);
    let original = [0xff, 0xd8, 19, 0xff, 0xd9];
    app.client
        .dispatch(ClientCommand::OpenAlbumComposer { chat: CHAT });
    app.client.dispatch(ClientCommand::AddAlbumItem {
        chat: CHAT,
        file_name: "unique.jpg".into(),
        mime_type: "image/jpeg".into(),
        bytes: original.to_vec(),
        caption: "first".into(),
        spoiler: AlbumSpoilerMode::Visible,
    });
    submit_photos(&mut app, CHAT);
    app.client.tick();
    let key = app
        .blobs
        .list_keys(STORE_NAMESPACE)
        .expect("stored files")
        .into_iter()
        .find(|name| {
            app.blobs
                .read(STORE_NAMESPACE, name)
                .expect("read")
                .as_deref()
                == Some(&original[..])
        })
        .expect("the original must be durable before uploading");
    app.blobs
        .write(STORE_NAMESPACE, &key, &[0; 5])
        .expect("damaged file");
    super::offline_composer::restart(&mut app);
    assert!(app.client.snapshot_ref().album_composer.items.is_empty());
    assert!(
        app.client
            .snapshot_ref()
            .status_banner
            .as_deref()
            .is_some_and(|msg| msg.contains("full album"))
    );
}

#[test]
fn a_disconnected_scheduled_album_keeps_the_item_ids_and_the_delivery_date() {
    scheduled_retry(false);
}

#[test]
fn a_scheduled_album_only_restores_in_its_original_topic() {
    scheduled_retry(true);
}

fn scheduled_retry(restart: bool) {
    use crangram_client::{ScheduleDate, schedule_now};

    use super::{forum::FORUM, offline_composer::AfterReconnect, topic_actions::forum_with};
    let chat = ChatId::Channel(FORUM);
    let at = i32::try_from(schedule_now() + 3600).expect("future");
    let date = Some(ScheduleDate::At(at));
    let mut photo_id = 0;
    let mut sent = None;
    let mut app = forum_with(move |query| {
        if let Ok(req) = functions::channels::GetMessages::from_bytes(query) {
            return album_original(
                req,
                Some(super::forum::message(
                    75,
                    super::forum::DAY,
                    "🦀 notes",
                    Some(42),
                )),
            );
        }
        if let Ok(req) = functions::messages::SendMultiMedia::from_bytes(query) {
            assert_eq!(req.schedule_date, Some(at));
            let Some(enums::InputReplyTo::Message(reply)) = req.reply_to else {
                panic!("missing topic reply")
            };
            assert_eq!(reply.top_msg_id, Some(42));
            assert_eq!(reply.reply_to_msg_id, 75);
            assert_eq!(reply.quote_text.as_deref(), Some("notes"));
            assert_eq!(reply.quote_offset, Some(3));
            let ids: Vec<_> = req.multi_media.iter().map(|v| v.random_id).collect();
            if let Some(ref first) = sent {
                assert_eq!(first, &ids);
                return queued_album(at, [42, 42]);
            }
            sent = Some(ids);
            return Reply::Disconnect;
        }
        album_upload(query, &mut photo_id)
    });
    app.client.dispatch(ClientCommand::SelectForumTopic {
        chat,
        topic_id: Some(42),
    });
    app.client.dispatch(ClientCommand::ComposeAlbum {
        target: crangram_client::client::DraftTarget {
            chat,
            topic_id: Some(42),
        },
        reply: Some(crangram_client::DraftReply::Local(
            crangram_client::AttachmentReply {
                message_id: 75,
                quote: crangram_client::MessageQuote::selected("🦀 notes", &[], 5, 10),
            },
        )),
    });
    app.client
        .dispatch(ClientCommand::SetAlbumSchedule { chat, date });
    submit_photos(&mut app, chat);
    assert!(app.tick_until(|c| c.snapshot_ref().album_composer.error.is_some()));
    let draft = &app.client.snapshot_ref().album_composer;
    assert_eq!(draft.schedule, date);
    assert_eq!(
        draft.error.as_deref(),
        Some("Delivery unconfirmed. Check scheduled messages before retrying.")
    );
    let _clock = AfterReconnect::advance();
    if restart {
        super::offline_composer::restart(&mut app);
        assert!(app.client.snapshot_ref().album_composer.chat.is_none());
        app.client.dispatch(ClientCommand::OpenChat(Some(chat)));
        app.client.dispatch(ClientCommand::SelectForumTopic {
            chat,
            topic_id: Some(1),
        });
        app.client.tick();
        assert!(app.client.snapshot_ref().album_composer.chat.is_none());
        app.client.dispatch(ClientCommand::SelectForumTopic {
            chat,
            topic_id: Some(42),
        });
        app.client.tick();
        let restored = &app.client.snapshot_ref().album_composer;
        assert_eq!(restored.schedule, date);
        assert!(restored.paused && !restored.sending);
    } else {
        assert!(app.tick_until(|c| c.snapshot_ref().connection.can_submit_message()));
    }
    app.client.dispatch(ClientCommand::SendAlbum);
    assert!(app.tick_until(|c| c.snapshot_ref().album_composer.chat.is_none()));
}

#[test]
fn editing_after_an_uncertain_album_send_starts_a_new_submission() {
    retry_album(Some("Updated caption"), false);
}

#[test]
fn restart_offers_the_unconfirmed_album_and_reuses_ids_only_if_unchanged() {
    retry_album(None, true);
    retry_album(Some("After restart"), true);
}

fn retry_album(edit: Option<&'static str>, restart: bool) {
    use super::offline_composer::AfterReconnect;
    let mut photo_id = 0;
    let mut submitted: Option<Vec<i64>> = None;
    let mut app = SignedIn::new(move |query| {
        if let Ok(req) = functions::messages::SendMultiMedia::from_bytes(query) {
            let ids: Vec<_> = req.multi_media.iter().map(|item| item.random_id).collect();
            assert_eq!(ids.len(), 2);
            assert_ne!(ids[0], ids[1]);
            let Some(first) = &submitted else {
                submitted = Some(ids);
                return Reply::Disconnect;
            };
            if let Some(caption) = edit {
                assert_eq!(req.multi_media[0].message, caption);
                assert!(ids.iter().all(|id| !first.contains(id)));
            } else {
                assert_eq!(first, &ids);
            }
            return Reply::Result(
                types::Updates {
                    updates: ids
                        .into_iter()
                        .zip([101, 102])
                        .map(|(random_id, id)| {
                            enums::Update::MessageId(types::UpdateMessageId { random_id, id })
                        })
                        .collect(),
                    chats: vec![],
                    users: vec![],
                    date: 1_760_000_010,
                    seq: 1,
                }
                .to_bytes(),
            );
        }
        album_upload(query, &mut photo_id)
    });
    app.client
        .dispatch(ClientCommand::OpenAlbumComposer { chat: CHAT });
    submit_photos(&mut app, CHAT);
    assert!(app.tick_until(|c| c.snapshot_ref().album_composer.error.is_some()));
    let draft = &app.client.snapshot_ref().album_composer;
    assert!(!draft.sending);
    assert_eq!(draft.items.len(), 2);
    assert_eq!(
        draft.error.as_deref(),
        Some("Delivery unconfirmed. Check this chat before retrying.")
    );
    let _clock = AfterReconnect::advance();
    if restart {
        super::offline_composer::restart(&mut app);
    } else {
        assert!(app.tick_until(|c| c.snapshot_ref().connection.can_submit_message()));
    }
    let draft = &app.client.snapshot_ref().album_composer;
    assert_eq!(draft.chat, Some(CHAT));
    assert!(!draft.sending);
    assert_eq!(draft.items.len(), 2);
    assert!(
        draft
            .error
            .as_deref()
            .is_some_and(|s| s.contains("unconfirmed"))
    );
    let item_id = draft.items[0].id;
    if let Some(caption) = edit {
        app.client.dispatch(ClientCommand::UpdateAlbumItemCaption {
            item_id,
            caption: caption.into(),
        });
    }
    app.client.dispatch(ClientCommand::SendAlbum);
    assert!(app.tick_until(|c| c.snapshot_ref().album_composer.chat.is_none()));
    if restart {
        super::offline_composer::restart(&mut app);
        assert!(app.client.snapshot_ref().album_composer.chat.is_none());
    }
}

#[test]
fn album_addresses_the_original_forum_topic_and_leaves_general_and_all_unthreaded() {
    use super::{forum::FORUM, topic_actions::forum_with};
    let chat = ChatId::Channel(FORUM);
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&seen);
    let mut photo_id = 0;
    let mut app = forum_with(move |query| {
        if let Ok(req) = functions::messages::SendMultiMedia::from_bytes(query) {
            assert!(!req.clear_draft);
            assert!(
                matches!(req.peer, enums::InputPeer::Channel(channel) if channel.channel_id == FORUM)
            );
            let ids = req.reply_to.map(|header| {
                let enums::InputReplyTo::Message(parent) = header else {
                    panic!("missing forum reply")
                };
                (parent.reply_to_msg_id, parent.top_msg_id)
            });
            log.lock().expect("sent albums").push(ids);
            return receipt(&req.multi_media);
        }
        album_upload(query, &mut photo_id)
    });
    for (index, topic_id) in [Some(42), Some(crangram_client::TopicHistory::GENERAL), None]
        .into_iter()
        .enumerate()
    {
        app.client
            .dispatch(ClientCommand::SelectForumTopic { chat, topic_id });
        app.client
            .dispatch(ClientCommand::OpenAlbumComposer { chat });
        submit_photos(&mut app, chat);
        app.client.dispatch(ClientCommand::SelectForumTopic {
            chat,
            topic_id: Some(42),
        });
        assert!(
            app.tick_until(|c| seen.lock().expect("album requests").len() == index + 1
                && c.snapshot_ref().album_composer.chat.is_none())
        );
    }
    assert_eq!(
        *seen.lock().expect("albums"),
        [Some((42, None)), None, None]
    );
}

#[test]
fn album_quotes_survive_a_topic_switch_and_a_late_picker_cannot_reopen_a_closed_album() {
    use super::{forum::FORUM, topic_actions::forum_with};
    let chat = ChatId::Channel(FORUM);
    let mut photo_id = 0;
    let mut app = forum_with(move |data| {
        if let Ok(req) = functions::channels::GetMessages::from_bytes(data) {
            return album_original(
                req,
                Some(super::forum::message(
                    75,
                    super::forum::DAY,
                    "🦀 notes",
                    Some(42),
                )),
            );
        }
        if let Ok(req) = functions::messages::SendMultiMedia::from_bytes(data) {
            let Some(enums::InputReplyTo::Message(header)) = req.reply_to else {
                panic!("missing quote")
            };
            assert_eq!(header.top_msg_id, Some(42));
            assert_eq!(header.reply_to_msg_id, 75);
            assert_eq!(header.quote_text.as_deref(), Some("notes"));
            assert_eq!(header.quote_offset, Some(3));
            return receipt(&req.multi_media);
        }
        album_upload(data, &mut photo_id)
    });
    let target = crangram_client::client::DraftTarget {
        chat,
        topic_id: Some(42),
    };
    let open = || ClientCommand::ComposeAlbum {
        target,
        reply: Some(crangram_client::DraftReply::Local(
            crangram_client::AttachmentReply {
                message_id: 75,
                quote: crangram_client::MessageQuote::selected("🦀 notes", &[], 5, 10),
            },
        )),
    };
    app.client.dispatch(open());
    app.client.tick();
    assert!(app.client.snapshot_ref().album_composer.chat.is_none());
    app.client.dispatch(ClientCommand::SelectForumTopic {
        chat,
        topic_id: Some(42),
    });
    app.client.dispatch(open());
    app.client.tick();
    assert!(app.client.snapshot_ref().album_composer.reply.is_some());
    submit_photos(&mut app, chat);
    app.client.dispatch(ClientCommand::SelectForumTopic {
        chat,
        topic_id: Some(crangram_client::TopicHistory::GENERAL),
    });
    assert!(app.tick_until(|c| c.snapshot_ref().album_composer.status_message.is_some()));
    app.client
        .dispatch(ClientCommand::OpenAlbumComposer { chat });
    app.client.dispatch(ClientCommand::CloseAlbumComposer);
    app.client.dispatch(ClientCommand::AddAlbumItem {
        chat,
        file_name: "late.jpg".into(),
        mime_type: "image/jpeg".into(),
        bytes: vec![1],
        caption: String::new(),
        spoiler: AlbumSpoilerMode::Visible,
    });
    app.client.tick();
    assert!(app.client.snapshot_ref().album_composer.chat.is_none());
    assert!(app.client.snapshot_ref().album_composer.items.is_empty());
}

fn queued_album(at: i32, topics: [i32; 2]) -> Reply {
    queued_album_with_mappings(at, topics, vec![])
}

fn queued_album_with_mappings(at: i32, topics: [i32; 2], mut updates: Vec<enums::Update>) -> Reply {
    updates.extend(topics.into_iter().zip([24, 25]).map(|(topic, id)| {
        let mut message = super::forum::message(id, at, "Photo", Some(topic));
        if let enums::Message::Message(m) = &mut message {
            m.out = true;
            m.grouped_id = Some(87);
        }
        enums::Update::NewScheduledMessage(types::UpdateNewScheduledMessage { message })
    }));
    Reply::Result(
        types::Updates {
            updates,
            users: vec![],
            chats: vec![],
            date: at,
            seq: 1,
        }
        .to_bytes(),
    )
}

#[test]
fn scheduled_album_requires_every_photo_in_the_captured_topic_and_keeps_its_date_on_retry() {
    use crangram_client::{ScheduleDate, schedule_now};

    use super::{forum::FORUM, topic_actions::forum_with};
    let chat = ChatId::Channel(FORUM);
    let at = i32::try_from(schedule_now() + 3600).expect("future");
    let date = Some(ScheduleDate::At(at));
    let mut photo_id = 0;
    let mut attempt = 0;
    let mut app = forum_with(move |data| {
        if let Ok(req) = functions::messages::SendMultiMedia::from_bytes(data) {
            assert_eq!(req.schedule_date, Some(at));
            assert_eq!(req.multi_media.len(), 2);
            assert!(req.silent && !req.clear_draft);
            assert!(
                matches!(req.reply_to, Some(enums::InputReplyTo::Message(header)) if header.reply_to_msg_id == 42)
            );
            attempt += 1;
            let topics = if attempt == 1 { [42, 91] } else { [42, 42] };
            let ids = if attempt == 2 { [24, 26] } else { [24, 25] };
            let mappings = req
                .multi_media
                .iter()
                .zip(ids)
                .map(|(item, id)| {
                    enums::Update::MessageId(types::UpdateMessageId {
                        random_id: item.random_id,
                        id,
                    })
                })
                .collect();
            return queued_album_with_mappings(at, topics, mappings);
        }
        album_upload(data, &mut photo_id)
    });
    app.client.dispatch(ClientCommand::SelectForumTopic {
        chat,
        topic_id: Some(42),
    });
    app.client
        .dispatch(ClientCommand::OpenAlbumComposer { chat });
    app.client
        .dispatch(ClientCommand::SetAlbumSchedule { chat, date });
    app.client
        .dispatch(ClientCommand::SetAlbumSendSilence(AlbumSendSilence::Silent));
    submit_photos(&mut app, chat);
    app.client
        .dispatch(ClientCommand::SetAlbumSchedule { chat, date: None });
    app.client.dispatch(ClientCommand::SelectForumTopic {
        chat,
        topic_id: None,
    });
    assert!(app.tick_until(|c| c.snapshot_ref().album_composer.error.is_some()));
    let pending = &app.client.snapshot_ref().album_composer;
    assert_eq!(pending.schedule, date);
    assert_eq!(pending.items.len(), 2);
    assert!(
        pending
            .error
            .as_deref()
            .is_some_and(|message| message.contains("confirm"))
    );
    app.client.dispatch(ClientCommand::SendAlbum);
    assert!(app.tick_until(|c| c.snapshot_ref().album_composer.error.is_some()));
    assert_eq!(app.client.snapshot_ref().album_composer.items.len(), 2);
    app.client.dispatch(ClientCommand::SendAlbum);
    assert!(app.tick_until(|c| c.snapshot_ref().album_composer.chat.is_none()));
    let snap = app.client.snapshot_ref();
    assert!(snap.album_composer.schedule.is_none());
    assert_eq!(
        snap.status_banner.as_deref(),
        Some("Album scheduled (2 items).")
    );
}

#[test]
fn an_invalid_or_unavailable_album_schedule_never_falls_back_to_immediate_delivery() {
    use crangram_client::{ScheduleDate, schedule_now};

    use super::{forum::FORUM, topic_actions::forum_with};
    let chat = ChatId::Channel(FORUM);
    let mut photo_id = 0;
    let mut app = forum_with(move |query| {
        if let Ok(req) = functions::messages::SendMultiMedia::from_bytes(query) {
            assert_eq!(req.schedule_date, None);
            return receipt(&req.multi_media);
        }
        album_upload(query, &mut photo_id)
    });
    app.client
        .dispatch(ClientCommand::OpenAlbumComposer { chat });
    let past = ScheduleDate::At(i32::try_from(schedule_now() - 1).expect("past"));
    app.client.dispatch(ClientCommand::SetAlbumSchedule {
        chat,
        date: Some(past),
    });
    submit_photos(&mut app, chat);
    app.client.tick();
    assert!(!app.client.snapshot_ref().album_composer.sending);
    assert!(app.client.snapshot_ref().album_composer.error.is_some());
    app.client.dispatch(ClientCommand::SetAlbumSchedule {
        chat,
        date: Some(ScheduleDate::WhenOnline),
    });
    app.client.dispatch(ClientCommand::SetAlbumSchedule {
        chat: CHAT,
        date: None,
    });
    app.client.dispatch(ClientCommand::SendAlbum);
    app.client.tick();
    let album = &app.client.snapshot_ref().album_composer;
    assert_eq!(album.schedule, Some(ScheduleDate::WhenOnline));
    assert!(!album.sending && album.error.is_some());
    app.client
        .dispatch(ClientCommand::SetAlbumSchedule { chat, date: None });
    app.client.dispatch(ClientCommand::SendAlbum);
    assert!(app.tick_until(|c| c.snapshot_ref().album_composer.chat.is_none()));
}

fn album_original(
    req: functions::channels::GetMessages,
    original: Option<enums::Message>,
) -> Reply {
    assert!(
        matches!(req.channel, enums::InputChannel::InputChannel(ch) if ch.channel_id == super::forum::FORUM)
    );
    assert!(matches!(req.id.as_slice(), [enums::InputMessage::Id(id)] if id.id == 75));
    Reply::Result(
        types::messages::Messages {
            messages: original.into_iter().collect(),
            topics: vec![],
            chats: vec![],
            users: vec![],
        }
        .to_bytes(),
    )
}

#[test]
fn edited_deleted_protected_or_moved_album_quotes_keep_the_photos_for_retry() {
    use crangram_client::{AttachmentReply, DraftReply, MessageQuote, client::DraftTarget};

    use super::{
        forum::{DAY, FORUM, message},
        topic_actions::forum_with,
    };

    let chat = ChatId::Channel(FORUM);
    let mut reformatted = message(75, DAY, "🦀 notes", Some(42));
    if let enums::Message::Message(row) = &mut reformatted {
        row.entities = Some(vec![enums::MessageEntity::Spoiler(
            types::MessageEntitySpoiler {
                offset: 3,
                length: 5,
            },
        )]);
    }
    let mut protected = message(75, DAY, "🦀 notes", Some(42));
    if let enums::Message::Message(row) = &mut protected {
        row.noforwards = true;
    }
    let mut originals = [
        Some(message(75, DAY, "🦀 words", Some(42))),
        Some(reformatted),
        Some(protected),
        Some(message(75, DAY, "🦀 notes", Some(82))),
        None,
    ]
    .into_iter();
    let cases = originals.len();
    let mut photo_id = 0;
    let mut app = forum_with(move |query| {
        if let Ok(req) = functions::channels::GetMessages::from_bytes(query) {
            assert!(photo_id >= 2);
            return album_original(
                req,
                originals.next().expect("no lookup after quote removal"),
            );
        }
        if let Ok(req) = functions::messages::SendMultiMedia::from_bytes(query) {
            assert_eq!(originals.len(), 0);
            let Some(enums::InputReplyTo::Message(reply)) = req.reply_to else {
                panic!("topic missing")
            };
            assert_eq!(reply.reply_to_msg_id, 42);
            assert!(reply.quote_text.is_none());
            assert_eq!(req.multi_media.len(), 2);
            return receipt(&req.multi_media);
        }
        album_upload(query, &mut photo_id)
    });
    let target = DraftTarget {
        chat,
        topic_id: Some(42),
    };
    let reply = DraftReply::Local(AttachmentReply {
        message_id: 75,
        quote: MessageQuote::selected("🦀 notes", &[], 5, 10),
    });
    app.client.dispatch(ClientCommand::SelectForumTopic {
        chat,
        topic_id: target.topic_id,
    });
    app.client.dispatch(ClientCommand::ComposeAlbum {
        target,
        reply: Some(reply.clone()),
    });
    submit_photos(&mut app, chat);
    for attempt in 0..cases {
        if attempt != 0 {
            app.client.dispatch(ClientCommand::SendAlbum);
        }
        assert!(app.tick_until(|c| {
            c.snapshot_ref()
                .album_composer
                .error
                .as_deref()
                .is_some_and(|error| error.contains("quote"))
        }));
        let album = &app.client.snapshot_ref().album_composer;
        assert!(!album.sending && album.paused);
        assert_eq!(album.items.len(), 2);
        assert_eq!(album.reply.as_ref(), Some(&reply));
    }
    app.client
        .dispatch(ClientCommand::ClearAlbumReply { chat, reply });
    app.client.dispatch(ClientCommand::SendAlbum);
    assert!(app.tick_until(|c| c.snapshot_ref().album_composer.status_message.is_some()));
}
