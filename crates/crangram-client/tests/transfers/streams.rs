//! A player reads a file of a chat while its parts still arrive.

use std::{
    io,
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

use crangram_client::{
    MediaStream,
    media::{CloudDocKind, DownloadTarget, MediaQueue},
    model::{ChatId, ClientCommand, MessageAttachment},
};
use crangram_crypto::{Aes256Ctr, sha256};
use crangram_secret::EncryptedMediaMeta;
use crangram_tl::api::{enums, functions, types};

use crate::support::{
    CHAT, Reply, SignedIn, blobs::lock, calls, file, file_part, history, photo, reference_of,
};

const FILM: i32 = 40;
const PHOTO: i32 = 41;
const FILM_BYTES: usize = 200 << 20;
const PART: usize = 128 << 10;
const PATIENCE: Duration = Duration::from_secs(10);

fn film_byte(at: usize) -> u8 {
    (at * 31 + at / 4093) as u8
}

fn film(range: std::ops::Range<usize>) -> Vec<u8> {
    range.map(film_byte).collect()
}

fn film_message(size: usize) -> enums::MessageMedia {
    film_message_of(FILM, size)
}

fn film_message_of(id: i32, size: usize) -> enums::MessageMedia {
    film_with_reference(id, size, 1)
}

fn film_with_reference(id: i32, size: usize, reference: u8) -> enums::MessageMedia {
    enums::MessageMedia::Document(Box::new(types::MessageMediaDocument {
        nopremium: false,
        spoiler: false,
        video: true,
        round: false,
        voice: false,
        document: Some(enums::Document::Document(Box::new(types::Document {
            id: i64::from(id),
            access_hash: 1,
            file_reference: vec![reference],
            date: 1_700_000_000,
            mime_type: "video/mp4".to_owned(),
            size: size as i64,
            thumbs: None,
            video_thumbs: None,
            dc_id: 2,
            attributes: vec![enums::DocumentAttribute::Video(Box::new(
                types::DocumentAttributeVideo {
                    round_message: false,
                    supports_streaming: true,
                    nosound: false,
                    duration: 5400.0,
                    w: 1920,
                    h: 1080,
                    preload_prefix_size: None,
                    video_start_ts: None,
                    video_codec: None,
                },
            ))],
        }))),
        alt_documents: None,
        video_cover: None,
        video_timestamp: None,
        ttl_seconds: None,
    }))
}

type Asked = Arc<Mutex<Vec<usize>>>;

// Serves the film and tells the offsets that the client asked for.
fn cinema(
    size: usize,
    mut part: impl FnMut(usize) -> Option<Reply> + Send + 'static,
) -> (Asked, impl FnMut(&[u8]) -> Reply + Send + 'static) {
    let asked = Asked::default();
    let log = Arc::clone(&asked);
    let answer = move |query: &[u8]| {
        if calls::<functions::messages::GetHistory>(query) {
            return Reply::Result(history(&[(FILM, film_message(size))]));
        }
        let Some((_, offset, limit)) = file_part(query) else {
            return Reply::unknown();
        };
        lock(&log).push(offset);
        part(offset).unwrap_or_else(|| file(film(offset..size.min(offset + limit))))
    };
    (asked, answer)
}

fn play(app: &mut SignedIn, size: usize) -> MediaStream {
    wait_for_film(app, false);
    let stream = MediaStream::new(CHAT, i64::from(FILM), size as u64);
    app.client
        .dispatch(ClientCommand::StreamMedia(stream.clone()));
    stream
}

fn wait_for_film(app: &mut SignedIn, whole: bool) {
    assert!(app.tick_until(|client| {
        let messages = &client.snapshot_ref().active_messages;
        messages.iter().any(|message| {
            matches!(
                message.attachment,
                Some(MessageAttachment::Video { downloaded, .. }) if downloaded == whole
            )
        })
    }));
}

// Reads like a player does, on a thread of its own.
fn read(app: &mut SignedIn, stream: &MediaStream, at: usize, len: usize) -> io::Result<Vec<u8>> {
    let stream = stream.clone();
    let reader = thread::spawn(move || {
        let mut bytes = vec![0; len];
        let mut done = 0;
        while done < len {
            match stream.read_at((at + done) as u64, &mut bytes[done..], PATIENCE)? {
                0 => break,
                read => done += read,
            }
        }
        bytes.truncate(done);
        Ok(bytes)
    });
    assert!(app.tick_until(|_| reader.is_finished()), "the reader waits");
    reader.join().expect("a reader")
}

fn settle(app: &mut SignedIn) {
    for _ in 0..200 {
        app.client.tick();
    }
}

#[test]
fn a_film_starts_and_jumps_without_the_rest_of_the_file() {
    let (asked, answer) = cinema(FILM_BYTES, |_| None);
    let mut app = SignedIn::new(answer);
    let stream = play(&mut app, FILM_BYTES);

    assert_eq!(read(&mut app, &stream, 0, 1000).unwrap(), film(0..1000));
    settle(&mut app);
    let start = lock(&asked).len() * PART;
    assert!(start <= 1 << 20, "{start} bytes for the first thousand");

    let end = FILM_BYTES - 5000;
    lock(&asked).clear();
    assert_eq!(
        read(&mut app, &stream, end, 9000).unwrap(),
        film(end..FILM_BYTES)
    );
    assert_eq!(lock(&asked)[0], end / PART * PART);

    let middle = 90 << 20;
    lock(&asked).clear();
    assert_eq!(
        read(&mut app, &stream, middle, 3 << 20).unwrap(),
        film(middle..middle + (3 << 20))
    );
    settle(&mut app);
    let ahead = lock(&asked).len() * PART;
    assert!(ahead <= 12 << 20, "{ahead} bytes for three mebibytes");
    assert_eq!(lock(&asked)[0], middle);
}

#[test]
fn a_closed_player_ends_its_requests() {
    let (asked, answer) = cinema(FILM_BYTES, |_| None);
    let mut app = SignedIn::new(answer);
    let stream = play(&mut app, FILM_BYTES);
    read(&mut app, &stream, 0, 2 << 20).unwrap();
    let reader = stream.clone();
    drop(stream);
    reader
        .read_at(150 << 20, &mut [0; 10], Duration::ZERO)
        .expect_err("a part that is not here");
    drop(reader);
    // The link still sends what it got before.
    app.client.tick();
    lock(&asked).clear();

    settle(&mut app);

    assert_eq!(*lock(&asked), [0_usize; 0]);
}

#[test]
fn a_photo_arrives_while_a_film_fills_its_window() {
    let answer = |query: &[u8]| {
        if calls::<functions::messages::GetHistory>(query) {
            return Reply::Result(history(&[
                (PHOTO, photo(PHOTO, 1000)),
                (FILM, film_message(FILM_BYTES)),
            ]));
        }
        match file_part(query) {
            Some((id, ..)) if id == i64::from(PHOTO) => file(vec![3; 1000]),
            // The parts of the film never arrive, so they hold each request that they got.
            Some(_) => Reply::Silence,
            None => Reply::unknown(),
        }
    };
    let mut app = SignedIn::new(answer);
    let stream = play(&mut app, FILM_BYTES);
    stream
        .read_at(0, &mut [0; 10], Duration::ZERO)
        .expect_err("a part that is not here");

    let arrived = app.tick_until(|client| {
        let messages = &client.snapshot_ref().active_messages;
        messages.iter().any(|message| {
            matches!(
                &message.attachment,
                Some(MessageAttachment::Photo { bytes: Some(_), .. })
            )
        })
    });

    assert!(arrived, "the film took the requests of the photo");
}

#[test]
fn a_flood_wait_delays_a_film_and_does_not_end_it() {
    let mut refused = false;
    let (_, answer) = cinema(FILM_BYTES, move |offset| {
        let refuse = offset == 0 && !std::mem::replace(&mut refused, true);
        refuse.then(|| Reply::Error(420, "FLOOD_PREMIUM_WAIT_1".to_owned()))
    });
    let mut app = SignedIn::new(answer);
    let stream = play(&mut app, FILM_BYTES);

    let start = Instant::now();
    assert_eq!(read(&mut app, &stream, 0, 1000).unwrap(), film(0..1000));
    assert!(start.elapsed() >= Duration::from_millis(900));
}

// Serves a film whose file reference expires after the first mebibyte. The next history of the
// chat has `next` in the place of the film. It counts the histories.
fn aging_cinema(
    next: enums::MessageMedia,
) -> (
    Arc<Mutex<usize>>,
    impl FnMut(&[u8]) -> Reply + Send + 'static,
) {
    let histories = Arc::new(Mutex::new(0));
    let count = Arc::clone(&histories);
    let answer = move |query: &[u8]| {
        if calls::<functions::messages::GetHistory>(query) {
            let mut count = lock(&count);
            *count += 1;
            let shown = if *count == 1 {
                film_message(FILM_BYTES)
            } else {
                next.clone()
            };
            return Reply::Result(history(&[(FILM, shown)]));
        }
        match file_part(query) {
            Some((_, offset, _)) if offset >= 1 << 20 && reference_of(query) == Some(1) => {
                Reply::Error(400, "FILE_REFERENCE_EXPIRED".to_owned())
            }
            Some((_, offset, limit)) => file(film(offset..offset + limit)),
            None => Reply::unknown(),
        }
    };
    (histories, answer)
}

#[test]
fn a_film_goes_on_after_its_file_reference_expires() {
    let (histories, answer) = aging_cinema(film_with_reference(FILM, FILM_BYTES, 2));
    let mut app = SignedIn::new(answer);
    let stream = play(&mut app, FILM_BYTES);

    let whole = 0..3 << 20;
    assert_eq!(
        read(&mut app, &stream, 0, whole.end).unwrap(),
        film(whole),
        "the film stops at the old reference"
    );
    assert_eq!(*lock(&histories), 2, "one question renews the reference");

    // A player that opens later starts with the new reference.
    let again = play(&mut app, FILM_BYTES);
    let far = 90 << 20;
    assert_eq!(
        read(&mut app, &again, far, 1000).unwrap(),
        film(far..far + 1000)
    );
    assert_eq!(*lock(&histories), 2);
}

#[test]
fn a_message_that_got_another_file_ends_the_film() {
    let (_, answer) = aging_cinema(film_message_of(FILM + 9, FILM_BYTES));
    let mut app = SignedIn::new(answer);
    let stream = play(&mut app, FILM_BYTES);

    let error = read(&mut app, &stream, 0, 3 << 20).expect_err("bytes of another file");

    assert_eq!(error.kind(), io::ErrorKind::Other);
}

#[test]
fn a_film_that_the_server_refuses_tells_the_player() {
    let (_, answer) = cinema(FILM_BYTES, |_| {
        Some(Reply::Error(400, "FILE_REFERENCE_EXPIRED".to_owned()))
    });
    let mut app = SignedIn::new(answer);
    let stream = play(&mut app, FILM_BYTES);

    let error = read(&mut app, &stream, 0, 1000).expect_err("no file");

    assert_eq!(error.kind(), io::ErrorKind::Other);
    assert!(error.to_string().contains("FILE_REFERENCE_EXPIRED"));
}

#[test]
fn a_file_of_an_earlier_download_plays_from_the_store() {
    let size = (3 << 20) + 5;
    let (asked, answer) = cinema(size, |_| None);
    let mut app = SignedIn::new(answer);
    wait_for_film(&mut app, false);
    app.client.dispatch(ClientCommand::DownloadDocument {
        chat: CHAT,
        message_id: i64::from(FILM),
    });
    wait_for_film(&mut app, true);
    lock(&asked).clear();

    let stream = MediaStream::new(CHAT, i64::from(FILM), size as u64);
    app.client
        .dispatch(ClientCommand::StreamMedia(stream.clone()));

    let end = size - 1000;
    assert_eq!(read(&mut app, &stream, end, 2000).unwrap(), film(end..size));
    assert_eq!(*lock(&asked), [0_usize; 0]);
}

fn stream(app: &mut SignedIn, message_id: i32, size: usize) -> MediaStream {
    let stream = MediaStream::new(CHAT, i64::from(message_id), size as u64);
    app.client
        .dispatch(ClientCommand::StreamMedia(stream.clone()));
    stream
}

#[test]
fn a_film_that_played_before_plays_again_without_a_request() {
    let size = (5 << 20) + 5;
    let (asked, answer) = cinema(size, |_| None);
    let mut app = SignedIn::new(answer);
    let first = play(&mut app, size);
    assert!(read(&mut app, &first, 0, size).unwrap() == film(0..size));
    drop(first);
    lock(&asked).clear();

    let again = stream(&mut app, FILM, size);
    assert!(read(&mut app, &again, 0, size).unwrap() == film(0..size));
    assert_eq!(*lock(&asked), [0_usize; 0]);
    drop(again);

    app.client.dispatch(ClientCommand::ClearCache);
    let cleared = stream(&mut app, FILM, size);
    assert_eq!(read(&mut app, &cleared, 0, 10).unwrap(), film(0..10));
    assert_eq!(lock(&asked)[0], 0);
}

#[test]
fn the_oldest_files_leave_the_disk_when_it_holds_too_much() {
    // Each of these files is one piece on the disk, which holds 512 pieces.
    const FILES: i32 = 513;
    let asked = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&asked);
    let mut app = SignedIn::new(move |query: &[u8]| {
        if calls::<functions::messages::GetHistory>(query) {
            let messages: Vec<_> = (1..=FILES)
                .map(|id| (id, film_message_of(id, 1000)))
                .collect();
            return Reply::Result(history(&messages));
        }
        let Some((id, ..)) = file_part(query) else {
            return Reply::unknown();
        };
        lock(&log).push(id);
        file(film(0..1000))
    });
    wait_for_film(&mut app, false);
    for id in 1..=FILES {
        let stream = stream(&mut app, id, 1000);
        read(&mut app, &stream, 0, 1000).unwrap();
    }
    lock(&asked).clear();

    for id in [2, FILES, 1] {
        let stream = stream(&mut app, id, 1000);
        assert_eq!(read(&mut app, &stream, 0, 1000).unwrap(), film(0..1000));
    }

    assert_eq!(*lock(&asked), [1]);
}

#[test]
fn a_film_that_only_played_is_saved_after_its_download() {
    let size = 300_000;
    let (_, answer) = cinema(size, |_| None);
    let mut app = SignedIn::new(answer);
    let stream = play(&mut app, size);
    read(&mut app, &stream, 0, 1000).unwrap();

    app.client.dispatch(ClientCommand::RequestExportMedia {
        chat: CHAT,
        message_id: i64::from(FILM),
    });

    assert!(app.tick_until(|client| client.snapshot_ref().pending_export.is_some()));
    let export = app.client.snapshot_ref().pending_export.clone();
    assert!(export.is_some_and(|(_, bytes)| bytes == film(0..size)));
}

struct Cdn {
    key: [u8; 32],
    iv: [u8; 16],
}

impl Cdn {
    const FILE: i64 = 5 * PART as i64 + 777;

    fn hashes(from: i64, count: i64) -> Vec<types::FileHash> {
        (from..from + count)
            .map(|part| part * PART as i64)
            .take_while(|offset| *offset < Self::FILE)
            .map(|offset| {
                let limit = (PART as i64).min(Self::FILE - offset);
                types::FileHash {
                    offset,
                    limit: limit as i32,
                    hash: sha256(&film(offset as usize..(offset + limit) as usize)).to_vec(),
                }
            })
            .collect()
    }

    fn redirect(&self) -> enums::upload::File {
        enums::upload::File::CdnRedirect(Box::new(types::upload::FileCdnRedirect {
            dc_id: 203,
            file_token: vec![9],
            encryption_key: self.key.to_vec(),
            encryption_iv: self.iv.to_vec(),
            file_hashes: Self::hashes(0, 2),
        }))
    }

    fn part(&self, offset: i64) -> Vec<u8> {
        let end = Self::FILE.min(offset + PART as i64);
        let mut bytes = film(offset as usize..end as usize);
        let mut iv = self.iv;
        iv[12..].copy_from_slice(&((offset / 16) as u32).to_be_bytes());
        Aes256Ctr::new(&self.key, &iv).apply_keystream(&mut bytes);
        bytes
    }
}

// Answers all requests of the queue once, as the home, the CDN and the file data centers do.
fn serve(queue: &mut MediaQueue, cdn: &Cdn, spoil: bool) {
    use crangram_client::media::CdnHomeRequest::{GetHashes, Reupload};
    for dc in queue.idle_download_dcs() {
        while let Some(part) = queue.next_download_part_for_dc(dc) {
            queue.on_download_result(part.job_id, cdn.redirect());
        }
    }
    for dc in queue.idle_cdn_download_dcs() {
        assert_eq!(dc, 203);
        while let Some(part) = queue.next_cdn_download_part_for_dc(dc) {
            let mut bytes = cdn.part(part.request.offset);
            bytes[0] ^= u8::from(spoil);
            let chunk = types::upload::CdnFile { bytes };
            queue.on_cdn_download_result(part.job_id, enums::upload::CdnFile::CdnFile(chunk));
        }
    }
    while let Some(request) = queue.next_cdn_home_request() {
        match request {
            GetHashes { job_id, request } => {
                let from = request.offset / PART as i64;
                queue.on_cdn_hashes_result(job_id, Cdn::hashes(from, 1));
            }
            Reupload { .. } => panic!("nothing is lost"),
        }
    }
}

fn cdn_stream(queue: &mut MediaQueue) -> MediaStream {
    let stream = MediaStream::new(CHAT, 1, Cdn::FILE as u64);
    let target = DownloadTarget::CloudDocument {
        chat: CHAT,
        message_id: 1,
        doc_id: 1,
        access_hash: 1,
        file_reference: vec![1],
        dc_id: 2,
        kind: CloudDocKind::Video,
        file_name: "film.mp4".to_owned(),
        mime_type: "video/mp4".to_owned(),
    };
    queue.open_stream(&stream, target);
    stream
}

#[test]
fn the_encrypted_bytes_of_a_secret_file_never_reach_a_player() {
    let chat = ChatId::Secret(7);
    let mut queue = MediaQueue::new();
    let stream = MediaStream::new(chat, 1, 4096);
    queue.open_stream(
        &stream,
        DownloadTarget::SecretFile {
            chat_id: 7,
            message_id: 1,
            file_id: 1,
            access_hash: 1,
            dc_id: 2,
            meta: EncryptedMediaMeta {
                key: [1; 32],
                iv: [2; 32],
                key_fingerprint: 0,
                original_size: 4096,
            },
            is_photo: false,
            is_voice: false,
        },
    );

    let error = stream.read_at(0, &mut [0; 16], Duration::ZERO);

    assert_eq!(error.unwrap_err().kind(), io::ErrorKind::Other);
    assert!(queue.idle_download_dcs().is_empty());
}

#[test]
fn a_film_on_a_cdn_reaches_the_player_after_its_hashes_match() {
    let cdn = Cdn {
        key: [4; 32],
        iv: [6; 16],
    };
    let mut queue = MediaQueue::new();
    let stream = cdn_stream(&mut queue);
    let mut bytes = vec![0; Cdn::FILE as usize];
    let mut done = 0;

    for _ in 0..200 {
        match stream.read_at(done as u64, &mut bytes[done..], Duration::ZERO) {
            Ok(0) => break,
            Ok(read) => done += read,
            Err(error) => assert_eq!(error.kind(), io::ErrorKind::TimedOut),
        }
        serve(&mut queue, &cdn, false);
    }

    assert_eq!(done, Cdn::FILE as usize);
    assert!(bytes == film(0..Cdn::FILE as usize));
}

#[test]
fn bytes_of_a_cdn_with_a_wrong_hash_never_reach_the_player() {
    let cdn = Cdn {
        key: [4; 32],
        iv: [6; 16],
    };
    let mut queue = MediaQueue::new();
    let stream = cdn_stream(&mut queue);
    let read = || stream.read_at(0, &mut [0; 10], Duration::ZERO);
    assert_eq!(read().unwrap_err().kind(), io::ErrorKind::TimedOut);

    for _ in 0..5 {
        serve(&mut queue, &cdn, true);
    }

    assert_eq!(read().unwrap_err().kind(), io::ErrorKind::Other);
}
