//! The original packed envelope belongs to the upload. The visible bars are a lossy preview.
use crangram_voip::audio::MAX_VOICE_WAVEFORM_BYTES;

#[derive(Clone, Copy)]
pub(crate) struct VoiceEnvelope {
    pub(crate) duration_secs: i32,
    packed: [u8; MAX_VOICE_WAVEFORM_BYTES],
    len: u8,
}

impl VoiceEnvelope {
    pub(crate) const NAME: &'static str = "voice.ogg";

    pub(crate) fn new(duration_secs: i32, waveform: &[u8]) -> Option<Self> {
        if duration_secs <= 0 || waveform.is_empty() {
            return None;
        }
        let mut packed = [0; MAX_VOICE_WAVEFORM_BYTES];
        packed.get_mut(..waveform.len())?.copy_from_slice(waveform);
        Some(Self {
            duration_secs,
            packed,
            len: u8::try_from(waveform.len()).ok()?,
        })
    }

    pub(crate) fn waveform(&self) -> &[u8] {
        &self.packed[..usize::from(self.len)]
    }

    pub(crate) fn write(&self, output: &mut Vec<u8>) {
        output.extend_from_slice(&self.duration_secs.to_le_bytes());
        output.push(self.len);
        output.extend_from_slice(self.waveform());
    }
}
