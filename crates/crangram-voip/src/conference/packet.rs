//! End-to-end conference frames. Telegram relays opaque packets with a sender ID.
use std::collections::{BTreeMap, BTreeSet, VecDeque};

use crangram_tl::{TlReader, TlWriter};
use ed25519_dalek::{Signature, Signer, SigningKey};
use zeroize::Zeroizing;

use super::{
    ConferenceError as Error, Entropy,
    chain::State,
    cipher::{self, Secret, Word},
};

const PACKET: u32 = 0x40a6bee9;
const LARGE_ID: u32 = 0x1ce56c2d;
// Telegram's reference receiver retains 15 epochs for up to 10 seconds and 1024 sequence numbers.
const EPOCH_LIMIT: usize = 15;
const GRACE_MS: u64 = 10_000;
const WINDOW: u32 = 1024;

struct Epoch {
    hash: Word,
    members: BTreeMap<i64, Word>,
    key: Secret,
    expires: Option<u64>,
}

#[derive(Default)]
pub(super) struct Packets {
    epochs: VecDeque<Epoch>,
    sent: BTreeMap<u32, u32>,
    seen: BTreeMap<(Word, u32), BTreeSet<u32>>,
}

fn authenticated(header: &[u8], prefix: &[u8]) -> Vec<u8> {
    let mut w = TlWriter::with_capacity(4 + header.len() + prefix.len());
    w.write_u32(PACKET);
    w.write_raw(header);
    w.write_raw(prefix);
    w.into_bytes()
}

fn signature_input(id: Word) -> [u8; 36] {
    let mut bytes = [0; 36];
    bytes[..4].copy_from_slice(&LARGE_ID.to_le_bytes());
    bytes[4..].copy_from_slice(&id);
    bytes
}

impl Packets {
    pub(super) fn expire(&mut self, now: u64) {
        while self.epochs.len() > EPOCH_LIMIT
            || self
                .epochs
                .front()
                .and_then(|e| e.expires)
                .is_some_and(|end| end <= now)
        {
            self.epochs.pop_front();
        }
    }

    pub(super) fn rotate(&mut self, state: &State, key: Secret, now: u64) {
        if let Some(last) = self.epochs.back_mut() {
            last.expires = Some(now.saturating_add(GRACE_MS));
        }
        let members = state.member_keys();
        // Do not wrap any new traffic for a participant who left or replaced their key.
        self.epochs
            .retain(|e| e.members.iter().all(|(id, k)| members.get(id) == Some(k)));
        self.epochs.push_back(Epoch {
            hash: state.hash,
            members,
            key,
            expires: None,
        });
        self.expire(now);
    }

    pub(super) fn send(
        &mut self,
        local: &SigningKey,
        channel: u32,
        payload: &[u8],
        prefix: &[u8],
        fill: Entropy,
    ) -> Result<Vec<u8>, Error> {
        if self.epochs.is_empty() || prefix.len() > usize::from(u16::MAX) {
            return Err(Error::Packet);
        }
        let next = self.sent.entry(channel).or_default();
        *next = next.checked_add(1).ok_or(Error::Exhausted)?;
        let mut data = Zeroizing::new(Vec::with_capacity(8 + payload.len()));
        data.extend_from_slice(&channel.to_le_bytes());
        data.extend_from_slice(&next.to_le_bytes());
        data.extend_from_slice(payload);
        let mut w = TlWriter::new();
        w.write_raw(prefix);
        w.write_u32(self.epochs.len() as u32);
        for epoch in &self.epochs {
            w.write_int256(epoch.hash);
        }
        let extra = authenticated(&w.as_slice()[prefix.len()..], prefix);
        let once = cipher::random(fill)?;
        let (envelope, id) = cipher::seal(&data, &once, &extra, fill)?;
        for epoch in &self.epochs {
            w.write_int256(cipher::wrap(&once, &envelope, &epoch.key)?);
        }
        w.write_raw(&envelope);
        w.write_raw(&local.sign(&signature_input(id)).to_bytes());
        w.write_u32(prefix.len() as u32);
        Ok(w.into_bytes())
    }

    pub(super) fn receive(
        &mut self,
        sender: i64,
        channel: u32,
        bytes: &[u8],
    ) -> Result<(Vec<u8>, usize), Error> {
        let (packet, trailer) = bytes
            .split_at_checked(bytes.len().checked_sub(4).ok_or(Error::Packet)?)
            .ok_or(Error::Packet)?;
        let prefix_len = TlReader::new(trailer).read_u32()? as usize;
        if prefix_len > usize::from(u16::MAX) {
            return Err(Error::Packet);
        }
        let (prefix, body) = packet.split_at_checked(prefix_len).ok_or(Error::Packet)?;
        let mut r = TlReader::new(body);
        let count = r.read_u32()? as usize;
        if !(1..=EPOCH_LIMIT).contains(&count) {
            return Err(Error::Packet);
        }
        let hashes = r.read_raw_slice(32 * count)?;
        let keys = r.read_raw_slice(32 * count)?;
        let envelope = r.read_raw_slice(r.remaining().checked_sub(64).ok_or(Error::Packet)?)?;
        let signature =
            Signature::from_slice(r.read_raw_slice(64)?).map_err(|_| Error::Signature)?;
        let extra = authenticated(&body[..4 + 32 * count], prefix);
        for (hash, key) in hashes.chunks_exact(32).zip(keys.chunks_exact(32)) {
            let Some(epoch) = self.epochs.iter().find(|e| e.hash.as_slice() == hash) else {
                continue;
            };
            let Some(signer) = epoch.members.get(&sender) else {
                continue;
            };
            let header = key.try_into().map_err(|_| Error::Packet)?;
            let once = cipher::unwrap_key(header, envelope, &epoch.key)?;
            let Ok((plain, id)) = cipher::open(envelope, &once, &extra) else {
                continue;
            };
            cipher::public(signer)?
                .verify_strict(&signature_input(id), &signature)
                .map_err(|_| Error::Signature)?;
            let mut r = TlReader::new(&plain);
            if r.read_u32()? != channel {
                return Err(Error::Packet);
            }
            let seq = r.read_u32()?;
            let seen = self.seen.entry((*signer, channel)).or_default();
            if seq == 0
                || seen
                    .last()
                    .is_some_and(|top| top.saturating_sub(seq) >= WINDOW)
                || !seen.insert(seq)
            {
                return Err(Error::Replay);
            }
            let first = seq.saturating_sub(WINDOW - 1);
            while seen.first().is_some_and(|n| *n < first) {
                seen.pop_first();
            }
            let mut result = prefix.to_vec();
            result.extend_from_slice(r.read_raw_slice(r.remaining())?);
            return Ok((result, prefix_len));
        }
        Err(Error::Authentication)
    }
}
