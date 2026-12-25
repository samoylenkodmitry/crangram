/// Minimum Telegram VoIP protocol layer advertised for UDP reflector/P2P calls.
pub const VOIP_MIN_LAYER: i32 = 65;

/// Maximum Telegram VoIP protocol layer advertised for UDP reflector/P2P calls.
pub const VOIP_MAX_LAYER: i32 = 92;

/// Server-assigned Telegram phone call identifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CallId(pub i64);

/// Local participant role in a one-to-one voice or video call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallRole {
    /// Initiator who commits `SHA-256(g_a)` and confirms with `g_a`.
    Caller,
    /// Recipient who responds with `g_b` and verifies `g_a` and `key_fingerprint`.
    Callee,
}

/// Media capability mode for a VoIP call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallMedia {
    /// Voice-only call.
    Audio,
    /// Call with video capability enabled.
    Video,
}

impl CallMedia {
    /// Returns `true` when video capability is enabled for the call.
    #[must_use]
    pub const fn is_video(self) -> bool {
        matches!(self, Self::Video)
    }
}

/// Reason a call transitioned to [`CallState::Ended`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallEndReason {
    /// Normal hangup by either participant.
    Hangup,
    /// Incoming call was not answered in time.
    Missed,
    /// Callee rejected the call or was busy on another call.
    Busy,
    /// Transport or network connection was lost.
    Disconnect,
}

/// Lifecycle state machine for a one-to-one VoIP call session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallState {
    /// No active call handshake or media session.
    Idle,
    /// Waiting for DH parameters (`messages.getDhConfig`) before starting the call.
    RequestingDh,
    /// Caller has emitted `phone.requestCall` and is waiting for `phoneCallAccepted`.
    WaitingAccept,
    /// Callee has acknowledged receipt and is ringing locally.
    IncomingRinging,
    /// Callee is preparing or sending `phone.acceptCall`.
    Accepting,
    /// Callee has sent `g_b` and is waiting for `phoneCall` confirmation with `g_a`.
    Confirming,
    /// DH keys are established and UDP hole-punching/keepalive probes are in flight.
    Connecting,
    /// Authenticated peer media or control packets have been exchanged.
    Active,
    /// Call has terminated with the recorded reason.
    Ended(CallEndReason),
}

/// Outbound MTProto signaling RPC action emitted by [`crate::protocol::VoipCallSession`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CallAction {
    /// Send `phone.requestCall` to initiate an outgoing call.
    RequestCall {
        /// Target peer user ID.
        user_id: i64,
        /// Caller-chosen random correlation ID.
        random_id: i32,
        /// `SHA-256(g_a)` commitment digest.
        g_a_hash: [u8; 32],
        /// Minimum supported VoIP protocol layer.
        protocol_min_layer: i32,
        /// Maximum supported VoIP protocol layer.
        protocol_max_layer: i32,
        /// Whether video calling is requested.
        video: bool,
    },
    /// Send `phone.receivedCall` to inform the server that the callee is ringing.
    ReceivedCall {
        /// Call ID from `phoneCallRequested`.
        call_id: i64,
        /// Call access hash from `phoneCallRequested`.
        access_hash: i64,
    },
    /// Send `phone.acceptCall` with the callee's Diffie-Hellman public value `g_b`.
    AcceptCall {
        /// Call ID.
        call_id: i64,
        /// Call access hash.
        access_hash: i64,
        /// Callee public DH value `g_b` (256 bytes big-endian).
        g_b: Vec<u8>,
    },
    /// Send `phone.confirmCall` revealing `g_a` and the 64-bit key fingerprint.
    ConfirmCall {
        /// Call ID.
        call_id: i64,
        /// Call access hash.
        access_hash: i64,
        /// Caller public DH value `g_a` (256 bytes big-endian).
        g_a: Vec<u8>,
        /// 64-bit little-endian `SHA-1(auth_key)[12..20]` fingerprint.
        key_fingerprint: i64,
    },
    /// Send `phone.discardCall` to end or reject a call.
    DiscardCall {
        /// Call ID.
        call_id: i64,
        /// Call access hash.
        access_hash: i64,
        /// Active call duration in whole seconds.
        duration: i32,
        /// Discard reason.
        reason: CallEndReason,
        /// Active reflector or P2P connection ID (`0` if none).
        connection_id: i64,
        /// Whether video calling was enabled.
        video: bool,
    },
    /// Send `phone.sendSignalingData` with an encrypted signaling payload.
    SendSignalingData {
        /// Call ID.
        call_id: i64,
        /// Call access hash.
        access_hash: i64,
        /// Encrypted signaling payload (`msg_key[16] || ciphertext`).
        data: Vec<u8>,
    },
}
