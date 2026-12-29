//! A file of a chat loads to the disk and goes to the Save dialog.

use std::fs;

use crangram_client::{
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

// Asks for the file of the film and sends `change` to the client while the file loads.
fn save_while_the_message_changes(change: enums::Update, changed: impl Fn(&[ChatMessage]) -> bool) {
    let size = (16 << 20) + 5;
    let (asked, film_answer) = cinema(size, |_| None);
    let update = types::UpdateShort {
        update: change,
        date: 1,
    };
    let mut app = SignedIn::new(film_answer);
    wait_for_film(&mut app);

    app.client.dispatch(ClientCommand::RequestExportMedia {
        chat: CHAT,
        message_id: i64::from(FILM),
    });
    app.deliver(update.to_bytes());
    assert!(app.tick_until(|client| changed(&client.snapshot_ref().active_messages)));
    let state = app.client.snapshot_ref();
    assert_eq!(state.downloads.len(), 1, "the file still loads");

    assert!(app.tick_until(|client| client.snapshot_ref().downloads.is_empty()));
    assert_each_part_once(&asked, size);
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
    save_while_the_message_changes(change, <[ChatMessage]>::is_empty);
}

#[test]
fn a_file_of_a_message_that_is_protected_meanwhile_stays_in_the_app() {
    let bytes = history(&[(FILM, film_message((16 << 20) + 5))]);
    let mut page = types::messages::Messages::from_bytes(&bytes).expect("a history");
    let mut message = page.messages.pop().expect("the film");
    if let enums::Message::Message(film) = &mut message {
        film.noforwards = true;
    }
    let change = enums::Update::EditMessage(types::UpdateEditMessage {
        message,
        pts: 1,
        pts_count: 1,
    });
    save_while_the_message_changes(change, |messages| {
        messages.iter().any(|message| message.protected)
    });
}

#[test]
fn replacing_a_file_with_another_of_the_same_size_during_save_keeps_the_old_file_private() {
    let bytes = history(&[(FILM, film_message_of(FILM + 1, (16 << 20) + 5))]);
    let mut page = types::messages::Messages::from_bytes(&bytes).expect("history");
    let mut message = page.messages.pop().expect("replacement");
    if let enums::Message::Message(film) = &mut message {
        film.message = "Replacement".into();
        film.edit_date = Some(film.date + 1);
    }
    let change = enums::Update::EditMessage(types::UpdateEditMessage {
        message,
        pts: 1,
        pts_count: 1,
    });
    save_while_the_message_changes(change, |messages| {
        messages.iter().any(|message| message.text == "Replacement")
    });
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

    // Nothing new leaves the client, and the parts on the way still come to an open file.
    let stream = stream(&mut app, FILM, size);
    app.client.dispatch(ClientCommand::PauseDownload {
        chat: CHAT,
        message_id: i64::from(FILM),
    });
    settle(&mut app);
    let before = lock(&asked).len();
    settle(&mut app);
    assert_eq!(lock(&asked).len(), before);
    let state = &app.client.snapshot_ref().downloads;
    assert!(
        matches!(&**state, [file] if file.status == DownloadStatus::Paused && file.percent > 0)
    );
    let document_id = state[0].document_id;
    let usage = app.client.storage_scan().measure();
    assert!(usage.total_bytes() > 0 && usage.total_bytes() < size as u64);
    assert_eq!(usage.total_bytes(), usage.chats[0].bytes);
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
    assert_eq!(before.measure().chats[0].bytes, size as u64);
    assert_eq!(usage.total_bytes(), size as u64);
    assert_eq!(usage.shared_bytes, size as u64);
    assert!(usage.chats.is_empty());
}

#[test]
fn batch_pause_and_resume_leave_later_transfers_and_cancelled_rows_alone() {
    use std::sync::Arc;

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
