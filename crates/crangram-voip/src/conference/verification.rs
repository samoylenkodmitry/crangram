//! Each membership hash starts a new round. A local contribution counts only on its echo.
use std::collections::BTreeMap;

use crangram_crypto::{call_emoji_from_digest, sha256};
use crangram_tl::{TlReader, TlWriter};
use ed25519_dalek::SigningKey;
use zeroize::Zeroizing;

use super::{
    ConferenceError as Error, Entropy,
    chain::{self, State, required},
    cipher::{self, Secret, Word},
};

const COMMIT: u32 = 0xd1512ae7;
const REVEAL: u32 = 0x83f4f9d8;

/// Progress of the current membership round. Only participant counts leave
/// the protocol layer. The local contribution counts after its server echo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VerificationProgress {
    /// Participants whose first response has arrived.
    Commitments(usize),
    /// Participants whose second response has arrived.
    Confirmations(usize),
}

pub(super) struct Round {
    local: i64,
    nonce: Secret,
    commitments: BTreeMap<i64, Word>,
    revealed: BTreeMap<i64, Word>,
    pub emojis: Option<[&'static str; 4]>,
}

impl Round {
    pub fn new(local: i64, fill: Entropy) -> Result<Self, Error> {
        Ok(Self {
            local,
            nonce: cipher::random(fill)?,
            commitments: BTreeMap::new(),
            revealed: BTreeMap::new(),
            emojis: None,
        })
    }

    pub(super) fn progress(&self, participants: usize) -> Option<VerificationProgress> {
        if self.emojis.is_some() {
            None
        } else if self.commitments.len() < participants {
            Some(VerificationProgress::Commitments(self.commitments.len()))
        } else {
            Some(VerificationProgress::Confirmations(self.revealed.len()))
        }
    }

    pub fn commit(&self, state: &State, key: &SigningKey) -> Vec<u8> {
        self.broadcast(COMMIT, sha256(&self.nonce[..]), state, key)
    }

    fn broadcast(&self, kind: u32, value: Word, state: &State, key: &SigningKey) -> Vec<u8> {
        let mut w = TlWriter::new();
        w.write_u32(kind);
        w.write_raw(&[0; 64]);
        w.write_i64(self.local);
        w.write_i32(state.height);
        w.write_int256(state.hash);
        w.write_int256(value);
        chain::sign(w, key)
    }

    pub fn receive(
        &mut self,
        server: &[u8],
        state: &State,
        local: &SigningKey,
    ) -> Result<Option<Vec<u8>>, Error> {
        let mut r = TlReader::new(server);
        let kind = r.read_u32()?.checked_sub(1).ok_or(Error::Chain)?;
        required(matches!(kind, COMMIT | REVEAL))?;
        r.read_raw_slice(64)?;
        let user = r.read_i64()?;
        let height = r.read_i32()?;
        let hash = r.read_int256()?;
        let value = r.read_int256()?;
        r.finish()?;
        if height < state.height {
            return Ok(None);
        }
        if height > state.height {
            return Err(Error::Ahead);
        }
        required(hash == state.hash)?;
        let public = state.key(user).ok_or(Error::Signature)?;
        chain::verify(chain::canonical(server, kind)?, &public)?;
        let count = state.member_count();
        if kind == COMMIT {
            if let Some(first) = self.commitments.get(&user) {
                required(*first == value)?;
                return Ok(None);
            }
            self.commitments.insert(user, value);
            return Ok((self.commitments.len() == count)
                .then(|| self.broadcast(REVEAL, *self.nonce, state, local)));
        }
        required(
            self.commitments.len() == count && self.commitments.get(&user) == Some(&sha256(&value)),
        )?;
        self.revealed.insert(user, value);
        if self.revealed.len() == count && self.emojis.is_none() {
            let mut nonces: Vec<_> = self.revealed.values().copied().collect();
            nonces.sort_unstable();
            let ordered = Zeroizing::new(nonces);
            let digest = cipher::derive(ordered.as_flattened(), &state.hash)?;
            self.emojis = Some(call_emoji_from_digest(&digest));
        }
        Ok(None)
    }
}
