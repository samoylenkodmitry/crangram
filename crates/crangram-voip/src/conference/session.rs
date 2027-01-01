//! A fresh identity belongs to one conference visit.
use crangram_crypto::sha256;
use ed25519_dalek::SigningKey;
use thiserror::Error;

use super::{
    chain::{self, State},
    cipher::{self, Word},
    packet::Packets,
    verification::Round,
};

/// Fill the entire destination with OS entropy and return true, or fail.
pub type Entropy = fn(&mut [u8]) -> bool;

/// A conference protocol failure. Errors never contain packet or key data.
#[derive(Debug, Error)]
pub enum ConferenceError {
    /// Invalid membership or permissions.
    #[error("Invalid conference membership update")]
    Chain,
    /// Invalid signature or signing key.
    #[error("Could not verify a conference signature")]
    Signature,
    /// Failed to retrieve fresh cryptographic randomness.
    #[error("Could not create a conference identity")]
    Entropy,
    /// Mismatching encrypted data or keys.
    #[error("Conference authentication failed")]
    Authentication,
    /// Local membership was revoked or replaced.
    #[error("This device is no longer a conference participant")]
    Removed,
    /// Verification arrived before its membership update.
    #[error("Waiting for the latest conference members")]
    Ahead,
    /// A packet was malformed or sent on the wrong channel.
    #[error("Invalid conference packet")]
    Packet,
    /// The packet sequence number has already been accepted or is too old.
    #[error("Duplicate conference packet")]
    Replay,
    /// Outbound sequence numbers cannot be reused.
    #[error("Conference packet counter exhausted")]
    Exhausted,
}

impl From<crangram_tl::TlError> for ConferenceError {
    fn from(_: crangram_tl::TlError) -> Self {
        Self::Packet
    }
}

/// Per-call signing identity, verified membership and packet counters. Never persisted.
pub struct Conference {
    user: i64,
    signer: SigningKey,
    fill: Entropy,
    expected: Option<Word>,
    state: Option<State>,
    round: Option<Round>,
    packets: Packets,
}

impl Conference {
    /// Propose a self-add based on the server's last block, or a genesis block for an empty room.
    /// The proposal cannot send traffic until Telegram returns the matching signed block.
    pub fn propose(
        user: i64,
        latest: Option<&[u8]>,
        fill: Entropy,
    ) -> Result<(Self, Vec<u8>), ConferenceError> {
        let signer = cipher::signing_key(fill)?;
        let state = latest.map(|bytes| chain::accept(bytes, None)).transpose()?;
        let block = chain::propose(state.as_ref(), user, &signer, fill)?;
        let expected = Some(sha256(&block));
        Ok((
            Self {
                user,
                signer,
                fill,
                expected,
                state,
                round: None,
                packets: Packets::default(),
            },
            block,
        ))
    }

    /// The public identity to attach to the join RPC.
    #[must_use]
    pub fn public_key(&self) -> [u8; 32] {
        self.signer.verifying_key().to_bytes()
    }

    /// Identifies the latest accepted membership round.
    #[must_use]
    pub fn height(&self) -> Option<i32> {
        self.state
            .as_ref()
            .filter(|_| self.expected.is_none())
            .map(|state| state.height)
    }

    /// Number of identities in the signed membership.
    #[must_use]
    pub fn participants(&self) -> usize {
        self.state
            .as_ref()
            .filter(|_| self.expected.is_none())
            .map_or(0, State::member_count)
    }

    /// Returns the current response count only during a verification round.
    #[must_use]
    pub fn verification_progress(&self) -> Option<super::VerificationProgress> {
        self.round.as_ref()?.progress(self.participants())
    }

    /// Only available after all current participants have committed and revealed.
    #[must_use]
    pub fn fingerprint(&self) -> Option<[&'static str; 4]> {
        self.round.as_ref().and_then(|round| round.emojis)
    }

    /// Atomically authenticate one server block and return the new nonce commitment.
    /// Discard the session on any error.
    pub fn membership(&mut self, server: &[u8], now_ms: u64) -> Result<Vec<u8>, ConferenceError> {
        let state = chain::accept(server, self.state.as_ref())?;
        if self.expected.is_some_and(|expected| expected != state.hash) {
            return Err(ConferenceError::Chain);
        }
        let secret = state.secret(self.user, &self.signer)?;
        let round = Round::new(self.user, self.fill)?;
        let commit = round.commit(&state, &self.signer);
        self.packets.rotate(&state, secret, now_ms);
        self.expected = None;
        self.round = Some(round);
        self.state = Some(state);
        Ok(commit)
    }

    /// Check a server broadcast. Returns the signed reveal once all commitments have arrived.
    pub fn verification(&mut self, server: &[u8]) -> Result<Option<Vec<u8>>, ConferenceError> {
        let state = self.state.as_ref().ok_or(ConferenceError::Chain)?;
        self.round
            .as_mut()
            .ok_or(ConferenceError::Chain)?
            .receive(server, state, &self.signer)
    }

    /// Discard superseded epochs when their receive window ends.
    pub fn expire(&mut self, now_ms: u64) {
        self.packets.expire(now_ms);
    }

    /// Protect a frame on its own replay channel. Prefix bytes remain visible but authenticated.
    pub fn seal(
        &mut self,
        channel: u32,
        payload: &[u8],
        prefix: &[u8],
        now_ms: u64,
    ) -> Result<Vec<u8>, ConferenceError> {
        self.expire(now_ms);
        self.packets
            .send(&self.signer, channel, payload, prefix, self.fill)
    }

    /// Verify the sender, epoch, signature, and sequence. Returns the complete frame and prefix length.
    pub fn open(
        &mut self,
        sender: i64,
        channel: u32,
        packet: &[u8],
        now_ms: u64,
    ) -> Result<(Vec<u8>, usize), ConferenceError> {
        self.expire(now_ms);
        self.packets.receive(sender, channel, packet)
    }
}
