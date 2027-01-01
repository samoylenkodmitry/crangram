//! Telegram's unified broadcast wraps a muxed media file in one stream event.
//! https://core.telegram.org/api/group-calls describes the wire clock and request sizes.
use crangram_tl::{
    TlDeserialize, TlReader,
    api::{enums, functions, types},
};

use super::input_group_call;
use crate::{BroadcastPart, GroupCallRef, model::SharedBytes};

pub(super) const DURATION_MS: i64 = 1000;
const STREAM_INFO: u32 = 0xa12e810d;
const MAX_BYTES: i32 = 1024 * 1024;

pub(super) fn request(call: GroupCallRef, at_ms: i64) -> functions::upload::GetFile {
    functions::upload::GetFile {
        precise: false,
        cdn_supported: false,
        location: enums::InputFileLocation::InputGroupCallStream(Box::new(
            types::InputGroupCallStream {
                call: input_group_call(call),
                time_ms: at_ms,
                scale: 0,
                video_channel: Some(1),
                video_quality: Some(2),
            },
        )),
        offset: 0,
        limit: MAX_BYTES,
    }
}

pub(super) fn decode(body: &[u8], id: u64, at_ms: i64) -> Option<BroadcastPart> {
    let enums::upload::File::File(file) = enums::upload::File::from_bytes(body).ok()? else {
        return None;
    };
    if file.bytes.len() > MAX_BYTES as usize {
        return None;
    }
    let mut r = TlReader::new(&file.bytes);
    if r.read_u32().ok()? != STREAM_INFO {
        return None;
    }
    let mime = match r.read_bytes_slice().ok()? {
        b"mp4" | b"mov" | b"mov,mp4,m4a,3gp,3g2,mj2" => "video/mp4",
        b"mpegts" => "video/mp2t",
        b"matroska" => "video/x-matroska",
        b"webm" => "video/webm",
        _ => return None,
    };
    let _active_mask = r.read_i32().ok()?;
    if r.read_i32().ok()? != 1 {
        return None;
    }
    let offset = usize::try_from(r.read_i32().ok()?).ok()?;
    let _endpoint = r.read_bytes_slice().ok()?;
    let rotation = r.read_i32().ok()?;
    let _extra = r.read_i32().ok()?;
    let start = r.position().checked_add(offset)?;
    if start >= file.bytes.len() || !matches!(rotation, 0 | 90 | 180 | 270) {
        return None;
    }
    Some(BroadcastPart {
        id,
        at_ms,
        mime,
        rotation,
        media: SharedBytes::new(&file.bytes[start..]),
    })
}
