//! Local transport identity for a group-call join. No OS or network dependencies.

use dimpl::DtlsCertificate;
use is::IceCreds;
use zeroize::Zeroize;

use super::{
    TgCallsError, generate_self_signed_cert,
    session::{derive_u32, local_credentials},
    sha256_fingerprint_colon_hex,
};

/// A fresh audio source and its matching ICE and DTLS material.
/// Keep the offer alive for the WebRTC session. A stream-only join can drop it.
pub struct GroupCallOffer {
    certificate: DtlsCertificate,
    ice: IceCreds,
    source: u32,
}

impl GroupCallOffer {
    /// Uses a fresh entropy sample and the current Unix time from the host.
    pub fn new(entropy: &[u8; 32], now_unix_secs: u64) -> Result<Self, TgCallsError> {
        Ok(Self {
            certificate: generate_self_signed_cert(*entropy, now_unix_secs)?,
            ice: local_credentials(entropy),
            source: derive_u32(entropy, b"crangram-rtp-ssrc"),
        })
    }

    /// Nonzero RTP source in the signed representation used by Telegram.
    #[must_use]
    pub fn source(&self) -> i32 {
        self.source.cast_signed()
    }

    /// Local ICE username fragment.
    #[must_use]
    pub fn ufrag(&self) -> &str {
        &self.ice.ufrag
    }

    /// Local ICE password for this offer only.
    #[must_use]
    pub fn password(&self) -> &str {
        &self.ice.pass
    }

    /// SHA-256 fingerprint of the actual local DTLS certificate.
    #[must_use]
    pub fn fingerprint(&self) -> String {
        sha256_fingerprint_colon_hex(&self.certificate.certificate)
    }
}

impl Drop for GroupCallOffer {
    fn drop(&mut self) {
        self.certificate.private_key.zeroize();
        self.ice.pass.zeroize();
    }
}
