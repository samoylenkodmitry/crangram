//! Sans-I/O Telegram Secret Chat state machine, framing, and E2E encryption.

use core::fmt;
use std::collections::BTreeMap;

use crangram_crypto::{
    AuthKey, CryptoError, Direction, aes256_ige_decrypt_in_place, aes256_ige_encrypt_in_place,
    constant_time_eq, dh_compute_public, dh_compute_shared, format_hex_fingerprint, identicon_grid,
    mtproto2_decrypt, mtproto2_encrypt, secret_kdf_v1, secret_key_fingerprint,
    secret_key_visualization, secret_msg_key_v1, validate_dh_prime, validate_dh_public,
};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    secret::{
        enums::{
            DecryptedMessage, DecryptedMessageAction, DecryptedMessageMedia, MessageEntity,
            SendMessageAction,
        },
        types::{
            DecryptedMessageActionCommitKey, DecryptedMessageActionFlushHistory,
            DecryptedMessageActionNotifyLayer, DecryptedMessageActionSetMessageTtl,
            DecryptedMessageLayer, DecryptedMessageMediaEmpty, DecryptedMessageServiceV8,
            DecryptedMessageServiceV17, DecryptedMessageV8, DecryptedMessageV17,
            DecryptedMessageV45, DecryptedMessageV73,
        },
    },
};
use log::{debug, warn};
use zeroize::{Zeroize, Zeroizing};

use crate::{
    error::SecretError,
    rekey::{RekeyOutcome, RekeyState},
};

// Maximum number of missing incoming messages buffered while awaiting gap fill.
const MAX_OUT_OF_ORDER_GAP: i32 = 32;

struct BufferedIncoming {
    header: LayerHeader,
    message: DecryptedMessage,
}

enum IncomingSeqOrder {
    Duplicate,
    Expected,
    FutureGap { start_seq_no: i32, end_seq_no: i32 },
}

/// Default Secret Chat TL layer supported for outgoing messages.
pub const DEFAULT_SECRET_LAYER: i32 = 144;

/// Lowest legacy Secret Chat TL layer accepted when decoding incoming messages.
pub const MIN_SECRET_LAYER: i32 = 8;

/// First Secret Chat layer using MTProto 2.0 (SHA-256) key derivation.
pub const KDF_V2_MIN_LAYER: i32 = 46;

/// Maximum number of messages exchanged on one key before Telegram requires PFS rekeying.
pub const MAX_REKEY_MESSAGES: u32 = 100;

/// Maximum key age in seconds (7 days) before Telegram requires PFS rekeying.
pub const MAX_REKEY_AGE_SECS: i32 = 7 * 24 * 60 * 60;

const LAYER_V17: i32 = 17;
const LAYER_V45: i32 = 45;
const LAYER_V73: i32 = 73;
const RANDOM_BYTES_LEN: usize = 15;
const BLOCK_SIZE: usize = 16;
const MIN_MTPROTO_PADDING: usize = 12;
const MAX_MTPROTO_PADDING: usize = 1024;
const ENVELOPE_HEADER_LEN: usize = 8 + 16;
const MIN_ENVELOPE_LEN: usize = ENVELOPE_HEADER_LEN + BLOCK_SIZE;

/// Identifier of a Telegram `EncryptedChat`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SecretChatId(pub i32);

/// Diffie-Hellman group parameters `(p, g)` supplied by `messages.getDhConfig`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DhConfig<'a> {
    /// 2048-bit big-endian safe prime `p`.
    pub p: &'a [u8],
    /// Primitive root generator `g`.
    pub g: u32,
}

/// Role of the local client in a Secret Chat handshake and sequence-number parity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SecretChatRole {
    /// Client that initiated `messages.requestEncryption` (odd outgoing, even incoming seqnos).
    Originator,
    /// Client that accepted via `messages.acceptEncryption` (even outgoing, odd incoming seqnos).
    Participant,
}

impl SecretChatRole {
    const fn out_parity(self) -> i32 {
        match self {
            Self::Originator => 1,
            Self::Participant => 0,
        }
    }

    const fn in_parity(self) -> i32 {
        match self {
            Self::Originator => 0,
            Self::Participant => 1,
        }
    }

    const fn encrypt_dir(self) -> Direction {
        match self {
            Self::Originator => Direction::ClientToServer,
            Self::Participant => Direction::ServerToClient,
        }
    }

    const fn decrypt_dir(self) -> Direction {
        match self {
            Self::Originator => Direction::ServerToClient,
            Self::Participant => Direction::ClientToServer,
        }
    }
}

/// Lifecycle state of a Telegram Secret Chat.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SecretChatState {
    /// Waiting to fetch Diffie-Hellman parameters before generating `g_a`.
    WaitingDhConfig,
    /// Peer initiated a chat request waiting for local acceptance.
    Requested,
    /// Local originator sent `g_a` and is waiting for peer's `g_b`.
    WaitingAccept,
    /// Shared secret key is established and encrypted messaging is active.
    Active,
    /// Chat has been discarded and all secret key material zeroized.
    Discarded,
}

/// Application-level message payload exchanged inside a Secret Chat.
#[derive(Debug, Clone, PartialEq)]
pub struct SecretMessage {
    /// Client-generated 64-bit random message identifier.
    pub random_id: i64,
    /// Self-destruct timer in seconds (`0` disables auto-deletion).
    pub ttl: i32,
    /// Message text body (empty for captionless media messages).
    pub text: String,
    /// Optional encrypted or external media attachment.
    pub media: Option<DecryptedMessageMedia>,
    /// Optional formatting entities (Layer 45+).
    pub entities: Option<Vec<MessageEntity>>,
    /// Optional `random_id` of the replied-to message (Layer 45+).
    pub reply_to_random_id: Option<i64>,
    /// Optional album grouping identifier (Layer 73+).
    pub grouped_id: Option<i64>,
    /// Send silently without triggering notification sound (Layer 73+).
    pub silent: bool,
    /// Suppress webpage link preview generation (Layer 73+).
    pub no_webpage: bool,
}

/// Event decoded from an incoming encrypted Secret Chat payload.
#[derive(Debug, Clone, PartialEq)]
pub enum IncomingSecretEvent {
    /// A regular text or media message.
    Message(SecretMessage),
    /// A service action requiring caller handling (for example `RequestKey` needing fresh entropy).
    Action(DecryptedMessageAction),
    /// Peer requested retransmission of messages in `[start_seq_no, end_seq_no]`.
    ResendRequested {
        /// First requested sequence number.
        start_seq_no: i32,
        /// Last requested sequence number.
        end_seq_no: i32,
    },
    /// Local receiver detected an incoming sequence gap and buffered a later message.
    GapDetected {
        /// First missing incoming sequence number (inclusive).
        start_seq_no: i32,
        /// Last missing incoming sequence number (inclusive).
        end_seq_no: i32,
    },
    /// Peer advertised support for the given Secret Chat TL layer.
    PeerLayerUpdated(i32),
    /// PFS rekeying state machine produced an outcome or outgoing service action.
    RekeyEvent(RekeyOutcome),
    /// Peer changed the chat self-destruct timer in seconds.
    TtlChanged(i32),
    /// Peer read the messages identified by these `random_id` values.
    ReadMessages(Vec<i64>),
    /// Peer deleted the messages identified by these `random_id` values.
    DeleteMessages(Vec<i64>),
    /// Peer took a screenshot covering these `random_id` values.
    Screenshot(Vec<i64>),
    /// Peer requested clearing chat history.
    FlushHistory,
    /// Peer reported a typing or upload activity indicator.
    Typing(SendMessageAction),
}

/// Snapshot of persisted Secret Chat fields consumed and produced by `store`.
pub(crate) struct ChatRecord {
    pub(crate) id: SecretChatId,
    pub(crate) access_hash: i64,
    pub(crate) peer_user_id: i64,
    pub(crate) role: SecretChatRole,
    pub(crate) state: SecretChatState,
    pub(crate) layer: i32,
    pub(crate) peer_layer: i32,
    pub(crate) in_count: i32,
    pub(crate) out_count: i32,
    pub(crate) ttl_seconds: i32,
    pub(crate) messages_since_rekey: u32,
    pub(crate) key_created_at: i32,
    pub(crate) awaiting_local_commit: bool,
    pub(crate) dh_g: u32,
    pub(crate) dh_p: Vec<u8>,
    pub(crate) g_a: Option<Vec<u8>>,
    pub(crate) private_a: Option<Zeroizing<[u8; 256]>>,
    pub(crate) auth_key: Option<AuthKey>,
    pub(crate) previous_key: Option<AuthKey>,
    pub(crate) rekey: RekeyState,
}

/// Sans-I/O Telegram Secret Chat session managing DH state, framing, layers, and PFS rekeying.
pub struct SecretChat {
    id: SecretChatId,
    access_hash: i64,
    peer_user_id: i64,
    role: SecretChatRole,
    state: SecretChatState,
    layer: i32,
    peer_layer: i32,
    in_count: i32,
    out_count: i32,
    ttl_seconds: i32,
    messages_since_rekey: u32,
    key_created_at: i32,
    awaiting_local_commit: bool,
    pending_commit_at: Option<i32>,
    dh_g: u32,
    dh_p: Vec<u8>,
    g_a: Option<Vec<u8>>,
    private_a: Option<Zeroizing<[u8; 256]>>,
    auth_key: Option<AuthKey>,
    key_fingerprint: Option<i64>,
    previous_key: Option<AuthKey>,
    previous_fingerprint: Option<i64>,
    rekey: RekeyState,
    pending_in: BTreeMap<i32, BufferedIncoming>,
}

impl fmt::Debug for SecretChat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SecretChat")
            .field("id", &self.id)
            .field("peer_user_id", &self.peer_user_id)
            .field("role", &self.role)
            .field("state", &self.state)
            .field("layer", &self.layer)
            .field("peer_layer", &self.peer_layer)
            .field("in_seq_no", &self.in_seq_no())
            .field("out_seq_no", &self.out_seq_no())
            .field("ttl_seconds", &self.ttl_seconds)
            .field("messages_since_rekey", &self.messages_since_rekey)
            .field("key_fingerprint", &self.key_fingerprint)
            .field("rekey", &self.rekey)
            .finish_non_exhaustive()
    }
}

impl SecretChat {
    /// Starts an outgoing Secret Chat handshake and returns `(chat, g_a)`.
    pub fn new_outgoing(
        chat_id: SecretChatId,
        access_hash: i64,
        peer_user_id: i64,
        dh: DhConfig<'_>,
        private_a: &[u8; 256],
        now_unix_secs: i32,
    ) -> Result<(Self, Vec<u8>), SecretError> {
        validate_dh_prime(dh.p, dh.g).map_err(SecretError::Crypto)?;
        let g_a = dh_compute_public(dh.g, private_a, dh.p)
            .map_err(SecretError::Crypto)?
            .to_vec();
        let chat = Self {
            id: chat_id,
            access_hash,
            peer_user_id,
            role: SecretChatRole::Originator,
            state: SecretChatState::WaitingAccept,
            layer: DEFAULT_SECRET_LAYER,
            peer_layer: DEFAULT_SECRET_LAYER,
            in_count: 0,
            out_count: 0,
            ttl_seconds: 0,
            messages_since_rekey: 0,
            key_created_at: now_unix_secs,
            awaiting_local_commit: false,
            pending_commit_at: None,
            dh_g: dh.g,
            dh_p: dh.p.to_vec(),
            g_a: Some(g_a.clone()),
            private_a: Some(Zeroizing::new(*private_a)),
            auth_key: None,
            key_fingerprint: None,
            previous_key: None,
            previous_fingerprint: None,
            rekey: RekeyState::Idle,
            pending_in: BTreeMap::new(),
        };
        Ok((chat, g_a))
    }

    /// Accepts an incoming Secret Chat request and returns `(chat, g_b, key_fingerprint)`.
    pub fn accept_incoming(
        chat_id: SecretChatId,
        access_hash: i64,
        peer_user_id: i64,
        dh: DhConfig<'_>,
        peer_g_a: &[u8],
        private_b: &[u8; 256],
        now_unix_secs: i32,
    ) -> Result<(Self, Vec<u8>, i64), SecretError> {
        validate_dh_prime(dh.p, dh.g).map_err(SecretError::Crypto)?;
        validate_dh_public(peer_g_a, dh.p).map_err(SecretError::Crypto)?;
        let g_b = dh_compute_public(dh.g, private_b, dh.p)
            .map_err(SecretError::Crypto)?
            .to_vec();
        let auth_key = dh_compute_shared(peer_g_a, private_b, dh.p).map_err(SecretError::Crypto)?;
        let fingerprint = secret_key_fingerprint(auth_key.as_bytes());
        let chat = Self {
            id: chat_id,
            access_hash,
            peer_user_id,
            role: SecretChatRole::Participant,
            state: SecretChatState::Active,
            layer: DEFAULT_SECRET_LAYER,
            peer_layer: DEFAULT_SECRET_LAYER,
            in_count: 0,
            out_count: 0,
            ttl_seconds: 0,
            messages_since_rekey: 0,
            key_created_at: now_unix_secs,
            awaiting_local_commit: false,
            pending_commit_at: None,
            dh_g: dh.g,
            dh_p: dh.p.to_vec(),
            g_a: Some(peer_g_a.to_vec()),
            private_a: None,
            auth_key: Some(auth_key),
            key_fingerprint: Some(fingerprint),
            previous_key: None,
            previous_fingerprint: None,
            rekey: RekeyState::Idle,
            pending_in: BTreeMap::new(),
        };
        Ok((chat, g_b, fingerprint))
    }

    /// Completes an outgoing Secret Chat handshake after receiving the peer's `g_b` and fingerprint.
    pub fn complete_outgoing(
        &mut self,
        peer_g_b: &[u8],
        expected_fingerprint: i64,
        now_unix_secs: i32,
    ) -> Result<(), SecretError> {
        match self.state {
            SecretChatState::Discarded => return Err(SecretError::ChatDiscarded),
            SecretChatState::Requested | SecretChatState::WaitingAccept => {}
            _ => {
                return Err(SecretError::InvalidState(
                    "secret chat is not awaiting peer g_b",
                ));
            }
        }
        let Some(ref private_a) = self.private_a else {
            return Err(SecretError::InvalidState("missing ephemeral DH exponent"));
        };
        let auth_key =
            dh_compute_shared(peer_g_b, private_a, &self.dh_p).map_err(SecretError::Crypto)?;
        let fingerprint = secret_key_fingerprint(auth_key.as_bytes());
        if fingerprint != expected_fingerprint {
            warn!(
                "secret chat {}: key fingerprint mismatch during handshake",
                self.id.0
            );
            return Err(SecretError::KeyFingerprintMismatch);
        }
        // `g_a` remains the originator's public value so both sides compute identical identicons.
        self.private_a = None;
        self.auth_key = Some(auth_key);
        self.key_fingerprint = Some(fingerprint);
        self.state = SecretChatState::Active;
        self.key_created_at = now_unix_secs;
        self.messages_since_rekey = 0;
        Ok(())
    }

    /// Encrypts a user message wrapped in the negotiated layer and KDF version.
    ///
    /// Supply at least 42 bytes of cryptographically secure random `entropy`
    /// (15 bytes for `random_bytes` plus 12..=1024 bytes of MTProto padding).
    pub fn encrypt_message(
        &mut self,
        msg: SecretMessage,
        entropy: &[u8],
        _now_unix_secs: i32,
    ) -> Result<Vec<u8>, SecretError> {
        self.ensure_active()?;
        let (random_bytes, pad_entropy) = split_entropy(entropy)?;
        let effective_layer = self.effective_layer();
        let tl_msg = build_decrypted_message(effective_layer, msg, random_bytes);
        self.encrypt_inner(tl_msg, effective_layer, random_bytes, pad_entropy)
    }

    /// Encrypts a Secret Chat service action.
    ///
    /// When sending the initiator's `CommitKey`, the action is encrypted with the
    /// previous key before promoting the newly negotiated key to active.
    /// Callers that need to wait for RPC confirmation before rotating should use
    /// [`Self::encrypt_commit_key`], [`Self::confirm_rekey_commit`], and
    /// [`Self::abort_rekey_commit`].
    pub fn encrypt_action(
        &mut self,
        action: DecryptedMessageAction,
        random_id: i64,
        entropy: &[u8],
        now_unix_secs: i32,
    ) -> Result<Vec<u8>, SecretError> {
        self.ensure_active()?;
        let pending_commit = match &action {
            DecryptedMessageAction::CommitKey(commit) => {
                if !self.matches_pending_commit(commit.exchange_id, commit.key_fingerprint) {
                    return Err(SecretError::RekeyConflict);
                }
                Some((commit.exchange_id, commit.key_fingerprint))
            }
            _ => None,
        };
        let abort_id = match &action {
            DecryptedMessageAction::AbortKey(abort) => Some(abort.exchange_id),
            _ => None,
        };
        let encrypted = self.encrypt_service_action(action, random_id, entropy)?;
        if let Some((exchange_id, key_fingerprint)) = pending_commit {
            self.promote_after_local_commit(exchange_id, key_fingerprint, now_unix_secs)?;
        } else if let Some(exchange_id) = abort_id
            && self.rekey.exchange_id() == Some(exchange_id)
        {
            self.clear_pending_rekey();
        }
        Ok(encrypted)
    }

    /// Encrypts `decryptedMessageActionCommitKey` under the current active key
    /// without promoting the staged key until [`Self::confirm_rekey_commit`] is called.
    pub fn encrypt_commit_key(
        &mut self,
        exchange_id: i64,
        key_fingerprint: i64,
        random_id: i64,
        entropy: &[u8],
        now_unix_secs: i32,
    ) -> Result<Vec<u8>, SecretError> {
        self.ensure_active()?;
        if !self.matches_pending_commit(exchange_id, key_fingerprint) {
            return Err(SecretError::RekeyConflict);
        }
        let action = DecryptedMessageAction::CommitKey(DecryptedMessageActionCommitKey {
            exchange_id,
            key_fingerprint,
        });
        let encrypted = self.encrypt_service_action(action, random_id, entropy)?;
        self.pending_commit_at = Some(now_unix_secs);
        Ok(encrypted)
    }

    /// Promotes the staged `RekeyState::Accepted` key after `CommitKey` RPC succeeds.
    ///
    /// Retains `previous_key` until the first valid packet encrypted under the new key arrives,
    /// resets `messages_since_rekey` to zero, and returns the new key fingerprint.
    pub fn confirm_rekey_commit(&mut self) -> Option<i64> {
        if !matches!(self.state, SecretChatState::Active) || !self.awaiting_local_commit {
            return None;
        }
        let (exchange_id, key_fingerprint) = match self.rekey {
            RekeyState::Accepted {
                exchange_id,
                fingerprint,
                ..
            } => (exchange_id, fingerprint),
            RekeyState::Idle | RekeyState::Requested { .. } => return None,
        };
        let now_unix_secs = self.pending_commit_at.take().unwrap_or(self.key_created_at);
        self.promote_after_local_commit(exchange_id, key_fingerprint, now_unix_secs)
            .ok()?;
        Some(key_fingerprint)
    }

    /// Clears a failed `CommitKey` attempt cleanly without losing the current active key.
    pub fn abort_rekey_commit(&mut self) {
        self.pending_commit_at = None;
        if self.awaiting_local_commit {
            self.rekey.reset();
            self.awaiting_local_commit = false;
        }
    }

    /// Encrypts a `decryptedMessageActionNotifyLayer` advertising [`Self::layer`].
    pub fn encrypt_notify_layer(
        &mut self,
        random_id: i64,
        entropy: &[u8],
        now_unix_secs: i32,
    ) -> Result<Vec<u8>, SecretError> {
        let action = DecryptedMessageAction::NotifyLayer(DecryptedMessageActionNotifyLayer {
            layer: self.layer,
        });
        self.encrypt_action(action, random_id, entropy, now_unix_secs)
    }

    /// Updates the local self-destruct timer and encrypts `decryptedMessageActionSetMessageTTL`.
    pub fn encrypt_set_ttl(
        &mut self,
        ttl_seconds: i32,
        random_id: i64,
        entropy: &[u8],
        now_unix_secs: i32,
    ) -> Result<Vec<u8>, SecretError> {
        if ttl_seconds < 0 {
            return Err(SecretError::InvalidState("TTL must be non-negative"));
        }
        let action = DecryptedMessageAction::SetMessageTtl(DecryptedMessageActionSetMessageTtl {
            ttl_seconds,
        });
        let encrypted = self.encrypt_action(action, random_id, entropy, now_unix_secs)?;
        self.ttl_seconds = ttl_seconds;
        Ok(encrypted)
    }

    /// Encrypts a `decryptedMessageActionFlushHistory` requesting history wipe on the peer.
    pub fn encrypt_flush_history(
        &mut self,
        random_id: i64,
        entropy: &[u8],
        now_unix_secs: i32,
    ) -> Result<Vec<u8>, SecretError> {
        let action = DecryptedMessageAction::FlushHistory(DecryptedMessageActionFlushHistory);
        self.encrypt_action(action, random_id, entropy, now_unix_secs)
    }

    /// Decrypts an incoming Secret Chat payload, validates fingerprints and seqnos,
    /// and advances PFS rekeying state transparently.
    pub fn decrypt_payload(
        &mut self,
        encrypted: &[u8],
        now_unix_secs: i32,
    ) -> Result<Vec<IncomingSecretEvent>, SecretError> {
        self.ensure_active()?;
        if encrypted.len() < MIN_ENVELOPE_LEN
            || !(encrypted.len() - ENVELOPE_HEADER_LEN).is_multiple_of(BLOCK_SIZE)
        {
            return Err(SecretError::Crypto(CryptoError::InvalidLength));
        }

        let fp_bytes = &encrypted[..8];
        let mut msg_key = [0u8; 16];
        msg_key.copy_from_slice(&encrypted[8..24]);
        let ciphertext = &encrypted[24..];

        let use_current = self
            .key_fingerprint
            .is_some_and(|fp| constant_time_eq(fp_bytes, &fp.to_le_bytes()));
        let use_previous = !use_current
            && self
                .previous_fingerprint
                .is_some_and(|fp| constant_time_eq(fp_bytes, &fp.to_le_bytes()));
        if !use_current && !use_previous {
            return Err(SecretError::KeyFingerprintMismatch);
        }

        let active_key = if use_current {
            self.auth_key.as_ref()
        } else {
            self.previous_key.as_ref()
        };
        let Some(key) = active_key else {
            return Err(SecretError::InvalidState("missing secret chat key"));
        };

        let mut plaintext = decrypt_with_fallback(
            key.as_bytes(),
            self.role.decrypt_dir(),
            &msg_key,
            ciphertext,
        )?;
        let decoded = self.decode_plaintext(&plaintext);
        plaintext.zeroize();
        let (layer_opt, message) = decoded?;

        let mut events = Vec::with_capacity(2);
        if let Some(header) = layer_opt {
            match self.classify_incoming_seqno(header.in_seq_no, header.out_seq_no)? {
                IncomingSeqOrder::Duplicate => return Ok(Vec::new()),
                IncomingSeqOrder::FutureGap {
                    start_seq_no,
                    end_seq_no,
                } => {
                    if self.pending_in.len() < MAX_OUT_OF_ORDER_GAP as usize {
                        self.pending_in
                            .entry(header.out_seq_no)
                            .or_insert(BufferedIncoming { header, message });
                    }
                    events.push(IncomingSecretEvent::GapDetected {
                        start_seq_no,
                        end_seq_no,
                    });
                    return Ok(events);
                }
                IncomingSeqOrder::Expected => {
                    self.accept_decrypted_message(
                        Some(header),
                        message,
                        use_current,
                        now_unix_secs,
                        &mut events,
                    );
                    while let Some(buffered) = self.pending_in.remove(&self.in_seq_no()) {
                        self.accept_decrypted_message(
                            Some(buffered.header),
                            buffered.message,
                            use_current,
                            now_unix_secs,
                            &mut events,
                        );
                    }
                }
            }
        } else {
            self.accept_decrypted_message(None, message, use_current, now_unix_secs, &mut events);
        }
        Ok(events)
    }

    fn accept_decrypted_message(
        &mut self,
        layer_opt: Option<LayerHeader>,
        message: DecryptedMessage,
        use_current: bool,
        now_unix_secs: i32,
        events: &mut Vec<IncomingSecretEvent>,
    ) {
        self.in_count = self.in_count.saturating_add(1);
        self.messages_since_rekey = self.messages_since_rekey.saturating_add(1);
        if use_current && self.previous_key.is_some() {
            self.previous_key = None;
            self.previous_fingerprint = None;
        }
        if let Some(header) = layer_opt {
            self.record_peer_layer(header.layer, &message, events);
        } else if matches!(
            message,
            DecryptedMessage::V8(_) | DecryptedMessage::ServiceV8(_)
        ) && self.peer_layer > MIN_SECRET_LAYER
        {
            self.peer_layer = MIN_SECRET_LAYER;
            events.push(IncomingSecretEvent::PeerLayerUpdated(MIN_SECRET_LAYER));
        }
        self.dispatch_message(message, now_unix_secs, events);
    }

    /// Initiates a PFS key rotation and returns the `requestKey` action to encrypt and send.
    pub fn start_rekey(
        &mut self,
        exchange_id: i64,
        private_a: &[u8; 256],
    ) -> Result<DecryptedMessageAction, SecretError> {
        self.ensure_active()?;
        self.rekey
            .start_request(exchange_id, &self.dh_p, self.dh_g, private_a)
    }

    /// Accepts an incoming `requestKey` action using fresh responder entropy `private_b`.
    pub fn accept_rekey(
        &mut self,
        exchange_id: i64,
        peer_g_a: &[u8],
        private_b: &[u8; 256],
    ) -> Result<RekeyOutcome, SecretError> {
        self.ensure_active()?;
        self.rekey
            .accept_request(exchange_id, peer_g_a, &self.dh_p, self.dh_g, private_b)
    }

    /// Returns `true` when the chat is active, idle in rekeying, and meets Telegram's PFS rotation threshold.
    #[must_use]
    pub const fn needs_rekey(&self, now_unix_secs: i32) -> bool {
        if !matches!(self.state, SecretChatState::Active) || !matches!(self.rekey, RekeyState::Idle)
        {
            return false;
        }
        self.messages_since_rekey >= MAX_REKEY_MESSAGES
            || now_unix_secs.saturating_sub(self.key_created_at) >= MAX_REKEY_AGE_SECS
    }

    /// Returns the 12x12 Telegram key visualization grid with color indices in `0..=3`.
    #[must_use]
    pub fn identicon_grid(&self) -> Option<[[u8; 12]; 12]> {
        let key = self.auth_key.as_ref()?;
        let g_a = self.g_a.as_deref()?;
        Some(identicon_grid(key.as_bytes(), g_a))
    }

    /// Returns the 36-byte key visualization formatted as space-separated 2-byte hex groups.
    #[must_use]
    pub fn hex_fingerprint(&self) -> Option<String> {
        let key = self.auth_key.as_ref()?;
        let g_a = self.g_a.as_deref()?;
        let visualization = secret_key_visualization(key.as_bytes(), g_a);
        Some(format_hex_fingerprint(&visualization))
    }

    /// Returns the active 64-bit shared key fingerprint.
    #[must_use]
    pub const fn key_fingerprint(&self) -> Option<i64> {
        self.key_fingerprint
    }

    /// Discards the chat and immediately zeroizes all stored secret key material.
    pub fn discard(&mut self) {
        self.state = SecretChatState::Discarded;
        self.auth_key = None;
        self.key_fingerprint = None;
        self.previous_key = None;
        self.previous_fingerprint = None;
        self.private_a = None;
        self.pending_in.clear();
        self.clear_pending_rekey();
        if let Some(mut g_a) = self.g_a.take() {
            g_a.zeroize();
        }
        self.dh_p.zeroize();
        debug!("secret chat {}: discarded and zeroized", self.id.0);
    }

    /// Returns the chat identifier.
    #[must_use]
    pub const fn id(&self) -> SecretChatId {
        self.id
    }

    /// Returns the server-assigned chat `access_hash`.
    #[must_use]
    pub const fn access_hash(&self) -> i64 {
        self.access_hash
    }

    /// Returns the remote peer's Telegram user ID.
    #[must_use]
    pub const fn peer_user_id(&self) -> i64 {
        self.peer_user_id
    }

    /// Returns the local client's role in the handshake.
    #[must_use]
    pub const fn role(&self) -> SecretChatRole {
        self.role
    }

    /// Returns the current lifecycle state.
    #[must_use]
    pub const fn state(&self) -> SecretChatState {
        self.state
    }

    /// Returns the local supported Secret Chat layer.
    #[must_use]
    pub const fn layer(&self) -> i32 {
        self.layer
    }

    /// Returns the peer's latest known Secret Chat layer.
    #[must_use]
    pub const fn peer_layer(&self) -> i32 {
        self.peer_layer
    }

    /// Returns the active self-destruct timer in seconds (`0` means disabled).
    #[must_use]
    pub const fn ttl_seconds(&self) -> i32 {
        self.ttl_seconds
    }

    /// Returns the next expected incoming `out_seq_no` with role parity applied.
    #[must_use]
    pub const fn in_seq_no(&self) -> i32 {
        self.in_count
            .saturating_mul(2)
            .saturating_add(self.role.in_parity())
    }

    /// Returns the next outgoing `out_seq_no` with role parity applied.
    #[must_use]
    pub const fn out_seq_no(&self) -> i32 {
        self.out_count
            .saturating_mul(2)
            .saturating_add(self.role.out_parity())
    }

    /// Returns the number of messages encrypted or decrypted on the current key.
    #[must_use]
    pub const fn messages_since_rekey(&self) -> u32 {
        self.messages_since_rekey
    }

    /// Returns the Unix timestamp in seconds when the active key was established.
    #[must_use]
    pub const fn key_created_at(&self) -> i32 {
        self.key_created_at
    }

    /// Borrows the PFS rekeying state machine.
    #[must_use]
    pub const fn rekey_state(&self) -> &RekeyState {
        &self.rekey
    }

    /// Borrows the originator's public `g_a` bytes used for key verification.
    #[must_use]
    pub fn g_a(&self) -> Option<&[u8]> {
        self.g_a.as_deref()
    }

    pub(crate) fn as_record_fields(&self) -> RecordRef<'_> {
        RecordRef {
            id: self.id,
            access_hash: self.access_hash,
            peer_user_id: self.peer_user_id,
            role: self.role,
            state: self.state,
            layer: self.layer,
            peer_layer: self.peer_layer,
            in_count: self.in_count,
            out_count: self.out_count,
            ttl_seconds: self.ttl_seconds,
            messages_since_rekey: self.messages_since_rekey,
            key_created_at: self.key_created_at,
            awaiting_local_commit: self.awaiting_local_commit,
            dh_g: self.dh_g,
            dh_p: &self.dh_p,
            g_a: self.g_a.as_deref(),
            private_a: self.private_a.as_deref(),
            auth_key: self.auth_key.as_ref(),
            previous_key: self.previous_key.as_ref(),
            rekey: &self.rekey,
        }
    }

    pub(crate) fn from_record(record: ChatRecord) -> Self {
        let key_fingerprint = record
            .auth_key
            .as_ref()
            .map(|key| secret_key_fingerprint(key.as_bytes()));
        let previous_fingerprint = record
            .previous_key
            .as_ref()
            .map(|key| secret_key_fingerprint(key.as_bytes()));
        Self {
            id: record.id,
            access_hash: record.access_hash,
            peer_user_id: record.peer_user_id,
            role: record.role,
            state: record.state,
            layer: record.layer,
            peer_layer: record.peer_layer,
            in_count: record.in_count,
            out_count: record.out_count,
            ttl_seconds: record.ttl_seconds,
            messages_since_rekey: record.messages_since_rekey,
            key_created_at: record.key_created_at,
            awaiting_local_commit: record.awaiting_local_commit,
            pending_commit_at: None,
            dh_g: record.dh_g,
            dh_p: record.dh_p,
            g_a: record.g_a,
            private_a: record.private_a,
            auth_key: record.auth_key,
            key_fingerprint,
            previous_key: record.previous_key,
            previous_fingerprint,
            rekey: record.rekey,
            pending_in: BTreeMap::new(),
        }
    }

    const fn ensure_active(&self) -> Result<(), SecretError> {
        match self.state {
            SecretChatState::Active => Ok(()),
            SecretChatState::Discarded => Err(SecretError::ChatDiscarded),
            _ => Err(SecretError::InvalidState("secret chat is not active")),
        }
    }

    fn effective_layer(&self) -> i32 {
        self.layer.min(self.peer_layer).max(MIN_SECRET_LAYER)
    }

    fn encrypt_inner(
        &mut self,
        tl_msg: DecryptedMessage,
        effective_layer: i32,
        random_bytes: &[u8],
        pad_entropy: &[u8],
    ) -> Result<Vec<u8>, SecretError> {
        let Some(ref auth_key) = self.auth_key else {
            return Err(SecretError::InvalidState("missing secret chat key"));
        };
        let Some(fingerprint) = self.key_fingerprint else {
            return Err(SecretError::InvalidState("missing key fingerprint"));
        };

        let mut tl_bytes = if effective_layer >= LAYER_V17 {
            DecryptedMessageLayer {
                random_bytes: random_bytes.to_vec(),
                layer: self.layer,
                in_seq_no: self.in_seq_no(),
                out_seq_no: self.out_seq_no(),
                message: tl_msg,
            }
            .to_bytes()
        } else {
            tl_msg.to_bytes()
        };

        let tl_len = u32::try_from(tl_bytes.len())
            .map_err(|_| SecretError::SerializationError("TL payload exceeds u32 limit"))?;
        let mut body = Vec::with_capacity(4 + tl_bytes.len());
        body.extend_from_slice(&tl_len.to_le_bytes());
        body.extend_from_slice(&tl_bytes);
        tl_bytes.zeroize();

        let enc_result = if effective_layer >= KDF_V2_MIN_LAYER {
            mtproto2_encrypt(
                auth_key.as_bytes(),
                self.role.encrypt_dir(),
                &body,
                pad_entropy,
            )
        } else {
            encrypt_v1(auth_key.as_bytes(), &body, pad_entropy)
        };
        body.zeroize();
        let (msg_key, ciphertext) = enc_result.map_err(SecretError::Crypto)?;

        self.out_count = self
            .out_count
            .checked_add(1)
            .ok_or(SecretError::InvalidState("outgoing seqno overflow"))?;
        self.messages_since_rekey = self.messages_since_rekey.saturating_add(1);

        let mut envelope = Vec::with_capacity(ENVELOPE_HEADER_LEN + ciphertext.len());
        envelope.extend_from_slice(&fingerprint.to_le_bytes());
        envelope.extend_from_slice(&msg_key);
        envelope.extend_from_slice(&ciphertext);
        Ok(envelope)
    }

    fn matches_pending_commit(&self, exchange_id: i64, key_fingerprint: i64) -> bool {
        self.awaiting_local_commit
            && matches!(
                self.rekey,
                RekeyState::Accepted {
                    exchange_id: cur_id,
                    fingerprint,
                    ..
                } if cur_id == exchange_id && fingerprint == key_fingerprint
            )
    }

    fn clear_pending_rekey(&mut self) {
        self.rekey.reset();
        self.awaiting_local_commit = false;
        self.pending_commit_at = None;
    }

    fn encrypt_service_action(
        &mut self,
        action: DecryptedMessageAction,
        random_id: i64,
        entropy: &[u8],
    ) -> Result<Vec<u8>, SecretError> {
        let (random_bytes, pad_entropy) = split_entropy(entropy)?;
        let effective_layer = self.effective_layer();
        let tl_msg = if effective_layer >= LAYER_V17 {
            DecryptedMessage::ServiceV17(DecryptedMessageServiceV17 { random_id, action })
        } else {
            DecryptedMessage::ServiceV8(DecryptedMessageServiceV8 {
                random_id,
                random_bytes: random_bytes.to_vec(),
                action,
            })
        };
        self.encrypt_inner(tl_msg, effective_layer, random_bytes, pad_entropy)
    }

    fn promote_after_local_commit(
        &mut self,
        exchange_id: i64,
        key_fingerprint: i64,
        now_unix_secs: i32,
    ) -> Result<(), SecretError> {
        let Some((new_key, new_fp)) = self.rekey.take_accepted(exchange_id, key_fingerprint) else {
            return Err(SecretError::RekeyConflict);
        };
        self.previous_key = self.auth_key.take();
        self.previous_fingerprint = self.key_fingerprint.take();
        self.auth_key = Some(new_key);
        self.key_fingerprint = Some(new_fp);
        self.awaiting_local_commit = false;
        self.pending_commit_at = None;
        self.messages_since_rekey = 0;
        self.key_created_at = now_unix_secs;
        debug!("secret chat {}: key rotated via local commit", self.id.0);
        Ok(())
    }

    fn decode_plaintext(
        &self,
        plaintext: &[u8],
    ) -> Result<(Option<LayerHeader>, DecryptedMessage), SecretError> {
        if plaintext.len() < 4 {
            return Err(SecretError::Crypto(CryptoError::InvalidLength));
        }
        let payload_len =
            u32::from_le_bytes([plaintext[0], plaintext[1], plaintext[2], plaintext[3]]) as usize;
        let payload_end = 4usize
            .checked_add(payload_len)
            .ok_or(SecretError::Crypto(CryptoError::InvalidLength))?;
        if payload_end > plaintext.len() || payload_len < 4 || !payload_len.is_multiple_of(4) {
            return Err(SecretError::Crypto(CryptoError::InvalidLength));
        }
        let payload = &plaintext[4..payload_end];
        let ctor = u32::from_le_bytes([payload[0], payload[1], payload[2], payload[3]]);
        if ctor == DecryptedMessageLayer::CONSTRUCTOR_ID {
            let msg_layer = DecryptedMessageLayer::from_bytes(payload)?;
            let header = LayerHeader {
                layer: msg_layer.layer,
                in_seq_no: msg_layer.in_seq_no,
                out_seq_no: msg_layer.out_seq_no,
            };
            Ok((Some(header), msg_layer.message))
        } else {
            let message = DecryptedMessage::from_bytes(payload)?;
            Ok((None, message))
        }
    }

    fn classify_incoming_seqno(
        &self,
        msg_in_seq: i32,
        msg_out_seq: i32,
    ) -> Result<IncomingSeqOrder, SecretError> {
        let expected_out = self.in_seq_no();
        if (msg_out_seq & 1) != self.role.in_parity() || msg_out_seq < 0 {
            return Err(SecretError::SeqNoViolation {
                expected: expected_out,
                got: msg_out_seq,
            });
        }
        let max_ack = self.out_seq_no();
        if (msg_in_seq & 1) != self.role.out_parity() || msg_in_seq < 0 || msg_in_seq > max_ack {
            return Err(SecretError::SeqNoViolation {
                expected: max_ack,
                got: msg_in_seq,
            });
        }
        if msg_out_seq < expected_out {
            return Ok(IncomingSeqOrder::Duplicate);
        }
        if msg_out_seq > expected_out {
            let gap_steps = (msg_out_seq - expected_out) / 2;
            if gap_steps > MAX_OUT_OF_ORDER_GAP {
                return Err(SecretError::SeqNoViolation {
                    expected: expected_out,
                    got: msg_out_seq,
                });
            }
            return Ok(IncomingSeqOrder::FutureGap {
                start_seq_no: expected_out,
                end_seq_no: msg_out_seq - 2,
            });
        }
        Ok(IncomingSeqOrder::Expected)
    }

    fn record_peer_layer(
        &mut self,
        layer: i32,
        message: &DecryptedMessage,
        events: &mut Vec<IncomingSecretEvent>,
    ) {
        if layer < MIN_SECRET_LAYER || layer == self.peer_layer {
            return;
        }
        self.peer_layer = layer;
        let is_same_notify = matches!(
            message,
            DecryptedMessage::ServiceV17(DecryptedMessageServiceV17 {
                action: DecryptedMessageAction::NotifyLayer(n),
                ..
            }) | DecryptedMessage::ServiceV8(DecryptedMessageServiceV8 {
                action: DecryptedMessageAction::NotifyLayer(n),
                ..
            }) if n.layer == layer
        );
        if !is_same_notify {
            events.push(IncomingSecretEvent::PeerLayerUpdated(layer));
        }
    }

    fn dispatch_message(
        &mut self,
        message: DecryptedMessage,
        now_unix_secs: i32,
        events: &mut Vec<IncomingSecretEvent>,
    ) {
        match message {
            DecryptedMessage::V8(msg) => events.push(IncomingSecretEvent::Message(SecretMessage {
                random_id: msg.random_id,
                ttl: 0,
                text: msg.message,
                media: non_empty_media(msg.media),
                entities: None,
                reply_to_random_id: None,
                grouped_id: None,
                silent: false,
                no_webpage: false,
            })),
            DecryptedMessage::V17(msg) => {
                events.push(IncomingSecretEvent::Message(SecretMessage {
                    random_id: msg.random_id,
                    ttl: msg.ttl,
                    text: msg.message,
                    media: non_empty_media(msg.media),
                    entities: None,
                    reply_to_random_id: None,
                    grouped_id: None,
                    silent: false,
                    no_webpage: false,
                }));
            }
            DecryptedMessage::V45(msg) => {
                events.push(IncomingSecretEvent::Message(SecretMessage {
                    random_id: msg.random_id,
                    ttl: msg.ttl,
                    text: msg.message,
                    media: msg.media.and_then(non_empty_media),
                    entities: msg.entities,
                    reply_to_random_id: msg.reply_to_random_id,
                    grouped_id: None,
                    silent: false,
                    no_webpage: false,
                }));
            }
            DecryptedMessage::V73(msg) => {
                events.push(IncomingSecretEvent::Message(SecretMessage {
                    random_id: msg.random_id,
                    ttl: msg.ttl,
                    text: msg.message,
                    media: msg.media.and_then(non_empty_media),
                    entities: msg.entities,
                    reply_to_random_id: msg.reply_to_random_id,
                    grouped_id: msg.grouped_id,
                    silent: msg.silent,
                    no_webpage: msg.no_webpage,
                }));
            }
            DecryptedMessage::ServiceV8(svc) => {
                self.dispatch_action(svc.action, now_unix_secs, events);
            }
            DecryptedMessage::ServiceV17(svc) => {
                self.dispatch_action(svc.action, now_unix_secs, events);
            }
        }
    }

    fn dispatch_action(
        &mut self,
        action: DecryptedMessageAction,
        now_unix_secs: i32,
        events: &mut Vec<IncomingSecretEvent>,
    ) {
        match action {
            DecryptedMessageAction::SetMessageTtl(ttl) => {
                self.ttl_seconds = ttl.ttl_seconds.max(0);
                events.push(IncomingSecretEvent::TtlChanged(ttl.ttl_seconds));
            }
            DecryptedMessageAction::ReadMessages(read) => {
                events.push(IncomingSecretEvent::ReadMessages(read.random_ids));
            }
            DecryptedMessageAction::DeleteMessages(del) => {
                events.push(IncomingSecretEvent::DeleteMessages(del.random_ids));
            }
            DecryptedMessageAction::ScreenshotMessages(shot) => {
                events.push(IncomingSecretEvent::Screenshot(shot.random_ids));
            }
            DecryptedMessageAction::FlushHistory(_) => {
                events.push(IncomingSecretEvent::FlushHistory);
            }
            DecryptedMessageAction::Resend(resend) => {
                events.push(IncomingSecretEvent::ResendRequested {
                    start_seq_no: resend.start_seq_no,
                    end_seq_no: resend.end_seq_no,
                });
            }
            DecryptedMessageAction::NotifyLayer(notify) => {
                if notify.layer >= MIN_SECRET_LAYER {
                    self.peer_layer = notify.layer;
                }
                events.push(IncomingSecretEvent::PeerLayerUpdated(notify.layer));
            }
            DecryptedMessageAction::Typing(typing) => {
                events.push(IncomingSecretEvent::Typing(typing.action));
            }
            other => self.dispatch_rekey_action(other, now_unix_secs, events),
        }
    }

    fn dispatch_rekey_action(
        &mut self,
        action: DecryptedMessageAction,
        now_unix_secs: i32,
        events: &mut Vec<IncomingSecretEvent>,
    ) {
        match action {
            DecryptedMessageAction::RequestKey(req) => match &self.rekey {
                RekeyState::Requested { exchange_id, .. } if req.exchange_id > *exchange_id => {
                    let aborted_id = *exchange_id;
                    self.clear_pending_rekey();
                    events.push(IncomingSecretEvent::RekeyEvent(RekeyOutcome::Aborted {
                        exchange_id: aborted_id,
                    }));
                    events.push(IncomingSecretEvent::Action(
                        DecryptedMessageAction::RequestKey(req),
                    ));
                }
                RekeyState::Requested { exchange_id, .. } if req.exchange_id < *exchange_id => {
                    events.push(IncomingSecretEvent::RekeyEvent(RekeyOutcome::None));
                }
                RekeyState::Requested { exchange_id, .. } => {
                    let aborted_id = *exchange_id;
                    self.clear_pending_rekey();
                    events.push(IncomingSecretEvent::RekeyEvent(RekeyOutcome::Aborted {
                        exchange_id: aborted_id,
                    }));
                    events.push(IncomingSecretEvent::RekeyEvent(RekeyOutcome::SendAction(
                        RekeyState::abort_action(aborted_id),
                    )));
                }
                RekeyState::Accepted { exchange_id, .. } if *exchange_id == req.exchange_id => {
                    events.push(IncomingSecretEvent::RekeyEvent(RekeyOutcome::None));
                }
                RekeyState::Accepted { .. } => {
                    events.push(IncomingSecretEvent::RekeyEvent(RekeyOutcome::SendAction(
                        RekeyState::abort_action(req.exchange_id),
                    )));
                }
                RekeyState::Idle => {
                    events.push(IncomingSecretEvent::Action(
                        DecryptedMessageAction::RequestKey(req),
                    ));
                }
            },
            DecryptedMessageAction::AcceptKey(acc) => {
                match self.rekey.handle_accept_checked(
                    acc.exchange_id,
                    &acc.g_b,
                    acc.key_fingerprint,
                    &self.dh_p,
                ) {
                    Ok(Some(fingerprint)) => {
                        self.awaiting_local_commit = true;
                        events.push(IncomingSecretEvent::RekeyEvent(RekeyOutcome::SendAction(
                            DecryptedMessageAction::CommitKey(DecryptedMessageActionCommitKey {
                                exchange_id: acc.exchange_id,
                                key_fingerprint: fingerprint,
                            }),
                        )));
                    }
                    Ok(None) => events.push(IncomingSecretEvent::RekeyEvent(RekeyOutcome::None)),
                    Err(_) => {
                        self.awaiting_local_commit = false;
                        self.pending_commit_at = None;
                        events.push(IncomingSecretEvent::RekeyEvent(RekeyOutcome::Aborted {
                            exchange_id: acc.exchange_id,
                        }));
                        events.push(IncomingSecretEvent::RekeyEvent(RekeyOutcome::SendAction(
                            RekeyState::abort_action(acc.exchange_id),
                        )));
                    }
                }
            }
            DecryptedMessageAction::CommitKey(commit) => {
                if self.awaiting_local_commit {
                    events.push(IncomingSecretEvent::RekeyEvent(RekeyOutcome::None));
                } else if let Some((new_key, new_fp)) = self
                    .rekey
                    .take_accepted(commit.exchange_id, commit.key_fingerprint)
                {
                    self.auth_key = Some(new_key);
                    self.key_fingerprint = Some(new_fp);
                    self.previous_key = None;
                    self.previous_fingerprint = None;
                    self.messages_since_rekey = 0;
                    self.key_created_at = now_unix_secs;
                    events.push(IncomingSecretEvent::RekeyEvent(RekeyOutcome::KeyRotated {
                        new_fingerprint: new_fp,
                    }));
                    events.push(IncomingSecretEvent::RekeyEvent(RekeyOutcome::SendAction(
                        RekeyState::noop_action(),
                    )));
                } else if self.rekey.exchange_id() == Some(commit.exchange_id) {
                    self.rekey.reset();
                    events.push(IncomingSecretEvent::RekeyEvent(RekeyOutcome::Aborted {
                        exchange_id: commit.exchange_id,
                    }));
                    events.push(IncomingSecretEvent::RekeyEvent(RekeyOutcome::SendAction(
                        RekeyState::abort_action(commit.exchange_id),
                    )));
                } else {
                    events.push(IncomingSecretEvent::RekeyEvent(RekeyOutcome::None));
                }
            }
            DecryptedMessageAction::AbortKey(abort) => {
                let outcome = self.rekey.handle_abort(abort.exchange_id);
                if matches!(outcome, RekeyOutcome::Aborted { .. }) {
                    self.awaiting_local_commit = false;
                    self.pending_commit_at = None;
                }
                events.push(IncomingSecretEvent::RekeyEvent(outcome));
            }
            DecryptedMessageAction::Noop(_) => {
                events.push(IncomingSecretEvent::RekeyEvent(RekeyOutcome::None));
            }
            other => events.push(IncomingSecretEvent::Action(other)),
        }
    }
}

#[derive(Clone, Copy)]
struct LayerHeader {
    layer: i32,
    in_seq_no: i32,
    out_seq_no: i32,
}

pub(crate) struct RecordRef<'a> {
    pub(crate) id: SecretChatId,
    pub(crate) access_hash: i64,
    pub(crate) peer_user_id: i64,
    pub(crate) role: SecretChatRole,
    pub(crate) state: SecretChatState,
    pub(crate) layer: i32,
    pub(crate) peer_layer: i32,
    pub(crate) in_count: i32,
    pub(crate) out_count: i32,
    pub(crate) ttl_seconds: i32,
    pub(crate) messages_since_rekey: u32,
    pub(crate) key_created_at: i32,
    pub(crate) awaiting_local_commit: bool,
    pub(crate) dh_g: u32,
    pub(crate) dh_p: &'a [u8],
    pub(crate) g_a: Option<&'a [u8]>,
    pub(crate) private_a: Option<&'a [u8; 256]>,
    pub(crate) auth_key: Option<&'a AuthKey>,
    pub(crate) previous_key: Option<&'a AuthKey>,
    pub(crate) rekey: &'a RekeyState,
}

fn build_decrypted_message(
    effective_layer: i32,
    msg: SecretMessage,
    random_bytes: &[u8],
) -> DecryptedMessage {
    if effective_layer >= LAYER_V73 {
        DecryptedMessage::V73(Box::new(DecryptedMessageV73 {
            no_webpage: msg.no_webpage,
            silent: msg.silent,
            random_id: msg.random_id,
            ttl: msg.ttl,
            message: msg.text,
            media: msg.media,
            entities: msg.entities,
            via_bot_name: None,
            reply_to_random_id: msg.reply_to_random_id,
            grouped_id: msg.grouped_id,
        }))
    } else if effective_layer >= LAYER_V45 {
        DecryptedMessage::V45(Box::new(DecryptedMessageV45 {
            random_id: msg.random_id,
            ttl: msg.ttl,
            message: msg.text,
            media: msg.media,
            entities: msg.entities,
            via_bot_name: None,
            reply_to_random_id: msg.reply_to_random_id,
        }))
    } else if effective_layer >= LAYER_V17 {
        DecryptedMessage::V17(Box::new(DecryptedMessageV17 {
            random_id: msg.random_id,
            ttl: msg.ttl,
            message: msg.text,
            media: msg
                .media
                .unwrap_or(DecryptedMessageMedia::Empty(DecryptedMessageMediaEmpty)),
        }))
    } else {
        DecryptedMessage::V8(Box::new(DecryptedMessageV8 {
            random_id: msg.random_id,
            random_bytes: random_bytes.to_vec(),
            message: msg.text,
            media: msg
                .media
                .unwrap_or(DecryptedMessageMedia::Empty(DecryptedMessageMediaEmpty)),
        }))
    }
}

fn non_empty_media(media: DecryptedMessageMedia) -> Option<DecryptedMessageMedia> {
    match media {
        DecryptedMessageMedia::Empty(_) => None,
        other => Some(other),
    }
}

fn split_entropy(entropy: &[u8]) -> Result<(&[u8], &[u8]), SecretError> {
    if entropy.len() < RANDOM_BYTES_LEN + MIN_MTPROTO_PADDING {
        return Err(SecretError::Crypto(CryptoError::InvalidPadding));
    }
    Ok(entropy.split_at(RANDOM_BYTES_LEN))
}

fn encrypt_v1(
    auth_key: &[u8; 256],
    body: &[u8],
    pad_entropy: &[u8],
) -> Result<([u8; 16], Vec<u8>), CryptoError> {
    let min_pad = min_padding_len(body.len());
    if pad_entropy.len() < min_pad {
        return Err(CryptoError::InvalidPadding);
    }
    let capped = pad_entropy.len().min(MAX_MTPROTO_PADDING);
    let pad_len = min_pad + ((capped - min_pad) / BLOCK_SIZE) * BLOCK_SIZE;
    let msg_key = secret_msg_key_v1(body);
    let (mut aes_key, mut aes_iv) = secret_kdf_v1(auth_key, &msg_key, Direction::ClientToServer);

    let mut buf = Vec::with_capacity(body.len() + pad_len);
    buf.extend_from_slice(body);
    buf.extend_from_slice(&pad_entropy[..pad_len]);
    let res = aes256_ige_encrypt_in_place(&aes_key, &aes_iv, &mut buf);
    aes_key.zeroize();
    aes_iv.zeroize();
    res?;
    Ok((msg_key, buf))
}

fn decrypt_with_fallback(
    auth_key: &[u8; 256],
    decrypt_dir: Direction,
    msg_key: &[u8; 16],
    ciphertext: &[u8],
) -> Result<Vec<u8>, SecretError> {
    match mtproto2_decrypt(auth_key, decrypt_dir, msg_key, ciphertext) {
        Ok(plaintext) => {
            if valid_padding_bounds(&plaintext, true) {
                return Ok(plaintext);
            }
            let mut zero = plaintext;
            zero.zeroize();
            return Err(SecretError::Crypto(CryptoError::InvalidPadding));
        }
        Err(CryptoError::MsgKeyMismatch) => {}
        Err(err) => return Err(SecretError::Crypto(err)),
    }

    // Legacy Secret Chat peers (layer < 46) use MTProto 1.0 KDF with x = 0 and SHA-1 msg_key.
    let (mut aes_key, mut aes_iv) = secret_kdf_v1(auth_key, msg_key, Direction::ClientToServer);
    let mut plaintext = ciphertext.to_vec();
    let res = aes256_ige_decrypt_in_place(&aes_key, &aes_iv, &mut plaintext);
    aes_key.zeroize();
    aes_iv.zeroize();
    if let Err(err) = res {
        plaintext.zeroize();
        return Err(SecretError::Crypto(err));
    }
    if valid_padding_bounds(&plaintext, false) {
        let payload_len =
            u32::from_le_bytes([plaintext[0], plaintext[1], plaintext[2], plaintext[3]]) as usize;
        let expected = secret_msg_key_v1(&plaintext[..4 + payload_len]);
        if constant_time_eq(&expected, msg_key) {
            return Ok(plaintext);
        }
    }
    plaintext.zeroize();
    Err(SecretError::Crypto(CryptoError::MsgKeyMismatch))
}

fn valid_padding_bounds(plaintext: &[u8], require_mtproto2_min: bool) -> bool {
    if plaintext.len() < 4 {
        return false;
    }
    let payload_len =
        u32::from_le_bytes([plaintext[0], plaintext[1], plaintext[2], plaintext[3]]) as usize;
    let Some(payload_end) = 4usize.checked_add(payload_len) else {
        return false;
    };
    if payload_end > plaintext.len() || !payload_len.is_multiple_of(4) {
        return false;
    }
    let pad_len = plaintext.len() - payload_end;
    let min_pad = if require_mtproto2_min {
        MIN_MTPROTO_PADDING
    } else {
        0
    };
    (min_pad..=MAX_MTPROTO_PADDING).contains(&pad_len)
}

const fn min_padding_len(body_len: usize) -> usize {
    let rem = body_len % BLOCK_SIZE;
    let align = if rem == 0 { 0 } else { BLOCK_SIZE - rem };
    if align < MIN_MTPROTO_PADDING {
        align + BLOCK_SIZE
    } else {
        align
    }
}
