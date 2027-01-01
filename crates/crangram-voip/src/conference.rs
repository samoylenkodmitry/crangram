//! [Telegram E2E calls](https://core.telegram.org/api/end-to-end/group-calls).
//! The owner provides entropy and monotonic timestamps. No network or filesystem access.
mod chain;
mod cipher;
mod packet;
mod session;
mod verification;

pub use session::{Conference, ConferenceError, Entropy};
pub use verification::VerificationProgress;
