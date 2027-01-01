//! Cooperative non-blocking MTProto data-center TCP link.

use core::net::SocketAddr;
use std::{
    collections::VecDeque,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use coroflow::Sender;
use crangram_crypto::AuthKey;
use crangram_mtproto::{
    AuthHandshake, ConnectionConfig, DcId, Environment, HandshakeStep, MtprotoSession,
    RpcErrorInfo, SessionEvent, TransportCodec, TransportMode, dc_endpoint,
};
use crangram_tl::TlFunction;
use cranpose_services::{SocketError, TcpStreamHandle, fill_random, sockets, unix_time_secs};
use zeroize::Zeroize;

use crate::error::ClientError;

const KEEPALIVE_INTERVAL_MS: u64 = 25_000;
const KEEPALIVE_DISCONNECT_SECS: i32 = 60;
const ACK_FLUSH_INTERVAL_MS: u64 = 1_000;
const CONNECT_TIMEOUT_MS: u64 = 15_000;
const BASE_BACKOFF_MS: u64 = 1_000;
const MAX_BACKOFF_MS: u64 = 30_000;
const MAX_READS_PER_TICK: usize = 8;
const READ_BUF_LEN: usize = 16_384;
const PADDING_ENTROPY_LEN: usize = 64;

/// Whether a [`DcLink`] carries primary RPC/update traffic or media transfer chunks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkPurpose {
    /// Primary session and updates link.
    Main,
    /// Media upload/download connection.
    Media,
}

/// Restorable authorization state for an established DC key.
#[derive(Clone)]
pub struct DcAuthState {
    /// 2048-bit MTProto authorization key bytes.
    pub auth_key: [u8; 256],
    /// Last accepted server salt.
    pub server_salt: i64,
    /// Server clock offset in seconds.
    pub time_offset_secs: f64,
}

impl Drop for DcAuthState {
    fn drop(&mut self) {
        self.auth_key.zeroize();
    }
}

/// Configuration used to open and initialize a [`DcLink`].
#[derive(Clone, Debug)]
pub struct DcLinkConfig {
    /// Telegram environment (production or test).
    pub env: Environment,
    /// Target data center identifier.
    pub dc_id: DcId,
    /// Main or media connection flag for Obfuscated2 framing.
    pub purpose: LinkPurpose,
    /// Client metadata passed inside `initConnection`.
    pub connection: ConnectionConfig,
}

/// Event emitted cooperatively by [`DcLink::tick`].
#[expect(
    clippy::large_enum_variant,
    reason = "public API avoids Box; Ready is emitted once per established session"
)]
#[derive(Clone, Debug)]
pub enum DcEvent {
    /// Transport and MTProto session are ready for RPC traffic.
    Ready {
        /// Connected data center.
        dc_id: DcId,
        /// Negotiated or restored 2048-bit authorization key.
        auth_key: [u8; 256],
        /// Current server salt.
        server_salt: i64,
        /// Server clock offset in seconds.
        time_offset_secs: f64,
    },
    /// Decoded RPC response payload.
    RpcResult {
        /// Request `msg_id`.
        req_msg_id: i64,
        /// Raw boxed TL response bytes.
        body: Vec<u8>,
    },
    /// Server returned an `rpc_error`.
    RpcError {
        /// Request `msg_id`.
        req_msg_id: i64,
        /// Parsed error metadata.
        error: RpcErrorInfo,
    },
    /// Unsolicited server update bytes (`Updates` / `Update`).
    Update(Vec<u8>),
    /// Server invalidated the authorization key; caller must clear auth and reconnect.
    AuthKeyInvalid {
        /// Affected data center.
        dc_id: DcId,
    },
    /// Connection dropped and scheduled for exponential-backoff retry.
    Disconnected {
        /// Affected data center.
        dc_id: DcId,
        /// Human-readable reason.
        reason: String,
    },
}

enum LinkState {
    Idle,
    Connecting {
        tcp: TcpStreamHandle,
        started_ms: u64,
    },
    Handshaking {
        tcp: TcpStreamHandle,
        codec: Box<TransportCodec>,
        handshake: Box<AuthHandshake>,
        tx_buf: VecDeque<u8>,
        last_io_ms: u64,
    },
    Active {
        tcp: TcpStreamHandle,
        codec: Box<TransportCodec>,
        session: Box<MtprotoSession>,
        tx_buf: VecDeque<u8>,
        last_ping_ms: u64,
        last_ack_ms: u64,
        next_ping_id: i64,
    },
    Backoff {
        retry_at_ms: u64,
    },
}

/// Non-blocking single-DC MTProto link.
pub struct DcLink {
    config: DcLinkConfig,
    custom_addr: Option<SocketAddr>,
    saved_auth: Option<DcAuthState>,
    state: LinkState,
    backoff_attempt: u32,
    wake: Option<Sender<()>>,
    listener_failed: Option<Arc<AtomicBool>>,
}

impl DcLink {
    /// Creates an idle [`DcLink`] ready to connect on [`Self::connect_now`].
    #[must_use]
    pub const fn new(config: DcLinkConfig, saved_auth: Option<DcAuthState>) -> Self {
        Self::new_with_addr(config, saved_auth, None)
    }

    /// Creates an idle [`DcLink`] using an optional explicit socket address instead of the built-in DC table.
    #[must_use]
    pub const fn new_with_addr(
        config: DcLinkConfig,
        saved_auth: Option<DcAuthState>,
        custom_addr: Option<SocketAddr>,
    ) -> Self {
        Self {
            config,
            custom_addr,
            saved_auth,
            state: LinkState::Idle,
            backoff_attempt: 0,
            wake: None,
            listener_failed: None,
        }
    }

    pub(crate) fn set_wake(&mut self, wake: Sender<()>) {
        self.wake = Some(wake);
    }

    fn signal(&self) {
        if let Some(wake) = &self.wake {
            let _ = wake.try_send(());
        }
    }

    pub(crate) fn deadline_ms(&self) -> Option<u64> {
        match &self.state {
            LinkState::Idle => None,
            LinkState::Backoff { retry_at_ms } => Some(*retry_at_ms),
            LinkState::Connecting { started_ms, .. } => {
                Some(started_ms.saturating_add(CONNECT_TIMEOUT_MS))
            }
            LinkState::Handshaking { last_io_ms, .. } => {
                Some(last_io_ms.saturating_add(CONNECT_TIMEOUT_MS))
            }
            LinkState::Active {
                session,
                last_ping_ms,
                last_ack_ms,
                ..
            } => {
                let ping = last_ping_ms.saturating_add(KEEPALIVE_INTERVAL_MS);
                Some(if session.has_pending_acks() {
                    ping.min(last_ack_ms.saturating_add(ACK_FLUSH_INTERVAL_MS))
                } else {
                    ping
                })
            }
        }
    }

    /// Overrides the socket address used on subsequent [`Self::connect_now`] calls.
    pub const fn set_custom_addr(&mut self, addr: Option<SocketAddr>) {
        self.custom_addr = addr;
    }

    /// Returns the currently targeted data center ID.
    #[must_use]
    pub const fn dc_id(&self) -> DcId {
        self.config.dc_id
    }

    /// Returns `true` when the encrypted MTProto session is active.
    #[must_use]
    pub const fn is_ready(&self) -> bool {
        matches!(self.state, LinkState::Active { .. })
    }

    /// Returns `true` while TCP connect or DH auth key exchange is in progress.
    #[must_use]
    pub const fn is_connecting(&self) -> bool {
        matches!(
            self.state,
            LinkState::Connecting { .. } | LinkState::Handshaking { .. }
        )
    }

    /// Media timestamp based on the same server offset as outgoing message IDs.
    pub(crate) fn server_time_ms(&self) -> Option<i64> {
        let LinkState::Active { session, .. } = &self.state else {
            return None;
        };
        let (_, offset) = session.salt_and_offset();
        let seconds = unix_time_secs() + offset;
        (seconds.is_finite() && seconds > 0.0).then_some((seconds * 1000.0) as i64)
    }

    /// Exports current authorization state for durable session persistence.
    #[must_use]
    pub fn auth_state(&self) -> Option<DcAuthState> {
        if let LinkState::Active { ref session, .. } = self.state {
            let (server_salt, time_offset_secs) = session.salt_and_offset();
            return Some(DcAuthState {
                auth_key: *session.auth_key().as_bytes(),
                server_salt,
                time_offset_secs,
            });
        }
        self.saved_auth.clone()
    }

    /// Replaces the API ID stored inside `initConnection` metadata.
    pub const fn set_api_id(&mut self, api_id: i32) {
        self.config.connection.api_id = api_id;
    }

    /// Switches environment and DC, dropping any open socket and replacing cached auth state.
    pub fn switch_target(
        &mut self,
        env: Environment,
        dc_id: DcId,
        saved_auth: Option<DcAuthState>,
    ) {
        self.disconnect();
        self.config.env = env;
        self.config.dc_id = dc_id;
        self.custom_addr = None;
        self.saved_auth = saved_auth;
        self.backoff_attempt = 0;
    }

    /// Clears cached auth state and drops the current socket so the next connect runs DH exchange.
    pub fn reset_auth(&mut self) {
        self.disconnect();
        self.saved_auth = None;
        self.backoff_attempt = 0;
    }

    /// Closes any active socket and returns to the idle state.
    pub fn disconnect(&mut self) {
        match core::mem::replace(&mut self.state, LinkState::Idle) {
            LinkState::Connecting { mut tcp, .. }
            | LinkState::Handshaking { mut tcp, .. }
            | LinkState::Active { mut tcp, .. } => {
                if let Err(err) = tcp.shutdown() {
                    log::debug!(
                        "socket shutdown error on DC {}: {err}",
                        self.config.dc_id.as_i16()
                    );
                }
            }
            LinkState::Idle | LinkState::Backoff { .. } => {}
        }
    }

    /// Starts a connection if idle or if the scheduled retry is due.
    /// Repeated requests from the client or a media queue preserve the same deadline.
    pub fn connect_now(&mut self, now_ms: u64) {
        match self.state {
            LinkState::Idle => {}
            LinkState::Backoff { retry_at_ms } if now_ms >= retry_at_ms => {}
            _ => return,
        }
        let addr = match self.custom_addr {
            Some(addr) => addr,
            None => {
                let Some(endpoint) = dc_endpoint(self.config.env, self.config.dc_id) else {
                    self.schedule_backoff(now_ms);
                    return;
                };
                SocketAddr::from((endpoint.ipv4, endpoint.port))
            }
        };
        match sockets().connect_tcp(addr) {
            Ok(mut tcp) => {
                self.listener_failed = None;
                if let Some(wake) = self.wake.clone() {
                    let failed = Arc::new(AtomicBool::new(false));
                    self.listener_failed = Some(Arc::clone(&failed));
                    // Custom hosts can advance a connection explicitly without a native event source.
                    if let Err(error) = tcp.on_ready(move |result| {
                        if result.is_err() {
                            failed.store(true, Ordering::Release);
                        }
                        let _ = wake.try_send(());
                    }) && !matches!(error, SocketError::Unsupported)
                    {
                        log::warn!("Cannot subscribe to DC connection: {error}");
                        self.schedule_backoff(now_ms);
                        return;
                    }
                }
                self.state = LinkState::Connecting {
                    tcp,
                    started_ms: now_ms,
                };
                self.signal();
            }
            Err(_) => self.schedule_backoff(now_ms),
        }
    }

    /// Encodes and queues a typed TL RPC request on the active session.
    pub fn send_rpc<F: TlFunction>(&mut self, func: &F) -> Result<i64, ClientError> {
        let encoded = func.to_bytes();
        self.send_rpc_raw(&encoded)
    }

    /// Queues a pre-encoded TL query, wrapping the session's first call in `initConnection`.
    pub fn send_rpc_raw(&mut self, query: &[u8]) -> Result<i64, ClientError> {
        let LinkState::Active {
            ref mut codec,
            ref mut session,
            ref mut tx_buf,
            ..
        } = self.state
        else {
            return Err(ClientError::InvalidState("DC link is not active"));
        };
        let mut entropy = [0u8; PADDING_ENTROPY_LEN];
        fill_random(&mut entropy).map_err(|err| ClientError::Entropy(err.to_string()))?;
        let now_secs = unix_time_secs();
        let (msg_id, packet) = if session.is_initialized() {
            session.queue_rpc_raw(query, now_secs, &entropy)?
        } else {
            // Keep wrapping outbound RPCs until the server confirms session initialization.
            session.queue_rpc_init(&self.config.connection, query, now_secs, &entropy)?
        };
        let framed = codec.encode_packet(&packet);
        tx_buf.extend(framed);
        self.signal();
        Ok(msg_id)
    }

    /// Advances socket connect, handshake, I/O, keepalive, and ack flushing without blocking.
    pub fn tick(&mut self, now_ms: u64) -> Vec<DcEvent> {
        let mut events = Vec::new();
        if self
            .listener_failed
            .as_ref()
            .is_some_and(|failed| failed.swap(false, Ordering::AcqRel))
            && matches!(
                self.state,
                LinkState::Connecting { .. }
                    | LinkState::Handshaking { .. }
                    | LinkState::Active { .. }
            )
        {
            self.fail_link(None, now_ms, "TCP readiness listener stopped", &mut events);
            return events;
        }
        match core::mem::replace(&mut self.state, LinkState::Idle) {
            LinkState::Idle => {}
            waiting @ LinkState::Backoff { .. } => {
                self.state = waiting;
                self.connect_now(now_ms);
            }
            LinkState::Connecting { tcp, started_ms } => {
                self.tick_connecting(tcp, started_ms, now_ms, &mut events);
            }
            LinkState::Handshaking {
                tcp,
                codec,
                handshake,
                tx_buf,
                last_io_ms,
            } => {
                self.tick_handshaking(
                    tcp,
                    codec,
                    handshake,
                    tx_buf,
                    last_io_ms,
                    now_ms,
                    &mut events,
                );
            }
            LinkState::Active {
                tcp,
                codec,
                session,
                tx_buf,
                last_ping_ms,
                last_ack_ms,
                next_ping_id,
            } => {
                self.tick_active(
                    ActiveParts {
                        tcp,
                        codec,
                        session,
                        tx_buf,
                        last_ping_ms,
                        last_ack_ms,
                        next_ping_id,
                    },
                    now_ms,
                    &mut events,
                );
            }
        }
        events
    }

    fn tick_connecting(
        &mut self,
        mut tcp: TcpStreamHandle,
        started_ms: u64,
        now_ms: u64,
        events: &mut Vec<DcEvent>,
    ) {
        if now_ms.saturating_sub(started_ms) >= CONNECT_TIMEOUT_MS {
            self.fail_link(Some(&mut tcp), now_ms, "TCP connect timed out", events);
            return;
        }
        match tcp.poll_connect() {
            Ok(false) => {
                self.state = LinkState::Connecting { tcp, started_ms };
            }
            Ok(true) => {
                self.on_tcp_connected(tcp, now_ms, events);
                self.signal();
            }
            Err(err) => {
                self.fail_link(Some(&mut tcp), now_ms, &err.to_string(), events);
            }
        }
    }

    fn on_tcp_connected(
        &mut self,
        mut tcp: TcpStreamHandle,
        now_ms: u64,
        events: &mut Vec<DcEvent>,
    ) {
        let mut init_entropy = [0u8; 64];
        if let Err(err) = fill_random(&mut init_entropy) {
            self.fail_link(Some(&mut tcp), now_ms, &err.to_string(), events);
            return;
        }
        let wire_dc = self.config.dc_id.wire_dc(self.config.env) as i16;
        let media = matches!(self.config.purpose, LinkPurpose::Media);
        let mut codec = TransportCodec::new(
            TransportMode::Obfuscated2 { dc: wire_dc, media },
            &init_entropy,
        );
        let mut tx_buf = VecDeque::from(codec.take_init_header());

        if let Some(auth) = self.saved_auth.clone() {
            let mut sid_bytes = [0u8; 8];
            if let Err(err) = fill_random(&mut sid_bytes) {
                self.fail_link(Some(&mut tcp), now_ms, &err.to_string(), events);
                return;
            }
            let session_id = i64::from_le_bytes(sid_bytes);
            let session = MtprotoSession::new(
                AuthKey::from_bytes(auth.auth_key),
                session_id,
                auth.server_salt,
                auth.time_offset_secs,
            );
            self.backoff_attempt = 0;
            events.push(DcEvent::Ready {
                dc_id: self.config.dc_id,
                auth_key: auth.auth_key,
                server_salt: auth.server_salt,
                time_offset_secs: auth.time_offset_secs,
            });
            self.state = LinkState::Active {
                tcp,
                codec: Box::new(codec),
                session: Box::new(session),
                tx_buf,
                last_ping_ms: now_ms,
                last_ack_ms: now_ms,
                next_ping_id: 1,
            };
            return;
        }

        let mut nonce = [0u8; 16];
        if let Err(err) = fill_random(&mut nonce) {
            self.fail_link(Some(&mut tcp), now_ms, &err.to_string(), events);
            return;
        }
        let mut handshake = AuthHandshake::new();
        let req_pq = handshake.start(&nonce, unix_time_secs());
        tx_buf.extend(codec.encode_packet(&req_pq));
        self.state = LinkState::Handshaking {
            tcp,
            codec: Box::new(codec),
            handshake: Box::new(handshake),
            tx_buf,
            last_io_ms: now_ms,
        };
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "internal state transition unpacking LinkState::Handshaking"
    )]
    fn tick_handshaking(
        &mut self,
        mut tcp: TcpStreamHandle,
        mut codec: Box<TransportCodec>,
        mut handshake: Box<AuthHandshake>,
        mut tx_buf: VecDeque<u8>,
        mut last_io_ms: u64,
        now_ms: u64,
        events: &mut Vec<DcEvent>,
    ) {
        if let Err(err) = flush_tx(&mut tcp, &mut tx_buf) {
            self.fail_link(Some(&mut tcp), now_ms, &err, events);
            return;
        }
        let mut read_buf = [0u8; READ_BUF_LEN];
        match read_chunks(&mut tcp, &mut codec, &mut read_buf, self.wake.as_ref()) {
            Ok(read_any) => {
                if read_any {
                    last_io_ms = now_ms;
                }
            }
            Err(err) => {
                self.fail_link(Some(&mut tcp), now_ms, &err, events);
                return;
            }
        }
        if now_ms.saturating_sub(last_io_ms) >= CONNECT_TIMEOUT_MS {
            self.fail_link(Some(&mut tcp), now_ms, "auth handshake timed out", events);
            return;
        }
        let wire_dc = self.config.dc_id.wire_dc(self.config.env) as i16;
        loop {
            let packet = match codec.next_packet() {
                Ok(Some(pkt)) => pkt,
                Ok(None) => break,
                Err(err) => {
                    self.fail_link(Some(&mut tcp), now_ms, &err.to_string(), events);
                    return;
                }
            };
            let mut entropy = [0u8; 320];
            if let Err(err) = fill_random(&mut entropy) {
                self.fail_link(Some(&mut tcp), now_ms, &err.to_string(), events);
                return;
            }
            let step = handshake.handle_packet(&packet, wire_dc, &entropy, unix_time_secs());
            entropy.zeroize();
            match step {
                Ok(HandshakeStep::Send(reply)) => {
                    tx_buf.extend(codec.encode_packet(&reply));
                    if let Err(err) = flush_tx(&mut tcp, &mut tx_buf) {
                        self.fail_link(Some(&mut tcp), now_ms, &err, events);
                        return;
                    }
                }
                Ok(HandshakeStep::Complete(result)) => {
                    let key_bytes = *result.auth_key.as_bytes();
                    let auth_state = DcAuthState {
                        auth_key: key_bytes,
                        server_salt: result.server_salt,
                        time_offset_secs: result.time_offset_secs,
                    };
                    self.saved_auth = Some(auth_state);
                    let mut sid_bytes = [0u8; 8];
                    if let Err(err) = fill_random(&mut sid_bytes) {
                        self.fail_link(Some(&mut tcp), now_ms, &err.to_string(), events);
                        return;
                    }
                    let session = MtprotoSession::new(
                        result.auth_key,
                        i64::from_le_bytes(sid_bytes),
                        result.server_salt,
                        result.time_offset_secs,
                    );
                    self.backoff_attempt = 0;
                    events.push(DcEvent::Ready {
                        dc_id: self.config.dc_id,
                        auth_key: key_bytes,
                        server_salt: result.server_salt,
                        time_offset_secs: result.time_offset_secs,
                    });
                    self.signal();
                    self.state = LinkState::Active {
                        tcp,
                        codec,
                        session: Box::new(session),
                        tx_buf,
                        last_ping_ms: now_ms,
                        last_ack_ms: now_ms,
                        next_ping_id: 1,
                    };
                    return;
                }
                Err(err) => {
                    self.fail_link(Some(&mut tcp), now_ms, &err.to_string(), events);
                    return;
                }
            }
        }
        self.state = LinkState::Handshaking {
            tcp,
            codec,
            handshake,
            tx_buf,
            last_io_ms,
        };
    }

    fn tick_active(&mut self, mut p: ActiveParts, now_ms: u64, events: &mut Vec<DcEvent>) {
        if let Err(err) = flush_tx(&mut p.tcp, &mut p.tx_buf) {
            self.fail_link(Some(&mut p.tcp), now_ms, &err, events);
            return;
        }
        let mut read_buf = [0u8; READ_BUF_LEN];
        if let Err(err) = read_chunks(&mut p.tcp, &mut p.codec, &mut read_buf, self.wake.as_ref()) {
            self.fail_link(Some(&mut p.tcp), now_ms, &err, events);
            return;
        }

        let mut received_any = false;
        let mut auth_invalid = false;
        let now_secs = unix_time_secs();
        loop {
            let packet = match p.codec.next_packet() {
                Ok(Some(pkt)) => pkt,
                Ok(None) => break,
                Err(err) => {
                    let msg = err.to_string();
                    if msg.contains("-404") {
                        self.saved_auth = None;
                        events.push(DcEvent::AuthKeyInvalid {
                            dc_id: self.config.dc_id,
                        });
                    }
                    self.fail_link(Some(&mut p.tcp), now_ms, &msg, events);
                    return;
                }
            };
            received_any = true;
            match p.session.receive_packet(&packet, now_secs) {
                Ok(session_events) => {
                    for ev in session_events {
                        match ev {
                            SessionEvent::RpcResult { req_msg_id, body } => {
                                events.push(DcEvent::RpcResult { req_msg_id, body });
                            }
                            SessionEvent::RpcError { req_msg_id, error } => {
                                events.push(DcEvent::RpcError { req_msg_id, error });
                            }
                            SessionEvent::Update(bytes) => events.push(DcEvent::Update(bytes)),
                            SessionEvent::SaltUpdated(salt) => {
                                if let Some(ref mut auth) = self.saved_auth {
                                    auth.server_salt = salt;
                                }
                            }
                            SessionEvent::NewSession { server_salt, .. } => {
                                if let Some(ref mut auth) = self.saved_auth {
                                    auth.server_salt = server_salt;
                                }
                            }
                            SessionEvent::BadMsg {
                                resend_msg: Some(pkt),
                                ..
                            } => {
                                p.tx_buf.extend(p.codec.encode_packet(&pkt));
                            }
                            SessionEvent::AuthKeyInvalid => {
                                auth_invalid = true;
                            }
                            SessionEvent::NeedResend(msg_ids) => {
                                log::debug!(
                                    "server requested resend of {} message(s) on DC {}",
                                    msg_ids.len(),
                                    self.config.dc_id.as_i16(),
                                );
                            }
                            SessionEvent::Pong { .. }
                            | SessionEvent::BadMsg {
                                resend_msg: None, ..
                            } => {}
                        }
                    }
                }
                Err(err) => {
                    self.fail_link(Some(&mut p.tcp), now_ms, &err.to_string(), events);
                    return;
                }
            }
        }

        if auth_invalid {
            self.saved_auth = None;
            events.push(DcEvent::AuthKeyInvalid {
                dc_id: self.config.dc_id,
            });
            self.fail_link(
                Some(&mut p.tcp),
                now_ms,
                "authorization key invalid",
                events,
            );
            return;
        }

        if received_any || now_ms.saturating_sub(p.last_ack_ms) >= ACK_FLUSH_INTERVAL_MS {
            p.last_ack_ms = now_ms;
            let mut entropy = [0u8; PADDING_ENTROPY_LEN];
            if fill_random(&mut entropy).is_ok()
                && let Ok(Some(ack_pkt)) = p.session.build_acks(now_secs, &entropy)
            {
                p.tx_buf.extend(p.codec.encode_packet(&ack_pkt));
            }
        }

        if now_ms.saturating_sub(p.last_ping_ms) >= KEEPALIVE_INTERVAL_MS {
            p.last_ping_ms = now_ms;
            let ping_id = p.next_ping_id;
            p.next_ping_id = p.next_ping_id.wrapping_add(1);
            let mut entropy = [0u8; PADDING_ENTROPY_LEN];
            if fill_random(&mut entropy).is_ok()
                && let Ok((_id, ping_pkt)) =
                    p.session
                        .build_ping(ping_id, KEEPALIVE_DISCONNECT_SECS, now_secs, &entropy)
            {
                p.tx_buf.extend(p.codec.encode_packet(&ping_pkt));
            }
        }

        if let Err(err) = flush_tx(&mut p.tcp, &mut p.tx_buf) {
            self.fail_link(Some(&mut p.tcp), now_ms, &err, events);
            return;
        }

        self.state = LinkState::Active {
            tcp: p.tcp,
            codec: p.codec,
            session: p.session,
            tx_buf: p.tx_buf,
            last_ping_ms: p.last_ping_ms,
            last_ack_ms: p.last_ack_ms,
            next_ping_id: p.next_ping_id,
        };
    }

    fn fail_link(
        &mut self,
        tcp: Option<&mut TcpStreamHandle>,
        now_ms: u64,
        reason: &str,
        events: &mut Vec<DcEvent>,
    ) {
        if let Some(stream) = tcp {
            let _ = stream.shutdown();
        }
        events.push(DcEvent::Disconnected {
            dc_id: self.config.dc_id,
            reason: reason.to_owned(),
        });
        self.schedule_backoff(now_ms);
    }

    fn schedule_backoff(&mut self, now_ms: u64) {
        let shift = self.backoff_attempt.min(5);
        let delay = BASE_BACKOFF_MS
            .saturating_mul(1u64 << shift)
            .min(MAX_BACKOFF_MS);
        self.backoff_attempt = self.backoff_attempt.saturating_add(1);
        self.state = LinkState::Backoff {
            retry_at_ms: now_ms.saturating_add(delay),
        };
    }
}

struct ActiveParts {
    tcp: TcpStreamHandle,
    codec: Box<TransportCodec>,
    session: Box<MtprotoSession>,
    tx_buf: VecDeque<u8>,
    last_ping_ms: u64,
    last_ack_ms: u64,
    next_ping_id: i64,
}

fn flush_tx(tcp: &mut TcpStreamHandle, tx_buf: &mut VecDeque<u8>) -> Result<(), String> {
    while !tx_buf.is_empty() {
        let slice = tx_buf.make_contiguous();
        match tcp.try_write(slice) {
            Ok(0) => return Err("peer closed socket during write".to_owned()),
            Ok(written) => {
                tx_buf.drain(..written);
            }
            Err(SocketError::WouldBlock) => break,
            Err(err) => return Err(err.to_string()),
        }
    }
    match tcp.flush() {
        Ok(()) | Err(SocketError::WouldBlock) => Ok(()),
        Err(err) => Err(err.to_string()),
    }
}

fn read_chunks(
    tcp: &mut TcpStreamHandle,
    codec: &mut TransportCodec,
    buf: &mut [u8; READ_BUF_LEN],
    wake: Option<&Sender<()>>,
) -> Result<bool, String> {
    let mut read_any = false;
    for _ in 0..MAX_READS_PER_TICK {
        match tcp.try_read(buf) {
            Ok(0) => return Err("connection closed by peer".to_owned()),
            Ok(n) => {
                codec.feed_bytes(&buf[..n]);
                read_any = true;
            }
            Err(SocketError::WouldBlock) => return Ok(read_any),
            Err(err) => return Err(err.to_string()),
        }
    }
    // Edge-triggered sockets may stay readable across the bounded batch.
    if let Some(wake) = wake {
        let _ = wake.try_send(());
    }
    Ok(read_any)
}
