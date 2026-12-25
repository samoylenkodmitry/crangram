//! Four-step Telegram Perfect Forward Secrecy (PFS) rekeying state machine.

use core::{cmp::Ordering, fmt};

use crangram_crypto::{
    AuthKey, dh_compute_public, dh_compute_shared, secret_key_fingerprint, validate_dh_prime,
    validate_dh_public,
};
use crangram_tl::secret::{
    enums::DecryptedMessageAction,
    types::{
        DecryptedMessageActionAbortKey, DecryptedMessageActionAcceptKey,
        DecryptedMessageActionNoop, DecryptedMessageActionRequestKey,
    },
};
use zeroize::{Zeroize, ZeroizeOnDrop};

use crate::error::SecretError;

/// State of the Telegram PFS key-rotation handshake (`requestKey` -> `acceptKey` -> `commitKey` -> `noop`).
#[derive(Zeroize, ZeroizeOnDrop)]
pub enum RekeyState {
    /// No rekeying handshake is currently active.
    Idle,
    /// We sent `requestKey` and are waiting for `acceptKey`.
    Requested {
        /// Unique identifier for the pending key exchange.
        exchange_id: i64,
        /// Ephemeral 2048-bit DH private exponent (zeroized on transition or drop).
        private_a: [u8; 256],
        /// Serialized `g^private_a mod p` public value sent to the peer.
        g_a: Vec<u8>,
    },
    /// A peer request was accepted or an `acceptKey` response was verified.
    Accepted {
        /// Unique identifier for the staged key exchange.
        exchange_id: i64,
        /// Derived candidate shared key (zeroized on transition or drop).
        new_key: AuthKey,
        /// 64-bit fingerprint of `new_key`.
        fingerprint: i64,
    },
}

impl fmt::Debug for RekeyState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Idle => f.write_str("Idle"),
            Self::Requested {
                exchange_id, g_a, ..
            } => f
                .debug_struct("Requested")
                .field("exchange_id", exchange_id)
                .field("g_a_len", &g_a.len())
                .finish_non_exhaustive(),
            Self::Accepted {
                exchange_id,
                new_key,
                fingerprint,
            } => f
                .debug_struct("Accepted")
                .field("exchange_id", exchange_id)
                .field("new_key", new_key)
                .field("fingerprint", fingerprint)
                .finish(),
        }
    }
}

/// Result produced after advancing the PFS rekeying handshake.
#[derive(Debug, Clone, PartialEq)]
pub enum RekeyOutcome {
    /// No outgoing service action or key rotation occurred.
    None,
    /// Encrypt and transmit this action to continue or abort the handshake.
    SendAction(DecryptedMessageAction),
    /// The chat rotated to a new shared key with the given 64-bit fingerprint.
    KeyRotated {
        /// Fingerprint of the newly active shared authorization key.
        new_fingerprint: i64,
    },
    /// The pending exchange was aborted and its ephemeral material zeroized.
    Aborted {
        /// Identifier of the aborted exchange.
        exchange_id: i64,
    },
}

impl RekeyState {
    /// Returns the active exchange identifier, if a handshake is in progress.
    #[must_use]
    pub const fn exchange_id(&self) -> Option<i64> {
        match self {
            Self::Idle => None,
            Self::Requested { exchange_id, .. } | Self::Accepted { exchange_id, .. } => {
                Some(*exchange_id)
            }
        }
    }

    /// Initiates a new PFS exchange and returns the `requestKey` action to send.
    pub fn start_request(
        &mut self,
        exchange_id: i64,
        dh_p: &[u8],
        dh_g: u32,
        private_a: &[u8; 256],
    ) -> Result<DecryptedMessageAction, SecretError> {
        if !matches!(self, Self::Idle) {
            return Err(SecretError::RekeyConflict);
        }
        validate_dh_prime(dh_p, dh_g).map_err(SecretError::Crypto)?;
        let g_a = dh_compute_public(dh_g, private_a, dh_p)
            .map_err(SecretError::Crypto)?
            .to_vec();
        *self = Self::Requested {
            exchange_id,
            private_a: *private_a,
            g_a: g_a.clone(),
        };
        Ok(DecryptedMessageAction::RequestKey(
            DecryptedMessageActionRequestKey { exchange_id, g_a },
        ))
    }

    /// Handles an incoming `requestKey` using fresh responder entropy `private_b`.
    ///
    /// When both peers initiate simultaneously, the smaller `exchange_id` aborts
    /// its own request and accepts the peer's request; equal IDs abort both.
    pub fn accept_request(
        &mut self,
        exchange_id: i64,
        peer_g_a: &[u8],
        dh_p: &[u8],
        dh_g: u32,
        private_b: &[u8; 256],
    ) -> Result<RekeyOutcome, SecretError> {
        match self {
            Self::Idle => {}
            Self::Requested {
                exchange_id: my_id, ..
            } => match (*my_id).cmp(&exchange_id) {
                Ordering::Less => self.reset(),
                Ordering::Greater => return Ok(RekeyOutcome::None),
                Ordering::Equal => {
                    self.reset();
                    return Ok(abort_action(exchange_id));
                }
            },
            Self::Accepted {
                exchange_id: cur_id,
                ..
            } => {
                if *cur_id == exchange_id {
                    return Ok(RekeyOutcome::None);
                }
                return Ok(abort_action(exchange_id));
            }
        }

        if validate_dh_prime(dh_p, dh_g).is_err() || validate_dh_public(peer_g_a, dh_p).is_err() {
            return Ok(abort_action(exchange_id));
        }

        let g_b = dh_compute_public(dh_g, private_b, dh_p)
            .map_err(SecretError::Crypto)?
            .to_vec();
        let new_key = dh_compute_shared(peer_g_a, private_b, dh_p).map_err(SecretError::Crypto)?;
        let fingerprint = secret_key_fingerprint(new_key.as_bytes());
        *self = Self::Accepted {
            exchange_id,
            new_key,
            fingerprint,
        };
        Ok(RekeyOutcome::SendAction(DecryptedMessageAction::AcceptKey(
            DecryptedMessageActionAcceptKey {
                exchange_id,
                g_b,
                key_fingerprint: fingerprint,
            },
        )))
    }

    /// Processes an incoming `acceptKey` on the initiator side.
    ///
    /// Returns `Ok(Some(fingerprint))` when the staged key passed DH and
    /// fingerprint verification and `self` transitioned to `Accepted`.
    /// Returns `Ok(None)` when `exchange_id` does not match our pending request.
    /// On invalid `peer_g_b` or fingerprint mismatch, resets to `Idle` and
    /// returns `Err(SecretError::KeyFingerprintMismatch)` or `Err(SecretError::Crypto(_))`.
    pub(crate) fn handle_accept_checked(
        &mut self,
        exchange_id: i64,
        peer_g_b: &[u8],
        expected_fingerprint: i64,
        dh_p: &[u8],
    ) -> Result<Option<i64>, SecretError> {
        let computed = match self {
            Self::Requested {
                exchange_id: cur_id,
                private_a,
                ..
            } if *cur_id == exchange_id => dh_compute_shared(peer_g_b, private_a, dh_p),
            _ => return Ok(None),
        };

        let new_key = match computed {
            Ok(key) => key,
            Err(err) => {
                self.reset();
                return Err(SecretError::Crypto(err));
            }
        };
        let fingerprint = secret_key_fingerprint(new_key.as_bytes());
        if fingerprint != expected_fingerprint {
            self.reset();
            return Err(SecretError::KeyFingerprintMismatch);
        }

        *self = Self::Accepted {
            exchange_id,
            new_key,
            fingerprint,
        };
        Ok(Some(fingerprint))
    }

    /// Processes an incoming `abortKey`, zeroizing staged material when `exchange_id` matches.
    pub fn handle_abort(&mut self, exchange_id: i64) -> RekeyOutcome {
        if self.exchange_id() == Some(exchange_id) {
            self.reset();
            RekeyOutcome::Aborted { exchange_id }
        } else {
            RekeyOutcome::None
        }
    }

    /// Aborts any active exchange, zeroizing staged material and returning `abortKey` if active.
    pub fn abort(&mut self) -> Option<DecryptedMessageAction> {
        let exchange_id = self.exchange_id()?;
        self.reset();
        Some(DecryptedMessageAction::AbortKey(
            DecryptedMessageActionAbortKey { exchange_id },
        ))
    }

    /// Zeroizes any staged secrets and resets the state machine to [`Self::Idle`].
    pub fn reset(&mut self) {
        self.zeroize();
        *self = Self::Idle;
    }

    pub(crate) fn take_accepted(
        &mut self,
        exchange_id: i64,
        expected_fingerprint: i64,
    ) -> Option<(AuthKey, i64)> {
        let matches = matches!(
            self,
            Self::Accepted {
                exchange_id: cur_id,
                fingerprint,
                ..
            } if *cur_id == exchange_id && *fingerprint == expected_fingerprint
        );
        if !matches {
            return None;
        }
        let cloned = match self {
            Self::Accepted {
                new_key,
                fingerprint,
                ..
            } => Some((new_key.clone(), *fingerprint)),
            Self::Idle | Self::Requested { .. } => None,
        };
        *self = Self::Idle;
        cloned
    }

    pub(crate) fn noop_action() -> DecryptedMessageAction {
        DecryptedMessageAction::Noop(DecryptedMessageActionNoop)
    }

    pub(crate) fn abort_action(exchange_id: i64) -> DecryptedMessageAction {
        DecryptedMessageAction::AbortKey(DecryptedMessageActionAbortKey { exchange_id })
    }
}

const fn abort_action(exchange_id: i64) -> RekeyOutcome {
    RekeyOutcome::SendAction(DecryptedMessageAction::AbortKey(
        DecryptedMessageActionAbortKey { exchange_id },
    ))
}
