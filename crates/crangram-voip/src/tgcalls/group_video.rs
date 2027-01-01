//! Telegram conference frame transform for an Annex B H.264 encoder.
//! https://github.com/TelegramMessenger/tgcalls/blob/master/tgcalls/group/GroupFrameTransformer.cpp

use super::{TgCallsError, group_voice::MEDIA_CHANNEL, video_rtp::split_annex_b_nals};
use crate::conference::Conference;

// The first three unsigned Exp-Golomb codes identify the first macroblock,
// the slice type and the PPS. Count bytes in the escaped stream.
fn slice_header(bytes: &[u8]) -> Option<usize> {
    let mut zeros = 0;
    let mut leading = 0;
    let mut suffix = 0;
    let mut fields = 0;
    for (index, &byte) in bytes.iter().enumerate() {
        if zeros == 2 && byte == 3 {
            zeros = 0;
            continue;
        }
        zeros = if byte == 0 { zeros + 1 } else { 0 };
        for bit in (0..8).rev() {
            if suffix > 0 {
                suffix -= 1;
            } else if byte & (1 << bit) == 0 {
                leading += 1;
                if leading >= u32::BITS {
                    return None;
                }
                continue;
            } else {
                suffix = leading;
                leading = 0;
            }
            if suffix == 0 {
                fields += 1;
                if fields == 3 {
                    return Some(index + 1);
                }
            }
        }
    }
    None
}

// The receiving depacketizer normalizes every start code to four bytes.
// Keep only codec parameter sets ahead of the first slice. In particular
// never expose supplementary encoder metadata as an unencrypted prefix.
fn normalized(bytes: &[u8]) -> Option<(zeroize::Zeroizing<Vec<u8>>, usize)> {
    let mut frame = zeroize::Zeroizing::new(Vec::with_capacity(bytes.len()));
    let mut prefix = None;
    for nal in split_annex_b_nals(bytes) {
        if prefix.is_none() {
            match nal[0] & 0x1f {
                7 | 8 => {}
                1 | 5 => {
                    let length = slice_header(&nal[1..])?;
                    prefix = Some(frame.len() + 4 + 1 + length);
                }
                _ => continue,
            }
        }
        frame.extend_from_slice(&[0, 0, 0, 1]);
        frame.extend_from_slice(nal);
    }
    let end = prefix?;
    (end < frame.len()).then_some((frame, end))
}

pub(super) fn seal(
    crypto: &mut Conference,
    bytes: &[u8],
    now_ms: u64,
) -> Result<Option<Vec<u8>>, TgCallsError> {
    let Some((frame, end)) = normalized(bytes) else {
        // Parameter sets without a slice are not a complete picture.
        return Ok(None);
    };
    let (prefix, body) = frame.split_at(end);
    // Telegram's frame transformer allows four attempts to avoid spurious
    // Annex B delimiters. Never modify the authenticated bytes or send clear data.
    for _ in 0..4 {
        let sealed = crypto
            .seal(MEDIA_CHANNEL, body, prefix, now_ms)
            .map_err(|_| TgCallsError::Closed)?;
        if !sealed[end - 2..].windows(3).any(|w| w == [0, 0, 1]) {
            return Ok(Some(sealed));
        }
    }
    Ok(None)
}
