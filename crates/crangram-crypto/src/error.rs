//! Error types returned by cryptographic operations.

use thiserror::Error;

/// Errors produced by `crangram-crypto` primitives and protocol validations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum CryptoError {
    /// Input buffer or integer length did not meet the operation's requirement.
    #[error("invalid input length")]
    InvalidLength,
    /// Padding length or padding entropy did not satisfy the framing rule.
    #[error("invalid padding")]
    InvalidPadding,
    /// Key material or modulus representation was invalid.
    #[error("invalid key")]
    InvalidKey,
    /// Diffie-Hellman prime `p` or generator `g` failed safe-prime validation.
    #[error("invalid Diffie-Hellman prime or generator")]
    InvalidDhPrime,
    /// Diffie-Hellman public value or private exponent failed bounds validation.
    #[error("invalid Diffie-Hellman exponent or public value")]
    InvalidDhExponent,
    /// Pollard's rho factorization failed to split the given `pq` value.
    #[error("failed to factorize pq")]
    FactorizationFailed,
    /// None of the server-offered RSA key fingerprints matched a known key.
    #[error("matching RSA public key not found")]
    RsaKeyNotFound,
    /// Decrypted MTProto message key did not match the computed message key.
    #[error("message key mismatch")]
    MsgKeyMismatch,
    /// SRP-6a parameter validation or intermediate check failed.
    #[error("invalid SRP parameter")]
    SrpInvalidParam,
    /// Underlying cipher or encryption framing operation failed.
    #[error("cipher operation failed")]
    CipherError,
}
