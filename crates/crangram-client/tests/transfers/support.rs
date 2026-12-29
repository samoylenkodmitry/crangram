//! A Telegram data center in memory. It speaks the encrypted protocol over the socket service.

pub(crate) mod blobs;
pub(crate) mod cinema;
mod folders;

use core::net::SocketAddr;
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

use blobs::Blobs;
use crangram_client::{
    TelegramClient,
    model::{ChatId, ClientCommand},
    storage::{SessionRecord, save_session},
};
use crangram_crypto::{Aes256Ctr, AuthKey, Direction, mtproto2_decrypt, mtproto2_encrypt};
use crangram_tl::{
    RpcResult, TlFunction, TlReader, TlSerialize, TlWriter, api,
    mtproto::{functions, types},
};
use cranpose_services::{
    DnsLookupHandle, SocketError, SocketProvider, TcpConnection, TcpStreamHandle, UdpSocketHandle,
    clear_host_controller, clear_platform_blob_store, clear_platform_sockets,
    set_platform_blob_store, set_platform_sockets, unix_time_secs,
};
use tempfile::TempDir;

/// The key that the client and the data center share.
pub(crate) const AUTH_KEY: [u8; 256] = [0x5a; 256];

const INVOKE_WITH_LAYER: u32 = 0xda9b_0d0d;
const RPC_ERROR: u32 = 0x2144_ca19;
const INIT_LEN: usize = 64;

/// What the data center does with one request.
pub(crate) enum Reply {
    /// A server update rather than an RPC result.
    Update(Vec<u8>),
    /// Delivers a server update first, followed by a delayed RPC result for the request.
    UpdateAndResult(Vec<u8>, Vec<u8>),
    /// It sends the bytes of a result.
    Result(Vec<u8>),
    /// It sends an error with this code and this name.
    Error(i32, String),
    /// It consumes the request and closes the connection before a receipt.
    Disconnect,
    /// It sends nothing.
    Silence,
    /// Holds the request metadata so a later call can flush its reply out of order.
    Hold,
    /// Flushes the oldest held request with this result bytes payload and sends nothing for the trigger.
    FlushOldestHeldResult(Vec<u8>),
    /// Holds the request metadata so a later call can flush its reply out of order.
    Hold,
    /// Flushes the oldest held request with this result bytes payload and sends nothing for the trigger.
    FlushOldestHeldResult(Vec<u8>),
    /// Flushes the oldest held request with an RPC error and sends nothing for the trigger.
    FlushOldestHeldError(i32, String),
}

impl Reply {
    /// The reply to a method that the data center does not know.
    pub(crate) fn unknown() -> Self {
        Self::Error(400, "METHOD_INVALID".to_owned())
    }
}

/// Answers the requests of a client.
pub(crate) type Answer = dyn FnMut(&[u8]) -> Reply + Send;

/// The sockets of a process with one data center behind each address.
pub(crate) struct FakeDc {
    update: Arc<Mutex<Option<Vec<u8>>>>,
    answer: Arc<Mutex<Box<Answer>>>,
}

impl FakeDc {
    pub(crate) fn new(answer: impl FnMut(&[u8]) -> Reply + Send + 'static) -> Self {
        Self {
            answer: Arc::new(Mutex::new(Box::new(answer))),
            update: Arc::default(),
        }
    }
}

impl SocketProvider for FakeDc {
    fn resolve(&self, _: &str, _: u16) -> Result<DnsLookupHandle, SocketError> {
        Err(SocketError::Unsupported)
    }

    fn connect_tcp(&self, _: SocketAddr) -> Result<TcpStreamHandle, SocketError> {
        Ok(TcpStreamHandle::new(Connection {
            answer: Arc::clone(&self.answer),
            update: Arc::clone(&self.update),
            destination: None,
            received: Vec::new(),
            ciphers: None,
            replies: VecDeque::new(),
            held: VecDeque::new(),
            next_message: 0,
            closed: false,
        }))
    }

    fn bind_udp(&self, _: SocketAddr) -> Result<UdpSocketHandle, SocketError> {
        Err(SocketError::Unsupported)
    }
}

struct Ciphers {
    from_client: Aes256Ctr,
    to_client: Aes256Ctr,
}

impl Ciphers {
    fn new(init: &[u8]) -> Self {
        let mut reversed = init[8..56].to_vec();
        reversed.reverse();
        let mut from_client = cipher(&init[8..56]);
        from_client.apply_keystream(&mut [0; INIT_LEN]);
        Self {
            from_client,
            to_client: cipher(&reversed),
        }
    }
}

fn cipher(key_and_iv: &[u8]) -> Aes256Ctr {
    let (key, iv) = key_and_iv.split_at(32);
    Aes256Ctr::new(
        key.try_into().expect("a key"),
        iv.try_into().expect("an initial vector"),
    )
}

struct Connection {
    update: Arc<Mutex<Option<Vec<u8>>>>,
    destination: Option<(i64, i64)>,
    answer: Arc<Mutex<Box<Answer>>>,
    received: Vec<u8>,
    ciphers: Option<Ciphers>,
    replies: VecDeque<u8>,
    held: VecDeque<(i64, i64, i64)>,
    next_message: i64,
    closed: bool,
}

impl Connection {
    fn receive(&mut self, data: &[u8]) {
        let start = self.received.len();
        self.received.extend_from_slice(data);
        if let Some(ciphers) = &mut self.ciphers {
            ciphers
                .from_client
                .apply_keystream(&mut self.received[start..]);
        } else if self.received.len() >= INIT_LEN {
            let mut ciphers = Ciphers::new(&self.received[..INIT_LEN]);
            self.received.drain(..INIT_LEN);
            ciphers.from_client.apply_keystream(&mut self.received);
            self.ciphers = Some(ciphers);
        }
        while self.ciphers.is_some()
            && let Some(header) = self.received.first_chunk::<4>()
        {
            let end = 4 + u32::from_le_bytes(*header) as usize;
            if self.received.len() < end {
                break;
            }
            let packet: Vec<u8> = self.received.drain(..end).skip(4).collect();
            self.serve(&packet);
        }
    }

    fn serve(&mut self, packet: &[u8]) {
        if packet.first_chunk::<8>() == Some(&[0u8; 8]) {
            return;
        }
        let key = packet[8..24].try_into().expect("a message key");
        let sealed = &packet[24..];
        let plain = mtproto2_decrypt(
            &AUTH_KEY,
            Direction::ClientToServer,
            key,
            &sealed[..sealed.len() & !15],
        )
        .expect("a sealed message");
        let mut head = TlReader::new(&plain);
        let salt = head.read_i64().expect("a salt");
        let session = head.read_i64().expect("a session");
        self.destination = Some((salt, session));
        let request = head.read_i64().expect("a message id");
        head.read_i32().expect("a sequence number");
        let len = head.read_i32().expect("a length");
        let body = head
            .read_raw_slice(usize::try_from(len).expect("a length"))
            .expect("a body");
        let query = without_init(body);
        let ctor = u32::from_le_bytes(*query.first_chunk().expect("a constructor"));
        let service = [
            types::MsgsAck::CONSTRUCTOR_ID,
            functions::PingDelayDisconnect::CONSTRUCTOR_ID,
        ];
        if service.contains(&ctor) {
            return;
        }
        let reply = (self.answer.lock().unwrap_or_else(PoisonError::into_inner))(query);
        let result = match reply {
            Reply::Update(bytes) => return self.reply(salt, session, &bytes),
            Reply::UpdateAndResult(update, bytes) => {
                self.reply(salt, session, &update);
                bytes
            }
            Reply::Result(bytes) => bytes,
            Reply::Error(code, name) => {
                let mut error = TlWriter::new();
                error.write_u32(RPC_ERROR);
                error.write_i32(code);
                error.write_str(&name);
                error.into_bytes()
            }
            Reply::Disconnect => {
                self.closed = true;
                return;
            }
            Reply::Silence => return,
            Reply::Hold => {
                self.held.push_back((salt, session, request));
                return;
            }
            Reply::FlushOldestHeldResult(bytes) => {
                if let Some((h_salt, h_session, h_req)) = self.held.pop_front() {
                    self.reply(
                        h_salt,
                        h_session,
                        &RpcResult {
                            req_msg_id: h_req,
                            result: bytes,
                        }
                        .to_bytes(),
                    );
                }
                return;
            }
            Reply::Hold => {
                self.held.push_back((salt, session, request));
                return;
            }
            Reply::FlushOldestHeldResult(bytes) => {
                if let Some((h_salt, h_session, h_req)) = self.held.pop_front() {
                    self.reply(
                        h_salt,
                        h_session,
                        &RpcResult {
                            req_msg_id: h_req,
                            result: bytes,
                        }
                        .to_bytes(),
                    );
                }
                return;
            }
            Reply::FlushOldestHeldError(code, name) => {
                if let Some((h_salt, h_session, h_req)) = self.held.pop_front() {
                    let mut error = TlWriter::new();
                    error.write_u32(RPC_ERROR);
                    error.write_i32(code);
                    error.write_str(&name);
                    self.reply(
                        h_salt,
                        h_session,
                        &RpcResult {
                            req_msg_id: h_req,
                            result: error.into_bytes(),
                        }
                        .to_bytes(),
                    );
                }
                return;
            }
        };
        self.reply(
            salt,
            session,
            &RpcResult {
                req_msg_id: request,
                result,
            }
            .to_bytes(),
        );
    }

    fn reply(&mut self, salt: i64, session: i64, body: &[u8]) {
        self.next_message += 4;
        let mut plain = TlWriter::new();
        plain.write_i64(salt);
        plain.write_i64(session);
        plain.write_i64(((unix_time_secs() as i64) << 32) + self.next_message + 1);
        plain.write_i32(1);
        plain.write_i32(i32::try_from(body.len()).expect("a length"));
        plain.write_raw(body);
        let (key, sealed) = mtproto2_encrypt(
            &AUTH_KEY,
            Direction::ServerToClient,
            plain.as_slice(),
            &[7; 32],
        )
        .expect("a sealed answer");
        let len = u32::try_from(24 + sealed.len()).expect("a length");
        let mut frame = len.to_le_bytes().to_vec();
        frame.extend_from_slice(&AuthKey::from_bytes(AUTH_KEY).id().to_le_bytes());
        frame.extend_from_slice(&key);
        frame.extend_from_slice(&sealed);
        if let Some(ciphers) = &mut self.ciphers {
            ciphers.to_client.apply_keystream(&mut frame);
        }
        self.replies.extend(frame);
    }
}

impl TcpConnection for Connection {
    fn poll_connect(&mut self) -> Result<bool, SocketError> {
        Ok(true)
    }

    fn try_read(&mut self, buf: &mut [u8]) -> Result<usize, SocketError> {
        if let Some((salt, session)) = self.destination {
            let update = self.update.lock().expect("server update").take();
            if let Some(body) = update {
                self.reply(salt, session, &body);
            }
        }
        if self.replies.is_empty() {
            return if self.closed {
                Ok(0)
            } else {
                Err(SocketError::WouldBlock)
            };
        }
        let len = buf.len().min(self.replies.len());
        for (slot, byte) in buf.iter_mut().zip(self.replies.drain(..len)) {
            *slot = byte;
        }
        Ok(len)
    }

    fn try_write(&mut self, data: &[u8]) -> Result<usize, SocketError> {
        self.receive(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> Result<(), SocketError> {
        Ok(())
    }

    fn shutdown(&mut self) -> Result<(), SocketError> {
        Ok(())
    }

    fn peer_addr(&self) -> Option<SocketAddr> {
        None
    }
}

// The first requests of a session travel inside `invokeWithLayer(initConnection(…))`.
fn without_init(body: &[u8]) -> &[u8] {
    if body.first_chunk() != Some(&INVOKE_WITH_LAYER.to_le_bytes()) {
        return body;
    }
    let mut head = TlReader::new(body);
    for _ in 0..5 {
        head.read_i32().expect("a number of the connection");
    }
    for _ in 0..6 {
        head.read_str().expect("a text of the connection");
    }
    head.read_raw_slice(head.remaining()).expect("a query")
}

/// The chat that [`SignedIn`] opens.
pub(crate) const CHAT: ChatId = ChatId::User(77);

/// A client that is signed in to a data center in memory and shows [`CHAT`].
pub(crate) struct SignedIn {
    update: Arc<Mutex<Option<Vec<u8>>>>,
    pub(crate) client: TelegramClient,
    pub(crate) blobs: Arc<Blobs>,
    _folder: TempDir,
    _alone: MutexGuard<'static, ()>,
}

// The sockets and the store belong to the process, so one client runs at a time.
static ALONE: Mutex<()> = Mutex::new(());

impl SignedIn {
    pub(crate) fn new(answer: impl FnMut(&[u8]) -> Reply + Send + 'static) -> Self {
        Self::with_blobs(Blobs::default(), answer)
    }

    /// A client that finds `blobs` of an earlier run.
    pub(crate) fn with_blobs(
        blobs: Blobs,
        answer: impl FnMut(&[u8]) -> Reply + Send + 'static,
    ) -> Self {
        let mut app = Self::connect(Some(5), blobs, answer);
        app.client.dispatch(ClientCommand::OpenChat(Some(CHAT)));
        app
    }

    pub(crate) fn onboarding(answer: impl FnMut(&[u8]) -> Reply + Send + 'static) -> Self {
        Self::connect(None, Blobs::default(), answer)
    }

    fn connect(
        user_id: Option<i64>,
        blobs: Blobs,
        answer: impl FnMut(&[u8]) -> Reply + Send + 'static,
    ) -> Self {
        let alone = ALONE.lock().unwrap_or_else(PoisonError::into_inner);
        let blobs = Arc::new(blobs);
        let folder = TempDir::new().expect("a folder");
        folders::install(folder.path());
        set_platform_blob_store(Arc::<Blobs>::clone(&blobs));
        let server = FakeDc::new(answer);
        let update = Arc::clone(&server.update);
        set_platform_sockets(Arc::new(server));
        save_session(&SessionRecord {
            api_id: 1,
            api_hash: "hash".to_owned(),
            auth_key: Some(AUTH_KEY),
            user_id,
            ..SessionRecord::default()
        })
        .expect("a session");
        let mut client = TelegramClient::new();
        client.tick();
        client.tick();
        Self {
            client,
            blobs,
            update,
            _folder: folder,
            _alone: alone,
        }
    }

    /// Pushes a live event through the in-memory connection without an outgoing RPC.
    pub(crate) fn deliver(&mut self, update: Vec<u8>) {
        *self.update.lock().expect("server update") = Some(update);
        self.client.tick();
        assert!(
            self.update.lock().expect("server update").is_none(),
            "client missed update"
        );
    }

    /// Runs the client until `done` or until half a minute is over.
    pub(crate) fn tick_until(&mut self, mut done: impl FnMut(&TelegramClient) -> bool) -> bool {
        let start = Instant::now();
        while !done(&self.client) {
            if start.elapsed() > Duration::from_secs(30) {
                return false;
            }
            self.client.tick();
        }
        true
    }
}

impl Drop for SignedIn {
    fn drop(&mut self) {
        clear_platform_sockets();
        clear_platform_blob_store();
        clear_host_controller();
    }
}

/// A `messages.messages` that holds one message of [`CHAT`] for each `(id, media)`.
pub(crate) fn history(media: &[(i32, api::enums::MessageMedia)]) -> Vec<u8> {
    const VECTOR: u32 = 0x1cb5_c415;
    let mut wire = TlWriter::new();
    wire.write_u32(api::types::messages::Messages::CONSTRUCTOR_ID);
    wire.write_u32(VECTOR);
    wire.write_i32(i32::try_from(media.len()).expect("a length"));
    for (id, media) in media {
        wire.write_u32(api::types::Message::CONSTRUCTOR_ID);
        wire.write_u32(1 << 9);
        wire.write_u32(0);
        wire.write_i32(*id);
        api::types::PeerUser { user_id: 77 }.serialize_boxed(&mut wire);
        wire.write_i32(1_700_000_000 + id);
        wire.write_str("");
        media.serialize_boxed(&mut wire);
    }
    for _ in 0..3 {
        wire.write_u32(VECTOR);
        wire.write_i32(0);
    }
    wire.into_bytes()
}

/// A photo message whose picture has `size` bytes.
pub(crate) fn photo(id: i32, size: usize) -> api::enums::MessageMedia {
    use api::{enums, types};
    enums::MessageMedia::Photo(types::MessageMediaPhoto {
        spoiler: false,
        live_photo: false,
        photo: Some(enums::Photo::Photo(Box::new(types::Photo {
            has_stickers: false,
            id: i64::from(id),
            access_hash: 1,
            file_reference: vec![1],
            date: 1_700_000_000,
            sizes: vec![enums::PhotoSize::PhotoSize(Box::new(types::PhotoSize {
                r#type: "x".to_owned(),
                w: 800,
                h: 600,
                size: i32::try_from(size).expect("a size"),
            }))],
            video_sizes: None,
            dc_id: 2,
        }))),
        ttl_seconds: None,
        video: None,
    })
}

/// An `upload.file` with these bytes.
pub(crate) fn file(bytes: Vec<u8>) -> Reply {
    Reply::Result(
        api::types::upload::File {
            r#type: api::enums::storage::FileType::FileUnknown(api::types::storage::FileUnknown {}),
            mtime: 0,
            bytes,
        }
        .to_bytes(),
    )
}

/// Whether `query` calls the method `F`.
pub(crate) fn calls<F: TlFunction>(query: &[u8]) -> bool {
    query.first_chunk() == Some(&F::CONSTRUCTOR_ID.to_le_bytes())
}

/// The first byte of the file reference in a request for a part of a document.
pub(crate) fn reference_of(query: &[u8]) -> Option<u8> {
    file_part(query)?;
    query.get(29).copied()
}

/// The `(file id, offset, limit)` of a request for a part of a photo or a document.
pub(crate) fn file_part(query: &[u8]) -> Option<(i64, usize, usize)> {
    if !calls::<api::functions::upload::GetFile>(query) {
        return None;
    }
    let id = i64::from_le_bytes(query.get(12..20)?.try_into().ok()?);
    let tail = query.get(query.len() - 12..)?;
    let offset = i64::from_le_bytes(tail[..8].try_into().ok()?);
    let limit = i32::from_le_bytes(tail[8..].try_into().ok()?);
    Some((
        id,
        usize::try_from(offset).ok()?,
        usize::try_from(limit).ok()?,
    ))
}
