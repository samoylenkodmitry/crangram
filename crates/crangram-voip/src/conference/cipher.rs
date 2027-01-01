//! The key envelope and media packet formats share the same authenticated payload.
use crangram_crypto::{aes256_cbc_decrypt, aes256_cbc_encrypt, constant_time_eq};
use ed25519_dalek::{SigningKey, VerifyingKey};
use hmac::{Hmac, Mac};
use sha2::{Sha256, Sha512};
use zeroize::Zeroizing;

use super::{ConferenceError as Error, Entropy};
pub(super) type Word = [u8; 32];
pub(super) type Secret = Zeroizing<Word>;

pub(super) fn random(fill: Entropy) -> Result<Secret, Error> {
    let mut bytes = Secret::default();
    if !fill(&mut bytes[..]) {
        return Err(Error::Entropy);
    }
    Ok(bytes)
}

pub(super) fn signing_key(fill: Entropy) -> Result<SigningKey, Error> {
    let seed = random(fill)?;
    Ok(SigningKey::from_bytes(&seed))
}

pub(super) fn public(bytes: &Word) -> Result<VerifyingKey, Error> {
    let key = VerifyingKey::from_bytes(bytes).map_err(|_| Error::Signature)?;
    let point = key.to_edwards();
    if key.is_weak() || !point.is_torsion_free() || point.compress().to_bytes() != *bytes {
        return Err(Error::Signature);
    }
    Ok(key)
}

fn expand(secret: &[u8], context: &[u8]) -> Result<Zeroizing<[u8; 64]>, Error> {
    let mut mac = Hmac::<Sha512>::new_from_slice(secret).map_err(|_| Error::Authentication)?;
    mac.update(context);
    Ok(Zeroizing::new(mac.finalize().into_bytes().into()))
}

pub(super) fn derive(secret: &[u8], context: &[u8]) -> Result<Secret, Error> {
    let mut word = Secret::default();
    word.copy_from_slice(&expand(secret, context)?[..32]);
    Ok(word)
}

pub(super) fn agreement(local: &SigningKey, recipient: &Word) -> Result<Secret, Error> {
    let scalar = Zeroizing::new(local.to_scalar_bytes());
    let point = public(recipient)?.to_montgomery().mul_clamped(*scalar);
    let shared = Zeroizing::new(point.to_bytes());
    if constant_time_eq(&shared[..], &[0; 32]) {
        return Err(Error::Authentication);
    }
    derive(b"tde2e_shared_secret", &shared[..])
}

fn tag(key: &[u8], padded: &[u8], extra: &[u8]) -> Result<Word, Error> {
    let len = i32::try_from(extra.len()).map_err(|_| Error::Packet)?;
    let mut mac = Hmac::<Sha256>::new_from_slice(key).map_err(|_| Error::Authentication)?;
    mac.update(padded);
    mac.update(extra);
    mac.update(&len.to_le_bytes());
    Ok(mac.finalize().into_bytes().into())
}

struct KeyIv(Zeroizing<[u8; 64]>);

impl KeyIv {
    fn new(key: &[u8], envelope: &[u8]) -> Result<Self, Error> {
        Ok(Self(expand(key, envelope.get(..16).ok_or(Error::Packet)?)?))
    }

    fn encrypt(&self, input: &[u8]) -> Result<Vec<u8>, Error> {
        let key = self.0[..32].try_into().map_err(|_| Error::Packet)?;
        let iv = self.0[32..48].try_into().map_err(|_| Error::Packet)?;
        aes256_cbc_encrypt(key, iv, input).map_err(|_| Error::Packet)
    }

    fn decrypt(&self, input: &[u8]) -> Result<Zeroizing<Vec<u8>>, Error> {
        let key = self.0[..32].try_into().map_err(|_| Error::Packet)?;
        let iv = self.0[32..48].try_into().map_err(|_| Error::Packet)?;
        aes256_cbc_decrypt(key, iv, input)
            .map(Zeroizing::new)
            .map_err(|_| Error::Packet)
    }
}

pub(super) fn wrap(key: &Word, envelope: &[u8], secret: &Word) -> Result<Word, Error> {
    let subkey = derive(secret, b"tde2e_encrypt_header")?;
    KeyIv::new(&subkey[..], envelope)?
        .encrypt(key)?
        .try_into()
        .map_err(|_| Error::Packet)
}

pub(super) fn unwrap_key(header: &Word, envelope: &[u8], secret: &Word) -> Result<Secret, Error> {
    let subkey = derive(secret, b"tde2e_encrypt_header")?;
    let decoded = KeyIv::new(&subkey[..], envelope)?.decrypt(header)?;
    to_secret(&decoded)
}

pub(super) fn to_secret(bytes: &[u8]) -> Result<Secret, Error> {
    Ok(Zeroizing::new(bytes.try_into().map_err(|_| Error::Packet)?))
}

pub(super) fn seal(
    data: &[u8],
    key: &Word,
    extra: &[u8],
    fill: Entropy,
) -> Result<(Vec<u8>, Word), Error> {
    // One mandatory padding block, then align to the next AES block boundary.
    let pad = 16 + (16 - data.len() % 16) % 16;
    let mut input = Zeroizing::new(vec![0; pad + data.len()]);
    input[0] = pad as u8;
    if !fill(&mut input[1..pad]) {
        return Err(Error::Entropy);
    }
    input[pad..].copy_from_slice(data);
    let keys = expand(key, b"tde2e_encrypt_data")?;
    let id = tag(&keys[32..], &input, extra)?;
    let encrypted = KeyIv::new(&keys[..32], &id)?.encrypt(&input)?;
    let mut message = Vec::with_capacity(16 + encrypted.len());
    message.extend_from_slice(&id[..16]);
    message.extend_from_slice(&encrypted);
    Ok((message, id))
}

pub(super) fn open(
    data: &[u8],
    key: &Word,
    extra: &[u8],
) -> Result<(Zeroizing<Vec<u8>>, Word), Error> {
    let keys = expand(key, b"tde2e_encrypt_data")?;
    let (id, encrypted) = data.split_at_checked(16).ok_or(Error::Packet)?;
    let mut plain = KeyIv::new(&keys[..32], id)?.decrypt(encrypted)?;
    let expected = tag(&keys[32..], &plain, extra)?;
    if !constant_time_eq(id, &expected[..16]) {
        return Err(Error::Authentication);
    }
    let pad = usize::from(*plain.first().ok_or(Error::Packet)?);
    if !(16..=31).contains(&pad) || pad > plain.len() {
        return Err(Error::Packet);
    }
    plain.drain(..pad);
    Ok((plain, expected))
}
