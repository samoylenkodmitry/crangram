//! Streaming AES-256-CTR with a 128-bit big-endian counter.

use core::hint::black_box;

use aes::{
    Aes256,
    cipher::{BlockEncrypt, KeyInit, generic_array::GenericArray},
};
use zeroize::{Zeroize, ZeroizeOnDrop};

const BLOCK_SIZE: usize = 16;

/// Streaming AES-256-CTR cipher used by Telegram Obfuscated2 transport and media streams.
pub struct Aes256Ctr {
    cipher: Aes256,
    counter: [u8; BLOCK_SIZE],
    keystream: [u8; BLOCK_SIZE],
    offset: usize,
}

impl Aes256Ctr {
    /// Creates a new AES-256-CTR stream cipher initialized with `key` and 128-bit big-endian `iv`.
    #[must_use]
    pub fn new(key: &[u8; 32], iv: &[u8; 16]) -> Self {
        Self {
            cipher: Aes256::new(GenericArray::from_slice(key)),
            counter: *iv,
            keystream: [0u8; BLOCK_SIZE],
            offset: BLOCK_SIZE,
        }
    }

    /// XORs `data` in place with the next bytes of the CTR keystream.
    pub fn apply_keystream(&mut self, data: &mut [u8]) {
        for byte in data {
            if self.offset == BLOCK_SIZE {
                self.refill();
            }
            *byte ^= self.keystream[self.offset];
            self.offset += 1;
        }
    }

    fn refill(&mut self) {
        self.keystream = self.counter;
        self.cipher
            .encrypt_block(GenericArray::from_mut_slice(&mut self.keystream));
        let next = u128::from_be_bytes(self.counter).wrapping_add(1);
        self.counter = next.to_be_bytes();
        self.offset = 0;
    }
}

impl Drop for Aes256Ctr {
    fn drop(&mut self) {
        self.cipher = Aes256::new(&GenericArray::default());
        let _ = black_box(&mut self.cipher);
        self.counter.zeroize();
        self.keystream.zeroize();
        self.offset.zeroize();
    }
}

impl ZeroizeOnDrop for Aes256Ctr {}
