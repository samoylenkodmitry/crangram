//! A player reads a file of a chat while its parts still arrive.

use std::{
    io,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use crangram_client::{
    media::{CloudDocKind, DownloadTarget, MediaQueue, PartsFor},
    model::{ClientCommand, MessageAttachment},
};
use crangram_crypto::{Aes256Ctr, sha256};
use crangram_secret::EncryptedMediaMeta;
use crangram_tl::api::{enums, functions, types};
use cranpose_services::{MediaByteSource, MediaCache, ProgressiveMedia};
use tempfile::TempDir;

use crate::support::{
    CHAT, Reply, SignedIn,
    blobs::lock,
    calls,
    cinema::{
        FILM, FILM_BYTES, PART, cinema, film, film_message, film_message_of, film_with_reference,
        play, read, settle, stream,
    },
    file, file_part, history, photo, reference_of,
};

const PHOTO: i32 = 41;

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
fn dropping_a_scrub_reader_keeps_the_primary_stream_and_its_cached_ranges() {
    let (asked, answer) = cinema(FILM_BYTES, |_| None);
    let mut app = SignedIn::new(answer);
    let primary = play(&mut app, FILM_BYTES);
    let preview = primary.clone();
    let middle = 90 << 20;
    assert_eq!(read(&mut app, &primary, 0, PART).unwrap(), film(0..PART));
    assert_eq!(
        read(&mut app, &preview, middle, PART).unwrap(),
        film(middle..middle + PART)
    );
    drop(preview);
    settle(&mut app);
    lock(&asked).clear();
    for offset in [0, middle] {
        assert_eq!(
            read(&mut app, &primary, offset, PART).unwrap(),
            film(offset..offset + PART)
        );
    }
    settle(&mut app);
    // The queue can read ahead of either range. It must not request either part twice.
    {
        let requests = lock(&asked);
        assert!(
            !requests.contains(&0) && !requests.contains(&middle),
            "{requests:?}"
        );
    }
    let end = FILM_BYTES - PART;
    assert_eq!(
        read(&mut app, &primary, end, PART).unwrap(),
        film(end..FILM_BYTES)
    );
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
fn reopening_a_failed_stream_reuses_the_prefix_and_recovers_the_missing_range() {
    let middle = 90 << 20;
    let mut failed = false;
    let (asked, answer) = cinema(FILM_BYTES, move |offset| {
        let interrupt = offset == middle && !std::mem::replace(&mut failed, true);
        interrupt.then(|| Reply::Error(400, "FILE_PART_INVALID".to_owned()))
    });
    let mut app = SignedIn::new(answer);
    let first = play(&mut app, FILM_BYTES);
    assert_eq!(
        read(&mut app, &first, 0, PART).expect("prefix"),
        film(0..PART)
    );
    settle(&mut app);
    assert_eq!(
        read(&mut app, &first, middle, PART)
            .expect_err("interruption")
            .kind(),
        io::ErrorKind::Other
    );
    settle(&mut app);
    lock(&asked).clear();

    // The first player still owns its reader when the bubble retries.
    let next = stream(&mut app, FILM, FILM_BYTES);
    assert_eq!(
        read(&mut app, &next, 0, PART).expect("cached prefix"),
        film(0..PART)
    );
    assert_eq!(
        read(&mut app, &next, middle, PART).expect("resumed"),
        film(middle..middle + PART)
    );
    assert!(!lock(&asked).contains(&0));
    assert!(lock(&asked).contains(&middle));
    drop(first);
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
fn a_film_that_plays_while_the_cache_is_cleared_opens_again() {
    let size = (5 << 20) + 5;
    let (_, answer) = cinema(size, |_| None);
    let mut app = SignedIn::new(answer);
    let player = play(&mut app, size);
    assert!(read(&mut app, &player, 0, size).unwrap() == film(0..size));

    app.client.dispatch(ClientCommand::ClearCache);

    let again = stream(&mut app, FILM, size);
    assert!(read(&mut app, &again, 0, size).unwrap() == film(0..size));
    assert!(read(&mut app, &player, 0, size).unwrap() == film(0..size));
}

fn open(folder: &TempDir, size: u64) -> ProgressiveMedia {
    let cache = MediaCache::open(folder.path(), 1 << 30).expect("a cache");
    cache.open_media("film", size, PART as u64)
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

fn cdn_film(queue: &mut MediaQueue, folder: &TempDir) -> ProgressiveMedia {
    let media = open(folder, Cdn::FILE as u64);
    queue_film(queue, &media);
    media
}

fn queue_film(queue: &mut MediaQueue, media: &ProgressiveMedia) {
    let target = DownloadTarget::CloudDocument {
        alternatives: Default::default(),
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
    queue.bring_parts(media, target, PartsFor::Playback);
}

#[test]
fn clearing_a_finished_film_leaves_the_queue_idle_until_replay() {
    let folder = TempDir::new().expect("a folder");
    let cache = MediaCache::open(folder.path(), 1 << 30).expect("a cache");
    let mut queue = MediaQueue::new();
    let tail = 2 * PART;
    let mut last = [0; 5];
    let size = tail + last.len();
    let bytes = film(0..size);
    cache.put_bytes("film", &bytes).expect("a cached film");
    let media = cache.open_media("film", size as u64, PART as u64);
    queue_film(&mut queue, &media);
    let count = media
        .read_at(tail as u64, &mut last, Duration::ZERO)
        .expect("cached tail");
    assert_eq!(count, last.len());
    assert_eq!(last, bytes[tail..]);

    cache.clear();
    assert!(queue.idle_download_dcs().is_empty());
    let missing = media
        .read_at(0, &mut last, Duration::ZERO)
        .expect_err("replay needs the beginning");
    assert_eq!(missing.kind(), io::ErrorKind::TimedOut);
    let part = queue.next_download_part_for_dc(2).expect("replay");
    assert_eq!(part.request.offset, 0);
}

#[test]
fn the_encrypted_bytes_of_a_secret_file_never_reach_a_player() {
    let mut queue = MediaQueue::new();
    let folder = TempDir::new().expect("a folder");
    let media = open(&folder, 4096);
    queue.bring_parts(
        &media,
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
        PartsFor::Playback,
    );

    let error = media.read_at(0, &mut [0; 16], Duration::ZERO);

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
    let folder = TempDir::new().expect("a folder");
    let media = cdn_film(&mut queue, &folder);
    let mut bytes = vec![0; Cdn::FILE as usize];
    let mut done = 0;

    for _ in 0..200 {
        match media.read_at(done as u64, &mut bytes[done..], Duration::ZERO) {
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
    let folder = TempDir::new().expect("a folder");
    let media = cdn_film(&mut queue, &folder);
    let read = || media.read_at(0, &mut [0; 10], Duration::ZERO);
    assert_eq!(read().unwrap_err().kind(), io::ErrorKind::TimedOut);

    for _ in 0..5 {
        serve(&mut queue, &cdn, true);
    }

    assert_eq!(read().unwrap_err().kind(), io::ErrorKind::Other);
}

// Telegram can return an HLS manifest next to a real MP4. Only the MP4 is
// a progressive video source. The shorter dimension labels a portrait video.
fn split_film(reference: u8) -> enums::MessageMedia {
    let mut original = film_message(FILM_BYTES);
    let enums::MessageMedia::Document(media) = &mut original else {
        panic!("film")
    };
    let enums::MessageMedia::Document(candidate) =
        film_with_reference(FILM + 2, 8 * PART, reference)
    else {
        panic!("variant")
    };
    let Some(enums::Document::Document(mut compact)) = candidate.document else {
        panic!("document")
    };
    let enums::DocumentAttribute::Video(info) = &mut compact.attributes[0] else {
        panic!("video")
    };
    info.w = 432;
    info.h = 768;
    let mut playlist = compact.clone();
    "application/x-mpegurl".clone_into(&mut playlist.mime_type);
    playlist.id += 1;
    media.alt_documents = Some(vec![
        enums::Document::Document(playlist),
        enums::Document::Document(compact),
    ]);
    original
}

fn film_config(ignore: bool) -> Reply {
    use crangram_tl::TlSerialize;
    let config = enums::JsonValue::JsonObject(types::JsonObject {
        value: vec![types::JsonObjectValue {
            key: "video_ignore_alt_documents".into(),
            value: enums::JsonValue::JsonBool(types::JsonBool { value: ignore }),
        }],
    });
    Reply::Result(types::help::AppConfig { hash: 123, config }.to_bytes())
}

#[test]
fn telegram_quality_uses_distinct_files_renews_the_selected_reference_and_keeps_the_original() {
    let mut reference = 0;
    let mut app = SignedIn::new(move |query| {
        if calls::<functions::messages::GetHistory>(query) {
            reference += 1;
            return Reply::Result(history(&[(FILM, split_film(reference))]));
        }
        if calls::<functions::help::GetAppConfig>(query) {
            return film_config(false);
        }
        match file_part(query) {
            Some((id, _, _)) if id == i64::from(FILM + 2) && reference_of(query) == Some(1) => {
                Reply::Error(400, "FILE_REFERENCE_EXPIRED".to_owned())
            }
            Some((id, _, limit)) if id == i64::from(FILM + 2) && reference_of(query) == Some(2) => {
                file(vec![12; limit])
            }
            Some((id, _, limit)) if id == i64::from(FILM) => file(vec![99; limit]),
            _ => Reply::unknown(),
        }
    });
    let original = play(&mut app, FILM_BYTES);
    let offers = original.video_qualities();
    assert!(app.tick_until(|_| !offers.value().is_empty()));
    let choices = offers.value();
    assert_eq!(
        choices.iter().map(|v| v.pixels).collect::<Vec<_>>(),
        [1080, 432]
    );
    let tracks = cranpose_services::TrackSelectionParameters::default();
    let duration = Duration::from_secs(200);
    let original_rate =
        u32::try_from(choices[0].size * 8 / duration.as_secs()).expect("film bitrate");
    let budget = original_rate * 2;
    let choice = crangram_client::VideoQuality::for_bandwidth(&choices, duration, budget, &tracks);
    assert_eq!(choice, Some(choices[0]));
    // At double speed the original no longer fits with the player's headroom.
    let accelerated =
        crangram_client::VideoQuality::for_bandwidth(&choices, duration / 2, budget, &tracks)
            .expect("automatic choice");
    assert_eq!(accelerated, choices[1]);
    let switched = original
        .with_video_quality(accelerated)
        .expect("alternative file");
    assert_eq!(switched.size(), (PART * 8) as u64);
    assert_eq!(switched.original_size(), original.size());
    app.client
        .dispatch(ClientCommand::StreamMedia(switched.clone()));
    assert_eq!(
        read(&mut app, &switched, 0, 20).expect("renewed rendition"),
        vec![12; 20]
    );
    let retried = switched.reopened();
    assert_ne!(retried, switched);
    assert_eq!(retried.video_quality(), Some(accelerated));
    assert_eq!(retried.original_size(), original.size());
    assert_eq!(retried.video_bandwidth().value(), None);
    app.client
        .dispatch(ClientCommand::StreamMedia(retried.clone()));
    assert_eq!(
        read(&mut app, &retried, 0, 20).expect("same rendition"),
        vec![12; 20]
    );
    let restored = retried
        .with_video_quality(choices[0])
        .expect("original file");
    app.client
        .dispatch(ClientCommand::StreamMedia(restored.clone()));
    assert_eq!(
        read(&mut app, &restored, 0, 20).expect("original bytes"),
        vec![99; 20]
    );
    assert!(
        original
            .with_video_quality(crangram_client::VideoQuality {
                pixels: 240,
                size: 2048
            })
            .is_none()
    );
}

#[test]
fn telegram_can_disable_alternative_video_files_without_blocking_the_primary() {
    let config = Arc::new(Mutex::new(false));
    let requested = Arc::clone(&config);
    let mut app = SignedIn::new(move |query| {
        if calls::<functions::messages::GetHistory>(query) {
            return Reply::Result(history(&[(FILM, split_film(1))]));
        }
        if calls::<functions::help::GetAppConfig>(query) {
            *lock(&requested) = true;
            return film_config(true);
        }
        match file_part(query) {
            Some((id, _, limit)) if id == i64::from(FILM) => file(vec![99; limit]),
            _ => Reply::unknown(),
        }
    });
    let primary = play(&mut app, FILM_BYTES);
    assert_eq!(
        read(&mut app, &primary, 0, 20).expect("primary bytes"),
        vec![99; 20]
    );
    assert!(*lock(&config));
    assert!(primary.video_qualities().value().is_empty());
}
