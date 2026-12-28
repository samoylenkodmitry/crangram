//! Where a CDN data center keeps a file, and the hashes that prove its bytes.

use std::collections::BTreeMap;

use crangram_crypto::{Aes256Ctr, constant_time_eq, sha256};
use crangram_tl::api::{functions, types};
use zeroize::Zeroize;

const AES_BLOCK_BYTES: i64 = 16;

/// Whether the known hashes prove some bytes of a file.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Proof {
    /// Each byte has a hash that matches.
    Proven,
    /// The home data center has to send the hash of this offset.
    NeedsHash(i64),
    /// A hash does not match.
    Wrong,
}

/// A file on a CDN data center after an `upload.fileCdnRedirect`.
pub(crate) struct CdnRoute {
    pub(crate) dc_id: i16,
    pub(crate) file_token: Vec<u8>,
    encryption_key: [u8; 32],
    encryption_iv: [u8; 16],
    pub(crate) hashes: BTreeMap<i64, (i32, [u8; 32])>,
}

impl Drop for CdnRoute {
    fn drop(&mut self) {
        self.encryption_key.zeroize();
        self.encryption_iv.zeroize();
    }
}

impl CdnRoute {
    pub(crate) fn from_redirect(
        mut redirect: types::upload::FileCdnRedirect,
    ) -> Result<Self, &'static str> {
        let route = Self::read(&mut redirect);
        redirect.encryption_key.zeroize();
        redirect.encryption_iv.zeroize();
        route
    }

    fn read(redirect: &mut types::upload::FileCdnRedirect) -> Result<Self, &'static str> {
        let dc_id = i16::try_from(redirect.dc_id)
            .ok()
            .filter(|&id| id > 0)
            .ok_or("invalid CDN DC ID")?;
        if redirect.file_token.is_empty() {
            return Err("empty CDN file token");
        }
        let mut route = Self {
            dc_id,
            file_token: std::mem::take(&mut redirect.file_token),
            encryption_key: redirect
                .encryption_key
                .as_slice()
                .try_into()
                .map_err(|_| "invalid CDN encryption key length")?,
            encryption_iv: redirect
                .encryption_iv
                .as_slice()
                .try_into()
                .map_err(|_| "invalid CDN encryption IV length")?,
            hashes: BTreeMap::new(),
        };
        route.add_hashes(std::mem::take(&mut redirect.file_hashes));
        Ok(route)
    }

    pub(crate) fn add_hashes(&mut self, hashes: Vec<types::FileHash>) {
        for entry in hashes {
            if entry.offset < 0 || entry.limit <= 0 {
                continue;
            }
            if let Ok(digest) = entry.hash.try_into() {
                self.hashes.insert(entry.offset, (entry.limit, digest));
            }
        }
    }

    pub(crate) fn request(&self, offset: i64, limit: i32) -> functions::upload::GetCdnFile {
        functions::upload::GetCdnFile {
            file_token: self.file_token.clone(),
            offset,
            limit,
        }
    }

    /// Decrypts `bytes` that stand at `offset` of the file.
    pub(crate) fn decrypt(&self, offset: i64, bytes: &mut [u8]) -> Result<(), &'static str> {
        let block = (offset >= 0 && offset % AES_BLOCK_BYTES == 0)
            .then(|| u32::try_from(offset / AES_BLOCK_BYTES).ok())
            .flatten()
            .ok_or("invalid CDN offset")?;
        let mut iv = self.encryption_iv;
        iv[12..16].copy_from_slice(&block.to_be_bytes());
        Aes256Ctr::new(&self.encryption_key, &iv).apply_keystream(bytes);
        iv.zeroize();
        Ok(())
    }

    /// Checks the decrypted `bytes` at `offset` of a file with `size` bytes.
    pub(crate) fn prove(&self, offset: i64, bytes: &[u8], size: u64) -> Proof {
        let last = offset.saturating_add_unsigned(bytes.len() as u64) >= size.cast_signed();
        let mut at = offset;
        let mut rest = bytes;
        while !rest.is_empty() {
            let Some((limit, digest)) = self.hashes.get(&at) else {
                return Proof::NeedsHash(at);
            };
            let limit = usize::try_from(*limit).unwrap_or(usize::MAX);
            if limit > rest.len() && !last {
                return Proof::Wrong;
            }
            let (range, tail) = rest.split_at(limit.min(rest.len()));
            if !constant_time_eq(&sha256(range), digest) {
                return Proof::Wrong;
            }
            at = at.saturating_add(range.len() as i64);
            rest = tail;
        }
        Proof::Proven
    }
}
