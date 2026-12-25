//! Binary Telegram Type Language (TL) wire codec, traits, and MTProto envelope types.

use miniz_oxide::{deflate, inflate};
use thiserror::Error;

pub use crate::api::API_LAYER;

/// Constructor ID for TL `boolTrue`.
pub const BOOL_TRUE_ID: u32 = 0x9972_75b5;

/// Constructor ID for TL `boolFalse`.
pub const BOOL_FALSE_ID: u32 = 0xbc79_9737;

/// Constructor ID for boxed TL `Vector<T>`.
pub const VECTOR_ID: u32 = 0x1cb5_c415;

/// Constructor ID for MTProto `msg_container`.
pub const MSG_CONTAINER_ID: u32 = 0x73f1_f8dc;

/// Constructor ID for MTProto `rpc_result`.
pub const RPC_RESULT_ID: u32 = 0xf35c_6d01;

/// Constructor ID for MTProto `gzip_packed`.
pub const GZIP_PACKED_ID: u32 = 0x3072_cfa1;

/// Maximum recursive nesting depth permitted while decoding TL payloads.
pub const MAX_NESTING_DEPTH: usize = 64;

/// Maximum output size permitted when inflating `gzip_packed` payloads (64 MiB).
pub const MAX_DECOMPRESSED_BYTES: usize = 64 * 1024 * 1024;

// Maximum byte length representable in a 24-bit TL byte-string length prefix.
const MAX_TL_BYTES_LEN: usize = 0x00ff_ffff;

/// Errors produced while decoding TL binary payloads or decompressing envelopes.
#[derive(Error, Debug, Clone, PartialEq, Eq)]
pub enum TlError {
    /// Input buffer ended before the expected value was complete.
    #[error("unexpected end of TL input")]
    UnexpectedEof,
    /// Encountered a constructor ID that does not match the expected type.
    #[error("invalid TL constructor id: 0x{0:08x}")]
    InvalidConstructor(u32),
    /// Encountered a constructor ID other than `boolTrue` or `boolFalse`.
    #[error("invalid TL bool constructor id: 0x{0:08x}")]
    InvalidBool(u32),
    /// A TL string field did not contain valid UTF-8.
    #[error("invalid UTF-8 in TL string")]
    InvalidStringUtf8,
    /// A length prefix or count was negative or used the reserved `0xff` marker.
    #[error("invalid TL length")]
    InvalidLength,
    /// Decoding finished with unconsumed bytes left in the buffer.
    #[error("unexpected trailing bytes in TL input: {0}")]
    TrailingBytes(usize),
    /// Decompressing a `gzip_packed` envelope failed or failed integrity checks.
    #[error("gzip decompression failed: {0}")]
    DecompressFailed(String),
    /// Input nesting exceeded [`MAX_NESTING_DEPTH`].
    #[error("TL nesting depth limit exceeded")]
    NestingLimit,
}

/// Trait implemented by TL constructors, enums, functions, and wire primitives that serialize to bytes.
pub trait TlSerialize {
    /// Returns the 32-bit TL constructor ID for boxed serialization.
    fn constructor_id(&self) -> u32;

    /// Writes the bare body (without constructor ID) into `writer`.
    fn serialize_bare(&self, writer: &mut TlWriter);

    /// Writes the constructor ID followed by the bare body into `writer`.
    fn serialize_boxed(&self, writer: &mut TlWriter) {
        writer.write_u32(self.constructor_id());
        self.serialize_bare(writer);
    }

    /// Serializes this value in boxed form into a newly allocated `Vec<u8>`.
    fn to_bytes(&self) -> Vec<u8> {
        let mut writer = TlWriter::new();
        self.serialize_boxed(&mut writer);
        writer.into_bytes()
    }
}

/// Trait implemented by TL types that can be decoded from a boxed wire representation.
pub trait TlDeserialize: Sized {
    /// Reads a boxed TL value (constructor ID + body, or bare wire primitive) from `reader`.
    fn deserialize_boxed(reader: &mut TlReader<'_>) -> Result<Self, TlError>;

    /// Decodes a complete buffer in boxed form, returning [`TlError::TrailingBytes`] if input remains.
    fn from_bytes(bytes: &[u8]) -> Result<Self, TlError> {
        let mut reader = TlReader::new(bytes);
        let value = Self::deserialize_boxed(&mut reader)?;
        reader.finish()?;
        Ok(value)
    }
}

/// Trait implemented by TL types that can be decoded given an already-read constructor ID.
pub trait TlBareDeserialize: Sized {
    /// Reads the bare body of a TL value whose constructor ID is `ctor_id`.
    fn deserialize_bare(reader: &mut TlReader<'_>, ctor_id: u32) -> Result<Self, TlError>;
}

/// Trait implemented by TL RPC functions linking each request to its typed response.
pub trait TlFunction: TlSerialize {
    /// Expected boxed return type decoded from the server's `rpc_result`.
    type Return: TlDeserialize;

    /// 32-bit constructor ID of the RPC function.
    const CONSTRUCTOR_ID: u32;
}

/// Sequential binary writer producing Telegram TL wire encoding.
#[derive(Debug, Default, Clone)]
pub struct TlWriter {
    buf: Vec<u8>,
}

impl TlWriter {
    /// Creates an empty writer.
    #[must_use]
    pub const fn new() -> Self {
        Self { buf: Vec::new() }
    }

    /// Creates an empty writer with the given initial byte capacity.
    #[must_use]
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            buf: Vec::with_capacity(capacity),
        }
    }

    /// Writes a little-endian unsigned 32-bit integer.
    pub fn write_u32(&mut self, value: u32) {
        self.buf.extend_from_slice(&value.to_le_bytes());
    }

    /// Writes a little-endian signed 32-bit integer.
    pub fn write_i32(&mut self, value: i32) {
        self.buf.extend_from_slice(&value.to_le_bytes());
    }

    /// Writes a little-endian unsigned 64-bit integer.
    pub fn write_u64(&mut self, value: u64) {
        self.buf.extend_from_slice(&value.to_le_bytes());
    }

    /// Writes a little-endian signed 64-bit integer.
    pub fn write_i64(&mut self, value: i64) {
        self.buf.extend_from_slice(&value.to_le_bytes());
    }

    /// Writes a little-endian IEEE 754 64-bit floating-point number.
    pub fn write_f64(&mut self, value: f64) {
        self.buf.extend_from_slice(&value.to_le_bytes());
    }

    /// Writes a boxed TL `Bool` (`boolTrue` or `boolFalse`).
    pub fn write_bool(&mut self, value: bool) {
        self.write_u32(if value { BOOL_TRUE_ID } else { BOOL_FALSE_ID });
    }

    /// Writes a 128-bit integer in raw byte order.
    pub fn write_int128(&mut self, value: [u8; 16]) {
        self.buf.extend_from_slice(&value);
    }

    /// Writes a 256-bit integer in raw byte order.
    pub fn write_int256(&mut self, value: [u8; 32]) {
        self.buf.extend_from_slice(&value);
    }

    /// Writes a TL byte string using exact 1-byte or `0xfe` + 3-byte length framing padded to 4 bytes.
    pub fn write_bytes(&mut self, data: &[u8]) {
        // TL byte-string framing encodes lengths in 24 bits; truncate length and payload together
        // so the stream framing always remains self-consistent.
        let capped_len = data.len().min(MAX_TL_BYTES_LEN);
        let payload = &data[..capped_len];
        let header_len = if capped_len < 254 {
            #[expect(
                clippy::cast_possible_truncation,
                reason = "capped_len < 254 fits in u8"
            )]
            self.buf.push(capped_len as u8);
            1
        } else {
            #[expect(
                clippy::cast_possible_truncation,
                reason = "capped_len <= MAX_TL_BYTES_LEN fits in u32"
            )]
            let le = (capped_len as u32).to_le_bytes();
            self.buf.extend_from_slice(&[0xfe, le[0], le[1], le[2]]);
            4
        };
        self.buf.extend_from_slice(payload);
        let pad = (4 - ((header_len + capped_len) % 4)) % 4;
        if pad > 0 {
            self.buf.resize(self.buf.len() + pad, 0);
        }
    }

    /// Writes a UTF-8 string using TL byte-string framing.
    pub fn write_str(&mut self, value: &str) {
        self.write_bytes(value.as_bytes());
    }

    /// Writes a boxed TL `Vector<T>` (`#1cb5c415` + `i32` count + boxed items).
    pub fn write_vector<T: TlSerialize>(&mut self, items: &[T]) {
        self.write_u32(VECTOR_ID);
        self.write_bare_vector(items);
    }

    /// Writes a bare TL `vector<T>` (`i32` count + boxed items).
    pub fn write_bare_vector<T: TlSerialize>(&mut self, items: &[T]) {
        let count = i32::try_from(items.len()).unwrap_or(i32::MAX);
        self.write_i32(count);
        for item in &items[..count.max(0).unsigned_abs() as usize] {
            item.serialize_boxed(self);
        }
    }

    /// Writes a bare TL `vector<t>` (`i32` count + bare items without constructor IDs).
    pub fn write_bare_vector_items<T: TlSerialize>(&mut self, items: &[T]) {
        let count = i32::try_from(items.len()).unwrap_or(i32::MAX);
        self.write_i32(count);
        for item in &items[..count.max(0).unsigned_abs() as usize] {
            item.serialize_bare(self);
        }
    }

    /// Writes a boxed TL `Vector<bytes>`.
    pub fn write_bytes_vector(&mut self, items: &[Vec<u8>]) {
        self.write_u32(VECTOR_ID);
        self.write_bare_bytes_vector(items);
    }

    /// Writes a bare TL `vector<bytes>`.
    pub fn write_bare_bytes_vector(&mut self, items: &[Vec<u8>]) {
        let count = i32::try_from(items.len()).unwrap_or(i32::MAX);
        self.write_i32(count);
        for item in &items[..count.max(0).unsigned_abs() as usize] {
            self.write_bytes(item);
        }
    }

    /// Appends raw unframed bytes directly to the output buffer.
    pub fn write_raw(&mut self, data: &[u8]) {
        self.buf.extend_from_slice(data);
    }

    /// Consumes the writer and returns the encoded byte buffer.
    #[must_use]
    pub fn into_bytes(self) -> Vec<u8> {
        self.buf
    }

    /// Returns the bytes written so far.
    #[must_use]
    pub fn as_slice(&self) -> &[u8] {
        &self.buf
    }

    /// Returns the number of bytes written so far.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.buf.len()
    }

    /// Returns `true` when no bytes have been written.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.buf.is_empty()
    }
}

/// Sequential binary reader decoding Telegram TL wire encoding with nesting bounds.
#[derive(Debug, Clone)]
pub struct TlReader<'a> {
    buf: &'a [u8],
    pos: usize,
    depth: usize,
}

impl<'a> TlReader<'a> {
    /// Creates a reader positioned at byte 0 of `buf`.
    #[must_use]
    pub const fn new(buf: &'a [u8]) -> Self {
        Self {
            buf,
            pos: 0,
            depth: 0,
        }
    }

    /// Reads a little-endian unsigned 32-bit integer.
    pub fn read_u32(&mut self) -> Result<u32, TlError> {
        let bytes = self.read_raw_slice(4)?;
        let arr: [u8; 4] = bytes.try_into().map_err(|_| TlError::UnexpectedEof)?;
        Ok(u32::from_le_bytes(arr))
    }

    /// Returns the next little-endian `u32` without advancing the cursor.
    pub fn peek_u32(&self) -> Result<u32, TlError> {
        let end = self.pos.checked_add(4).ok_or(TlError::UnexpectedEof)?;
        let bytes = self.buf.get(self.pos..end).ok_or(TlError::UnexpectedEof)?;
        let arr: [u8; 4] = bytes.try_into().map_err(|_| TlError::UnexpectedEof)?;
        Ok(u32::from_le_bytes(arr))
    }

    /// Reads a little-endian signed 32-bit integer.
    pub fn read_i32(&mut self) -> Result<i32, TlError> {
        let bytes = self.read_raw_slice(4)?;
        let arr: [u8; 4] = bytes.try_into().map_err(|_| TlError::UnexpectedEof)?;
        Ok(i32::from_le_bytes(arr))
    }

    /// Reads a little-endian unsigned 64-bit integer.
    pub fn read_u64(&mut self) -> Result<u64, TlError> {
        let bytes = self.read_raw_slice(8)?;
        let arr: [u8; 8] = bytes.try_into().map_err(|_| TlError::UnexpectedEof)?;
        Ok(u64::from_le_bytes(arr))
    }

    /// Reads a little-endian signed 64-bit integer.
    pub fn read_i64(&mut self) -> Result<i64, TlError> {
        let bytes = self.read_raw_slice(8)?;
        let arr: [u8; 8] = bytes.try_into().map_err(|_| TlError::UnexpectedEof)?;
        Ok(i64::from_le_bytes(arr))
    }

    /// Reads a little-endian IEEE 754 64-bit floating-point number.
    pub fn read_f64(&mut self) -> Result<f64, TlError> {
        let bytes = self.read_raw_slice(8)?;
        let arr: [u8; 8] = bytes.try_into().map_err(|_| TlError::UnexpectedEof)?;
        Ok(f64::from_le_bytes(arr))
    }

    /// Reads a boxed TL `Bool` (`boolTrue` or `boolFalse`).
    pub fn read_bool(&mut self) -> Result<bool, TlError> {
        match self.read_u32()? {
            BOOL_TRUE_ID => Ok(true),
            BOOL_FALSE_ID => Ok(false),
            other => Err(TlError::InvalidBool(other)),
        }
    }

    /// Reads a 128-bit integer in raw byte order.
    pub fn read_int128(&mut self) -> Result<[u8; 16], TlError> {
        let bytes = self.read_raw_slice(16)?;
        bytes.try_into().map_err(|_| TlError::UnexpectedEof)
    }

    /// Reads a 256-bit integer in raw byte order.
    pub fn read_int256(&mut self) -> Result<[u8; 32], TlError> {
        let bytes = self.read_raw_slice(32)?;
        bytes.try_into().map_err(|_| TlError::UnexpectedEof)
    }

    /// Reads a TL byte string without copying the payload.
    pub fn read_bytes_slice(&mut self) -> Result<&'a [u8], TlError> {
        let first = *self
            .read_raw_slice(1)?
            .first()
            .ok_or(TlError::UnexpectedEof)?;
        let (len, header_len) = if first < 254 {
            (usize::from(first), 1usize)
        } else if first == 254 {
            let ext = self.read_raw_slice(3)?;
            let [b0, b1, b2] = *ext else {
                return Err(TlError::UnexpectedEof);
            };
            (u32::from_le_bytes([b0, b1, b2, 0]) as usize, 4usize)
        } else {
            return Err(TlError::InvalidLength);
        };
        let pad = (4 - ((header_len + len) % 4)) % 4;
        let payload = self.read_raw_slice(len)?;
        let _padding = self.read_raw_slice(pad)?;
        Ok(payload)
    }

    /// Reads a TL byte string into an owned `Vec<u8>`.
    pub fn read_bytes(&mut self) -> Result<Vec<u8>, TlError> {
        Ok(self.read_bytes_slice()?.to_vec())
    }

    /// Reads a UTF-8 TL string.
    pub fn read_str(&mut self) -> Result<String, TlError> {
        let bytes = self.read_bytes_slice()?;
        std::str::from_utf8(bytes)
            .map(str::to_owned)
            .map_err(|_| TlError::InvalidStringUtf8)
    }

    /// Reads a boxed TL `Vector<T>`.
    pub fn read_vector<T: TlDeserialize>(&mut self) -> Result<Vec<T>, TlError> {
        let ctor = self.read_u32()?;
        if ctor != VECTOR_ID {
            return Err(TlError::InvalidConstructor(ctor));
        }
        self.read_bare_vector()
    }

    /// Reads a bare TL `vector<T>` whose elements are boxed.
    pub fn read_bare_vector<T: TlDeserialize>(&mut self) -> Result<Vec<T>, TlError> {
        self.with_nesting(|reader| {
            let count = reader.read_count()?;
            let mut items = Vec::with_capacity(count.min(reader.remaining() / 4));
            for _ in 0..count {
                items.push(T::deserialize_boxed(reader)?);
            }
            Ok(items)
        })
    }

    /// Reads a bare TL `vector<t>` whose elements are bare with constructor ID `ctor_id`.
    pub fn read_bare_vector_items<T: TlBareDeserialize>(
        &mut self,
        ctor_id: u32,
    ) -> Result<Vec<T>, TlError> {
        self.with_nesting(|reader| {
            let count = reader.read_count()?;
            let mut items = Vec::with_capacity(count.min(reader.remaining() / 4));
            for _ in 0..count {
                items.push(T::deserialize_bare(reader, ctor_id)?);
            }
            Ok(items)
        })
    }

    /// Reads a boxed TL `Vector<bytes>`.
    pub fn read_bytes_vector(&mut self) -> Result<Vec<Vec<u8>>, TlError> {
        let ctor = self.read_u32()?;
        if ctor != VECTOR_ID {
            return Err(TlError::InvalidConstructor(ctor));
        }
        self.read_bare_bytes_vector()
    }

    /// Reads a bare TL `vector<bytes>`.
    pub fn read_bare_bytes_vector(&mut self) -> Result<Vec<Vec<u8>>, TlError> {
        self.with_nesting(|reader| {
            let count = reader.read_count()?;
            let mut items = Vec::with_capacity(count.min(reader.remaining() / 4));
            for _ in 0..count {
                items.push(reader.read_bytes()?);
            }
            Ok(items)
        })
    }

    /// Reads `len` raw unframed bytes into an owned `Vec<u8>`.
    pub fn read_raw(&mut self, len: usize) -> Result<Vec<u8>, TlError> {
        Ok(self.read_raw_slice(len)?.to_vec())
    }

    /// Reads `len` raw unframed bytes without copying.
    pub fn read_raw_slice(&mut self, len: usize) -> Result<&'a [u8], TlError> {
        let end = self.pos.checked_add(len).ok_or(TlError::UnexpectedEof)?;
        let slice = self.buf.get(self.pos..end).ok_or(TlError::UnexpectedEof)?;
        self.pos = end;
        Ok(slice)
    }

    /// Returns the number of unread bytes remaining.
    #[must_use]
    pub const fn remaining(&self) -> usize {
        self.buf.len().saturating_sub(self.pos)
    }

    /// Returns `true` when all bytes have been consumed.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.remaining() == 0
    }

    /// Returns the current byte offset from the beginning of the input slice.
    #[must_use]
    pub const fn position(&self) -> usize {
        self.pos
    }

    /// Returns [`TlError::TrailingBytes`] if any bytes remain unread.
    pub const fn finish(&self) -> Result<(), TlError> {
        let rem = self.remaining();
        if rem == 0 {
            Ok(())
        } else {
            Err(TlError::TrailingBytes(rem))
        }
    }

    /// Increments the nesting depth counter, returning [`TlError::NestingLimit`] if exceeded.
    pub const fn enter_nesting(&mut self) -> Result<(), TlError> {
        if self.depth >= MAX_NESTING_DEPTH {
            return Err(TlError::NestingLimit);
        }
        self.depth += 1;
        Ok(())
    }

    /// Decrements the nesting depth counter.
    pub const fn leave_nesting(&mut self) {
        self.depth = self.depth.saturating_sub(1);
    }

    /// Runs `f` inside a tracked nesting level, always balancing the depth counter on exit.
    pub fn with_nesting<T>(
        &mut self,
        f: impl FnOnce(&mut Self) -> Result<T, TlError>,
    ) -> Result<T, TlError> {
        self.enter_nesting()?;
        let result = f(self);
        self.leave_nesting();
        result
    }

    fn read_count(&mut self) -> Result<usize, TlError> {
        let raw = self.read_i32()?;
        usize::try_from(raw).map_err(|_| TlError::InvalidLength)
    }
}

impl TlSerialize for i32 {
    fn constructor_id(&self) -> u32 {
        0
    }

    fn serialize_bare(&self, writer: &mut TlWriter) {
        writer.write_i32(*self);
    }

    fn serialize_boxed(&self, writer: &mut TlWriter) {
        writer.write_i32(*self);
    }
}

impl TlDeserialize for i32 {
    fn deserialize_boxed(reader: &mut TlReader<'_>) -> Result<Self, TlError> {
        reader.read_i32()
    }
}

impl TlSerialize for u32 {
    fn constructor_id(&self) -> u32 {
        0
    }

    fn serialize_bare(&self, writer: &mut TlWriter) {
        writer.write_u32(*self);
    }

    fn serialize_boxed(&self, writer: &mut TlWriter) {
        writer.write_u32(*self);
    }
}

impl TlDeserialize for u32 {
    fn deserialize_boxed(reader: &mut TlReader<'_>) -> Result<Self, TlError> {
        reader.read_u32()
    }
}

impl TlSerialize for i64 {
    fn constructor_id(&self) -> u32 {
        0
    }

    fn serialize_bare(&self, writer: &mut TlWriter) {
        writer.write_i64(*self);
    }

    fn serialize_boxed(&self, writer: &mut TlWriter) {
        writer.write_i64(*self);
    }
}

impl TlDeserialize for i64 {
    fn deserialize_boxed(reader: &mut TlReader<'_>) -> Result<Self, TlError> {
        reader.read_i64()
    }
}

impl TlSerialize for f64 {
    fn constructor_id(&self) -> u32 {
        0
    }

    fn serialize_bare(&self, writer: &mut TlWriter) {
        writer.write_f64(*self);
    }

    fn serialize_boxed(&self, writer: &mut TlWriter) {
        writer.write_f64(*self);
    }
}

impl TlDeserialize for f64 {
    fn deserialize_boxed(reader: &mut TlReader<'_>) -> Result<Self, TlError> {
        reader.read_f64()
    }
}

impl TlSerialize for bool {
    fn constructor_id(&self) -> u32 {
        if *self { BOOL_TRUE_ID } else { BOOL_FALSE_ID }
    }

    fn serialize_bare(&self, _writer: &mut TlWriter) {}
}

impl TlDeserialize for bool {
    fn deserialize_boxed(reader: &mut TlReader<'_>) -> Result<Self, TlError> {
        reader.read_bool()
    }
}

impl TlBareDeserialize for bool {
    fn deserialize_bare(_reader: &mut TlReader<'_>, ctor_id: u32) -> Result<Self, TlError> {
        match ctor_id {
            BOOL_TRUE_ID => Ok(true),
            BOOL_FALSE_ID => Ok(false),
            other => Err(TlError::InvalidBool(other)),
        }
    }
}

impl TlSerialize for String {
    fn constructor_id(&self) -> u32 {
        0
    }

    fn serialize_bare(&self, writer: &mut TlWriter) {
        writer.write_str(self);
    }

    fn serialize_boxed(&self, writer: &mut TlWriter) {
        writer.write_str(self);
    }
}

impl TlDeserialize for String {
    fn deserialize_boxed(reader: &mut TlReader<'_>) -> Result<Self, TlError> {
        reader.read_str()
    }
}

impl TlSerialize for [u8; 16] {
    fn constructor_id(&self) -> u32 {
        0
    }

    fn serialize_bare(&self, writer: &mut TlWriter) {
        writer.write_int128(*self);
    }

    fn serialize_boxed(&self, writer: &mut TlWriter) {
        writer.write_int128(*self);
    }
}

impl TlDeserialize for [u8; 16] {
    fn deserialize_boxed(reader: &mut TlReader<'_>) -> Result<Self, TlError> {
        reader.read_int128()
    }
}

impl TlSerialize for [u8; 32] {
    fn constructor_id(&self) -> u32 {
        0
    }

    fn serialize_bare(&self, writer: &mut TlWriter) {
        writer.write_int256(*self);
    }

    fn serialize_boxed(&self, writer: &mut TlWriter) {
        writer.write_int256(*self);
    }
}

impl TlDeserialize for [u8; 32] {
    fn deserialize_boxed(reader: &mut TlReader<'_>) -> Result<Self, TlError> {
        reader.read_int256()
    }
}

impl<T: TlSerialize> TlSerialize for Vec<T> {
    fn constructor_id(&self) -> u32 {
        VECTOR_ID
    }

    fn serialize_bare(&self, writer: &mut TlWriter) {
        writer.write_bare_vector(self);
    }
}

impl<T: TlDeserialize> TlDeserialize for Vec<T> {
    fn deserialize_boxed(reader: &mut TlReader<'_>) -> Result<Self, TlError> {
        reader.read_vector()
    }
}

impl<T: TlDeserialize> TlBareDeserialize for Vec<T> {
    fn deserialize_bare(reader: &mut TlReader<'_>, ctor_id: u32) -> Result<Self, TlError> {
        if ctor_id != VECTOR_ID {
            return Err(TlError::InvalidConstructor(ctor_id));
        }
        reader.read_bare_vector()
    }
}

/// Wrapper for raw pre-encoded TL query or response bytes when wrapping generic `!X` functions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawQuery(pub Vec<u8>);

impl TlSerialize for RawQuery {
    fn constructor_id(&self) -> u32 {
        0
    }

    fn serialize_bare(&self, writer: &mut TlWriter) {
        writer.write_raw(&self.0);
    }

    fn serialize_boxed(&self, writer: &mut TlWriter) {
        writer.write_raw(&self.0);
    }
}

impl TlDeserialize for RawQuery {
    fn deserialize_boxed(reader: &mut TlReader<'_>) -> Result<Self, TlError> {
        Ok(Self(reader.read_raw(reader.remaining())?))
    }
}

impl TlBareDeserialize for RawQuery {
    fn deserialize_bare(reader: &mut TlReader<'_>, ctor_id: u32) -> Result<Self, TlError> {
        let mut out = Vec::with_capacity(4 + reader.remaining());
        out.extend_from_slice(&ctor_id.to_le_bytes());
        out.extend_from_slice(reader.read_raw_slice(reader.remaining())?);
        Ok(Self(out))
    }
}

impl TlFunction for RawQuery {
    type Return = Self;

    const CONSTRUCTOR_ID: u32 = 0;
}

/// MTProto `gzip_packed#3072cfa1` envelope wrapping a deflate-compressed TL payload in RFC 1952 gzip framing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GzipPacked {
    /// Raw RFC 1952 gzip bytes.
    pub packed_data: Vec<u8>,
}

impl GzipPacked {
    /// Constructor ID (`0x3072_cfa1`).
    pub const CONSTRUCTOR_ID: u32 = GZIP_PACKED_ID;

    /// Compresses `data` into an RFC 1952 gzip payload using pure-Rust `miniz_oxide`.
    #[must_use]
    pub fn compress(data: &[u8]) -> Self {
        let deflated = deflate::compress_to_vec(data, 6);
        let mut packed_data = Vec::with_capacity(10 + deflated.len() + 8);
        // RFC 1952 fixed 10-byte header: ID1, ID2, CM=deflate, FLG=0, MTIME=0, XFL=0, OS=unknown.
        packed_data
            .extend_from_slice(&[0x1f, 0x8b, 0x08, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xff]);
        packed_data.extend_from_slice(&deflated);
        packed_data.extend_from_slice(&crc32(data).to_le_bytes());
        #[expect(
            clippy::cast_possible_truncation,
            reason = "RFC 1952 ISIZE stores input length modulo 2^32"
        )]
        let isize_field = data.len() as u32;
        packed_data.extend_from_slice(&isize_field.to_le_bytes());
        Self { packed_data }
    }

    /// Validates the RFC 1952 header and trailer, decompressing the inner TL payload.
    pub fn decompress(&self) -> Result<Vec<u8>, TlError> {
        let src = self.packed_data.as_slice();
        let start = parse_gzip_header(src)?;
        let trailer_start = src
            .len()
            .checked_sub(8)
            .ok_or_else(|| TlError::DecompressFailed("truncated gzip trailer".to_owned()))?;
        if start > trailer_start {
            return Err(TlError::DecompressFailed(
                "truncated gzip stream".to_owned(),
            ));
        }
        let deflated = &src[start..trailer_start];
        let output = inflate::decompress_to_vec_with_limit(deflated, MAX_DECOMPRESSED_BYTES)
            .map_err(|err| TlError::DecompressFailed(format!("{err:?}")))?;
        let trailer = &src[trailer_start..];
        let expected_crc = u32::from_le_bytes([trailer[0], trailer[1], trailer[2], trailer[3]]);
        let expected_size = u32::from_le_bytes([trailer[4], trailer[5], trailer[6], trailer[7]]);
        let actual_crc = crc32(&output);
        if actual_crc != expected_crc {
            return Err(TlError::DecompressFailed(format!(
                "CRC32 mismatch: expected 0x{expected_crc:08x}, got 0x{actual_crc:08x}"
            )));
        }
        #[expect(
            clippy::cast_possible_truncation,
            reason = "RFC 1952 ISIZE stores output length modulo 2^32"
        )]
        let actual_size = output.len() as u32;
        if actual_size != expected_size {
            return Err(TlError::DecompressFailed(format!(
                "ISIZE mismatch: expected {expected_size}, got {actual_size}"
            )));
        }
        Ok(output)
    }
}

impl TlSerialize for GzipPacked {
    fn constructor_id(&self) -> u32 {
        GZIP_PACKED_ID
    }

    fn serialize_bare(&self, writer: &mut TlWriter) {
        writer.write_bytes(&self.packed_data);
    }
}

impl TlDeserialize for GzipPacked {
    fn deserialize_boxed(reader: &mut TlReader<'_>) -> Result<Self, TlError> {
        let ctor = reader.read_u32()?;
        Self::deserialize_bare(reader, ctor)
    }
}

impl TlBareDeserialize for GzipPacked {
    fn deserialize_bare(reader: &mut TlReader<'_>, ctor_id: u32) -> Result<Self, TlError> {
        if ctor_id != GZIP_PACKED_ID {
            return Err(TlError::InvalidConstructor(ctor_id));
        }
        Ok(Self {
            packed_data: reader.read_bytes()?,
        })
    }
}

/// Bare MTProto `message` entry stored inside a [`MsgContainer`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawMessage {
    /// 64-bit MTProto message identifier.
    pub msg_id: i64,
    /// Message sequence number inside the session.
    pub seqno: i32,
    /// Declared byte length of `body`.
    pub bytes: i32,
    /// Raw serialized TL payload of the message.
    pub body: Vec<u8>,
}

impl RawMessage {
    /// Constructs a message entry with `bytes` initialized from `body.len()`.
    #[must_use]
    pub fn new(msg_id: i64, seqno: i32, body: Vec<u8>) -> Self {
        let bytes = i32::try_from(body.len()).unwrap_or(i32::MAX);
        Self {
            msg_id,
            seqno,
            bytes,
            body,
        }
    }

    /// Writes the bare message header and raw body into `writer`.
    pub fn serialize_message(&self, writer: &mut TlWriter) {
        let len = i32::try_from(self.body.len()).unwrap_or(i32::MAX);
        let slice_len = len.max(0).unsigned_abs() as usize;
        writer.write_i64(self.msg_id);
        writer.write_i32(self.seqno);
        writer.write_i32(len);
        writer.write_raw(&self.body[..slice_len]);
    }

    /// Reads one bare message entry from `reader`.
    pub fn deserialize_message(reader: &mut TlReader<'_>) -> Result<Self, TlError> {
        let msg_id = reader.read_i64()?;
        let seqno = reader.read_i32()?;
        let bytes = reader.read_i32()?;
        let len = usize::try_from(bytes).map_err(|_| TlError::InvalidLength)?;
        let body = reader.read_raw(len)?;
        Ok(Self {
            msg_id,
            seqno,
            bytes,
            body,
        })
    }
}

impl TlSerialize for RawMessage {
    fn constructor_id(&self) -> u32 {
        0
    }

    fn serialize_bare(&self, writer: &mut TlWriter) {
        self.serialize_message(writer);
    }

    fn serialize_boxed(&self, writer: &mut TlWriter) {
        self.serialize_message(writer);
    }
}

impl TlDeserialize for RawMessage {
    fn deserialize_boxed(reader: &mut TlReader<'_>) -> Result<Self, TlError> {
        Self::deserialize_message(reader)
    }
}

/// MTProto `msg_container#73f1f8dc` batching multiple [`RawMessage`] items in one packet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MsgContainer {
    /// Messages contained in this batch.
    pub messages: Vec<RawMessage>,
}

impl MsgContainer {
    /// Constructor ID (`0x73f1_f8dc`).
    pub const CONSTRUCTOR_ID: u32 = MSG_CONTAINER_ID;
}

impl TlSerialize for MsgContainer {
    fn constructor_id(&self) -> u32 {
        MSG_CONTAINER_ID
    }

    fn serialize_bare(&self, writer: &mut TlWriter) {
        writer.write_bare_vector_items(&self.messages);
    }
}

impl TlDeserialize for MsgContainer {
    fn deserialize_boxed(reader: &mut TlReader<'_>) -> Result<Self, TlError> {
        let ctor = reader.read_u32()?;
        Self::deserialize_bare(reader, ctor)
    }
}

impl TlBareDeserialize for MsgContainer {
    fn deserialize_bare(reader: &mut TlReader<'_>, ctor_id: u32) -> Result<Self, TlError> {
        if ctor_id != MSG_CONTAINER_ID {
            return Err(TlError::InvalidConstructor(ctor_id));
        }
        reader.with_nesting(|r| {
            let count = r.read_count()?;
            let mut messages = Vec::with_capacity(count.min(r.remaining() / 16));
            for _ in 0..count {
                messages.push(RawMessage::deserialize_message(r)?);
            }
            Ok(Self { messages })
        })
    }
}

/// MTProto `rpc_result#f35c6d01` wrapping the raw response bytes for a prior RPC request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RpcResult {
    /// Message ID of the request this result answers.
    pub req_msg_id: i64,
    /// Raw serialized response payload (may be `gzip_packed`, `rpc_error`, or the function return type).
    pub result: Vec<u8>,
}

impl RpcResult {
    /// Constructor ID (`0xf35c_6d01`).
    pub const CONSTRUCTOR_ID: u32 = RPC_RESULT_ID;
}

impl TlSerialize for RpcResult {
    fn constructor_id(&self) -> u32 {
        RPC_RESULT_ID
    }

    fn serialize_bare(&self, writer: &mut TlWriter) {
        writer.write_i64(self.req_msg_id);
        writer.write_raw(&self.result);
    }
}

impl TlDeserialize for RpcResult {
    fn deserialize_boxed(reader: &mut TlReader<'_>) -> Result<Self, TlError> {
        let ctor = reader.read_u32()?;
        Self::deserialize_bare(reader, ctor)
    }
}

impl TlBareDeserialize for RpcResult {
    fn deserialize_bare(reader: &mut TlReader<'_>, ctor_id: u32) -> Result<Self, TlError> {
        if ctor_id != RPC_RESULT_ID {
            return Err(TlError::InvalidConstructor(ctor_id));
        }
        let req_msg_id = reader.read_i64()?;
        let result = reader.read_raw(reader.remaining())?;
        Ok(Self { req_msg_id, result })
    }
}

fn parse_gzip_header(src: &[u8]) -> Result<usize, TlError> {
    if src.len() < 18 {
        return Err(TlError::DecompressFailed(
            "gzip input shorter than header+trailer".to_owned(),
        ));
    }
    if src[0] != 0x1f || src[1] != 0x8b || src[2] != 0x08 {
        return Err(TlError::DecompressFailed(
            "invalid gzip magic or compression method".to_owned(),
        ));
    }
    let flags = src[3];
    if flags & 0xe0 != 0 {
        return Err(TlError::DecompressFailed(
            "reserved gzip header flags set".to_owned(),
        ));
    }
    let mut offset = 10usize;
    if flags & 0x04 != 0 {
        let xlen_end = offset
            .checked_add(2)
            .ok_or_else(|| TlError::DecompressFailed("truncated gzip FEXTRA length".to_owned()))?;
        let xlen_bytes = src
            .get(offset..xlen_end)
            .ok_or_else(|| TlError::DecompressFailed("truncated gzip FEXTRA length".to_owned()))?;
        let xlen = u16::from_le_bytes([xlen_bytes[0], xlen_bytes[1]]) as usize;
        offset = xlen_end
            .checked_add(xlen)
            .ok_or_else(|| TlError::DecompressFailed("truncated gzip FEXTRA field".to_owned()))?;
    }
    if flags & 0x08 != 0 {
        offset = skip_nul_terminated(src, offset, "FNAME")?;
    }
    if flags & 0x10 != 0 {
        offset = skip_nul_terminated(src, offset, "FCOMMENT")?;
    }
    if flags & 0x02 != 0 {
        offset = offset
            .checked_add(2)
            .ok_or_else(|| TlError::DecompressFailed("truncated gzip FHCRC field".to_owned()))?;
    }
    Ok(offset)
}

fn skip_nul_terminated(src: &[u8], start: usize, field: &str) -> Result<usize, TlError> {
    let tail = src
        .get(start..)
        .ok_or_else(|| TlError::DecompressFailed(format!("truncated gzip {field} field")))?;
    let rel = tail
        .iter()
        .position(|&byte| byte == 0)
        .ok_or_else(|| TlError::DecompressFailed(format!("unterminated gzip {field} field")))?;
    Ok(start + rel + 1)
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xffff_ffff_u32;
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let mask = 0u32.wrapping_sub(crc & 1);
            crc = (crc >> 1) ^ (0xedb8_8320 & mask);
        }
    }
    !crc
}
