// Pure-Rust ViewModel driving the pre-send media editor dialog (M02).

use coroflow::{MutableStateFlow, StateFlow};
use crangram_client::{
    AttachmentOptions, CaptionPlacement, ClientCommand, CropPreset, CropRect, DrawPoint,
    DrawStroke, DrawStrokeColor, EditedMediaRequest, MediaDeliveryFormat, MediaEditSpec,
    MediaQuality, MediaRotation, MediaSpoilerMode, RgbaImage, client::DraftTarget, decode_png,
    model::SharedBytes, process_media_bytes,
};

use crate::data::TelegramRepository;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MediaEditorSession {
    pub(crate) target: DraftTarget,
    pub(crate) options: AttachmentOptions,
    pub(crate) file_name: String,
    pub(crate) mime_type: String,
    pub(crate) original_bytes: SharedBytes,
    pub(crate) decoded_rgba: Option<RgbaImage>,
    pub(crate) spec: MediaEditSpec,
    pub(crate) caption: String,
    pub(crate) active_color: DrawStrokeColor,
    pub(crate) brush_radius_permille: u16,
    pub(crate) preview_bytes: SharedBytes,
    pub(crate) preview_dims: Option<(u32, u32)>,
    pub(crate) error: Option<String>,
}

pub(crate) struct MediaEditorViewModel {
    telegram: TelegramRepository,
    session: MutableStateFlow<Option<MediaEditorSession>>,
}

impl MediaEditorViewModel {
    pub(crate) fn new(telegram: TelegramRepository) -> Self {
        Self {
            telegram,
            session: MutableStateFlow::new(None),
        }
    }

    pub(crate) fn session(&self) -> StateFlow<Option<MediaEditorSession>> {
        self.session.as_state_flow()
    }

    pub(crate) fn on_open(
        &self,
        target: DraftTarget,
        options: AttachmentOptions,
        file_name: String,
        mime_type: String,
        bytes: Vec<u8>,
    ) {
        let decoded_rgba = decode_png(&bytes).ok();
        let preview_dims = decoded_rgba.as_ref().map(|img| (img.width, img.height));
        let shared = SharedBytes::from(bytes);
        let session = MediaEditorSession {
            target,
            options,
            file_name,
            mime_type,
            original_bytes: shared.clone(),
            decoded_rgba,
            spec: MediaEditSpec {
                quality: MediaQuality::Original,
                ..MediaEditSpec::default()
            },
            caption: String::new(),
            active_color: DrawStrokeColor::Crimson,
            brush_radius_permille: 24,
            preview_bytes: shared,
            preview_dims,
            error: None,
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
        });
    }

    pub(crate) fn on_set_caption(&self, caption: String) {
        let Some(mut session) = self.session.value() else {
            return;
        };
        session.caption = caption;
        self.session.set(Some(session));
    }

    pub(crate) fn on_reset(&self) {
        self.mutate_spec(|session| {
            session.spec = MediaEditSpec {
                quality: MediaQuality::Original,
                ..MediaEditSpec::default()
            };
        });
    }

    pub(crate) fn on_close(&self) {
        self.session.set(None);
    }

    pub(crate) fn on_send(&self) {
        let Some(session) = self.session.value() else {
            return;
        };
        let request = EditedMediaRequest {
            file_name: session.file_name,
            mime_type: session.mime_type,
            bytes: session.original_bytes.as_slice().to_vec(),
            decoded_rgba: session.decoded_rgba,
            caption: session.caption,
            spec: session.spec,
            reply: session.options.reply,
            delivery: session.options.delivery,
        };
        self.telegram.dispatch(ClientCommand::SendEditedMedia {
            target: session.target,
            request: Box::new(request),
        });
        self.session.set(None);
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
    match process_media_bytes(
        session.original_bytes.as_slice(),
        &session.file_name,
        &session.mime_type,
        session.decoded_rgba.as_ref(),
        &session.spec,
    ) {
        Ok(processed) => {
            session.preview_bytes = SharedBytes::from(processed.bytes);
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
    let kb = (session.preview_bytes.len() / 1024).max(1);
    parts.push(format!("{kb} KB"));
    if session.spec.rotation != MediaRotation::Deg0 {
        parts.push(format!("{} deg", session.spec.rotation.degrees()));
    }
    if !session.spec.crop.is_full() {
        parts.push("Cropped".to_owned());
    }
    if !session.spec.strokes.is_empty() {
        parts.push(format!("{} draw", session.spec.strokes.len()));
    }
    if session.spec.spoiler == MediaSpoilerMode::Spoiler {
        parts.push("Spoiler".to_owned());
    }
    if session.spec.caption_placement == CaptionPlacement::Above {
        parts.push("Caption above".to_owned());
    }
    if session.spec.delivery == MediaDeliveryFormat::OriginalFile {
        parts.push("As file".to_owned());
    } else {
        parts.push(session.spec.quality.label().to_owned());
    }
    parts.join(" · ")
}
