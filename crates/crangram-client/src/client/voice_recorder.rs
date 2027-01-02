//! Client orchestration for voice recording lock, pause/resume, preview/seek, discard,
//! and circular round video note uploads (`M14`).

use crangram_tl::api::{enums, types};
use crangram_voip::audio::OPUS_SAMPLE_RATE;
use cranpose_services::unix_time_ms;

use super::{
    TelegramClient, random_i64,
    transfers::{
        UploadReplyOptions, UploadVisibility, can_restore_scheduled, enqueue_attachment,
        push_optimistic_media,
    },
};
use crate::{
    AttachmentKind, AttachmentOptions,
    audio_bridge::AudioMode,
    media::{MAX_FILE_BYTES, NewUpload, UploadPayload, encode_ogg_voice},
    model::{ChatId, DirtySlices, MessageAttachment},
    voice_recorder::{
        MAX_ROUND_VIDEO_SECS, RECORDING_WAVEFORM_BARS, RoundVideoUpload, VoiceRecorderSnapshot,
        VoiceRecordingPhase, clamp_voice_trim_range, compute_pcm_waveform, trimmed_pcm_bounds,
    },
};

// A cut moves only the excluded samples out of the active clip. The appended
// recording starts after the kept span, even when another cut follows.
struct VoiceCut {
    kept: std::ops::Range<usize>,
    excluded: Vec<f32>,
}

pub(crate) struct VoiceRecorderStore {
    cuts: Vec<VoiceCut>,
    pub(crate) phase: VoiceRecordingPhase,
    pub(crate) locked: bool,
    pub(crate) trim_start: f32,
    pub(crate) trim_end: f32,
    pub(crate) preview_progress: f32,
    pub(crate) waveform: Vec<f32>,
    pub(crate) accumulated_ms: u64,
    pub(crate) segment_started_ms: Option<u64>,
}

impl Default for VoiceRecorderStore {
    fn default() -> Self {
        Self {
            cuts: Vec::new(),
            phase: VoiceRecordingPhase::Idle,
            locked: false,
            trim_start: 0.0,
            trim_end: 1.0,
            preview_progress: 0.0,
            waveform: Vec::new(),
            accumulated_ms: 0,
            segment_started_ms: None,
        }
    }
}

impl VoiceRecorderStore {
    pub(crate) fn reset(&mut self) {
        self.phase = VoiceRecordingPhase::Idle;
        self.locked = false;
        self.trim_start = 0.0;
        self.trim_end = 1.0;
        self.preview_progress = 0.0;
        self.waveform.clear();
        self.cuts.clear();
        self.accumulated_ms = 0;
        self.segment_started_ms = None;
    }

    fn use_audio_duration(&mut self, pcm: &[f32]) {
        self.accumulated_ms =
            (pcm.len() as u64).saturating_mul(1_000) / u64::from(OPUS_SAMPLE_RATE);
        self.trim_start = 0.0;
        self.trim_end = 1.0;
    }

    fn append_after_selection(&mut self, pcm: &mut Vec<f32>) {
        let kept = trimmed_pcm_bounds(pcm.len(), self.trim_start, self.trim_end);
        if kept.len() == pcm.len() {
            return;
        }
        // Store both excluded ends contiguously after the selected samples.
        pcm[..kept.end].rotate_left(kept.start);
        let excluded = pcm.split_off(kept.len());
        self.cuts.push(VoiceCut { kept, excluded });
        self.use_audio_duration(pcm);
        self.waveform = compute_pcm_waveform(pcm, RECORDING_WAVEFORM_BARS);
    }

    fn restore_samples(&mut self, pcm: &mut Vec<f32>) {
        while let Some(cut) = self.cuts.pop() {
            let split = cut.kept.len();
            pcm.splice(split..split, cut.excluded);
            pcm[..cut.kept.end].rotate_right(cut.kept.start);
        }
        self.use_audio_duration(pcm);
    }

    pub(crate) fn trimmed_secs(&self, pcm_len: usize, total_secs: u32) -> u32 {
        let (s, e) = clamp_voice_trim_range(self.trim_start, self.trim_end);
        let span = (e - s).clamp(0.0, 1.0);
        if (span - 1.0).abs() < 0.001 {
            return total_secs;
        }
        if pcm_len > 0 {
            let bounds = trimmed_pcm_bounds(pcm_len, s, e);
            let sample_secs = ((bounds.len() as f32) / (OPUS_SAMPLE_RATE as f32)).round() as u32;
            let scaled = (total_secs as f32 * span).round() as u32;
            sample_secs.max(scaled).max(1)
        } else {
            ((total_secs as f32 * span).round() as u32).max(u32::from(total_secs > 0))
        }
    }

    pub(crate) fn elapsed_secs(&self, pcm_len: usize, now_ms: u64) -> u32 {
        let live_ms = self
            .segment_started_ms
            .map_or(0, |start| now_ms.saturating_sub(start));
        let wall_secs = (self.accumulated_ms.saturating_add(live_ms) / 1_000) as u32;
        let sample_secs = (pcm_len as u64 / u64::from(OPUS_SAMPLE_RATE)) as u32;
        wall_secs.max(sample_secs)
    }

    pub(crate) fn freeze_segment(&mut self, now_ms: u64) {
        if let Some(start) = self.segment_started_ms.take() {
            self.accumulated_ms = self
                .accumulated_ms
                .saturating_add(now_ms.saturating_sub(start));
        }
    }
}

pub(crate) fn snapshot(c: &TelegramClient, now_ms: u64) -> VoiceRecorderSnapshot {
    let phase = c.voice_recorder.phase;
    let active = phase.is_active();
    let duration_secs = if active {
        c.voice_recorder.elapsed_secs(c.recording_pcm.len(), now_ms)
    } else {
        0
    };
    let (trim_start, trim_end) = if active {
        clamp_voice_trim_range(c.voice_recorder.trim_start, c.voice_recorder.trim_end)
    } else {
        (0.0, 1.0)
    };
    let trimmed_duration_secs = if active {
        c.voice_recorder
            .trimmed_secs(c.recording_pcm.len(), duration_secs)
    } else {
        0
    };
    VoiceRecorderSnapshot {
        phase,
        locked: c.voice_recorder.locked,
        has_cuts: !c.voice_recorder.cuts.is_empty(),
        audio_duration: std::time::Duration::from_secs_f64(
            c.recording_pcm.len() as f64 / f64::from(OPUS_SAMPLE_RATE),
        ),
        duration_secs,
        trimmed_duration_secs,
        trim_start,
        trim_end,
        level: if phase == VoiceRecordingPhase::Recording {
            c.audio.mic_level()
        } else {
            0.0
        },
        preview_progress: if active {
            c.voice_recorder.preview_progress
        } else {
            0.0
        },
        waveform: if active {
            c.voice_recorder.waveform.clone()
        } else {
            Vec::new()
        },
        has_audio: !c.recording_pcm.is_empty(),
    }
}

pub(crate) fn clear_state(c: &mut TelegramClient) {
    if c.voice_player.is_preview() {
        c.voice_player.stop(&mut c.audio);
    }
    if c.voice_recorder.phase == VoiceRecordingPhase::Recording {
        c.audio.stop_capture();
    }
    c.recording_voice = false;
    c.recording_pcm.clear();
    c.voice_recorder.reset();
}

pub(crate) fn handle_start(c: &mut TelegramClient) {
    // A repeated press must never replace an active or paused recording.
    if c.voice_recorder.phase.is_active()
        || !c.app_lock.visible()
        || super::ephemeral_media::owns_playback(c)
    {
        return;
    }
    if super::messaging::call_owns_audio(c) {
        c.status_banner = Some("Cannot record a voice note during a call".to_owned());
        c.mark_dirty();
        return;
    }
    c.voice_player.stop(&mut c.audio);
    c.recording_pcm.clear();
    c.voice_recorder.reset();
    match c.audio.start_capture(AudioMode::VoiceNote) {
        Ok(()) => {
            let now_ms = unix_time_ms();
            c.recording_voice = true;
            c.recording_started_ms = now_ms;
            c.voice_recorder.phase = VoiceRecordingPhase::Recording;
            c.voice_recorder.segment_started_ms = Some(now_ms);
            c.mark_dirty_slices(DirtySlices::RECORDING);
        }
        Err(err) => {
            c.status_banner = Some(err.to_string());
            c.mark_dirty();
        }
    }
}

pub(crate) fn handle_lock(c: &mut TelegramClient) {
    if !c.voice_recorder.phase.is_active() {
        return;
    }
    if !c.voice_recorder.locked {
        c.voice_recorder.locked = true;
        c.mark_dirty_slices(DirtySlices::RECORDING);
    }
}

pub(crate) fn handle_pause(c: &mut TelegramClient) {
    match c.voice_recorder.phase {
        VoiceRecordingPhase::Recording => {
            c.audio.drain_capture(&mut c.recording_pcm);
            c.audio.stop_capture();
            c.voice_recorder.freeze_segment(unix_time_ms());
            c.voice_recorder.phase = VoiceRecordingPhase::Paused;
            c.voice_recorder.locked = true;
            c.voice_recorder.waveform =
                compute_pcm_waveform(&c.recording_pcm, RECORDING_WAVEFORM_BARS);
            c.mark_dirty_slices(DirtySlices::RECORDING);
        }
        VoiceRecordingPhase::PreviewPlaying => {
            if let Some(progress) = c.voice_player.preview_progress() {
                c.voice_recorder.preview_progress = progress;
            }
            if c.voice_player.is_preview() {
                c.voice_player.stop(&mut c.audio);
            }
            c.voice_recorder.phase = VoiceRecordingPhase::Paused;
            c.mark_dirty_slices(DirtySlices::RECORDING);
        }
        VoiceRecordingPhase::Idle | VoiceRecordingPhase::Paused => {}
    }
}

pub(crate) fn handle_resume(c: &mut TelegramClient) {
    if !c.app_lock.visible()
        || super::ephemeral_media::owns_playback(c)
        || !matches!(
            c.voice_recorder.phase,
            VoiceRecordingPhase::Paused | VoiceRecordingPhase::PreviewPlaying
        )
    {
        return;
    }
    if super::messaging::call_owns_audio(c) {
        c.status_banner = Some("Cannot resume a voice note during a call".to_owned());
        c.mark_dirty_slices(DirtySlices::BANNER);
        return;
    }
    if c.voice_recorder.phase == VoiceRecordingPhase::PreviewPlaying {
        // Preserve the paused preview if the input device fails to open.
        handle_pause(c);
    }
    match c.audio.start_capture(AudioMode::VoiceNote) {
        Ok(()) => {
            // Keep the selection intact if microphone acquisition fails.
            c.voice_recorder
                .append_after_selection(&mut c.recording_pcm);
            c.recording_voice = true;
            c.voice_recorder.phase = VoiceRecordingPhase::Recording;
            c.voice_recorder.segment_started_ms = Some(unix_time_ms());
            c.voice_recorder.preview_progress = 0.0;
            c.mark_dirty_slices(DirtySlices::RECORDING);
        }
        Err(err) => {
            c.status_banner = Some(err.to_string());
            c.mark_dirty_slices(DirtySlices::BANNER);
        }
    }
}

pub(crate) fn handle_toggle_preview(c: &mut TelegramClient) {
    if super::messaging::call_owns_audio(c) || super::ephemeral_media::owns_playback(c) {
        return;
    }
    if c.voice_recorder.phase == VoiceRecordingPhase::PreviewPlaying {
        handle_pause(c);
        return;
    }
    if c.voice_recorder.phase == VoiceRecordingPhase::Recording {
        handle_pause(c);
    }
    if c.voice_recorder.phase != VoiceRecordingPhase::Paused {
        return;
    }
    if c.recording_pcm.is_empty() {
        c.status_banner = Some("Record audio before playing a preview.".to_owned());
        c.mark_dirty_slices(DirtySlices::BANNER);
        return;
    }
    let start_frac = if c.voice_recorder.preview_progress >= 0.99 {
        0.0
    } else {
        c.voice_recorder.preview_progress
    };
    c.voice_recorder.preview_progress = start_frac;
    let bounds = trimmed_pcm_bounds(
        c.recording_pcm.len(),
        c.voice_recorder.trim_start,
        c.voice_recorder.trim_end,
    );
    match c
        .voice_player
        .play_pcm_preview(&c.recording_pcm[bounds], start_frac, &mut c.audio)
    {
        Ok(()) => {
            c.voice_recorder.phase = VoiceRecordingPhase::PreviewPlaying;
            c.mark_dirty_slices(DirtySlices::RECORDING);
        }
        Err(err) => {
            c.status_banner = Some(err.to_string());
            c.mark_dirty_slices(DirtySlices::BANNER);
        }
    }
}

pub(crate) fn handle_seek_preview(c: &mut TelegramClient, fraction: f32) {
    if !c.voice_recorder.phase.is_active() || c.recording_pcm.is_empty() {
        return;
    }
    let clamped = if fraction.is_finite() {
        fraction.clamp(0.0, 1.0)
    } else {
        0.0
    };
    if c.voice_recorder.phase == VoiceRecordingPhase::Recording {
        handle_pause(c);
    }
    c.voice_recorder.preview_progress = clamped;
    if c.voice_recorder.phase == VoiceRecordingPhase::PreviewPlaying {
        c.voice_player.seek_preview(clamped, &mut c.audio);
    }
    c.mark_dirty_slices(DirtySlices::RECORDING);
}

pub(crate) fn handle_set_trim(c: &mut TelegramClient, start: f32, end: f32) {
    if !c.voice_recorder.phase.is_active() {
        return;
    }
    if c.voice_recorder.phase == VoiceRecordingPhase::Recording {
        handle_pause(c);
    } else if c.voice_recorder.phase == VoiceRecordingPhase::PreviewPlaying {
        if c.voice_player.is_preview() {
            c.voice_player.stop(&mut c.audio);
        }
        c.voice_recorder.phase = VoiceRecordingPhase::Paused;
    }
    let (s, e) = clamp_voice_trim_range(start, end);
    c.voice_recorder.trim_start = s;
    c.voice_recorder.trim_end = e;
    c.voice_recorder.preview_progress = 0.0;
    if !c.recording_pcm.is_empty() {
        let bounds = trimmed_pcm_bounds(c.recording_pcm.len(), s, e);
        c.voice_recorder.waveform =
            compute_pcm_waveform(&c.recording_pcm[bounds], RECORDING_WAVEFORM_BARS);
    }
    c.mark_dirty_slices(DirtySlices::RECORDING);
}

pub(super) fn reset_trim(c: &mut TelegramClient) {
    if !matches!(
        c.voice_recorder.phase,
        VoiceRecordingPhase::Paused | VoiceRecordingPhase::PreviewPlaying
    ) {
        return;
    }
    handle_pause(c);
    c.voice_recorder.restore_samples(&mut c.recording_pcm);
    handle_set_trim(c, 0.0, 1.0);
}

pub(crate) fn handle_cancel(c: &mut TelegramClient) {
    clear_state(c);
    c.mark_dirty();
}

pub(crate) fn take_recorded_pcm(c: &mut TelegramClient) -> Option<Vec<f32>> {
    if !c.voice_recorder.phase.is_active() && !c.recording_voice {
        return None;
    }
    if c.voice_recorder.phase == VoiceRecordingPhase::Recording {
        c.audio.drain_capture(&mut c.recording_pcm);
        c.audio.stop_capture();
    }
    if c.voice_player.is_preview() {
        c.voice_player.stop(&mut c.audio);
    }
    let (trim_start, trim_end) = (c.voice_recorder.trim_start, c.voice_recorder.trim_end);
    c.recording_voice = false;
    c.voice_recorder.reset();
    let mut pcm = core::mem::take(&mut c.recording_pcm);
    let bounds = trimmed_pcm_bounds(pcm.len(), trim_start, trim_end);
    if bounds.start > 0 {
        pcm.copy_within(bounds.start..bounds.end, 0);
    }
    pcm.truncate(bounds.len());
    Some(pcm)
}

pub(super) fn send(
    c: &mut TelegramClient,
    target: super::DraftTarget,
    reply: Option<crate::DraftReply>,
    delivery: crate::SendDeliveryMode,
) {
    if !c.voice_recorder.phase.is_active() {
        return;
    }
    if !target.is_active(c) {
        c.status_banner =
            Some("The conversation changed. Check the destination of this recording.".into());
        c.mark_dirty_slices(DirtySlices::BANNER);
        return;
    }
    let choice = super::transfers::UploadChoice::from_draft(reply, AttachmentKind::Media, delivery);
    match choice.prepare(c, target) {
        Ok(options) => upload(c, target.chat, options),
        Err(reason) => {
            c.status_banner = Some(reason.into());
            c.mark_dirty_slices(DirtySlices::BANNER);
        }
    }
}

pub(super) fn upload(c: &mut TelegramClient, chat: ChatId, reply: UploadReplyOptions) {
    if !c.voice_recorder.phase.is_active() {
        return;
    }
    let bounds = trimmed_pcm_bounds(
        c.recording_pcm.len(),
        c.voice_recorder.trim_start,
        c.voice_recorder.trim_end,
    );
    if bounds.is_empty() {
        c.status_banner = Some("Record audio before sending a voice note.".into());
        c.mark_dirty_slices(DirtySlices::BANNER);
        return;
    }
    // Keep the original samples and trim handles until the upload queue accepts the note.
    match encode_ogg_voice(&c.recording_pcm[bounds], OPUS_SAMPLE_RATE as f32) {
        Ok(encoded) => {
            if super::transfers::enqueue_voice_upload_with_reply(c, chat, encoded, reply) {
                clear_state(c);
            }
        }
        Err(error) => c.status_banner = Some(error.to_string()),
    }
    c.mark_dirty();
}

pub(crate) fn tick(c: &mut TelegramClient) {
    if c.voice_recorder.phase == VoiceRecordingPhase::Recording {
        let before = c.recording_pcm.len();
        c.audio.drain_capture(&mut c.recording_pcm);
        if c.recording_pcm.len() != before {
            c.voice_recorder.waveform =
                compute_pcm_waveform(&c.recording_pcm, RECORDING_WAVEFORM_BARS);
            c.mark_dirty_slices(DirtySlices::RECORDING);
        }
    }
    if c.voice_recorder.phase == VoiceRecordingPhase::PreviewPlaying {
        if let Some(progress) = c.voice_player.preview_progress() {
            if (progress - c.voice_recorder.preview_progress).abs() >= 0.01 {
                c.voice_recorder.preview_progress = progress;
                c.mark_dirty_slices(DirtySlices::RECORDING);
            }
        } else {
            c.voice_recorder.phase = VoiceRecordingPhase::Paused;
            c.voice_recorder.preview_progress = 0.0;
            c.mark_dirty_slices(DirtySlices::RECORDING);
        }
    }
}

impl RoundVideoUpload {
    pub(super) fn take_options(&mut self) -> AttachmentOptions {
        AttachmentOptions {
            delivery: self.delivery,
            kind: AttachmentKind::Media,
            reply: self.reply.take(),
        }
    }
}

pub(crate) fn handle_send_round_video(
    c: &mut TelegramClient,
    target: super::DraftTarget,
    mut video: RoundVideoUpload,
    selection: Option<crate::SelectedQuote>,
) {
    let chat = target.chat;
    if target != super::DraftTarget::active(c, chat) {
        c.status_banner = Some("The selected topic changed. Choose the video note again.".into());
        c.mark_dirty_slices(DirtySlices::BANNER);
        return;
    }
    let choice = match selection {
        Some(selection) => super::transfers::UploadChoice::Quoted {
            selection,
            kind: AttachmentKind::Media,
            delivery: video.delivery,
        },
        None => super::transfers::UploadChoice::Local(video.take_options()),
    };
    match choice.prepare(c, target) {
        Ok(reply) => enqueue_round_video(c, chat, video, reply),
        Err(reason) => {
            c.status_banner = Some(reason.into());
            c.mark_dirty_slices(DirtySlices::BANNER);
        }
    }
}

pub(super) fn enqueue_round_video(
    c: &mut TelegramClient,
    chat: ChatId,
    video: RoundVideoUpload,
    reply: UploadReplyOptions,
) {
    if video.bytes.is_empty() {
        c.status_banner = Some("Choose a non-empty video file for the round video note.".into());
        c.mark_dirty_slices(DirtySlices::BANNER);
        return;
    }
    if video.bytes.len() > MAX_FILE_BYTES {
        c.status_banner = Some("Video note exceeds the 64 MiB upload limit.".into());
        c.mark_dirty_slices(DirtySlices::BANNER);
        return;
    }
    let mime_type = if video.mime_type.starts_with("video/") {
        video.mime_type
    } else {
        "video/mp4".to_owned()
    };
    let duration_secs = video.duration_secs.clamp(0, MAX_ROUND_VIDEO_SECS);
    let width = if video.width > 0 { video.width } else { 384 };
    let height = if video.height > 0 {
        video.height
    } else {
        width
    };
    let random_id = random_i64();
    let Some(visibility) = reply.stage(c, chat, random_id) else {
        return;
    };
    let preview = || MessageAttachment::Video {
        file_name: video.file_name.clone(),
        mime_type: mime_type.clone(),
        duration_secs,
        width,
        height,
        is_gif: false,
        is_round: true,
        size_bytes: video.bytes.len() as i64,
        thumb_bytes: None,
        downloaded: true,
        downloading: false,
        spoiler: false,
    };
    if visibility == UploadVisibility::Live || can_restore_scheduled(c, chat) {
        push_optimistic_media(
            c,
            chat,
            random_id,
            preview(),
            String::new(),
            &video.bytes,
            &reply,
        );
    }
    let payload = match chat {
        ChatId::Secret(chat_id) => UploadPayload::SecretDocument {
            chat_id,
            meta: crangram_secret::EncryptedMediaMeta {
                key: [0u8; 32],
                iv: [0u8; 32],
                key_fingerprint: 0,
                original_size: 0,
            },
            file_name: video.file_name.clone(),
            mime_type,
            caption: String::new(),
            random_id,
        },
        other => UploadPayload::RoundVideo {
            chat: other,
            file_name: video.file_name.clone(),
            mime_type,
            duration_secs,
            width,
            height,
            reply_to: reply.header,
            random_id,
        },
    };
    enqueue_attachment(
        c,
        chat,
        random_id,
        NewUpload {
            file_name: video.file_name,
            bytes: video.bytes,
            payload,
        },
    );
}

pub(crate) fn build_round_video_media(
    input_file: enums::InputFile,
    file_name: String,
    mime_type: String,
    duration_secs: i32,
    width: i32,
    height: i32,
) -> enums::InputMedia {
    enums::InputMedia::UploadedDocument(Box::new(types::InputMediaUploadedDocument {
        nosound_video: false,
        force_file: false,
        spoiler: false,
        file: input_file,
        thumb: None,
        mime_type,
        attributes: vec![
            enums::DocumentAttribute::Filename(types::DocumentAttributeFilename { file_name }),
            enums::DocumentAttribute::Video(Box::new(types::DocumentAttributeVideo {
                round_message: true,
                supports_streaming: true,
                nosound: false,
                duration: f64::from(duration_secs.max(0)),
                w: width.max(1),
                h: height.max(1),
                preload_prefix_size: None,
                video_start_ts: None,
                video_codec: None,
            })),
        ],
        stickers: None,
        video_cover: None,
        video_timestamp: None,
        ttl_seconds: None,
    }))
}
