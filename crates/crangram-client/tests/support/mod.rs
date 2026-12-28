//! A Telegram data center in memory. It speaks the encrypted protocol over the socket service.

use core::net::SocketAddr;
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex, PoisonError},
};

use crangram_crypto::{Aes256Ctr, AuthKey, Direction, mtproto2_decrypt, mtproto2_encrypt};
use crangram_tl::{
    RpcResult, TlFunction, TlReader, TlSerialize, TlWriter,
    mtproto::{functions, types},
};
use cranpose_services::{
    DnsLookupHandle, SocketError, SocketProvider, TcpConnection, TcpStreamHandle, UdpSocketHandle,
    unix_time_secs,
};

/// The key that the client and the data center share.
pub(crate) const AUTH_KEY: [u8; 256] = [0x5a; 256];

const INVOKE_WITH_LAYER: u32 = 0xda9b_0d0d;
const RPC_ERROR: u32 = 0x2144_ca19;
const INIT_LEN: usize = 64;

/// Answers one request with the bytes of its result. `None` stands for an error.
pub(crate) type Answer = dyn FnMut(&[u8]) -> Option<Vec<u8>> + Send;

/// The sockets of a process with one data center behind each address.
pub(crate) struct FakeDc {
    answer: Arc<Mutex<Box<Answer>>>,
}

impl FakeDc {
    pub(crate) fn new(answer: impl FnMut(&[u8]) -> Option<Vec<u8>> + Send + 'static) -> Self {
        Self {
            answer: Arc::new(Mutex::new(Box::new(answer))),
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
            received: Vec::new(),
            ciphers: None,
            replies: VecDeque::new(),
            next_message: 0,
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
    answer: Arc<Mutex<Box<Answer>>>,
    received: Vec<u8>,
    ciphers: Option<Ciphers>,
    replies: VecDeque<u8>,
    next_message: i64,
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
        let answer = (self.answer.lock().unwrap_or_else(PoisonError::into_inner))(query);
        let result = answer.unwrap_or_else(|| {
            let mut error = TlWriter::new();
            error.write_u32(RPC_ERROR);
            error.write_i32(400);
            error.write_str("METHOD_INVALID");
            error.into_bytes()
        });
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
        if self.replies.is_empty() {
            return Err(SocketError::WouldBlock);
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

/// Whether `query` calls the method `F`.
pub(crate) fn calls<F: TlFunction>(query: &[u8]) -> bool {
    query.first_chunk() == Some(&F::CONSTRUCTOR_ID.to_le_bytes())
}

/// The `(file id, offset, limit)` of a request for a part of a photo or a document.
pub(crate) fn file_part(query: &[u8]) -> Option<(i64, usize, usize)> {
    if !calls::<crangram_tl::api::functions::upload::GetFile>(query) {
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
