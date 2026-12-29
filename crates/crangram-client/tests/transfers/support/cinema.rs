//! A film in a chat and the data center that has it.

use std::{
    io,
    sync::{Arc, Mutex},
    thread,
    time::Duration,
};

use crangram_client::{
    MediaStream, TelegramClient,
    model::{ClientCommand, MessageAttachment},
};
use crangram_tl::api::{enums, functions, types};

use super::{CHAT, Reply, SignedIn, blobs::lock, calls, file, file_part, history};

pub(crate) const FILM: i32 = 40;
pub(crate) const FILM_BYTES: usize = 200 << 20;
pub(crate) const PART: usize = 128 << 10;
const PATIENCE: Duration = Duration::from_secs(10);

fn film_byte(at: usize) -> u8 {
    (at * 31 + at / 4093) as u8
}

pub(crate) fn film(range: std::ops::Range<usize>) -> Vec<u8> {
    range.map(film_byte).collect()
}

pub(crate) fn film_message(size: usize) -> enums::MessageMedia {
    film_message_of(FILM, size)
}

pub(crate) fn film_message_of(id: i32, size: usize) -> enums::MessageMedia {
    film_with_reference(id, size, 1)
}

pub(crate) fn film_with_reference(id: i32, size: usize, reference: u8) -> enums::MessageMedia {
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

pub(crate) type Asked = Arc<Mutex<Vec<usize>>>;

/// Serves the film and tells the offsets that the client asked for.
pub(crate) fn cinema(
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

pub(crate) fn play(app: &mut SignedIn, size: usize) -> MediaStream {
    wait_for_film(app);
    stream(app, FILM, size)
}

/// Asks the client for the stream of a message like a player does.
pub(crate) fn stream(app: &mut SignedIn, message_id: i32, size: usize) -> MediaStream {
    let stream = MediaStream::new(CHAT, i64::from(message_id), size as u64);
    app.client
        .dispatch(ClientCommand::StreamMedia(stream.clone()));
    stream
}

/// Waits until the message is here and its file is not.
pub(crate) fn wait_for_film(app: &mut SignedIn) {
    assert!(app.tick_until(|client| film_is_whole(client) == Some(false)));
}

/// Waits until the message shows that its whole file is here.
pub(crate) fn wait_for_whole_film(app: &mut SignedIn) {
    assert!(app.tick_until(|client| film_is_whole(client) == Some(true)));
}

fn film_is_whole(client: &TelegramClient) -> Option<bool> {
    let messages = &client.snapshot_ref().active_messages;
    messages
        .iter()
        .find_map(|message| match message.attachment {
            Some(MessageAttachment::Video { downloaded, .. }) => Some(downloaded),
            _ => None,
        })
}

/// Reads like a player does, on a thread of its own.
pub(crate) fn read(
    app: &mut SignedIn,
    stream: &MediaStream,
    at: usize,
    len: usize,
) -> io::Result<Vec<u8>> {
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

pub(crate) fn settle(app: &mut SignedIn) {
    for _ in 0..200 {
        app.client.tick();
    }
}
