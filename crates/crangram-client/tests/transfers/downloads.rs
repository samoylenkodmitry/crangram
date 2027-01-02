//! A file of a chat loads to the disk and goes to the Save dialog.

use std::{fs, sync::Arc};

use crangram_client::{
    TelegramClient,
    media::{CloudDocKind, DownloadTarget, MediaQueue, PartsFor},
    model::{
        ChatMessage, ClientCommand, DownloadAction, DownloadStatus, ExportContent,
        MessageAttachment,
    },
    storage::{STORE_NAMESPACE, media_blob_key, message_media_cache_key},
};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{enums, functions, types},
};
use cranpose_services::{BlobStore, MediaByteSource, MediaCache, ProgressiveMedia};
use tempfile::TempDir;

use crate::support::{
    CHAT, Reply, SignedIn,
    blobs::{Blobs, lock},
    calls,
    cinema::{
        Asked, FILM, PART, cinema, film, film_message, film_message_of, play, read, settle, stream,
        wait_for_film, wait_for_whole_film,
    },
    file, file_part, history,
};

const COPY: i32 = 42;

fn save(app: &mut SignedIn, message_id: i32) -> Vec<u8> {
    request_export(app, message_id);
    exported_bytes(app)
}

fn request_export(app: &mut SignedIn, message_id: i32) {
    app.client.dispatch(ClientCommand::RequestExportMedia {
        chat: CHAT,
        message_id: i64::from(message_id),
    });
}

fn exported_bytes(app: &mut SignedIn) -> Vec<u8> {
    assert!(app.tick_until(|client| client.snapshot_ref().pending_export.is_some()));
    let export = app.client.snapshot_ref().pending_export.clone();
    match export.expect("an export").content {
        ExportContent::Gallery(..) => panic!("unexpected photo export"),
        ExportContent::File(media) => fs::read(media.path().expect("a whole file")),
        ExportContent::Bytes(bytes) => Ok(bytes.to_vec()),
    }
    .expect("the bytes of the file")
}

fn download(app: &mut SignedIn) {
    app.client.dispatch(ClientCommand::DownloadDocument {
        chat: CHAT,
        message_id: i64::from(FILM),
    });
}

// Each part of the file came from the data center one time.
fn assert_each_part_once(asked: &Asked, size: usize) {
    let mut offsets = lock(asked).clone();
    offsets.sort_unstable();
    let parts: Vec<_> = (0..size).step_by(PART).collect();
    assert_eq!(offsets, parts);
}

#[test]
fn a_save_during_the_film_asks_only_for_the_missing_parts() {
    let size = (8 << 20) + 5;
    let (asked, answer) = cinema(size, |_| None);
    let mut app = SignedIn::new(answer);
    let stream = play(&mut app, size);
    let middle = 3 << 20;
    read(&mut app, &stream, middle, 2 << 20).unwrap();

    assert!(save(&mut app, FILM) == film(0..size));

    assert_each_part_once(&asked, size);
    wait_for_whole_film(&mut app);
    assert!(read(&mut app, &stream, 0, size).unwrap() == film(0..size));
    assert_each_part_once(&asked, size);
}

#[test]
fn a_save_after_the_film_asks_only_for_the_missing_parts() {
    let size = (8 << 20) + 5;
    let (asked, answer) = cinema(size, |_| None);
    let mut app = SignedIn::new(answer);
    let stream = play(&mut app, size);
    read(&mut app, &stream, 0, 2 << 20).unwrap();
    settle(&mut app);
    drop(stream);

    assert!(save(&mut app, FILM) == film(0..size));

    assert_each_part_once(&asked, size);
}

#[test]
fn a_cleared_cache_shows_in_the_message_and_the_file_loads_again() {
    let size = (3 << 20) + 5;
    let (_, answer) = cinema(size, |_| None);
    let mut app = SignedIn::new(answer);
    wait_for_film(&mut app);
    download(&mut app);
    wait_for_whole_film(&mut app);

    assert_eq!(
        app.client.storage_scan().measure().total_bytes(),
        size as u64
    );
    app.client.dispatch(ClientCommand::ClearCache);
    wait_for_film(&mut app);
    assert_eq!(app.client.storage_scan().measure().total_bytes(), 0);

    download(&mut app);
    wait_for_whole_film(&mut app);
    assert!(save(&mut app, FILM) == film(0..size));
}

#[test]
fn autoplay_uses_only_complete_cached_video_and_never_requests_missing_parts() {
    use crangram_client::{AutoplayMedia, MediaStream};

    let size = PART + 71;
    let (asked, answer) = cinema(size, |_| None);
    let mut app = SignedIn::new(answer);
    wait_for_film(&mut app);
    let preview = |app: &mut SignedIn| {
        let reader = MediaStream::new(CHAT, i64::from(FILM), size as u64);
        app.client
            .dispatch(ClientCommand::PreviewCachedVideo(reader.clone()));
        read(app, &reader, 0, 32)
    };
    let enable = |enabled| ClientCommand::SetMediaAutoplay(AutoplayMedia::Videos(enabled));
    app.client.dispatch(enable(true));
    assert!(preview(&mut app).is_err());
    assert!(lock(&asked).is_empty());

    download(&mut app);
    wait_for_whole_film(&mut app);
    lock(&asked).clear();
    assert_eq!(preview(&mut app).expect("local film"), film(0..32));
    app.client.dispatch(enable(false));
    assert!(preview(&mut app).is_err());
    assert!(lock(&asked).is_empty());
}

#[test]
fn a_file_of_a_download_plays_and_saves_without_a_request() {
    let size = (3 << 20) + 5;
    let (asked, answer) = cinema(size, |_| None);
    let mut app = SignedIn::new(answer);
    wait_for_film(&mut app);
    download(&mut app);
    wait_for_whole_film(&mut app);
    lock(&asked).clear();

    let stream = stream(&mut app, FILM, size);
    let end = size - 1000;
    assert_eq!(read(&mut app, &stream, end, 2000).unwrap(), film(end..size));
    assert!(save(&mut app, FILM) == film(0..size));

    assert_eq!(*lock(&asked), [0_usize; 0]);
}

#[test]
fn a_file_over_64_mebibytes_goes_to_the_save_dialog() {
    let size = (64 << 20) + 7;
    let (asked, answer) = cinema(size, |_| None);
    let mut app = SignedIn::new(answer);
    wait_for_film(&mut app);

    request_export(&mut app, FILM);
    // The test clock limits a stalled part. A busy host can take longer for the whole file.
    for count in 1..=size.div_ceil(PART) {
        assert!(
            app.tick_until(|_| lock(&asked).len() >= count),
            "request for part {count}"
        );
    }
    assert!(exported_bytes(&mut app) == film(0..size));

    assert_each_part_once(&asked, size);
}

enum TransferAfterEdit {
    FinishLocally,
    Cancel,
}

fn save_while_the_message_changes(
    change: enums::Update,
    expected: TransferAfterEdit,
    changed: impl Fn(&[ChatMessage]) -> bool,
) {
    let size = (16 << 20) + 5;
    let (asked, film_answer) = cinema(size, |_| None);
    let update = types::UpdateShort {
        update: change,
        date: 1,
    };
    let mut app = SignedIn::new(film_answer);
    wait_for_film(&mut app);

    request_export(&mut app, FILM);
    assert!(app.tick_until(|_| !lock(&asked).is_empty()));
    assert_eq!(app.client.snapshot_ref().downloads.len(), 1);
    app.deliver(update.to_bytes());
    assert!(app.tick_until(|client| changed(&client.snapshot_ref().active_messages)));
    match expected {
        TransferAfterEdit::FinishLocally => {
            assert_eq!(app.client.snapshot_ref().downloads.len(), 1);
            assert!(app.tick_until(|client| client.snapshot_ref().downloads.is_empty()));
            assert_each_part_once(&asked, size);
        }
        TransferAfterEdit::Cancel => {
            assert!(app.client.snapshot_ref().downloads.is_empty());
            settle(&mut app);
            assert!(
                lock(&asked).len() < size.div_ceil(PART),
                "the old file must stop"
            );
        }
    }
    let state = app.client.snapshot_ref();
    assert!(state.pending_export.is_none());
    for message in &state.active_messages {
        if !message.protected
            && let Some(MessageAttachment::Video {
                downloaded,
                downloading,
                ..
            }) = &message.attachment
        {
            assert!(
                !downloaded && !downloading,
                "the replacement has not been requested"
            );
        }
    }
    assert_eq!(
        state.status_banner.as_deref(),
        Some("This file can no longer be saved")
    );
}

#[test]
fn a_file_of_a_message_that_is_deleted_meanwhile_stays_in_the_app() {
    let change = enums::Update::DeleteMessages(types::UpdateDeleteMessages {
        messages: vec![FILM],
        pts: 1,
        pts_count: 1,
    });
    save_while_the_message_changes(
        change,
        TransferAfterEdit::FinishLocally,
        <[ChatMessage]>::is_empty,
    );
}

#[test]
fn a_file_of_a_message_that_is_protected_meanwhile_stays_in_the_app() {
    let change = enums::Update::EditMessage(types::UpdateEditMessage {
        message: protected_film((16 << 20) + 5),
        pts: 1,
        pts_count: 1,
    });
    save_while_the_message_changes(change, TransferAfterEdit::FinishLocally, |messages| {
        messages.iter().any(|message| message.protected)
    });
}

fn film_edit(document: i32, size: usize) -> enums::Update {
    let bytes = history(&[(FILM, film_message_of(document, size))]);
    let mut page = types::messages::Messages::from_bytes(&bytes).expect("history");
    let mut message = page.messages.pop().expect("replacement");
    if let enums::Message::Message(film) = &mut message {
        film.message = "Replacement".into();
        film.edit_date = Some(film.date + 1);
    }
    enums::Update::EditMessage(types::UpdateEditMessage {
        message,
        pts: 1,
        pts_count: 1,
    })
}

#[test]
fn replacing_a_file_with_another_of_the_same_size_during_save_keeps_the_old_file_private() {
    let change = film_edit(FILM + 1, (16 << 20) + 5);
    save_while_the_message_changes(change, TransferAfterEdit::Cancel, |messages| {
        messages.iter().any(|message| message.text == "Replacement")
    });
}

fn queued_file_export(size: usize) -> (SignedIn, crangram_client::model::MediaExport) {
    let (_, answer) = cinema(size, |_| None);
    let mut app = SignedIn::new(answer);
    wait_for_film(&mut app);
    request_export(&mut app, FILM);
    assert!(app.tick_until(|client| client.snapshot_ref().pending_export.is_some()));
    let retained = app
        .client
        .snapshot_ref()
        .pending_export
        .clone()
        .expect("file for Save");
    (app, retained)
}

#[test]
fn a_queued_export_survives_a_caption_edit_but_not_a_new_document() {
    let size = PART * 2;
    let (mut app, retained) = queued_file_export(size);

    for (pts, document) in [(1, FILM), (2, COPY)] {
        let enums::Update::EditMessage(mut edit) = film_edit(document, size) else {
            panic!("expected a message edit");
        };
        edit.pts = pts;
        app.deliver(
            types::UpdateShort {
                update: enums::Update::EditMessage(edit),
                date: pts,
            }
            .to_bytes(),
        );
        assert_eq!(
            app.client.snapshot_ref().pending_export.is_some(),
            document == FILM
        );
        assert_eq!(app.client.can_export(&retained), document == FILM);
    }
    assert!(matches!(retained.content, ExportContent::File(_)));
}

#[test]
fn locking_the_app_revokes_the_queue_and_the_open_picker() {
    let (mut app, retained) = queued_file_export(PART * 2);
    let lock = app.client.app_lock();
    lock.set_pin(None, "321098").expect("enable local test PIN");
    assert!(app.client.can_export(&retained));
    let picked = lock.content_access().expect("authorized file picker");
    lock.lock_now();
    assert!(lock.content_access().is_none());
    assert!(!app.client.can_export(&retained));
    // No repository step separates the lock from the next unlock.
    lock.unlock_with_pin("321098").expect("unlock");
    assert_ne!(lock.content_access().expect("new visit"), picked);
    assert!(!app.client.can_export(&retained));
    app.client.tick();
    assert!(app.client.snapshot_ref().pending_export.is_none());

    request_export(&mut app, FILM);
    assert!(app.tick_until(|client| client.snapshot_ref().pending_export.is_some()));
    let next = app
        .client
        .snapshot_ref()
        .pending_export
        .as_ref()
        .expect("fresh request");
    assert!(app.client.can_export(next));
    assert!(!app.client.can_export(&retained));
}

#[test]
fn a_picker_cannot_save_the_file_after_the_message_becomes_protected() {
    let size = PART * 2;
    let (mut app, retained) = queued_file_export(size);
    app.client.dispatch(ClientCommand::ClearPendingExport);
    app.client.tick();
    assert!(app.client.can_export(&retained));
    app.deliver(
        types::UpdateShort {
            update: enums::Update::EditMessage(types::UpdateEditMessage {
                message: protected_film(size),
                pts: 1,
                pts_count: 1,
            }),
            date: 1,
        }
        .to_bytes(),
    );
    assert!(!app.client.can_export(&retained));
}

#[test]
fn a_stopped_download_goes_on_from_its_last_part() {
    let size = (8 << 20) + 5;
    let (asked, answer) = cinema(size, |_| None);
    let mut app = SignedIn::new(answer);
    wait_for_film(&mut app);
    download(&mut app);
    assert!(app.tick_until(|client| {
        let downloads = &client.snapshot_ref().downloads;
        matches!(&**downloads, [file] if (20..90).contains(&file.percent))
    }));

    // A pause stops new requests. The open stream still receives parts already in flight.
    let stream = stream(&mut app, FILM, size);
    app.client.dispatch(ClientCommand::PauseDownload {
        chat: CHAT,
        message_id: i64::from(FILM),
    });
    assert!(app.tick_until(|client| {
        let downloads = &client.snapshot_ref().downloads;
        if !matches!(&**downloads, [file] if file.status == DownloadStatus::Paused && file.percent > 0) {
            return false;
        }
        // The cache writes each received part asynchronously, even after Pause.
        let requested = (lock(&asked).len() * PART).min(size);
        requested > 0 && client.storage_scan().measure().total_bytes() == requested as u64
    }));
    let before = lock(&asked).len();
    // Reading the first byte needs no further request and keeps the stream open.
    assert_eq!(
        read(&mut app, &stream, 0, 1).expect("paused byte"),
        film(0..1)
    );
    assert_eq!(lock(&asked).len(), before);
    let state = &app.client.snapshot_ref().downloads;
    let document_id = state[0].document_id;
    let paused = app.client.storage_scan().measure();
    app.client.dispatch(ClientCommand::ClearChatCache {
        account: paused.account.expect("signed in"),
        chat: CHAT,
    });
    let usage = app.client.storage_scan().measure();
    assert_eq!(usage, paused);
    assert!(usage.total_bytes() > 0 && usage.total_bytes() < size as u64);
    assert_eq!(usage.total_bytes(), (before * PART) as u64);
    assert_eq!(lock(&asked).len(), before);
    assert_eq!(usage.total_bytes(), usage.queued_bytes);
    assert!(usage.chats.is_empty());
    assert!(usage.items.is_empty());
    wait_for_film(&mut app);
    drop(stream);

    app.client
        .dispatch(queue_action(document_id, DownloadAction::Resume));
    wait_for_whole_film(&mut app);
    assert_each_part_once(&asked, size);
}

#[test]
fn a_post_and_its_copy_share_one_file() {
    let size = (2 << 20) + 5;
    let asked = Asked::default();
    let log = Asked::clone(&asked);
    let mut app = SignedIn::new(move |query: &[u8]| {
        if calls::<functions::messages::GetHistory>(query) {
            let media = film_message_of(FILM, size);
            return Reply::Result(history(&[(FILM, media.clone()), (COPY, media)]));
        }
        let Some((_, offset, limit)) = file_part(query) else {
            return Reply::unknown();
        };
        lock(&log).push(offset);
        file(film(offset..size.min(offset + limit)))
    });
    let post = play(&mut app, size);
    read(&mut app, &post, 0, size).unwrap();

    assert!(save(&mut app, COPY) == film(0..size));
    let usage = app.client.storage_scan().measure();
    assert_eq!(usage.total_bytes(), size as u64);
    assert_eq!(usage.shared_bytes, 0);
    assert_eq!(usage.chats.len(), 1);
    assert_eq!(usage.chats[0].chat, CHAT);
    assert_eq!(usage.chats[0].bytes, size as u64);

    assert_each_part_once(&asked, size);
}

#[test]
fn a_download_that_the_server_refuses_can_start_again() {
    let size = (1 << 20) + 5;
    let mut refused = false;
    let (_, answer) = cinema(size, move |_| {
        let refuse = !std::mem::replace(&mut refused, true);
        refuse.then(|| Reply::Error(400, "LOCATION_INVALID".to_owned()))
    });
    let mut app = SignedIn::new(answer);
    wait_for_film(&mut app);
    download(&mut app);
    assert!(app.tick_until(|client| {
        let banner = &client.snapshot_ref().status_banner;
        banner
            .as_ref()
            .is_some_and(|text| text.contains("LOCATION_INVALID"))
    }));
    assert!(
        app.client
            .snapshot_ref()
            .active_messages
            .iter()
            .all(|message| {
                !matches!(
                    message.attachment,
                    Some(MessageAttachment::Video {
                        downloading: true,
                        ..
                    })
                )
            })
    );

    let state = &app.client.snapshot_ref().downloads;
    assert!(matches!(&**state, [file] if file.status == DownloadStatus::Failed));
    app.client
        .dispatch(queue_action(state[0].document_id, DownloadAction::Resume));
    wait_for_whole_film(&mut app);
}

fn gif(size: usize) -> enums::MessageMedia {
    let mut media = film_message(size);
    if let enums::MessageMedia::Document(message) = &mut media
        && let Some(enums::Document::Document(document)) = &mut message.document
    {
        document.attributes.push(enums::DocumentAttribute::Animated(
            types::DocumentAttributeAnimated {},
        ));
    }
    media
}

#[test]
fn a_message_only_blob_cannot_replace_the_current_cloud_document() {
    let size = 300_000;
    let blobs = Blobs::default();
    let key = media_blob_key(&message_media_cache_key(CHAT, i64::from(FILM)));
    blobs
        .write(STORE_NAMESPACE, &key, &vec![0; size])
        .expect("old bytes from the same message");
    let (asked, answer) = cinema(size, |_| None);
    let mut app = SignedIn::with_blobs(blobs, answer);
    app.client.tick();
    assert!(
        app.client
            .snapshot_ref()
            .active_messages
            .iter()
            .any(|row| row.id == i64::from(FILM))
    );
    let stream = stream(&mut app, FILM, size);
    let bytes = read(&mut app, &stream, 0, size).expect("playback");
    assert!(bytes == film(0..size), "player used the old message cache");
    assert!(save(&mut app, FILM) == film(0..size));
    assert_each_part_once(&asked, size);
}

#[test]
fn a_gif_plays_and_exports_from_the_same_parts_before_the_last_byte_arrives() {
    let last = 11 * PART;
    let size = last + 49;
    let (asked, mut answer) = cinema(size, move |offset| (offset == last).then_some(Reply::Hold));
    let mut app = SignedIn::new(move |query| {
        if calls::<functions::messages::GetHistory>(query) {
            return Reply::Result(history(&[(FILM, gif(size))]));
        }
        if calls::<functions::account::GetAccountTtl>(query)
            && let Reply::Result(bytes) = file(film(last..size))
        {
            return Reply::FlushOldestHeldResult(bytes);
        }
        answer(query)
    });
    wait_for_film(&mut app);
    let loading = app.client.snapshot_ref().active_messages.iter().any(|row| {
        matches!(
            row.attachment,
            Some(MessageAttachment::Video {
                is_gif: true,
                downloading: true,
                downloaded: false,
                ..
            })
        )
    });
    assert!(
        loading,
        "the automatic transfer exposes its progressive source"
    );
    let reader = stream(&mut app, FILM, size);
    assert_eq!(
        read(&mut app, &reader, 0, 1024).expect("opening bytes"),
        film(0..1024)
    );
    request_export(&mut app, FILM);
    assert!(app.tick_until(|_| lock(&asked).contains(&last)));
    assert!(app.client.snapshot_ref().pending_export.is_none());
    app.client.dispatch(ClientCommand::LoadInactivity);
    assert!(exported_bytes(&mut app) == film(0..size));
    wait_for_whole_film(&mut app);
    assert_each_part_once(&asked, size);
    let replay = stream(&mut app, FILM, size);
    assert_eq!(
        read(&mut app, &replay, 0, 1024).expect("cached bytes"),
        film(0..1024)
    );
    assert_each_part_once(&asked, size);
}

#[test]
fn roaming_skips_animation_parts_but_the_download_action_still_works() {
    let size = 11 * PART;
    let (asked, mut answer) = cinema(size, |_| None);
    let mut app = SignedIn::new(move |query| {
        if calls::<functions::messages::GetHistory>(query) {
            return Reply::Result(history(&[(FILM, gif(size))]));
        }
        answer(query)
    });
    app.client.dispatch(ClientCommand::SetActiveNetwork(
        crangram_client::NetworkKind::Roaming,
    ));
    wait_for_film(&mut app);
    assert!(app.client.snapshot_ref().downloads.is_empty());
    assert!(lock(&asked).is_empty());
    download(&mut app);
    wait_for_whole_film(&mut app);
    assert_each_part_once(&asked, size);
}

#[test]
fn a_caption_edit_leaves_a_gif_paused_until_the_next_tap() {
    let bytes = history(&[(FILM, gif(11 * PART))]);
    let mut page = types::messages::Messages::from_bytes(&bytes).expect("history");
    let mut message = page.messages.pop().expect("animation");
    if let enums::Message::Message(animation) = &mut message {
        animation.message = "New caption".into();
        animation.edit_date = Some(animation.date + 1);
    }
    let mut app = SignedIn::new(move |query| {
        if calls::<functions::messages::GetHistory>(query) {
            return Reply::Result(bytes.clone());
        }
        Reply::Silence
    });
    wait_for_film(&mut app);
    app.client.dispatch(ClientCommand::PauseDownload {
        chat: CHAT,
        message_id: i64::from(FILM),
    });
    app.deliver(
        types::UpdateShort {
            update: enums::Update::EditMessage(types::UpdateEditMessage {
                message,
                pts: 1,
                pts_count: 1,
            }),
            date: 1,
        }
        .to_bytes(),
    );
    assert!(app.tick_until(|client| {
        client
            .snapshot_ref()
            .active_messages
            .iter()
            .any(|row| row.text == "New caption")
    }));
    assert!(
        matches!(&*app.client.snapshot_ref().downloads, [file] if file.status==DownloadStatus::Paused)
    );
    download(&mut app);
    assert!(app.tick_until(|client| matches!(&*client.snapshot_ref().downloads, [file] if file.status==DownloadStatus::Loading)));
}

#[test]
fn a_gif_of_an_earlier_run_plays_from_the_blob_store() {
    let size = 300_000;
    let blobs = Blobs::default();
    let key = media_blob_key(&message_media_cache_key(CHAT, i64::from(FILM)));
    blobs
        .write(STORE_NAMESPACE, &key, &film(0..size))
        .expect("a blob");
    let asked = Asked::default();
    let log = Asked::clone(&asked);
    let mut app = SignedIn::with_blobs(blobs, move |query: &[u8]| {
        if calls::<functions::messages::GetHistory>(query) {
            return Reply::Result(history(&[(FILM, gif(size))]));
        }
        if let Some((_, offset, _)) = file_part(query) {
            lock(&log).push(offset);
        }
        Reply::unknown()
    });
    wait_for_whole_film(&mut app);

    let stream = stream(&mut app, FILM, size);

    assert!(read(&mut app, &stream, 0, size).unwrap() == film(0..size));
    assert!(save(&mut app, FILM) == film(0..size));
    assert_eq!(*lock(&asked), [0_usize; 0]);
}

#[test]
fn a_player_gets_its_parts_before_a_download() {
    let folder = TempDir::new().expect("a folder");
    let cache = MediaCache::open(folder.path(), 1 << 30).expect("a cache");
    let film = cache.open_media("film", 1 << 30, PART as u64);
    let book = cache.open_media("book", 1 << 30, PART as u64);
    let mut queue = MediaQueue::new();
    let bring = |queue: &mut MediaQueue, media: &ProgressiveMedia, doc_id, reader| {
        let target = DownloadTarget::CloudDocument {
            alternatives: Default::default(),
            chat: CHAT,
            message_id: doc_id,
            doc_id,
            access_hash: 1,
            file_reference: vec![1],
            dc_id: 2,
            kind: CloudDocKind::File,
            file_name: "file".to_owned(),
            mime_type: "video/mp4".to_owned(),
        };
        queue.bring_parts(media, target, reader);
    };
    bring(&mut queue, &film, 1, PartsFor::Playback);
    film.read_at(0, &mut [0; 1], std::time::Duration::ZERO)
        .expect_err("a part that is not here");
    let _download = book.download();
    bring(&mut queue, &book, 2, PartsFor::Download);

    let mut order = Vec::new();
    while let Some(part) = queue.next_download_part_for_dc(2) {
        if let enums::InputFileLocation::InputDocumentFileLocation(file) = part.request.location {
            order.push(file.id);
        }
    }

    assert_eq!(order, [1, 1, 1, 1, 2, 2, 2, 2]);
}

fn queue_action(document_id: i64, action: DownloadAction) -> ClientCommand {
    ClientCommand::ManageDownload {
        chat: CHAT,
        message_id: i64::from(FILM),
        document_id,
        action,
    }
}

#[test]
fn cancelling_a_queued_save_stops_the_transfer_and_invalidates_its_actions() {
    let size = (8 << 20) + 5;
    let (asked, answer) = cinema(size, |_| None);
    let mut app = SignedIn::new(answer);
    wait_for_film(&mut app);
    request_export(&mut app, FILM);
    assert!(app.tick_until(|c| !c.snapshot_ref().downloads.is_empty()));
    let id = app.client.snapshot_ref().downloads[0].document_id;
    app.client
        .dispatch(queue_action(id.wrapping_add(1), DownloadAction::Cancel));
    app.client.tick();
    assert_eq!(app.client.snapshot_ref().downloads.len(), 1);
    app.client.dispatch(queue_action(id, DownloadAction::Pause));
    assert!(app.tick_until(|c| c.snapshot_ref().downloads[0].status == DownloadStatus::Paused));
    app.client
        .dispatch(queue_action(id, DownloadAction::Cancel));
    assert!(app.tick_until(|c| c.snapshot_ref().downloads.is_empty()));
    settle(&mut app);
    let requests = lock(&asked).len();
    app.client
        .dispatch(queue_action(id, DownloadAction::Resume));
    settle(&mut app);
    assert_eq!(lock(&asked).len(), requests);
    assert!(app.client.snapshot_ref().pending_export.is_none());
}

#[test]
fn deleting_a_message_drops_its_paused_download_and_save_request() {
    let size = (8 << 20) + 5;
    let (_, answer) = cinema(size, |_| None);
    let mut app = SignedIn::new(answer);
    wait_for_film(&mut app);
    request_export(&mut app, FILM);
    assert!(app.tick_until(|c| !c.snapshot_ref().downloads.is_empty()));
    let id = app.client.snapshot_ref().downloads[0].document_id;
    app.client.dispatch(queue_action(id, DownloadAction::Pause));
    app.deliver(
        types::UpdateShort {
            update: enums::Update::DeleteMessages(types::UpdateDeleteMessages {
                messages: vec![FILM],
                pts: 1,
                pts_count: 1,
            }),
            date: 1,
        }
        .to_bytes(),
    );
    assert!(app.tick_until(|c| {
        let snap = c.snapshot_ref();
        snap.active_messages.is_empty() && snap.downloads.is_empty()
    }));
    app.client
        .dispatch(queue_action(id, DownloadAction::Resume));
    settle(&mut app);
    assert!(app.client.snapshot_ref().pending_export.is_none());
}

#[test]
fn a_storage_selection_removes_only_the_chosen_local_copies() {
    use crangram_client::storage::{load_media, save_media};
    let size = PART + 11;
    let (_, answer) = cinema(size, |_| None);
    let mut app = SignedIn::new(answer);
    wait_for_film(&mut app);
    download(&mut app);
    wait_for_whole_film(&mut app);

    let small = format!("photo_{}_1_9_x", CHAT.stable_key());
    let changed = format!("photo_{}_2_10_x", CHAT.stable_key());
    let kept = format!("photo_{}_3_11_x", CHAT.stable_key());
    for (key, bytes) in [(&small, 15), (&changed, 10), (&kept, 4)] {
        save_media(key, &vec![1; bytes]).expect("stored copy");
    }
    let mut report = app.client.storage_scan().measure();
    assert_eq!(
        report
            .items
            .iter()
            .map(|item| item.bytes())
            .collect::<Vec<_>>(),
        [size as u64, 15, 10, 4]
    );
    assert_eq!(
        report
            .chat_items(CHAT)
            .map(|(index, item)| (index, item.bytes()))
            .collect::<Vec<_>>(),
        [(0, size as u64), (1, 15), (2, 10), (3, 4)]
    );
    assert_eq!(
        report
            .chat_items(crangram_client::ChatId::Secret(77))
            .count(),
        0
    );
    assert_eq!(
        report
            .chat_items(crangram_client::ChatId::User(770))
            .count(),
        0
    );
    let mut stale = report.clone();
    stale.account = None;
    assert_eq!(stale.chat_items(CHAT).count(), 0);
    report.items.pop();
    save_media(&changed, b"updated").expect("replacement");
    app.client
        .dispatch(ClientCommand::ClearCachedItems(report.items));
    assert!(load_media(&small).expect("lookup").is_none());
    assert_eq!(
        load_media(&changed).expect("lookup").as_deref(),
        Some(b"updated".as_slice())
    );
    assert_eq!(load_media(&kept).expect("lookup").expect("kept").len(), 4);
    assert_eq!(app.client.storage_scan().measure().total_bytes(), 11);
    assert_eq!(save(&mut app, FILM), film(0..size));
}

#[test]
fn storage_usage_measures_cached_variants_and_ignores_account_records() {
    use crangram_client::storage::save_media;
    let app = SignedIn::new(|_| Reply::Silence);
    let id = CHAT.stable_key();
    save_media(&message_media_cache_key(CHAT, 1), &[0; 10]).expect("file");
    save_media(&format!("photo_{id}_2_9_x"), &[1; 14]).expect("photo");
    save_media(&format!("cloud_thumb_{id}_3"), &[2; 5]).expect("thumbnail");
    save_media("unassigned", &[3; 4]).expect("older format");
    let report = app.client.storage_scan().measure();
    assert!(!report.incomplete);
    assert_eq!(report.total_bytes(), 33);
    assert_eq!(report.other_bytes, 4);
    assert_eq!(report.chats.len(), 1);
    assert_eq!(report.chats[0].chat, CHAT);
    assert_eq!(report.chats[0].bytes, 29);

    *lock(&app.blobs.unavailable_size) = Some(media_blob_key(&message_media_cache_key(CHAT, 1)));
    let before = *lock(&app.blobs.reads);
    let partial = app.client.storage_scan().measure();
    assert!(partial.incomplete);
    assert_eq!(partial.total_bytes(), 23);
    assert_eq!(partial.chats[0].bytes, 19);
    assert_eq!(*lock(&app.blobs.reads), before, "metadata only");
}

#[test]
fn a_forward_in_another_conversation_moves_a_single_document_into_shared_files() {
    let size = PART + 19;
    let (_, answer) = cinema(size, |_| None);
    let mut app = SignedIn::new(answer);
    wait_for_film(&mut app);
    download(&mut app);
    wait_for_whole_film(&mut app);
    let before = app.client.storage_scan();
    let bytes = history(&[(COPY, film_message_of(FILM, size))]);
    let mut page = types::messages::Messages::from_bytes(&bytes).expect("page");
    let mut message = page.messages.pop().expect("copy");
    if let enums::Message::Message(row) = &mut message {
        row.peer_id = enums::Peer::User(types::PeerUser { user_id: 78 });
        row.from_id = Some(row.peer_id.clone());
    }
    app.deliver(
        types::UpdateShort {
            update: enums::Update::NewMessage(types::UpdateNewMessage {
                message,
                pts: 1,
                pts_count: 1,
            }),
            date: 1,
        }
        .to_bytes(),
    );
    let usage = app.client.storage_scan().measure();
    let before = before.measure();
    assert_eq!(before.chats[0].bytes, size as u64);
    assert_eq!(before.items.len(), 1);
    assert_eq!(
        before.items[0].kind(),
        crangram_client::client::storage_usage::StorageKind::Media
    );
    assert!(usage.items.is_empty());
    app.client
        .dispatch(ClientCommand::ClearCachedItems(before.items));
    assert_eq!(
        app.client.storage_scan().measure(),
        usage,
        "a selection cannot remove a newly shared file"
    );
    assert_eq!(usage.total_bytes(), size as u64);
    assert_eq!(usage.shared_bytes, size as u64);
    assert!(usage.chats.is_empty());
    app.client.dispatch(ClientCommand::ClearChatCache {
        account: usage.account.expect("signed in"),
        chat: CHAT,
    });
    assert_eq!(
        app.client.storage_scan().measure(),
        usage,
        "the copy arrived after the scan"
    );
}

#[test]
fn batch_pause_and_resume_leave_later_transfers_and_cancelled_rows_alone() {
    use crangram_client::model::DownloadBatch;
    let size = PART * 8;
    let mut app = SignedIn::new(move |query| {
        if calls::<functions::messages::GetHistory>(query) {
            return Reply::Result(history(&[
                (FILM, film_message(size)),
                (COPY, film_message_of(COPY, size)),
            ]));
        }
        let Some((_, offset, limit)) = file_part(query) else {
            return Reply::unknown();
        };
        file(film(offset..size.min(offset + limit)))
    });
    wait_for_film(&mut app);
    download(&mut app);
    app.client.tick();
    let first = Arc::clone(&app.client.snapshot_ref().downloads);
    assert_eq!(first.len(), 1);
    app.client.dispatch(ClientCommand::DownloadDocument {
        chat: CHAT,
        message_id: i64::from(COPY),
    });
    app.client.dispatch(ClientCommand::ManageDownloads {
        files: first,
        action: DownloadBatch::Pause,
    });
    app.client.tick();
    let mixed = Arc::clone(&app.client.snapshot_ref().downloads);
    assert_eq!(mixed.len(), 2);
    assert_eq!(mixed[0].status, DownloadStatus::Paused);
    assert_eq!(mixed[1].status, DownloadStatus::Loading);
    app.client.dispatch(ClientCommand::ManageDownloads {
        files: Arc::clone(&mixed),
        action: DownloadBatch::Pause,
    });
    app.client.tick();
    let paused = Arc::clone(&app.client.snapshot_ref().downloads);
    assert_eq!(paused.len(), 2);
    assert!(paused.iter().all(|f| f.status == DownloadStatus::Paused));
    app.client
        .dispatch(queue_action(paused[0].document_id, DownloadAction::Cancel));
    app.client.dispatch(ClientCommand::ManageDownloads {
        files: mixed,
        action: DownloadBatch::Resume,
    });
    app.client.tick();
    assert_eq!(app.client.snapshot_ref().downloads.as_ref(), &paused[1..]);
    app.client.dispatch(ClientCommand::ManageDownloads {
        files: paused,
        action: DownloadBatch::Resume,
    });
    assert!(app.tick_until(|client| client.snapshot_ref().downloads.is_empty()));
    let state = app.client.snapshot_ref();
    assert!(state.pending_export.is_none());
    let on_disk = |id| {
        state.active_messages.iter().any(|m| {
            m.id == i64::from(id)
                && matches!(
                    m.attachment,
                    Some(MessageAttachment::Video {
                        downloaded: true,
                        ..
                    })
                )
        })
    };
    assert!(on_disk(COPY));
    assert!(!on_disk(FILM));
    assert!(save(&mut app, COPY) == film(0..size));
}

fn interrupted_save(size: usize, fresh: enums::MessageMedia) -> (SignedIn, Asked) {
    restart_with(size, move |query| {
        calls::<functions::messages::GetMessages>(query)
            .then(|| Reply::Result(history(&[(FILM, fresh.clone())])))
    })
}

fn restart_with(
    size: usize,
    mut intercept: impl FnMut(&[u8]) -> Option<Reply> + Send + 'static,
) -> (SignedIn, Asked) {
    let (asked, mut answer) = cinema(size, |_| None);
    let mut app = SignedIn::new(move |query| intercept(query).unwrap_or_else(|| answer(query)));
    wait_for_film(&mut app);
    request_export(&mut app, FILM);
    assert!(app.tick_until(|client| {
        matches!(&*client.snapshot_ref().downloads, [file] if (20..90).contains(&file.percent))
    }));
    let first = app.client.snapshot_ref().downloads[0].clone();
    app.client = TelegramClient::new();
    let queue = &app.client.snapshot_ref().downloads;
    assert_eq!(queue.len(), 1, "restart must preserve the queue");
    assert_eq!(queue[0].document_id, first.document_id);
    assert_eq!(queue[0].name, first.name);
    assert!(queue[0].percent > 0);
    assert_eq!(queue[0].status, DownloadStatus::Interrupted);
    assert!(app.client.snapshot_ref().active_chat.is_none());
    assert!(app.tick_until(|c| c.snapshot_ref().connection.can_submit_message()));
    (app, asked)
}

#[test]
fn restart_requires_an_explicit_resume_and_never_replays_a_save_dialog() {
    let size = (8 << 20) + 5;
    let (mut app, asked) = interrupted_save(size, film_message(size));
    let before = lock(&asked).len();
    let usage = app.client.storage_scan().measure();
    assert!(usage.total_bytes() > 0);
    assert_eq!(usage.total_bytes(), usage.queued_bytes);
    assert!(usage.items.is_empty());
    assert!(app.client.snapshot_ref().downloads[0].percent > 0);
    assert_eq!(before, lock(&asked).len());
    app.client
        .dispatch(queue_action(i64::from(FILM), DownloadAction::Resume));
    assert!(app.tick_until(|c| c.snapshot_ref().downloads.is_empty()));
    assert!(app.client.snapshot_ref().pending_export.is_none());
    assert!(app.client.snapshot_ref().active_chat.is_none());
    assert_eq!(
        app.client.storage_scan().measure().total_bytes(),
        size as u64
    );
    assert!(
        !lock(&asked)[before..].contains(&0),
        "the saved first part must be reused"
    );
    app.client = TelegramClient::new();
    assert!(app.client.snapshot_ref().downloads.is_empty());
}

#[test]
fn caption_edit_before_opening_the_chat_keeps_the_interrupted_download() {
    let size = (8 << 20) + 5;
    let (mut app, asked) = interrupted_save(size, film_message(size));
    let before = lock(&asked).len();
    let queue = Arc::clone(&app.client.snapshot_ref().downloads);
    let stored = app.client.storage_scan().measure().total_bytes();
    app.deliver(
        types::UpdateShort {
            update: film_edit(FILM, size),
            date: 1,
        }
        .to_bytes(),
    );
    assert_eq!(*app.client.snapshot_ref().downloads, *queue);
    assert_eq!(app.client.storage_scan().measure().total_bytes(), stored);
    app.client = TelegramClient::new();

    // Cranpose can finish writes from the first session between the two cache opens.
    // This fixture has one file. Its durable parts determine the restored percentage.
    let restored = app.client.storage_scan().measure().total_bytes();
    assert!(restored >= stored && restored < size as u64);
    assert!(restored <= (before * PART) as u64);
    let mut expected = queue[0].clone();
    expected.percent = u8::try_from(restored * 100 / size as u64).expect("partial file");
    assert_eq!(app.client.snapshot_ref().downloads.as_ref(), &[expected]);
    assert_eq!(before, lock(&asked).len());
    assert!(app.client.snapshot_ref().pending_export.is_none());
}

#[test]
fn restart_rejects_a_replacement_file_even_if_its_size_matches() {
    let size = (8 << 20) + 5;
    let (mut app, asked) = interrupted_save(size, film_message_of(COPY, size));
    let before = lock(&asked).len();
    app.client
        .dispatch(queue_action(i64::from(FILM), DownloadAction::Resume));
    assert!(app.tick_until(|c| c.snapshot_ref().downloads.is_empty()));
    assert_eq!(before, lock(&asked).len());
    assert!(app.client.snapshot_ref().pending_export.is_none());
    app.client = TelegramClient::new();
    assert!(app.client.snapshot_ref().downloads.is_empty());
}

#[test]
fn shrinking_the_cache_preserves_interrupted_ranges_until_cancellation() {
    use crangram_client::storage::FileCacheLimit;
    let size = (8 << 20) + 5;
    let (mut app, _) = interrupted_save(size, film_message(size));
    let before = app.client.storage_scan().measure().queued_bytes;
    let limit = FileCacheLimit::from_mib(1).expect("small cache");
    assert!(before > limit.bytes());
    let resized = app
        .client
        .storage_scan()
        .apply_file_limit(limit)
        .expect("save limit");
    assert_eq!(resized.queued_bytes, before);
    app.client = TelegramClient::new();
    let restored = app.client.storage_scan().measure();
    assert_eq!(restored.files.expect("file cache").limit, limit);
    assert_eq!(restored.queued_bytes, before);
    assert!(app.client.snapshot_ref().downloads[0].percent > 0);
    app.client
        .dispatch(queue_action(i64::from(FILM), DownloadAction::Cancel));
    app.client = TelegramClient::new();
    assert!(app.client.snapshot_ref().downloads.is_empty());
    assert_eq!(app.client.storage_scan().measure().total_bytes(), 0);
}

#[test]
fn restart_after_cancel_or_cache_clear_does_not_resurrect_a_file() {
    for action in [
        queue_action(i64::from(FILM), DownloadAction::Cancel),
        ClientCommand::ClearCache,
    ] {
        let size = (8 << 20) + 5;
        let (mut app, _) = interrupted_save(size, film_message(size));
        app.client.dispatch(action);
        app.client = TelegramClient::new();
        assert!(app.client.snapshot_ref().downloads.is_empty());
    }
}

#[test]
fn restart_after_a_remote_delete_forgets_the_file_without_opening_the_chat() {
    let size = (8 << 20) + 5;
    let (mut app, asked) = interrupted_save(size, film_message(size));
    let before = lock(&asked).len();
    app.deliver(
        types::UpdateShort {
            update: enums::Update::DeleteMessages(types::UpdateDeleteMessages {
                messages: vec![FILM],
                pts: 1,
                pts_count: 1,
            }),
            date: 1,
        }
        .to_bytes(),
    );
    assert!(app.client.snapshot_ref().downloads.is_empty());
    app.client = TelegramClient::new();
    assert!(app.client.snapshot_ref().downloads.is_empty());
    assert_eq!(before, lock(&asked).len());
}

#[test]
fn restart_isolates_accounts_and_logout_removes_the_saved_queue() {
    use crangram_client::storage::{load_session, save_session};
    let size = (8 << 20) + 5;
    let (mut app, _) = interrupted_save(size, film_message(size));
    let mut session = load_session().expect("read session").expect("signed in");
    let owner = session.user_id;
    session.user_id = Some(6);
    save_session(&session).expect("second session");
    app.client = TelegramClient::new();
    assert!(app.client.snapshot_ref().downloads.is_empty());
    session.user_id = owner;
    save_session(&session).expect("return to original session");
    app.client = TelegramClient::new();
    assert_eq!(app.client.snapshot_ref().downloads.len(), 1);
    app.client.dispatch(ClientCommand::LogOut);
    save_session(&session).expect("sign in again");
    app.client = TelegramClient::new();
    assert!(app.client.snapshot_ref().downloads.is_empty());
}

#[test]
fn restart_cancel_during_verification_ignores_a_late_message() {
    let size = (8 << 20) + 5;
    let (mut app, asked) = restart_with(size, move |query| {
        if calls::<functions::messages::GetMessages>(query) {
            return Some(Reply::Hold);
        }
        if calls::<functions::account::GetAccountTtl>(query) {
            return Some(Reply::FlushOldestHeldResult(history(&[(
                FILM,
                film_message(size),
            )])));
        }
        None
    });
    let before = lock(&asked).len();
    app.client
        .dispatch(queue_action(i64::from(FILM), DownloadAction::Resume));
    assert!(app.tick_until(|c| matches!(&*c.snapshot_ref().downloads, [file] if file.status == DownloadStatus::Checking)));
    app.client
        .dispatch(queue_action(i64::from(FILM), DownloadAction::Cancel));
    app.client.dispatch(ClientCommand::LoadInactivity);
    app.client.dispatch(ClientCommand::OpenChat(Some(CHAT)));
    wait_for_film(&mut app);
    assert!(app.client.snapshot_ref().downloads.is_empty());
    assert!(app.client.snapshot_ref().pending_export.is_none());
    assert_eq!(before, lock(&asked).len());
}

#[test]
fn restart_after_a_retryable_check_failure_keeps_the_file_for_retry() {
    let size = (8 << 20) + 5;
    let mut first = true;
    let (mut app, asked) = restart_with(size, move |query| {
        if !calls::<functions::messages::GetMessages>(query) {
            return None;
        }
        if std::mem::take(&mut first) {
            return Some(Reply::Error(500, "INTERNAL".into()));
        }
        Some(Reply::Result(history(&[(FILM, film_message(size))])))
    });
    let before = lock(&asked).len();
    app.client
        .dispatch(queue_action(i64::from(FILM), DownloadAction::Resume));
    assert!(app.tick_until(|c| {
        let snap = c.snapshot_ref();
        matches!(&*snap.downloads, [file] if file.status == DownloadStatus::Interrupted)
            && snap
                .status_banner
                .as_deref()
                .is_some_and(|reason| reason.contains("original message"))
    }));
    assert_eq!(before, lock(&asked).len());
    app.client
        .dispatch(queue_action(i64::from(FILM), DownloadAction::Resume));
    assert!(app.tick_until(|c| c.snapshot_ref().downloads.is_empty()));
    assert_eq!(
        app.client.storage_scan().measure().total_bytes(),
        size as u64
    );
}

fn protected_film(size: usize) -> enums::Message {
    let bytes = history(&[(FILM, film_message(size))]);
    let mut page = types::messages::Messages::from_bytes(&bytes).expect("a history");
    let mut message = page.messages.pop().expect("the film");
    if let enums::Message::Message(film) = &mut message {
        film.noforwards = true;
    }
    message
}

#[test]
fn restart_forgets_a_protected_file_before_the_user_resumes_it() {
    let size = (8 << 20) + 5;
    let (mut app, asked) = interrupted_save(size, film_message(size));
    let before = lock(&asked).len();
    app.deliver(
        types::UpdateShort {
            update: enums::Update::EditMessage(types::UpdateEditMessage {
                message: protected_film(size),
                pts: 1,
                pts_count: 1,
            }),
            date: 1,
        }
        .to_bytes(),
    );
    assert!(app.client.snapshot_ref().downloads.is_empty());
    app.client
        .dispatch(queue_action(i64::from(FILM), DownloadAction::Resume));
    app.client = TelegramClient::new();
    assert!(app.client.snapshot_ref().downloads.is_empty());
    assert_eq!(before, lock(&asked).len());
}

#[test]
fn clear_chat_cache_releases_only_selected_cloud_files_and_allows_redownload() {
    use crangram_client::{
        ChatId,
        storage::{load_media, save_media},
    };
    let size = PART + 11;
    let (_, answer) = cinema(size, |_| None);
    let mut app = SignedIn::new(answer);
    wait_for_film(&mut app);
    download(&mut app);
    wait_for_whole_film(&mut app);
    let cloud = message_media_cache_key(CHAT, 12);
    let thumb = format!("cloud_thumb_{}_12", CHAT.stable_key());
    let other = message_media_cache_key(ChatId::User(770), 12);
    let secret = message_media_cache_key(ChatId::Secret(77), 12);
    for raw in [&cloud, &thumb, &other, &secret] {
        save_media(raw, b"data").expect("write media");
    }
    let before = app.client.storage_scan().measure();
    app.client.dispatch(ClientCommand::ClearChatCache {
        account: before.account.expect("signed in"),
        chat: ChatId::Secret(77),
    });
    app.client.dispatch(ClientCommand::ClearChatCache {
        account: before.account.expect("signed in"),
        chat: ChatId::User(770),
    });
    assert_eq!(
        app.client.storage_scan().measure(),
        before,
        "unavailable chat"
    );
    app.client.dispatch(ClientCommand::ClearChatCache {
        account: before.account.expect("signed in"),
        chat: CHAT,
    });
    wait_for_film(&mut app);
    let after = app.client.storage_scan().measure();
    assert_eq!(before.total_bytes() - after.total_bytes(), size as u64 + 8);
    for raw in [&cloud, &thumb] {
        assert!(load_media(raw).expect("lookup").is_none());
    }
    for raw in [&other, &secret] {
        assert_eq!(
            load_media(raw).expect("lookup").as_deref(),
            Some(b"data".as_slice())
        );
    }
    download(&mut app);
    wait_for_whole_film(&mut app);
    assert!(save(&mut app, FILM) == film(0..size));
}

#[test]
fn moving_a_lower_download_to_top_reorders_queue_and_part_priority() {
    let size_bytes = 12 * PART;
    let requested_docs = Arc::new(std::sync::Mutex::new(Vec::<i64>::new()));
    let docs_log = Arc::clone(&requested_docs);
    let gate = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let allow_replies = Arc::clone(&gate);

    let mut app = SignedIn::new(move |query: &[u8]| {
        if calls::<functions::messages::GetHistory>(query) {
            return Reply::Result(history(&[
                (102, film_message_of(5002, size_bytes)),
                (101, film_message_of(5001, size_bytes)),
            ]));
        }
        if let Some((doc_id, offset, limit)) = file_part(query) {
            lock(&docs_log).push(doc_id);
            if allow_replies.load(std::sync::atomic::Ordering::Acquire) {
                return file(film(offset..size_bytes.min(offset + limit)));
            }
            return Reply::Silence;
        }
        Reply::unknown()
    });
    assert!(app.tick_until(|c| c.snapshot_ref().active_messages.len() == 2));

    app.client.dispatch(ClientCommand::DownloadDocument {
        chat: CHAT,
        message_id: 101,
    });
    app.client.dispatch(ClientCommand::DownloadDocument {
        chat: CHAT,
        message_id: 102,
    });
    assert!(app.tick_until(|c| c.snapshot_ref().downloads.len() == 2));
    assert_eq!(app.client.snapshot_ref().downloads[0].document_id, 5001);
    assert_eq!(app.client.snapshot_ref().downloads[1].document_id, 5002);

    // Move the second download (5002) to the top of the queue.
    app.client.dispatch(ClientCommand::ManageDownload {
        chat: CHAT,
        message_id: 102,
        document_id: 5002,
        action: DownloadAction::MoveToTop,
    });
    assert!(app.tick_until(|c| c.snapshot_ref().downloads[0].document_id == 5002));
    assert_eq!(app.client.snapshot_ref().downloads[1].document_id, 5001);

    // Pause 5001 and release part replies -> 5002 streams parts and completes ahead of 5001.
    app.client.dispatch(ClientCommand::ManageDownload {
        chat: CHAT,
        message_id: 101,
        document_id: 5001,
        action: DownloadAction::Pause,
    });
    gate.store(true, std::sync::atomic::Ordering::Release);
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .downloads
            .iter()
            .all(|d| d.document_id != 5002)
    }));
    assert!(lock(&requested_docs).contains(&5002));
}

#[test]
fn shared_media_polls_tab_requests_poll_filter_and_populates_dates() {
    use crangram_client::SharedMediaTab;
    let saw_poll_filter = Arc::new(std::sync::Mutex::new(false));
    let filter_flag = Arc::clone(&saw_poll_filter);
    let mut app = SignedIn::new(move |query: &[u8]| {
        if calls::<functions::messages::Search>(query)
            && let Ok(req) = functions::messages::Search::from_bytes(query)
            && matches!(
                req.filter,
                enums::MessagesFilter::InputMessagesFilterPoll(_)
            )
        {
            *lock(&filter_flag) = true;
            let poll_media = enums::MessageMedia::Poll(Box::new(types::MessageMediaPoll {
                poll: types::Poll {
                    id: 888,
                    closed: false,
                    public_voters: true,
                    multiple_choice: false,
                    quiz: true,
                    open_answers: false,
                    revoting_disabled: false,
                    shuffle_answers: false,
                    hide_results_until_close: false,
                    creator: false,
                    subscribers_only: false,
                    question: types::TextWithEntities {
                        text: "Best weekend plan?".into(),
                        entities: vec![],
                    },
                    answers: vec![],
                    close_period: None,
                    close_date: None,
                    countries_iso2: None,
                    hash: 0,
                },
                results: Box::new(types::PollResults {
                    min: false,
                    has_unread_votes: false,
                    can_view_stats: false,
                    results: None,
                    total_voters: Some(19),
                    recent_voters: None,
                    solution: None,
                    solution_entities: None,
                    solution_media: None,
                }),
                attached_media: None,
            }));
            return Reply::Result(history(&[(777, poll_media)]));
        }
        Reply::unknown()
    });
    app.client.dispatch(ClientCommand::OpenChatInfo(CHAT));
    assert!(app.tick_until(|c| c.snapshot_ref().chat_info.is_some()));
    app.client.dispatch(ClientCommand::LoadSharedMedia {
        chat: CHAT,
        tab: SharedMediaTab::Polls,
    });
    assert!(app.tick_until(|c| {
        c.snapshot_ref().chat_info.as_ref().is_some_and(|info| {
            info.active_tab == SharedMediaTab::Polls && !info.shared_items.is_empty()
        })
    }));
    assert!(*lock(&saw_poll_filter));
    let info = app.client.snapshot_ref().chat_info.clone().expect("info");
    assert_eq!(info.shared_items[0].message_id, 777);
    assert_eq!(info.shared_items[0].date, 1_700_000_777);
    assert_eq!(info.shared_items[0].title, "Best weekend plan?");
    assert!(info.shared_items[0].subtitle.contains("Quiz"));
    assert!(info.shared_items[0].subtitle.contains("19 votes"));
}
