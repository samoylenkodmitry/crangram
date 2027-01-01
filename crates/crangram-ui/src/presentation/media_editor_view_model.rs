// Pure-Rust ViewModel driving the pre-send media editor dialog (M02).

use coroflow::{MutableStateFlow, StateFlow};
use crangram_client::{
    CaptionPlacement, ClientCommand, CropHandle, CropPreset, CropRect, DrawPoint, DrawStroke,
    DrawStrokeColor, EditedMediaRequest, LivePhotoMode, MAX_BLUR_RADIUS, MediaDeliveryFormat,
    MediaEditSpec, MediaOverlay, MediaQuality, MediaRotation, MediaSpoilerMode, PhotoAdjustments,
    RgbaImage, StickerBadgeKind, VideoCoverSelection, VideoProbe, VideoTrimRange, adjust_crop_rect,
    decode_png, model::SharedBytes, probe_video_mp4, process_media_bytes,
};

use super::app_messages::EditorTarget;
use crate::data::{PickerAccess, TelegramRepository};

#[derive(Clone, Debug, PartialEq, Eq)]
enum EditorSource {
    Upload {
        file_name: String,
        mime_type: String,
        bytes: SharedBytes,
    },
    Gif {
        doc_id: i64,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MediaEditorSession {
    pub(crate) id: u64,
    access: PickerAccess,
    pub(crate) target: EditorTarget,
    pub(crate) send_error: Option<String>,
    source: EditorSource,
    pub(crate) decoded_rgba: Option<RgbaImage>,
    pub(crate) video_probe: Option<VideoProbe>,
    pub(crate) spec: MediaEditSpec,
    pub(crate) caption: String,
    pub(crate) active_color: DrawStrokeColor,
    pub(crate) brush_radius_permille: u16,
    pub(crate) selected_overlay: Option<usize>,
    pub(crate) preview_bytes: Option<SharedBytes>,
    pub(crate) preview_dims: Option<(u32, u32)>,
    pub(crate) error: Option<String>,
    pub(crate) picking_motion: Option<LivePhotoMode>,
    pub(crate) motion_error: Option<String>,
}

pub(crate) enum MotionChoice {
    Mode(LivePhotoMode),
    Replace,
}

impl MediaEditorSession {
    pub(crate) fn original(&self) -> Option<&SharedBytes> {
        match &self.source {
            EditorSource::Upload { bytes, .. } => Some(bytes),
            EditorSource::Gif { .. } => None,
        }
    }

    pub(crate) fn is_gif(&self) -> bool {
        matches!(self.source, EditorSource::Gif { .. })
    }

    pub(crate) fn is_video(&self) -> bool {
        matches!(&self.source, EditorSource::Upload { mime_type, .. } if mime_type.starts_with("video/"))
    }

    pub(crate) fn supports_motion(&self) -> bool {
        !self.target.draft.chat.is_secret()
            && matches!(&self.source, EditorSource::Upload { mime_type, .. }
                if matches!(mime_type.as_str(), "image/jpeg" | "image/png" | "image/webp"))
            && self.spec.delivery == MediaDeliveryFormat::CompressedPhoto
    }

    fn clear_motion(&mut self) {
        self.spec.live_photo = LivePhotoMode::Still;
        self.spec.live_video_bytes = None;
        self.picking_motion = None;
        self.motion_error = None;
    }

    pub(crate) fn can_send(&self) -> bool {
        self.error.is_none() && self.picking_motion.is_none() && self.motion_error.is_none()
    }
}

pub(crate) struct MediaEditorViewModel {
    generation: std::cell::Cell<u64>,
    telegram: TelegramRepository,
    session: MutableStateFlow<Option<MediaEditorSession>>,
    effect_id: MutableStateFlow<Option<i64>>,
}

impl MediaEditorViewModel {
    pub(crate) fn new(telegram: TelegramRepository) -> Self {
        Self {
            generation: std::cell::Cell::default(),
            telegram,
            session: MutableStateFlow::new(None),
            effect_id: MutableStateFlow::new(None),
        }
    }

    pub(crate) fn session(&self) -> StateFlow<Option<MediaEditorSession>> {
        self.session.as_state_flow()
    }

    pub(crate) fn effect_picker(&self, scope: coroflow::MainScope) -> super::EffectPickerViewModel {
        super::EffectPickerViewModel::new(
            scope,
            self.telegram.clone(),
            super::EffectTarget::Editor(self.effect_id.clone()),
        )
    }

    pub(crate) fn effect_id(&self) -> StateFlow<Option<i64>> {
        self.effect_id.as_state_flow()
    }

    pub(crate) fn profile(&self) -> StateFlow<Option<crangram_client::AccountProfile>> {
        self.telegram.profile()
    }

    pub(crate) fn on_open_gif_editor(&self, target: EditorTarget, gif: super::GifPreview) {
        self.open_session(
            target,
            EditorSource::Gif { doc_id: gif.doc_id },
            gif.thumb,
            gif.dimensions,
            None,
            None,
        );
    }

    pub(crate) fn on_open(
        &self,
        target: EditorTarget,
        file_name: String,
        mime_type: String,
        bytes: Vec<u8>,
    ) {
        let decoded_rgba = decode_png(&bytes).ok();
        let video_probe = mime_type
            .starts_with("video/")
            .then(|| probe_video_mp4(&bytes))
            .flatten();
        let preview_dims = decoded_rgba
            .as_ref()
            .map(|img| (img.width, img.height))
            .or_else(|| video_probe.as_ref().map(|p| (p.width, p.height)));
        let shared = SharedBytes::from(bytes);
        self.open_session(
            target,
            EditorSource::Upload {
                file_name,
                mime_type,
                bytes: shared.clone(),
            },
            Some(shared),
            preview_dims,
            decoded_rgba,
            video_probe,
        );
    }

    fn open_session(
        &self,
        target: EditorTarget,
        source: EditorSource,
        preview_bytes: Option<SharedBytes>,
        preview_dims: Option<(u32, u32)>,
        decoded_rgba: Option<RgbaImage>,
        video_probe: Option<VideoProbe>,
    ) {
        let Some(access) = PickerAccess::capture(&self.telegram) else {
            return;
        };
        let id = self.generation.get().wrapping_add(1);
        self.generation.set(id);
        self.effect_id.set(None);
        let session = MediaEditorSession {
            id,
            access,
            target,
            send_error: None,
            source,
            decoded_rgba,
            video_probe,
            spec: MediaEditSpec {
                quality: MediaQuality::Original,
                ..MediaEditSpec::default()
            },
            caption: String::new(),
            active_color: DrawStrokeColor::Crimson,
            brush_radius_permille: 24,
            selected_overlay: None,
            preview_bytes,
            preview_dims,
            error: None,
            picking_motion: None,
            motion_error: None,
        };
        self.session.set(Some(session));
    }

    pub(crate) fn on_decoded_rgba(&self, rgba: RgbaImage) {
        let Some(mut current) = self.session.value() else {
            return;
        };
        if current.decoded_rgba.is_some() {
            return;
        }
        current.preview_dims = Some((rgba.width, rgba.height));
        current.decoded_rgba = Some(rgba);
        recompute_preview(&mut current);
        self.session.set(Some(current));
    }

    pub(crate) fn on_rotate_cw(&self) {
        self.mutate_spec(|session| {
            session.spec.rotation = session.spec.rotation.rotate_cw();
        });
    }

    pub(crate) fn on_crop_preset(&self, preset: CropPreset) {
        self.mutate_spec(|session| {
            let (w, h) = session
                .decoded_rgba
                .as_ref()
                .map_or((1000, 1000), |img| (img.width, img.height));
            session.spec.crop = CropRect::from_preset(preset, w, h);
        });
    }

    pub(crate) fn on_adjust_crop_handle(
        &self,
        handle: CropHandle,
        dx_permille: i16,
        dy_permille: i16,
    ) {
        self.mutate_spec(|session| {
            session.spec.crop =
                adjust_crop_rect(session.spec.crop, handle, dx_permille, dy_permille);
        });
    }

    pub(crate) fn on_set_adjustments(&self, adjustments: PhotoAdjustments) {
        self.mutate_spec(|session| {
            session.spec.adjustments = adjustments.normalized();
        });
    }

    pub(crate) fn on_step_adjustment(&self, kind: AdjustmentKind, delta: i16) {
        self.mutate_spec(|session| {
            let mut adj = session.spec.adjustments;
            match kind {
                AdjustmentKind::Exposure => {
                    adj.exposure = (i16::from(adj.exposure) + delta).clamp(-100, 100) as i8;
                }
                AdjustmentKind::Contrast => {
                    adj.contrast = (i16::from(adj.contrast) + delta).clamp(-100, 100) as i8;
                }
                AdjustmentKind::Saturation => {
                    adj.saturation = (i16::from(adj.saturation) + delta).clamp(-100, 100) as i8;
                }
                AdjustmentKind::Warmth => {
                    adj.warmth = (i16::from(adj.warmth) + delta).clamp(-100, 100) as i8;
                }
                AdjustmentKind::Blur => {
                    adj.blur_radius = (i16::from(adj.blur_radius) + delta)
                        .clamp(0, i16::from(MAX_BLUR_RADIUS))
                        as u8;
                }
            }
            session.spec.adjustments = adj.normalized();
        });
    }

    pub(crate) fn on_add_text_overlay(&self, text: String) {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return;
        }
        let label = trimmed.to_owned();
        self.mutate_spec(|session| {
            let offset = ((session.spec.overlays.len() % 5) as u16) * 55;
            session.spec.overlays.push(MediaOverlay::Text {
                text: label,
                color: session.active_color,
                x_permille: 500,
                y_permille: (360 + offset).min(860),
                scale_permille: 120,
            });
            session.selected_overlay = Some(session.spec.overlays.len() - 1);
        });
    }

    pub(crate) fn on_add_arrow_overlay(&self) {
        self.mutate_spec(|session| {
            let offset = ((session.spec.overlays.len() % 4) as u16) * 60;
            session.spec.overlays.push(MediaOverlay::Arrow {
                start: DrawPoint {
                    x_permille: 240,
                    y_permille: (660u16).saturating_sub(offset),
                },
                end: DrawPoint {
                    x_permille: 740,
                    y_permille: (360 + offset).min(860),
                },
                color: session.active_color,
                thickness_permille: 16,
            });
            session.selected_overlay = Some(session.spec.overlays.len() - 1);
        });
    }

    pub(crate) fn on_add_sticker_overlay(&self, badge: StickerBadgeKind) {
        self.mutate_spec(|session| {
            let offset = ((session.spec.overlays.len() % 5) as u16) * 65;
            session.spec.overlays.push(MediaOverlay::Sticker {
                badge,
                color: session.active_color,
                x_permille: (320 + offset).min(840),
                y_permille: (340 + offset).min(840),
                scale_permille: 170,
            });
            session.selected_overlay = Some(session.spec.overlays.len() - 1);
        });
    }

    pub(crate) fn on_select_overlay(&self, index: Option<usize>) {
        let Some(mut session) = self.session.value() else {
            return;
        };
        session.selected_overlay = index.filter(|&i| i < session.spec.overlays.len());
        self.session.set(Some(session));
    }

    pub(crate) fn on_move_selected_overlay(&self, dx_permille: i16, dy_permille: i16) {
        self.mutate_spec(|session| {
            let idx = session
                .selected_overlay
                .filter(|&i| i < session.spec.overlays.len())
                .or_else(|| session.spec.overlays.len().checked_sub(1));
            if let Some(i) = idx {
                session.spec.overlays[i].translate(dx_permille, dy_permille);
                session.selected_overlay = Some(i);
            }
        });
    }

    pub(crate) fn on_remove_selected_overlay(&self) {
        self.mutate_spec(|session| {
            let idx = session
                .selected_overlay
                .filter(|&i| i < session.spec.overlays.len())
                .or_else(|| session.spec.overlays.len().checked_sub(1));
            if let Some(i) = idx {
                session.spec.overlays.remove(i);
                session.selected_overlay = session.spec.overlays.len().checked_sub(1);
            }
        });
    }

    pub(crate) fn on_toggle_muted_gif(&self) {
        self.mutate_spec(|session| {
            if session.is_video() {
                session.spec.delivery = session.spec.delivery.toggled_muted_gif();
            }
        });
    }

    pub(crate) fn on_step_video_trim_start(&self, delta_ms: i32) {
        self.mutate_spec(|session| {
            let total = session
                .video_probe
                .as_ref()
                .map_or(0, |probe| probe.duration_ms);
            if total == 0 {
                return;
            }
            let effective_end = if session.spec.video_trim.end_ms == 0 {
                total
            } else {
                session.spec.video_trim.end_ms.min(total)
            };
            let max_start = effective_end.saturating_sub(1);
            let next = if delta_ms >= 0 {
                session
                    .spec
                    .video_trim
                    .start_ms
                    .saturating_add(delta_ms as u32)
                    .min(max_start)
            } else {
                session
                    .spec
                    .video_trim
                    .start_ms
                    .saturating_sub(delta_ms.unsigned_abs())
            };
            session.spec.video_trim.start_ms = next;
        });
    }

    pub(crate) fn on_step_video_trim_end(&self, delta_ms: i32) {
        self.mutate_spec(|session| {
            let total = session
                .video_probe
                .as_ref()
                .map_or(0, |probe| probe.duration_ms);
            if total == 0 {
                return;
            }
            let current_end = if session.spec.video_trim.end_ms == 0 {
                total
            } else {
                session.spec.video_trim.end_ms.min(total)
            };
            let min_end = session
                .spec
                .video_trim
                .start_ms
                .saturating_add(1)
                .min(total);
            let next = if delta_ms >= 0 {
                current_end.saturating_add(delta_ms as u32).min(total)
            } else {
                current_end
                    .saturating_sub(delta_ms.unsigned_abs())
                    .max(min_end)
            };
            session.spec.video_trim.end_ms = if next >= total { 0 } else { next };
        });
    }

    pub(crate) fn on_reset_video_trim(&self) {
        self.mutate_spec(|session| {
            session.spec.video_trim = VideoTrimRange::FULL;
        });
    }

    pub(crate) fn on_step_video_cover_ms(&self, delta_ms: i32) {
        self.mutate_spec(|session| {
            let total = session
                .video_probe
                .as_ref()
                .map_or(60_000, |probe| probe.duration_ms);
            let current = session.spec.video_cover.timestamp_ms().unwrap_or(0);
            let next = if delta_ms >= 0 {
                current.saturating_add(delta_ms as u32).min(total)
            } else {
                current.saturating_sub(delta_ms.unsigned_abs())
            };
            session.spec.video_cover = match session.spec.video_cover.clone() {
                VideoCoverSelection::CustomImage { bytes, .. } => {
                    VideoCoverSelection::CustomImage {
                        bytes,
                        timestamp_ms: Some(next),
                    }
                }
                VideoCoverSelection::DefaultFrame | VideoCoverSelection::TimestampMs(_) => {
                    VideoCoverSelection::TimestampMs(next)
                }
            };
        });
    }

    pub(crate) fn on_select_video_cover_keyframe(&self, ms: u32) {
        self.mutate_spec(|session| {
            session.spec.video_cover = match session.spec.video_cover.clone() {
                VideoCoverSelection::CustomImage { bytes, .. } => {
                    VideoCoverSelection::CustomImage {
                        bytes,
                        timestamp_ms: Some(ms),
                    }
                }
                VideoCoverSelection::DefaultFrame | VideoCoverSelection::TimestampMs(_) => {
                    VideoCoverSelection::TimestampMs(ms)
                }
            };
        });
    }

    pub(crate) fn accepts(&self, session: &MediaEditorSession) -> bool {
        session.id == self.generation.get() && session.access.current(&self.telegram)
    }

    pub(crate) fn on_cover_result(&self, id: u64, result: Result<Vec<u8>, &'static str>) {
        if !self
            .session
            .value()
            .is_some_and(|s| s.id == id && self.accepts(&s))
        {
            return;
        }
        let bytes = match result {
            Ok(bytes) if !bytes.is_empty() => bytes,
            Ok(_) => {
                self.telegram.dispatch(ClientCommand::IncomingFileError(
                    "This cover image is empty.",
                ));
                return;
            }
            Err(error) => {
                self.telegram
                    .dispatch(ClientCommand::IncomingFileError(error));
                return;
            }
        };
        self.mutate_spec(|session| {
            let ts = session.spec.video_cover.timestamp_ms();
            session.spec.video_cover = VideoCoverSelection::CustomImage {
                bytes,
                timestamp_ms: ts,
            };
        });
    }

    pub(crate) fn on_clear_video_cover(&self) {
        self.mutate_spec(|session| {
            session.spec.video_cover = VideoCoverSelection::DefaultFrame;
        });
    }

    pub(crate) fn on_set_color(&self, color: DrawStrokeColor) {
        let Some(mut session) = self.session.value() else {
            return;
        };
        session.active_color = color;
        self.session.set(Some(session));
    }

    pub(crate) fn on_add_stroke(&self, points: Vec<DrawPoint>) {
        if points.is_empty() {
            return;
        }
        self.mutate_spec(|session| {
            session.spec.strokes.push(DrawStroke {
                color: session.active_color,
                radius_permille: session.brush_radius_permille,
                points,
            });
        });
    }

    pub(crate) fn on_add_highlight_mark(&self) {
        self.on_add_stroke(vec![
            DrawPoint {
                x_permille: 220,
                y_permille: 500,
            },
            DrawPoint {
                x_permille: 780,
                y_permille: 500,
            },
        ]);
    }

    pub(crate) fn on_undo_stroke(&self) {
        self.mutate_spec(|session| {
            session.spec.strokes.pop();
        });
    }

    pub(crate) fn on_clear_strokes(&self) {
        self.mutate_spec(|session| {
            session.spec.strokes.clear();
        });
    }

    pub(crate) fn on_toggle_spoiler(&self) {
        self.mutate_spec(|session| {
            session.spec.spoiler = session.spec.spoiler.toggled();
        });
    }

    pub(crate) fn on_toggle_caption_placement(&self) {
        self.mutate_spec(|session| {
            session.spec.caption_placement = session.spec.caption_placement.toggled();
        });
    }

    pub(crate) fn on_set_quality(&self, quality: MediaQuality) {
        self.mutate_spec(|session| {
            session.spec.quality = quality;
        });
    }

    pub(crate) fn on_toggle_delivery(&self) {
        self.mutate_spec(|session| {
            session.spec.delivery = session.spec.delivery.toggled();
            session.clear_motion();
        });
    }

    pub(crate) fn on_choose_motion(&self, choice: MotionChoice) -> bool {
        let Some(mut session) = self.session.value() else {
            return false;
        };
        if !session.supports_motion() || session.picking_motion.is_some() {
            return false;
        }
        session.motion_error = None;
        let (mode, pick) = match choice {
            MotionChoice::Mode(mode) => (
                mode,
                mode.is_live() && session.spec.live_video_bytes.is_none(),
            ),
            MotionChoice::Replace => (session.spec.live_photo, true),
        };
        if pick {
            session.picking_motion = Some(mode);
        } else {
            session.spec.live_photo = mode;
            if !mode.is_live() {
                session.spec.live_video_bytes = None;
            }
        }
        self.session.set(Some(session));
        pick
    }

    pub(crate) fn on_motion_result(&self, id: u64, result: Result<Option<Vec<u8>>, &'static str>) {
        let Some(mut session) = self.session.value() else {
            return;
        };
        if session.id != id || !self.accepts(&session) {
            return;
        }
        let Some(mode) = session.picking_motion.take() else {
            return;
        };
        match result {
            Ok(Some(bytes)) if probe_video_mp4(&bytes).is_some() => {
                session.spec.live_photo = mode;
                session.spec.live_video_bytes = Some(SharedBytes::from(bytes));
            }
            Ok(Some(_)) => {
                session.motion_error =
                    Some("Choose an MP4 file with a playable video track.".into());
            }
            Ok(None) => {}
            Err(reason) => session.motion_error = Some(reason.into()),
        }
        self.session.set(Some(session));
    }

    pub(crate) fn on_set_caption(&self, caption: String) {
        let Some(mut session) = self.session.value() else {
            return;
        };
        session.caption = caption;
        self.session.set(Some(session));
    }

    pub(crate) fn on_reset(&self) {
        self.effect_id.set(None);
        self.mutate_spec(|session| {
            session.clear_motion();
            session.spec = MediaEditSpec {
                quality: MediaQuality::Original,
                ..MediaEditSpec::default()
            };
            session.selected_overlay = None;
        });
    }

    pub(crate) fn on_close(&self) {
        self.effect_id.set(None);
        self.session.set(None);
    }

    pub(crate) fn on_clear_reply(&self) {
        if let Some(mut current) = self.session.value() {
            current.target.reply = None;
            current.send_error = None;
            self.session.set(Some(current));
        }
    }

    pub(crate) fn on_send(&self) {
        let Some(session) = self.session.value() else {
            return;
        };
        if !self.accepts(&session) {
            self.on_close();
            return;
        }
        if !session.can_send() {
            return;
        }
        let target = session.target.draft;
        let effect_id = self.effect_id.value();
        let command = match session.source {
            EditorSource::Gif { doc_id } => ClientCommand::SendEditedGif {
                target,
                request: crangram_client::EditedGifRequest {
                    doc_id,
                    caption: session.caption,
                    placement: session.spec.caption_placement,
                    spoiler: session.spec.spoiler,
                    reply: session.target.reply,
                    delivery: session.target.delivery,
                    effect_id,
                },
            },
            EditorSource::Upload {
                file_name,
                mime_type,
                bytes,
            } => ClientCommand::SendEditedMedia {
                target,
                request: Box::new(EditedMediaRequest {
                    effect_id,
                    file_name,
                    mime_type,
                    bytes: bytes.as_slice().to_vec(),
                    decoded_rgba: session.decoded_rgba,
                    caption: session.caption,
                    spec: session.spec,
                    reply: session.target.reply,
                    delivery: session.target.delivery,
                }),
            },
        };
        let feedback = self.telegram.dispatch_with_feedback(command);
        match feedback {
            crangram_client::client::DispatchFeedback::Handled => self.on_close(),
            crangram_client::client::DispatchFeedback::KeepDraft => {
                if let Some(mut current) = self.session.value() {
                    current.send_error =
                        Some(self.telegram.banner().value().unwrap_or_else(|| {
                            "Check this attachment before sending again.".to_owned()
                        }));
                    self.session.set(Some(current));
                }
            }
        }
    }

    fn mutate_spec(&self, update: impl FnOnce(&mut MediaEditorSession)) {
        let Some(mut session) = self.session.value() else {
            return;
        };
        update(&mut session);
        recompute_preview(&mut session);
        self.session.set(Some(session));
    }
}

fn recompute_preview(session: &mut MediaEditorSession) {
    let EditorSource::Upload {
        bytes,
        file_name,
        mime_type,
    } = &session.source
    else {
        return;
    };
    match process_media_bytes(
        bytes.as_slice(),
        file_name,
        mime_type,
        session.decoded_rgba.as_ref(),
        &session.spec,
    ) {
        Ok(processed) => {
            session.preview_bytes = Some(SharedBytes::from(processed.bytes));
            if processed.width > 0 && processed.height > 0 {
                session.preview_dims = Some((processed.width, processed.height));
            }
            session.error = None;
        }
        Err(err) => {
            session.error = Some(err.to_string());
        }
    }
}

pub(crate) fn summary_badge(session: &MediaEditorSession) -> String {
    let mut parts = Vec::new();
    if let Some((w, h)) = session.preview_dims {
        parts.push(format!("{w}x{h}"));
    }
    if session.is_gif() {
        parts.push("Original GIF".into());
    } else if let Some(bytes) = &session.preview_bytes {
        let kb = (bytes.len() / 1024).max(1);
        parts.push(format!("{kb} KB"));
    }
    if session.spec.rotation != MediaRotation::Deg0 {
        parts.push(format!("{} deg", session.spec.rotation.degrees()));
    }
    if !session.spec.crop.is_full() {
        parts.push("Cropped".to_owned());
    }
    if !session.spec.adjustments.is_identity() {
        parts.push("Adjusted".to_owned());
    }
    if !session.spec.strokes.is_empty() {
        parts.push(format!("{} draw", session.spec.strokes.len()));
    }
    if !session.spec.overlays.is_empty() {
        parts.push(format!("{} overlay", session.spec.overlays.len()));
    }
    if session.spec.spoiler == MediaSpoilerMode::Spoiler {
        parts.push("Spoiler".to_owned());
    }
    if session.spec.caption_placement == CaptionPlacement::Above {
        parts.push("Caption above".to_owned());
    }
    if let Some(probe) = &session.video_probe
        && session.spec.video_trim.is_active(probe.duration_ms)
        && let Some((start, end)) = session.spec.video_trim.resolve(probe.duration_ms)
    {
        parts.push(format!(
            "Trim {:.1}s-{:.1}s",
            f64::from(start) / 1000.0,
            f64::from(end) / 1000.0
        ));
    }
    match &session.spec.video_cover {
        VideoCoverSelection::DefaultFrame => {}
        VideoCoverSelection::TimestampMs(ms) => {
            parts.push(format!("Cover {:.1}s", f64::from(*ms) / 1000.0));
        }
        VideoCoverSelection::CustomImage { .. } => {
            parts.push("Custom cover".to_owned());
        }
    }
    if session.is_gif() {
        return parts.join(" · ");
    }
    match session.spec.delivery {
        MediaDeliveryFormat::OriginalFile => parts.push("As file".to_owned()),
        MediaDeliveryFormat::MutedGif => parts.push("Muted GIF".to_owned()),
        MediaDeliveryFormat::CompressedPhoto => parts.push(session.spec.quality.label().to_owned()),
    }
    if session.spec.live_photo.is_live() {
        parts.push(format!("Live: {}", session.spec.live_photo.label()));
    }
    parts.join(" · ")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AdjustmentKind {
    Exposure,
    Contrast,
    Saturation,
    Warmth,
    Blur,
}
