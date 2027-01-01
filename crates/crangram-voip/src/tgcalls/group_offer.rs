//! Local transport identity for a group-call join. No OS or network dependencies.

use dimpl::DtlsCertificate;
use is::IceCreds;
use zeroize::Zeroize;

use super::{
    TgCallsError, generate_self_signed_cert,
    session::{derive_tie_breaker, derive_u32, local_credentials},
    sha256_fingerprint_colon_hex,
};

/// A fresh audio source and its matching ICE and DTLS material.
/// Keep the offer alive for the WebRTC session. A stream-only join can drop it.
pub struct GroupCallOffer {
    certificate: DtlsCertificate,
    ice: IceCreds,
    source: u32,
    tie_breaker: u64,
}

impl GroupCallOffer {
    /// Uses a fresh entropy sample and the current Unix time from the host.
    pub fn new(entropy: &[u8; 32], now_unix_secs: u64) -> Result<Self, TgCallsError> {
        Ok(Self {
            certificate: generate_self_signed_cert(*entropy, now_unix_secs)?,
            ice: local_credentials(entropy),
            tie_breaker: derive_tie_breaker(entropy),
            source: derive_u32(entropy, b"crangram-rtp-ssrc"),
        })
    }

    pub(super) fn into_transport(
        mut self,
        now: std::time::Instant,
    ) -> Result<(is::IceAgent, dimpl::Dtls), TgCallsError> {
        let certificate = DtlsCertificate {
            certificate: std::mem::take(&mut self.certificate.certificate),
            private_key: std::mem::take(&mut self.certificate.private_key),
        };
        let creds = IceCreds {
            ufrag: std::mem::take(&mut self.ice.ufrag),
            pass: std::mem::take(&mut self.ice.pass),
        };
        super::session::transport(
            certificate,
            creds,
            self.tie_breaker,
            super::SrtpRole::Server,
            now,
        )
    }

    /// Nonzero RTP source in the signed representation used by Telegram.
    #[must_use]
    pub fn source(&self) -> i32 {
        self.source.cast_signed()
    }

    /// Telegram places a primary stream and a retransmission stream after the audio SSRC.
    /// Both must be nonzero. One layer needs one FID pair and no SIM group.
    #[must_use]
    pub fn camera_sources(&self) -> Option<[i32; 2]> {
        let primary = self.source.checked_add(1)?;
        Some([primary.cast_signed(), primary.checked_add(1)?.cast_signed()])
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
