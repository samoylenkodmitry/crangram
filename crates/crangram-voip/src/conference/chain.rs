//! Telegram's main call chain, distinct from the account's MTProto update sequence.
use std::collections::{BTreeMap, BTreeSet};

use crangram_crypto::sha256;
use crangram_tl::{TlReader, TlWriter, VECTOR_ID};
use ed25519_dalek::{Signature, Signer, SigningKey};

use super::{
    ConferenceError as Error, Entropy,
    cipher::{self, Secret, Word},
};

// Constructor IDs from https://core.telegram.org/api/end-to-end/group-calls#full-tl-schema
const BLOCK: u32 = 0x639a3db6;
const GROUP: u32 = 0x1ddc7584;
const PARTICIPANT: u32 = 0x28852f20;
const SHARED: u32 = 0x8a847e7f;
const SET_GROUP: u32 = 0x2cf17146;
const SET_KEY: u32 = 0x987a2158;
const SET_VALUE: u32 = 0x7c4f9bfa;
const NOOP: u32 = 0xdeb4a41b;
const PROOF: u32 = 0xd6b679e6;
const ADD: u32 = 1;
const REMOVE: u32 = 2;
const VALUE: u32 = 4;
const ALL: u32 = ADD | REMOVE | VALUE;
const VERSION: i32 = 1;

#[derive(Clone, PartialEq, Eq)]
struct Member {
    id: i64,
    key: Word,
    permissions: u32,
    version: i32,
}

#[derive(Clone, PartialEq, Eq)]
struct Group {
    members: Vec<Member>,
    external: u32,
}

#[derive(Clone, PartialEq, Eq)]
struct Envelope {
    ephemeral: Word,
    ciphertext: Vec<u8>,
    recipients: BTreeMap<i64, Word>,
}

pub(super) struct State {
    pub height: i32,
    pub hash: Word,
    kv: Word,
    group: Group,
    envelope: Envelope,
}

pub(super) fn required(valid: bool) -> Result<(), Error> {
    if valid { Ok(()) } else { Err(Error::Chain) }
}

fn check(r: &mut TlReader<'_>, magic: u32) -> Result<(), Error> {
    required(r.read_u32()? == magic)
}

fn count(r: &mut TlReader<'_>, item_bytes: usize) -> Result<usize, Error> {
    check(r, VECTOR_ID)?;
    let n = usize::try_from(r.read_i32()?).map_err(|_| Error::Chain)?;
    required(n <= r.remaining() / item_bytes)?;
    Ok(n)
}

fn vector(w: &mut TlWriter, len: usize) -> Result<(), Error> {
    w.write_u32(VECTOR_ID);
    w.write_i32(i32::try_from(len).map_err(|_| Error::Chain)?);
    Ok(())
}

impl Group {
    fn empty() -> Self {
        Self {
            members: Vec::new(),
            external: ALL,
        }
    }

    fn read(r: &mut TlReader<'_>) -> Result<Self, Error> {
        check(r, GROUP)?;
        let n = count(r, 4 + 8 + 32 + 4 + 4)?;
        let mut members = Vec::with_capacity(n);
        let mut ids = BTreeSet::new();
        let mut keys = BTreeSet::new();
        for _ in 0..n {
            check(r, PARTICIPANT)?;
            let id = r.read_i64()?;
            let key = r.read_int256()?;
            let permissions = r.read_u32()?;
            let version = r.read_i32()?;
            required(id > 0 && ids.insert(id) && keys.insert(key) && permissions & !ALL == 0)?;
            cipher::public(&key)?;
            members.push(Member {
                id,
                key,
                permissions,
                version,
            });
        }
        let external = r.read_u32()?;
        required(external & !ALL == 0)?;
        Ok(Self { members, external })
    }

    fn write(&self, w: &mut TlWriter) -> Result<(), Error> {
        w.write_u32(GROUP);
        vector(w, self.members.len())?;
        for m in &self.members {
            w.write_u32(PARTICIPANT);
            w.write_i64(m.id);
            w.write_int256(m.key);
            w.write_u32(m.permissions);
            w.write_i32(m.version);
        }
        w.write_u32(self.external);
        Ok(())
    }

    fn permissions(&self, signer: &Word) -> Option<u32> {
        self.members
            .iter()
            .find(|m| &m.key == signer)
            .map(|m| m.permissions)
    }

    fn transition(&self, next: &Self, author: &Word) -> Result<(), Error> {
        required(next.external & !self.external == 0)?;
        let rights = self.permissions(author).unwrap_or(self.external);
        let mut previous: BTreeMap<_, _> = self
            .members
            .iter()
            .map(|m| ((m.id, m.key), m.permissions))
            .collect();
        for member in &next.members {
            match previous.remove(&(member.id, member.key)) {
                None => required(rights & ADD != 0 && member.permissions & !rights == 0)?,
                Some(flags) if flags != member.permissions => {
                    required(
                        rights & (ADD | REMOVE) == (ADD | REMOVE)
                            && member.permissions & !rights == 0,
                    )?;
                }
                _ => {}
            }
        }
        required(previous.is_empty() || rights & REMOVE != 0)
    }
}

impl Envelope {
    fn read(r: &mut TlReader<'_>) -> Result<Self, Error> {
        check(r, SHARED)?;
        let ephemeral = r.read_int256()?;
        let ciphertext = r.read_bytes_slice()?;
        required(ciphertext.len() == 16 + 16 + 32)?;
        let n = count(r, 8)?;
        let ids = (0..n)
            .map(|_| r.read_i64())
            .collect::<Result<Vec<_>, _>>()?;
        required(count(r, 36)? == n)?;
        let mut recipients = BTreeMap::new();
        for id in ids {
            let header = r.read_bytes_slice()?.try_into().map_err(|_| Error::Chain)?;
            required(recipients.insert(id, header).is_none())?;
        }
        Ok(Self {
            ephemeral,
            ciphertext: ciphertext.to_vec(),
            recipients,
        })
    }

    fn validate(&self, group: &Group) -> Result<(), Error> {
        required(
            group.members.len() == self.recipients.len()
                && group
                    .members
                    .iter()
                    .all(|m| self.recipients.contains_key(&m.id)),
        )
    }

    fn write_new(w: &mut TlWriter, group: &Group, fill: Entropy) -> Result<(), Error> {
        let ephemeral = cipher::signing_key(fill)?;
        let group_key = cipher::random(fill)?;
        let one_time = cipher::random(fill)?;
        let (sealed, _) = cipher::seal(&group_key[..], &one_time, &[], fill)?;
        w.write_u32(SHARED);
        w.write_int256(ephemeral.verifying_key().to_bytes());
        w.write_bytes(&sealed);
        vector(w, group.members.len())?;
        for member in &group.members {
            w.write_i64(member.id);
        }
        vector(w, group.members.len())?;
        for member in &group.members {
            let secret = cipher::agreement(&ephemeral, &member.key)?;
            w.write_bytes(&cipher::wrap(&one_time, &sealed, &secret)?);
        }
        Ok(())
    }
}

impl State {
    pub(super) fn key(&self, id: i64) -> Option<Word> {
        self.group
            .members
            .iter()
            .find(|m| m.id == id)
            .map(|m| m.key)
    }

    pub(super) fn member_count(&self) -> usize {
        self.group.members.len()
    }

    pub(super) fn member_keys(&self) -> BTreeMap<i64, Word> {
        self.group.members.iter().map(|m| (m.id, m.key)).collect()
    }

    pub(super) fn secret(&self, user: i64, local: &SigningKey) -> Result<Secret, Error> {
        if self.key(user) != Some(local.verifying_key().to_bytes()) {
            return Err(Error::Removed);
        }
        let env = &self.envelope;
        let secret = cipher::agreement(local, &env.ephemeral)?;
        let header = env.recipients.get(&user).ok_or(Error::Removed)?;
        let one_time = cipher::unwrap_key(header, &env.ciphertext, &secret)?;
        let (raw, _) = cipher::open(&env.ciphertext, &one_time, &[])?;
        let raw = cipher::to_secret(&raw)?;
        if self.group.members.iter().all(|m| m.version >= 1) {
            cipher::derive(&raw[..], &self.hash)
        } else {
            Ok(raw)
        }
    }
}

pub(super) fn propose(
    previous: Option<&State>,
    user: i64,
    local: &SigningKey,
    fill: Entropy,
) -> Result<Vec<u8>, Error> {
    required(user > 0)?;
    let empty = Group::empty();
    let (old, last, prev, kv) = previous.map_or((&empty, -1, [0; 32], [0; 32]), |s| {
        (&s.group, s.height, s.hash, s.kv)
    });
    let key = local.verifying_key().to_bytes();
    let mut group = old.clone();
    group.members.retain(|m| m.id != user);
    group.members.push(Member {
        id: user,
        key,
        permissions: old.external,
        version: VERSION,
    });
    old.transition(&group, &key)?;
    let mut w = TlWriter::new();
    w.write_u32(BLOCK);
    w.write_raw(&[0; 64]);
    w.write_u32(1);
    w.write_int256(prev);
    vector(&mut w, 2)?;
    w.write_u32(SET_GROUP);
    group.write(&mut w)?;
    w.write_u32(SET_KEY);
    Envelope::write_new(&mut w, &group, fill)?;
    w.write_i32(last.checked_add(1).ok_or(Error::Chain)?);
    w.write_u32(PROOF);
    w.write_u32(0);
    w.write_int256(kv);
    w.write_int256(key);
    Ok(sign(w, local))
}

pub(super) fn sign(w: TlWriter, key: &SigningKey) -> Vec<u8> {
    let mut bytes = w.into_bytes();
    let signature = key.sign(&bytes).to_bytes();
    bytes[4..68].copy_from_slice(&signature);
    bytes
}

pub(super) fn canonical(server: &[u8], kind: u32) -> Result<Vec<u8>, Error> {
    let mut r = TlReader::new(server);
    check(&mut r, kind + 1)?;
    required(r.remaining() >= 64)?;
    let mut bytes = server.to_vec();
    bytes[..4].copy_from_slice(&kind.to_le_bytes());
    Ok(bytes)
}

pub(super) fn verify(mut bytes: Vec<u8>, signer: &Word) -> Result<(), Error> {
    let sig = Signature::from_slice(&bytes[4..68]).map_err(|_| Error::Signature)?;
    bytes[4..68].fill(0);
    cipher::public(signer)?
        .verify_strict(&bytes, &sig)
        .map_err(|_| Error::Signature)
}

enum Change {
    Group(Group),
    Key(Envelope),
    Value,
    Noop,
}

fn read_change(r: &mut TlReader<'_>) -> Result<Change, Error> {
    match r.read_u32()? {
        SET_GROUP => Ok(Change::Group(Group::read(r)?)),
        SET_KEY => Ok(Change::Key(Envelope::read(r)?)),
        SET_VALUE => {
            r.read_bytes_slice()?;
            r.read_bytes_slice()?;
            Ok(Change::Value)
        }
        NOOP => {
            r.read_int256()?;
            Ok(Change::Noop)
        }
        _ => Err(Error::Chain),
    }
}

/// A nonmember can only fetch a signed checkpoint. Enforce full continuity after that.
pub(super) fn accept(server: &[u8], previous: Option<&State>) -> Result<State, Error> {
    let bytes = canonical(server, BLOCK)?;
    let hash = sha256(&bytes);
    let mut r = TlReader::new(&bytes[68..]);
    let flags = r.read_u32()?;
    required(flags <= 1)?;
    let prev = r.read_int256()?;
    let n = count(&mut r, 4)?;
    let changes = (0..n)
        .map(|_| read_change(&mut r))
        .collect::<Result<Vec<_>, _>>()?;
    let height = r.read_i32()?;
    required(height >= 0)?;
    if let Some(old) = previous {
        required(old.height.checked_add(1) == Some(height) && prev == old.hash)?;
    } else if height == 0 {
        required(prev == [0; 32] && flags == 1)?;
    }
    check(&mut r, PROOF)?;
    let proof = r.read_u32()?;
    required(proof & !3 == 0)?;
    let kv = r.read_int256()?;
    let proof_group = (proof & 1 != 0).then(|| Group::read(&mut r)).transpose()?;
    let proof_key = (proof & 2 != 0)
        .then(|| Envelope::read(&mut r))
        .transpose()?;
    let signer = if flags == 1 {
        r.read_int256()?
    } else {
        let checkpoint = || {
            changes.iter().find_map(|change| match change {
                Change::Group(value) => Some(value),
                _ => None,
            })
        };
        previous
            .map(|s| &s.group)
            .or(proof_group.as_ref())
            .or_else(checkpoint)
            .and_then(|g| g.members.first())
            .ok_or(Error::Signature)?
            .key
    };
    r.finish()?;
    verify(bytes, &signer)?;
    let initial = Group::empty();
    let bootstrap = previous.is_none() && height > 0;
    let mut group = previous.map_or(&initial, |s| &s.group);
    let mut key = previous.map(|s| &s.envelope);
    if bootstrap {
        group = proof_group.as_ref().unwrap_or(&initial);
        key = proof_key.as_ref();
    }
    let mut changed = false;
    let mut values = false;
    for change in &changes {
        match change {
            Change::Group(next) => {
                if !bootstrap || changed {
                    group.transition(next, &signer)?;
                }
                group = next;
                key = None;
                changed = true;
            }
            Change::Key(envelope) => {
                required(
                    key.is_none()
                        && changed
                        && group
                            .permissions(&signer)
                            .is_some_and(|rights| rights & (ADD | REMOVE) != 0),
                )?;
                envelope.validate(group)?;
                key = Some(envelope);
            }
            Change::Value => {
                required(
                    group
                        .permissions(&signer)
                        .is_some_and(|rights| rights & VALUE != 0),
                )?;
                values = true;
            }
            Change::Noop => {}
        }
    }
    required(changed || values)?;
    if !values && !bootstrap {
        required(kv == previous.map_or([0; 32], |s| s.kv))?;
    }
    let envelope = key.ok_or(Error::Chain)?;
    envelope.validate(group)?;
    if changed {
        required(proof == 0)?;
    } else {
        required(proof_group.as_ref() == Some(group) && proof_key.as_ref() == Some(envelope))?;
    }
    Ok(State {
        height,
        hash,
        kv,
        group: group.clone(),
        envelope: envelope.clone(),
    })
}
