//! Sans-I/O pure-Rust MTProto 2.0 transport, auth key exchange, session, and RPC multiplexer.

#![deny(unsafe_code)]
#![deny(missing_docs)]

mod dc;
mod error;
mod handshake;
mod rpc_error;
mod session;
mod transport;

pub use dc::{
    DEFAULT_DC_PORT, DcEndpoint, DcId, Environment, PRODUCTION_DCS, TEST_DC_OFFSET, TEST_DCS,
    dc_endpoint,
};
pub use error::MtprotoError;
pub use handshake::{
    AuthHandshake, HandshakeResult, HandshakeStep, unwrap_unencrypted, wrap_unencrypted,
};
pub use rpc_error::RpcErrorInfo;
pub use session::{ConnectionConfig, MsgId, MsgIdGenerator, MtprotoSession, SessionEvent};
pub use transport::{TransportCodec, TransportMode};
