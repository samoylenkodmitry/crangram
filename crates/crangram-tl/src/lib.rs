//! Telegram Type Language (TL) binary codec and generated MTProto, API, and Secret Chat types.

#![deny(unsafe_code)]
#![deny(missing_docs)]

pub mod api;
pub mod mtproto;
pub mod secret;
pub mod wire;

pub use wire::{
    API_LAYER, BOOL_FALSE_ID, BOOL_TRUE_ID, GZIP_PACKED_ID, GzipPacked, MAX_DECOMPRESSED_BYTES,
    MAX_NESTING_DEPTH, MSG_CONTAINER_ID, MsgContainer, RPC_RESULT_ID, RawMessage, RawQuery,
    RpcResult, TlBareDeserialize, TlDeserialize, TlError, TlFunction, TlReader, TlSerialize,
    TlWriter, VECTOR_ID,
};
