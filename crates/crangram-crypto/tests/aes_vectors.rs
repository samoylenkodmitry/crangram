//! The AES modes give the published and independently computed answers.

use crangram_crypto::{Aes256Ctr, aes256_ige_decrypt, aes256_ige_encrypt};

fn bytes(hex: &str) -> Vec<u8> {
    hex.as_bytes()
        .chunks(2)
        .map(|pair| {
            let pair = core::str::from_utf8(pair).expect("hex digits");
            u8::from_str_radix(pair, 16).expect("a hex byte")
        })
        .collect()
}

/// NIST SP 800-38A, F.5.5 CTR-AES256.Encrypt.
#[test]
fn ctr_gives_the_answer_of_nist_for_any_split_of_the_stream() {
    let key = bytes("603deb1015ca71be2b73aef0857d77811f352c073b6108d72d9810a30914dff4");
    let key: [u8; 32] = key.try_into().expect("32 bytes");
    let counter = bytes("f0f1f2f3f4f5f6f7f8f9fafbfcfdfeff");
    let counter: [u8; 16] = counter.try_into().expect("16 bytes");
    let plain = bytes(concat!(
        "6bc1bee22e409f96e93d7e117393172a",
        "ae2d8a571e03ac9c9eb76fac45af8e51",
        "30c81c46a35ce411e5fbc1191a0a52ef",
        "f69f2445df4f9b17ad2b417be66c3710",
    ));
    let sealed = bytes(concat!(
        "601ec313775789a5b7a7f504bbf3d228",
        "f443e3ca4d62b59aca84e990cacaf5c5",
        "2b0930daa23de94ce87017ba2d84988d",
        "dfc9c58db67aada613c2dd08457941a6",
    ));
    for split in 0..=plain.len() {
        let mut data = plain.clone();
        let mut ctr = Aes256Ctr::new(&key, &counter);
        let (head, tail) = data.split_at_mut(split);
        ctr.apply_keystream(head);
        ctr.apply_keystream(tail);
        assert_eq!(data, sealed, "the stream was cut at byte {split}");
    }
}

/// The answer comes from the ECB mode of OpenSSL and the definition of IGE.
#[test]
fn ige_gives_the_answer_of_openssl_and_opens_it_again() {
    let key: [u8; 32] = core::array::from_fn(|i| i as u8);
    let iv: [u8; 32] = core::array::from_fn(|i| 32 + i as u8);
    let plain: Vec<u8> = (0..64_u8)
        .map(|i| i.wrapping_mul(7).wrapping_add(3))
        .collect();
    let sealed = aes256_ige_encrypt(&key, &iv, &plain).expect("whole blocks");
    assert_eq!(
        sealed,
        bytes(concat!(
            "62dde7a435afbc7bc6b16a3b7de42d3e",
            "aeb02459b457bf8ea35b5a86e0fb4e58",
            "93593375f49ab3b91e6e1cff638a85f9",
            "500b4eacc2a0f85ad429fa84c07271c2",
        ))
    );
    let opened = aes256_ige_decrypt(&key, &iv, &sealed).expect("whole blocks");
    assert_eq!(opened, plain);
}
