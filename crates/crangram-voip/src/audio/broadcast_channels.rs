//! Telegram associates publisher endpoints with the set bits of ACTIVE_MASK.
//! Each Ogg chunk has its own mapping, including gaps left by muted cameras.

use std::sync::Arc;

use opus_pure::OggOpusReader;

/// A mapping for one mixed Opus segment, in wire channel order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BroadcastChannels(Arc<[(String, i32)]>);

impl BroadcastChannels {
    /// Read the Opus header without decoding the audio. Invalid channel
    /// metadata disables video for this segment without suppressing its audio.
    #[must_use]
    pub fn from_ogg(bytes: &[u8]) -> Option<Self> {
        let reader = OggOpusReader::new(bytes).ok()?;
        let tags = reader.tags();
        Some(Self::mapping(tags.get("ACTIVE_MASK"), tags.get("ENDPOINTS")).unwrap_or_default())
    }

    fn mapping(mask: Option<&str>, names: Option<&str>) -> Option<Self> {
        let mask = mask?.trim().parse::<u32>().ok()?;
        let mut endpoints = names?.split_ascii_whitespace();
        let mut channels = Vec::with_capacity(mask.count_ones() as usize);
        for index in 0..u32::BITS {
            if mask & (1 << index) != 0 {
                let name = endpoints.next()?;
                if channels
                    .iter()
                    .any(|(known, _): &(String, i32)| known == name)
                {
                    return None;
                }
                channels.push((name.to_owned(), index as i32 + 1));
            }
        }
        endpoints.next().is_none().then(|| Self(channels.into()))
    }

    /// One-based video channel for this endpoint at this exact segment time.
    #[must_use]
    pub fn channel(&self, endpoint: &str) -> Option<i32> {
        self.0
            .iter()
            .find_map(|(name, channel)| (name == endpoint).then_some(*channel))
    }
}
