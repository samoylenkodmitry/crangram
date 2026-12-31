//! Pre-send media editing: cropping, rotation, drawing, spoiler covers, caption placement,
//! quality scaling, and pure-Rust PNG decoding/encoding (`M02`).

use std::fmt;

use thiserror::Error;

use crate::{
    DraftReply,
    media_editor_effects::{
        MediaOverlay, PhotoAdjustments, apply_photo_adjustments, rasterize_overlay,
    },
};

/// Maximum image width or height accepted by the pre-send media editor.
pub const MAX_EDITOR_DIMENSION: u32 = 4096;

/// Maximum total pixel count accepted by the pre-send media editor (`16 MP`).
pub const MAX_EDITOR_PIXELS: usize = 4096 * 4096;

/// Minimum normalized crop extent along either axis (`5%` = `50` permille).
pub const MIN_CROP_PERMILLE: u16 = 50;

/// Full normalized axis span (`100%` = `1000` permille).
pub const MAX_CROP_PERMILLE: u16 = 1000;

/// Errors returned while decoding, editing, or encoding pre-send media.
#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum MediaEditError {
    /// Source media payload was empty.
    #[error("Choose a media file before editing.")]
    EmptyInput,
    /// Input bytes exceeded the client upload budget.
    #[error("Media file exceeds the 64 MiB upload limit.")]
    TooLarge,
    /// Image dimensions are invalid or exceed the editor safety bound.
    #[error("Image dimensions are invalid or exceed 4096x4096.")]
    InvalidDimensions,
    /// Source format could not be decoded into RGBA pixels for geometric/drawing edits.
    #[error("Image format requires decoded pixels before pixel edits can be applied.")]
    UnsupportedFormat,
    /// The client could not create a video-only Telegram animation.
    #[error("Mute as GIF needs an H.264 MP4 clip without photo edits.")]
    UnsupportedAnimation,
    /// Video container or codec could not be trimmed or recompressed.
    #[error("Video trim and recompress need a non-fragmented MP4 video clip.")]
    UnsupportedVideoEdit,
    /// Trim start/end bounds were inverted or outside the video duration.
    #[error("Video trim start must be earlier than the trim end inside the clip duration.")]
    InvalidVideoTrim,
    /// PNG bitstream was malformed or failed checksum verification.
    #[error("Invalid PNG image: {0}")]
    InvalidPng(&'static str),
}

/// Clockwise rotation applied before sending.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MediaRotation {
    /// No rotation.
    #[default]
    Deg0,
    /// 90 degrees clockwise.
    Deg90,
    /// 180 degrees clockwise.
    Deg180,
    /// 270 degrees clockwise (90 degrees counter-clockwise).
    Deg270,
}

impl MediaRotation {
    /// Advances the rotation by 90 degrees clockwise.
    #[must_use]
    pub const fn rotate_cw(self) -> Self {
        match self {
            Self::Deg0 => Self::Deg90,
            Self::Deg90 => Self::Deg180,
            Self::Deg180 => Self::Deg270,
            Self::Deg270 => Self::Deg0,
        }
    }

    /// Rotation angle in degrees (`0`, `90`, `180`, or `270`).
    #[must_use]
    pub const fn degrees(self) -> u16 {
        match self {
            Self::Deg0 => 0,
            Self::Deg90 => 90,
            Self::Deg180 => 180,
            Self::Deg270 => 270,
        }
    }
}

/// Predefined crop aspect / framing choices.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CropPreset {
    /// Full uncropped image.
    Full,
    /// Centered `1:1` crop relative to normalized dimensions.
    Square,
    /// Centered `4:3` crop.
    Landscape4x3,
    /// Centered `16:9` crop.
    Widescreen16x9,
    /// Centered `80%` tight framing crop.
    Center80,
}

/// Normalized crop rectangle expressed in permille (`0..=1000`) of the source image.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CropRect {
    /// Left edge in permille (`0..=950`).
    pub left_permille: u16,
    /// Top edge in permille (`0..=950`).
    pub top_permille: u16,
    /// Width in permille (`50..=1000`).
    pub width_permille: u16,
    /// Height in permille (`50..=1000`).
    pub height_permille: u16,
}

impl Default for CropRect {
    fn default() -> Self {
        Self::FULL
    }
}

impl CropRect {
    /// Uncropped full-frame rectangle.
    pub const FULL: Self = Self {
        left_permille: 0,
        top_permille: 0,
        width_permille: MAX_CROP_PERMILLE,
        height_permille: MAX_CROP_PERMILLE,
    };

    /// Clamps coordinates into a valid non-empty normalized rectangle.
    #[must_use]
    pub const fn normalized(self) -> Self {
        let max_start = MAX_CROP_PERMILLE - MIN_CROP_PERMILLE;
        let left = if self.left_permille > max_start {
            max_start
        } else {
            self.left_permille
        };
        let top = if self.top_permille > max_start {
            max_start
        } else {
            self.top_permille
        };
        let max_w = MAX_CROP_PERMILLE - left;
        let max_h = MAX_CROP_PERMILLE - top;
        let width = if self.width_permille < MIN_CROP_PERMILLE {
            MIN_CROP_PERMILLE
        } else if self.width_permille > max_w {
            max_w
        } else {
            self.width_permille
        };
        let height = if self.height_permille < MIN_CROP_PERMILLE {
            MIN_CROP_PERMILLE
        } else if self.height_permille > max_h {
            max_h
        } else {
            self.height_permille
        };
        Self {
            left_permille: left,
            top_permille: top,
            width_permille: width,
            height_permille: height,
        }
    }

    /// Returns `true` when this crop covers the entire image without trimming.
    #[must_use]
    pub const fn is_full(self) -> bool {
        let n = self.normalized();
        n.left_permille == 0
            && n.top_permille == 0
            && n.width_permille == MAX_CROP_PERMILLE
            && n.height_permille == MAX_CROP_PERMILLE
    }

    /// Computes a centered crop rectangle matching `preset` for a `width x height` image.
    #[must_use]
    pub fn from_preset(preset: CropPreset, width: u32, height: u32) -> Self {
        let (w, h) = (width.max(1) as u64, height.max(1) as u64);
        match preset {
            CropPreset::Full => Self::FULL,
            CropPreset::Center80 => Self {
                left_permille: 100,
                top_permille: 100,
                width_permille: 800,
                height_permille: 800,
            },
            CropPreset::Square => centered_aspect_crop(w, h, 1, 1),
            CropPreset::Landscape4x3 => centered_aspect_crop(w, h, 4, 3),
            CropPreset::Widescreen16x9 => centered_aspect_crop(w, h, 16, 9),
        }
    }
}

fn centered_aspect_crop(img_w: u64, img_h: u64, target_w: u64, target_h: u64) -> CropRect {
    if img_w * target_h >= img_h * target_w {
        let desired_w = (img_h * target_w) / target_h;
        let width_pm = ((desired_w * u64::from(MAX_CROP_PERMILLE)) / img_w)
            .clamp(u64::from(MIN_CROP_PERMILLE), u64::from(MAX_CROP_PERMILLE))
            as u16;
        let left_pm = (MAX_CROP_PERMILLE - width_pm) / 2;
        CropRect {
            left_permille: left_pm,
            top_permille: 0,
            width_permille: width_pm,
            height_permille: MAX_CROP_PERMILLE,
        }
    } else {
        let desired_h = (img_w * target_h) / target_w;
        let height_pm = ((desired_h * u64::from(MAX_CROP_PERMILLE)) / img_h)
            .clamp(u64::from(MIN_CROP_PERMILLE), u64::from(MAX_CROP_PERMILLE))
            as u16;
        let top_pm = (MAX_CROP_PERMILLE - height_pm) / 2;
        CropRect {
            left_permille: 0,
            top_permille: top_pm,
            width_permille: MAX_CROP_PERMILLE,
            height_permille: height_pm,
        }
    }
}

/// Brush color palette for pre-send freehand drawing annotations.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DrawStrokeColor {
    /// Crisp white ink.
    White,
    /// Bright crimson highlight.
    #[default]
    Crimson,
    /// Warm amber marker.
    Amber,
    /// Vivid emerald ink.
    Emerald,
    /// Sky blue ink.
    Sky,
    /// Deep charcoal ink.
    Ink,
}

impl DrawStrokeColor {
    /// All selectable brush colors in display order.
    pub const ALL: [Self; 6] = [
        Self::Crimson,
        Self::Amber,
        Self::Emerald,
        Self::Sky,
        Self::White,
        Self::Ink,
    ];

    /// Straight RGBA8 color bytes for pixel rasterization.
    #[must_use]
    pub const fn rgba(self) -> [u8; 4] {
        match self {
            Self::White => [255, 255, 255, 255],
            Self::Crimson => [239, 68, 68, 255],
            Self::Amber => [245, 158, 11, 255],
            Self::Emerald => [16, 185, 129, 255],
            Self::Sky => [14, 165, 233, 255],
            Self::Ink => [24, 24, 27, 255],
        }
    }

    /// Short display label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::White => "White",
            Self::Crimson => "Red",
            Self::Amber => "Amber",
            Self::Emerald => "Green",
            Self::Sky => "Blue",
            Self::Ink => "Ink",
        }
    }
}

/// Normalized coordinate in permille (`0..=1000`) within the cropped and rotated image frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DrawPoint {
    /// Horizontal position (`0..=1000`).
    pub x_permille: u16,
    /// Vertical position (`0..=1000`).
    pub y_permille: u16,
}

/// Freehand drawing polyline baked into the image before upload.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DrawStroke {
    /// Brush color.
    pub color: DrawStrokeColor,
    /// Brush radius in permille of the image's shorter side (`4..=80`).
    pub radius_permille: u16,
    /// Ordered polyline vertices in normalized coordinates.
    pub points: Vec<DrawPoint>,
}

/// Output resolution and compression level chosen before sending.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MediaQuality {
    /// Keep original dimensions (no resize).
    Original,
    /// High detail (longest edge capped at 2560 px).
    High,
    /// Telegram standard detail (longest edge capped at 1280 px).
    #[default]
    Standard,
    /// Compact data-saving detail (longest edge capped at 720 px).
    Compact,
}

impl MediaQuality {
    /// All quality presets in display order.
    pub const ALL: [Self; 4] = [Self::Original, Self::High, Self::Standard, Self::Compact];

    /// Maximum edge length in pixels, or `None` for unmodified dimensions.
    #[must_use]
    pub const fn max_edge_px(self) -> Option<u32> {
        match self {
            Self::Original => None,
            Self::High => Some(2560),
            Self::Standard => Some(1280),
            Self::Compact => Some(720),
        }
    }

    /// Zlib compression level used when encoding PNG output.
    #[must_use]
    pub const fn zlib_level(self) -> u8 {
        match self {
            Self::Original | Self::High => 6,
            Self::Standard => 7,
            Self::Compact => 9,
        }
    }

    /// Short display label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Original => "Original",
            Self::High => "High",
            Self::Standard => "Standard",
            Self::Compact => "Compact",
        }
    }
}

/// Whether the caption renders below or above the media bubble (`invert_media`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CaptionPlacement {
    /// Standard Telegram placement below the media.
    #[default]
    Below,
    /// Inverted Telegram placement above the media (`messages.sendMedia.invert_media`).
    Above,
}

impl CaptionPlacement {
    /// Toggles between below and above placement.
    #[must_use]
    pub const fn toggled(self) -> Self {
        match self {
            Self::Below => Self::Above,
            Self::Above => Self::Below,
        }
    }

    /// Returns `true` when Telegram's `invert_media` flag should be set.
    #[must_use]
    pub const fn is_inverted(self) -> bool {
        matches!(self, Self::Above)
    }
}

/// Whether the media should be veiled with Telegram's spoiler cover.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MediaSpoilerMode {
    /// Visible normally.
    #[default]
    Visible,
    /// Covered with a tap-to-reveal spoiler shimmer (`InputMediaUploadedPhoto.spoiler`).
    Spoiler,
}

impl MediaSpoilerMode {
    /// Toggles between visible and spoiler cover.
    #[must_use]
    pub const fn toggled(self) -> Self {
        match self {
            Self::Visible => Self::Spoiler,
            Self::Spoiler => Self::Visible,
        }
    }

    /// Returns `true` when Telegram's `spoiler` flag should be set.
    #[must_use]
    pub const fn is_spoiler(self) -> bool {
        matches!(self, Self::Spoiler)
    }
}

/// Whether the edited media sends as inline photo media, an uncompressed file, or a muted GIF.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MediaDeliveryFormat {
    /// Send as Telegram inline photo or video media.
    #[default]
    CompressedPhoto,
    /// Send as a document preserving exact bytes (`force_file: true`).
    OriginalFile,
    /// Mute a video attachment and send it as an inline looping Telegram GIF (`nosound_video`).
    MutedGif,
}

impl MediaDeliveryFormat {
    /// Toggles between inline media and uncompressed file delivery.
    #[must_use]
    pub const fn toggled(self) -> Self {
        match self {
            Self::CompressedPhoto => Self::OriginalFile,
            Self::OriginalFile | Self::MutedGif => Self::CompressedPhoto,
        }
    }

    /// Toggles muted GIF conversion for video clips.
    #[must_use]
    pub const fn toggled_muted_gif(self) -> Self {
        match self {
            Self::MutedGif => Self::CompressedPhoto,
            Self::CompressedPhoto | Self::OriginalFile => Self::MutedGif,
        }
    }
}

/// Live / Motion Photo playback and upload mode (`L565`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LivePhotoMode {
    /// Send or display as a standard still photo (`live_photo: false`).
    #[default]
    Still,
    /// Send or display as a motion photo that plays its companion clip on demand (`live_photo: true`).
    Motion,
    /// Send or display as a continuously looping motion photo (`live_photo: true`).
    Loop,
}

impl LivePhotoMode {
    /// Ordered modes offered in the composer and receiver controls.
    pub const ALL: [Self; 3] = [Self::Still, Self::Motion, Self::Loop];

    /// Human-readable mode label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Still => "Still",
            Self::Motion => "Motion",
            Self::Loop => "Loop",
        }
    }

    /// Returns `true` when Telegram's `live_photo` flag should be enabled.
    #[must_use]
    pub const fn is_live(self) -> bool {
        !matches!(self, Self::Still)
    }
}

/// Complete set of pre-send media edits chosen by the user.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MediaEditSpec {
    /// Normalized crop rectangle.
    pub crop: CropRect,
    /// Clockwise rotation.
    pub rotation: MediaRotation,
    /// Exposure, contrast, saturation, warmth, and blur adjustments.
    pub adjustments: PhotoAdjustments,
    /// Freehand drawing strokes baked into the output image.
    pub strokes: Vec<DrawStroke>,
    /// Movable text, arrow, and sticker overlays baked into the output image.
    pub overlays: Vec<MediaOverlay>,
    /// Spoiler veil setting.
    pub spoiler: MediaSpoilerMode,
    /// Caption above/below media setting.
    pub caption_placement: CaptionPlacement,
    /// Output resolution / compression target.
    pub quality: MediaQuality,
    /// Inline photo vs uncompressed file vs muted GIF delivery.
    pub delivery: MediaDeliveryFormat,
    /// Optional keyframe-aligned start/end trim range for outgoing videos (`README.md:560`).
    pub video_trim: crate::VideoTrimRange,
    /// Optional cover frame timestamp or custom cover image for outgoing videos (`README.md:562`).
    pub video_cover: crate::VideoCoverSelection,
    /// Still vs Motion vs Loop mode for outgoing Live / Motion Photos (`L565`).
    pub live_photo: LivePhotoMode,
    /// Optional companion MP4 clip bytes attached to a Live / Motion Photo (`L565`).
    pub live_video_bytes: Option<crate::SharedBytes>,
}

impl MediaEditSpec {
    /// Returns `true` when photo-specific pixel edits (crop, rotate, adjust, draw, or overlay) are set.
    #[must_use]
    pub fn has_image_only_edits(&self) -> bool {
        !self.crop.is_full()
            || self.rotation != MediaRotation::Deg0
            || !self.adjustments.is_identity()
            || !self.strokes.is_empty()
            || !self.overlays.is_empty()
    }

    /// Returns `true` when pixel processing (crop, rotate, adjust, draw, overlay, or resize) is required.
    #[must_use]
    pub fn has_pixel_edits(&self) -> bool {
        self.has_image_only_edits() || self.quality != MediaQuality::Original
    }
}

/// Straight-alpha 8-bit RGBA image buffer used by the pure-Rust media editor.
#[derive(Clone, PartialEq, Eq)]
pub struct RgbaImage {
    /// Image width in pixels (`1..=4096`).
    pub width: u32,
    /// Image height in pixels (`1..=4096`).
    pub height: u32,
    /// Row-major RGBA8 bytes (`width * height * 4`).
    pub pixels: Vec<u8>,
}

impl fmt::Debug for RgbaImage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RgbaImage")
            .field("width", &self.width)
            .field("height", &self.height)
            .field("bytes", &self.pixels.len())
            .finish()
    }
}

impl RgbaImage {
    /// Validates and constructs an `RgbaImage`.
    pub fn new(width: u32, height: u32, pixels: Vec<u8>) -> Result<Self, MediaEditError> {
        let total = validate_dimensions(width, height)?;
        if pixels.len() != total * 4 {
            return Err(MediaEditError::InvalidDimensions);
        }
        Ok(Self {
            width,
            height,
            pixels,
        })
    }

    /// Reads the RGBA pixel at `(x, y)`.
    #[must_use]
    pub fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        let idx = ((y as usize) * (self.width as usize) + (x as usize)) * 4;
        [
            self.pixels[idx],
            self.pixels[idx + 1],
            self.pixels[idx + 2],
            self.pixels[idx + 3],
        ]
    }
}

/// Edits to a Telegram GIF. The client resolves the document from the picker.
/// Thumbnail pixels never represent a sendable attachment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditedGifRequest {
    /// Original document from saved GIFs or the current inline results.
    pub doc_id: i64,
    /// Caption with Telegram formatting.
    pub caption: String,
    /// Caption position relative to the animation.
    pub placement: CaptionPlacement,
    /// Tap to reveal the animation.
    pub spoiler: MediaSpoilerMode,
    /// Selected message or passage to quote.
    pub reply: Option<DraftReply>,
    /// Delivery choice captured when opening the editor.
    pub delivery: crate::SendDeliveryMode,
    /// Optional private chat effect.
    pub effect_id: Option<i64>,
}

/// Request payload dispatched when sending media from the pre-send editor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditedMediaRequest {
    /// Independent effect selected in this editor. The text draft keeps its own selection.
    pub effect_id: Option<i64>,
    /// Delivery choice captured by the composer before opening the picker.
    pub delivery: crate::SendDeliveryMode,
    /// Original file name.
    pub file_name: String,
    /// Original MIME type.
    pub mime_type: String,
    /// Original encoded media bytes.
    pub bytes: Vec<u8>,
    /// Optional pre-decoded RGBA pixels (for JPEG/WebP/BMP decoded by platform image loaders).
    pub decoded_rgba: Option<RgbaImage>,
    /// Optional Markdown caption.
    pub caption: String,
    /// Edit specification to apply before uploading.
    pub spec: MediaEditSpec,
    /// Optional reply/quote captured when the editor opened.
    pub reply: Option<DraftReply>,
}

/// Result of running the pre-send media edit pipeline.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProcessedMedia {
    /// Processed video metadata (duration, muted GIF mode, cover frame timestamp/image) for video clips.
    pub video: Option<crate::ProcessedVideo>,
    /// Final encoded bytes ready for upload.
    pub bytes: Vec<u8>,
    /// Output filename (updated to `.png` when re-encoded).
    pub file_name: String,
    /// Output MIME type (`"image/png"` when re-encoded).
    pub mime_type: String,
    /// Output image width in pixels (`0` when original bytes were passed through undecoded).
    pub width: u32,
    /// Output image height in pixels (`0` when original bytes were passed through undecoded).
    pub height: u32,
}

/// Processes source media bytes according to `spec`, returning upload-ready bytes and metadata.
pub fn process_media_bytes(
    original_bytes: &[u8],
    file_name: &str,
    mime_type: &str,
    decoded_rgba: Option<&RgbaImage>,
    spec: &MediaEditSpec,
) -> Result<ProcessedMedia, MediaEditError> {
    if original_bytes.is_empty() {
        return Err(MediaEditError::EmptyInput);
    }
    if original_bytes.len() > crate::media::MAX_FILE_BYTES {
        return Err(MediaEditError::TooLarge);
    }
    if spec.delivery == MediaDeliveryFormat::MutedGif && !mime_type.starts_with("video/") {
        return Err(MediaEditError::UnsupportedAnimation);
    }
    if mime_type.starts_with("video/")
        && (spec.delivery != MediaDeliveryFormat::OriginalFile
            || spec.video_trim != crate::VideoTrimRange::FULL
            || spec.quality != MediaQuality::Original
            || spec.video_cover != crate::VideoCoverSelection::DefaultFrame)
    {
        return crate::video_editor::prepare_video(original_bytes, file_name, mime_type, spec);
    }
    if !spec.has_pixel_edits() {
        let (width, height) = decoded_rgba
            .map(|img| (img.width, img.height))
            .or_else(|| png_dimensions(original_bytes))
            .unwrap_or((0, 0));
        return Ok(ProcessedMedia {
            video: None,
            bytes: original_bytes.to_vec(),
            file_name: file_name.to_owned(),
            mime_type: mime_type.to_owned(),
            width,
            height,
        });
    }
    let owned_decoded;
    let source = if let Some(rgba) = decoded_rgba {
        rgba
    } else if is_png_signature(original_bytes) {
        owned_decoded = decode_png(original_bytes)?;
        &owned_decoded
    } else {
        return Err(MediaEditError::UnsupportedFormat);
    };
    let edited = apply_media_edits(source, spec)?;
    let encoded = encode_png(&edited, spec.quality.zlib_level())?;
    if encoded.len() > crate::media::MAX_FILE_BYTES {
        return Err(MediaEditError::TooLarge);
    }
    Ok(ProcessedMedia {
        video: None,
        bytes: encoded,
        file_name: replace_extension_png(file_name),
        mime_type: "image/png".to_owned(),
        width: edited.width,
        height: edited.height,
    })
}

/// Applies crop, rotation, tone/blur adjustments, drawing strokes, overlays, and quality scaling.
pub fn apply_media_edits(
    image: &RgbaImage,
    spec: &MediaEditSpec,
) -> Result<RgbaImage, MediaEditError> {
    validate_dimensions(image.width, image.height)?;
    let cropped = crop_rgba(image, spec.crop);
    let mut rotated = rotate_rgba(&cropped, spec.rotation);
    apply_photo_adjustments(&mut rotated, spec.adjustments);
    for stroke in &spec.strokes {
        rasterize_stroke(&mut rotated, stroke);
    }
    for overlay in &spec.overlays {
        rasterize_overlay(&mut rotated, overlay);
    }
    if let Some(max_edge) = spec.quality.max_edge_px() {
        let current_max = rotated.width.max(rotated.height);
        if current_max > max_edge {
            let (new_w, new_h) = scaled_dimensions(rotated.width, rotated.height, max_edge);
            return Ok(resize_bilinear(&rotated, new_w, new_h));
        }
    }
    Ok(rotated)
}

fn validate_dimensions(width: u32, height: u32) -> Result<usize, MediaEditError> {
    if width == 0 || height == 0 || width > MAX_EDITOR_DIMENSION || height > MAX_EDITOR_DIMENSION {
        return Err(MediaEditError::InvalidDimensions);
    }
    let total = (width as usize)
        .checked_mul(height as usize)
        .ok_or(MediaEditError::InvalidDimensions)?;
    if total > MAX_EDITOR_PIXELS {
        return Err(MediaEditError::InvalidDimensions);
    }
    Ok(total)
}

fn crop_rgba(image: &RgbaImage, rect: CropRect) -> RgbaImage {
    let rect = rect.normalized();
    if rect.is_full() {
        return image.clone();
    }
    let x0 = ((u64::from(image.width) * u64::from(rect.left_permille))
        / u64::from(MAX_CROP_PERMILLE)) as u32;
    let y0 = ((u64::from(image.height) * u64::from(rect.top_permille))
        / u64::from(MAX_CROP_PERMILLE)) as u32;
    let raw_w = ((u64::from(image.width) * u64::from(rect.width_permille))
        / u64::from(MAX_CROP_PERMILLE)) as u32;
    let raw_h = ((u64::from(image.height) * u64::from(rect.height_permille))
        / u64::from(MAX_CROP_PERMILLE)) as u32;
    let x0 = x0.min(image.width.saturating_sub(1));
    let y0 = y0.min(image.height.saturating_sub(1));
    let out_w = raw_w.max(1).min(image.width - x0);
    let out_h = raw_h.max(1).min(image.height - y0);
    let mut pixels = vec![0u8; (out_w as usize) * (out_h as usize) * 4];
    let src_stride = (image.width as usize) * 4;
    let dst_stride = (out_w as usize) * 4;
    for row in 0..out_h as usize {
        let src_start = ((y0 as usize) + row) * src_stride + (x0 as usize) * 4;
        let dst_start = row * dst_stride;
        pixels[dst_start..dst_start + dst_stride]
            .copy_from_slice(&image.pixels[src_start..src_start + dst_stride]);
    }
    RgbaImage {
        width: out_w,
        height: out_h,
        pixels,
    }
}

fn rotate_rgba(image: &RgbaImage, rotation: MediaRotation) -> RgbaImage {
    let w = image.width as usize;
    let h = image.height as usize;
    match rotation {
        MediaRotation::Deg0 => image.clone(),
        MediaRotation::Deg90 => {
            let (out_w, out_h) = (h, w);
            let mut pixels = vec![0u8; out_w * out_h * 4];
            for y in 0..h {
                for x in 0..w {
                    let src = (y * w + x) * 4;
                    let dst_x = h - 1 - y;
                    let dst_y = x;
                    let dst = (dst_y * out_w + dst_x) * 4;
                    pixels[dst..dst + 4].copy_from_slice(&image.pixels[src..src + 4]);
                }
            }
            RgbaImage {
                width: out_w as u32,
                height: out_h as u32,
                pixels,
            }
        }
        MediaRotation::Deg180 => {
            let mut pixels = vec![0u8; w * h * 4];
            for y in 0..h {
                for x in 0..w {
                    let src = (y * w + x) * 4;
                    let dst = ((h - 1 - y) * w + (w - 1 - x)) * 4;
                    pixels[dst..dst + 4].copy_from_slice(&image.pixels[src..src + 4]);
                }
            }
            RgbaImage {
                width: image.width,
                height: image.height,
                pixels,
            }
        }
        MediaRotation::Deg270 => {
            let (out_w, out_h) = (h, w);
            let mut pixels = vec![0u8; out_w * out_h * 4];
            for y in 0..h {
                for x in 0..w {
                    let src = (y * w + x) * 4;
                    let dst_x = y;
                    let dst_y = w - 1 - x;
                    let dst = (dst_y * out_w + dst_x) * 4;
                    pixels[dst..dst + 4].copy_from_slice(&image.pixels[src..src + 4]);
                }
            }
            RgbaImage {
                width: out_w as u32,
                height: out_h as u32,
                pixels,
            }
        }
    }
}

fn rasterize_stroke(image: &mut RgbaImage, stroke: &DrawStroke) {
    if stroke.points.is_empty() {
        return;
    }
    let min_side = f32::from(image.width.min(image.height).min(u32::from(u16::MAX)) as u16);
    let radius = ((min_side * f32::from(stroke.radius_permille.clamp(4, 80))) / 1000.0).max(1.0);
    let rgba = stroke.color.rgba();
    let max_x = image.width.saturating_sub(1) as f32;
    let max_y = image.height.saturating_sub(1) as f32;
    let map_point = |pt: DrawPoint| -> (f32, f32) {
        let x = (f32::from(pt.x_permille.min(MAX_CROP_PERMILLE)) / 1000.0) * max_x;
        let y = (f32::from(pt.y_permille.min(MAX_CROP_PERMILLE)) / 1000.0) * max_y;
        (x, y)
    };
    if stroke.points.len() == 1 {
        let (x, y) = map_point(stroke.points[0]);
        stamp_disc(image, x, y, radius, rgba);
        return;
    }
    for pair in stroke.points.windows(2) {
        let (x0, y0) = map_point(pair[0]);
        let (x1, y1) = map_point(pair[1]);
        let dx = x1 - x0;
        let dy = y1 - y0;
        let dist = (dx * dx + dy * dy).sqrt();
        let steps = ((dist / (radius * 0.45).max(0.5)).ceil() as usize).max(1);
        for step in 0..=steps {
            let t = (step as f32) / (steps as f32);
            stamp_disc(image, x0 + dx * t, y0 + dy * t, radius, rgba);
        }
    }
}

fn stamp_disc(image: &mut RgbaImage, cx: f32, cy: f32, radius: f32, rgba: [u8; 4]) {
    let min_x = (cx - radius).floor().max(0.0) as u32;
    let max_x = (cx + radius).ceil().min((image.width - 1) as f32) as u32;
    let min_y = (cy - radius).floor().max(0.0) as u32;
    let max_y = (cy + radius).ceil().min((image.height - 1) as f32) as u32;
    let r2 = radius * radius;
    let width = image.width as usize;
    for y in min_y..=max_y {
        let dy = (y as f32) - cy;
        let dy2 = dy * dy;
        for x in min_x..=max_x {
            let dx = (x as f32) - cx;
            if dx * dx + dy2 <= r2 {
                let idx = (y as usize * width + x as usize) * 4;
                blend_pixel(&mut image.pixels[idx..idx + 4], rgba);
            }
        }
    }
}

fn blend_pixel(dst: &mut [u8], src: [u8; 4]) {
    let alpha = u16::from(src[3]);
    if alpha == 255 {
        dst.copy_from_slice(&src);
        return;
    }
    let inv = 255 - alpha;
    dst[0] = ((u16::from(src[0]) * alpha + u16::from(dst[0]) * inv) / 255) as u8;
    dst[1] = ((u16::from(src[1]) * alpha + u16::from(dst[1]) * inv) / 255) as u8;
    dst[2] = ((u16::from(src[2]) * alpha + u16::from(dst[2]) * inv) / 255) as u8;
    dst[3] = (alpha + (u16::from(dst[3]) * inv) / 255).min(255) as u8;
}

pub(crate) fn scaled_dimensions(width: u32, height: u32, max_edge: u32) -> (u32, u32) {
    if width >= height {
        let new_h = ((u64::from(height) * u64::from(max_edge)) / u64::from(width.max(1)))
            .max(1)
            .min(u64::from(max_edge)) as u32;
        (max_edge.max(1), new_h)
    } else {
        let new_w = ((u64::from(width) * u64::from(max_edge)) / u64::from(height.max(1)))
            .max(1)
            .min(u64::from(max_edge)) as u32;
        (new_w, max_edge.max(1))
    }
}

pub(crate) fn resize_bilinear(image: &RgbaImage, out_w: u32, out_h: u32) -> RgbaImage {
    let mut pixels = vec![0u8; (out_w as usize) * (out_h as usize) * 4];
    let src_w = image.width;
    let src_h = image.height;
    let x_scale = (src_w as f32) / (out_w as f32);
    let y_scale = (src_h as f32) / (out_h as f32);
    for dst_y in 0..out_h {
        let sy = ((dst_y as f32 + 0.5) * y_scale - 0.5).clamp(0.0, (src_h - 1) as f32);
        let y0 = sy.floor() as u32;
        let y1 = (y0 + 1).min(src_h - 1);
        let fy = sy - y0 as f32;
        for dst_x in 0..out_w {
            let sx = ((dst_x as f32 + 0.5) * x_scale - 0.5).clamp(0.0, (src_w - 1) as f32);
            let x0 = sx.floor() as u32;
            let x1 = (x0 + 1).min(src_w - 1);
            let fx = sx - x0 as f32;
            let p00 = image.pixel(x0, y0);
            let p10 = image.pixel(x1, y0);
            let p01 = image.pixel(x0, y1);
            let p11 = image.pixel(x1, y1);
            let dst = ((dst_y as usize) * (out_w as usize) + (dst_x as usize)) * 4;
            for ch in 0..4 {
                let top = f32::from(p00[ch]) * (1.0 - fx) + f32::from(p10[ch]) * fx;
                let bot = f32::from(p01[ch]) * (1.0 - fx) + f32::from(p11[ch]) * fx;
                pixels[dst + ch] = (top * (1.0 - fy) + bot * fy).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    RgbaImage {
        width: out_w,
        height: out_h,
        pixels,
    }
}

fn replace_extension_png(file_name: &str) -> String {
    let trimmed = file_name.trim();
    if trimmed.is_empty() {
        return "edited.png".to_owned();
    }
    match trimmed.rsplit_once('.') {
        Some((stem, _)) if !stem.is_empty() => format!("{stem}.png"),
        _ => format!("{trimmed}.png"),
    }
}

const PNG_SIG: [u8; 8] = [137, 80, 78, 71, 13, 10, 26, 10];

fn is_png_signature(bytes: &[u8]) -> bool {
    bytes.len() >= PNG_SIG.len() && bytes[..PNG_SIG.len()] == PNG_SIG
}

fn png_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    if !is_png_signature(bytes) || bytes.len() < 24 {
        return None;
    }
    if &bytes[12..16] != b"IHDR" {
        return None;
    }
    let width = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    let height = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
    (width > 0 && height > 0).then_some((width, height))
}

/// Decodes a non-interlaced 8-bit PNG image into an `RgbaImage`.
pub fn decode_png(bytes: &[u8]) -> Result<RgbaImage, MediaEditError> {
    if !is_png_signature(bytes) {
        return Err(MediaEditError::InvalidPng("missing PNG signature"));
    }
    let mut pos = PNG_SIG.len();
    let mut width = 0u32;
    let mut height = 0u32;
    let mut color_type = 0u8;
    let mut seen_ihdr = false;
    let mut palette: Vec<[u8; 3]> = Vec::new();
    let mut palette_alpha: Vec<u8> = Vec::new();
    let mut idat = Vec::new();

    while pos + 12 <= bytes.len() {
        let len = u32::from_be_bytes([bytes[pos], bytes[pos + 1], bytes[pos + 2], bytes[pos + 3]])
            as usize;
        let kind = &bytes[pos + 4..pos + 8];
        let data_start = pos + 8;
        let data_end = data_start
            .checked_add(len)
            .ok_or(MediaEditError::InvalidPng("chunk length overflow"))?;
        let crc_end = data_end
            .checked_add(4)
            .ok_or(MediaEditError::InvalidPng("chunk CRC overflow"))?;
        if crc_end > bytes.len() {
            return Err(MediaEditError::InvalidPng("truncated chunk"));
        }
        let data = &bytes[data_start..data_end];
        let expected_crc = u32::from_be_bytes([
            bytes[data_end],
            bytes[data_end + 1],
            bytes[data_end + 2],
            bytes[data_end + 3],
        ]);
        if crc32_chunk(kind, data) != expected_crc {
            return Err(MediaEditError::InvalidPng("chunk CRC mismatch"));
        }
        match kind {
            b"IHDR" => {
                if data.len() != 13 {
                    return Err(MediaEditError::InvalidPng("invalid IHDR length"));
                }
                width = u32::from_be_bytes([data[0], data[1], data[2], data[3]]);
                height = u32::from_be_bytes([data[4], data[5], data[6], data[7]]);
                let bit_depth = data[8];
                color_type = data[9];
                let compression = data[10];
                let filter = data[11];
                let interlace = data[12];
                if bit_depth != 8 || compression != 0 || filter != 0 || interlace != 0 {
                    return Err(MediaEditError::InvalidPng(
                        "only 8-bit non-interlaced PNG images are supported",
                    ));
                }
                validate_dimensions(width, height)?;
                seen_ihdr = true;
            }
            b"PLTE" => {
                if !data.len().is_multiple_of(3) {
                    return Err(MediaEditError::InvalidPng("invalid PLTE length"));
                }
                palette = data.as_chunks::<3>().0.to_vec();
            }
            b"tRNS" => {
                palette_alpha = data.to_vec();
            }
            b"IDAT" => idat.extend_from_slice(data),
            b"IEND" => break,
            _ => {}
        }
        pos = crc_end;
    }

    if !seen_ihdr || idat.is_empty() {
        return Err(MediaEditError::InvalidPng("missing IHDR or IDAT chunk"));
    }
    let bpp = match color_type {
        0 | 3 => 1usize,
        4 => 2usize,
        2 => 3usize,
        6 => 4usize,
        _ => return Err(MediaEditError::InvalidPng("unsupported PNG color type")),
    };
    let raw = miniz_oxide::inflate::decompress_to_vec_zlib(&idat)
        .map_err(|_| MediaEditError::InvalidPng("zlib decompression failed"))?;
    let row_bytes = (width as usize) * bpp;
    let expected_raw = (row_bytes + 1)
        .checked_mul(height as usize)
        .ok_or(MediaEditError::InvalidDimensions)?;
    if raw.len() < expected_raw {
        return Err(MediaEditError::InvalidPng(
            "truncated decompressed scanlines",
        ));
    }

    let mut prev_row = vec![0u8; row_bytes];
    let mut curr_row = vec![0u8; row_bytes];
    let mut pixels = vec![0u8; (width as usize) * (height as usize) * 4];
    for y in 0..height as usize {
        let base = y * (row_bytes + 1);
        let filter = raw[base];
        let src_row = &raw[base + 1..base + 1 + row_bytes];
        unfilter_scanline(filter, src_row, &prev_row, &mut curr_row, bpp)?;
        let dst_row = &mut pixels[y * (width as usize) * 4..(y + 1) * (width as usize) * 4];
        expand_row_to_rgba(color_type, &curr_row, &palette, &palette_alpha, dst_row)?;
        prev_row.copy_from_slice(&curr_row);
    }

    Ok(RgbaImage {
        width,
        height,
        pixels,
    })
}

fn unfilter_scanline(
    filter: u8,
    src: &[u8],
    prev: &[u8],
    dst: &mut [u8],
    bpp: usize,
) -> Result<(), MediaEditError> {
    match filter {
        0 => dst.copy_from_slice(src),
        1 => {
            for i in 0..src.len() {
                let left = if i >= bpp { dst[i - bpp] } else { 0 };
                dst[i] = src[i].wrapping_add(left);
            }
        }
        2 => {
            for i in 0..src.len() {
                dst[i] = src[i].wrapping_add(prev[i]);
            }
        }
        3 => {
            for i in 0..src.len() {
                let left = if i >= bpp { u16::from(dst[i - bpp]) } else { 0 };
                let up = u16::from(prev[i]);
                dst[i] = src[i].wrapping_add(((left + up) / 2) as u8);
            }
        }
        4 => {
            for i in 0..src.len() {
                let a = if i >= bpp { dst[i - bpp] } else { 0 };
                let b = prev[i];
                let c = if i >= bpp { prev[i - bpp] } else { 0 };
                dst[i] = src[i].wrapping_add(paeth_predictor(a, b, c));
            }
        }
        _ => return Err(MediaEditError::InvalidPng("unknown PNG scanline filter")),
    }
    Ok(())
}

fn paeth_predictor(a: u8, b: u8, c: u8) -> u8 {
    let (a, b, c) = (i32::from(a), i32::from(b), i32::from(c));
    let p = a + b - c;
    let pa = (p - a).abs();
    let pb = (p - b).abs();
    let pc = (p - c).abs();
    if pa <= pb && pa <= pc {
        a as u8
    } else if pb <= pc {
        b as u8
    } else {
        c as u8
    }
}

fn expand_row_to_rgba(
    color_type: u8,
    row: &[u8],
    palette: &[[u8; 3]],
    palette_alpha: &[u8],
    dst: &mut [u8],
) -> Result<(), MediaEditError> {
    match color_type {
        0 => {
            for (x, &g) in row.iter().enumerate() {
                let o = x * 4;
                dst[o..o + 4].copy_from_slice(&[g, g, g, 255]);
            }
        }
        2 => {
            for (x, rgb) in row.as_chunks::<3>().0.iter().enumerate() {
                let o = x * 4;
                dst[o..o + 4].copy_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
            }
        }
        3 => {
            for (x, &idx) in row.iter().enumerate() {
                let rgb = palette
                    .get(usize::from(idx))
                    .ok_or(MediaEditError::InvalidPng("palette index out of bounds"))?;
                let alpha = palette_alpha.get(usize::from(idx)).copied().unwrap_or(255);
                let o = x * 4;
                dst[o..o + 4].copy_from_slice(&[rgb[0], rgb[1], rgb[2], alpha]);
            }
        }
        4 => {
            for (x, ga) in row.as_chunks::<2>().0.iter().enumerate() {
                let o = x * 4;
                dst[o..o + 4].copy_from_slice(&[ga[0], ga[0], ga[0], ga[1]]);
            }
        }
        6 => dst.copy_from_slice(row),
        _ => return Err(MediaEditError::InvalidPng("unsupported PNG color type")),
    }
    Ok(())
}

/// Encodes an `RgbaImage` as a standard 8-bit RGBA PNG image.
pub fn encode_png(image: &RgbaImage, zlib_level: u8) -> Result<Vec<u8>, MediaEditError> {
    let total = validate_dimensions(image.width, image.height)?;
    if image.pixels.len() != total * 4 {
        return Err(MediaEditError::InvalidDimensions);
    }
    let row_bytes = (image.width as usize) * 4;
    let mut raw = Vec::with_capacity((row_bytes + 1) * (image.height as usize));
    for y in 0..image.height as usize {
        raw.push(0);
        let start = y * row_bytes;
        raw.extend_from_slice(&image.pixels[start..start + row_bytes]);
    }
    let compressed = miniz_oxide::deflate::compress_to_vec_zlib(&raw, zlib_level.clamp(1, 9));
    let mut out = Vec::with_capacity(64 + compressed.len());
    out.extend_from_slice(&PNG_SIG);
    let mut ihdr = [0u8; 13];
    ihdr[0..4].copy_from_slice(&image.width.to_be_bytes());
    ihdr[4..8].copy_from_slice(&image.height.to_be_bytes());
    ihdr[8] = 8;
    ihdr[9] = 6;
    write_png_chunk(&mut out, b"IHDR", &ihdr);
    write_png_chunk(&mut out, b"IDAT", &compressed);
    write_png_chunk(&mut out, b"IEND", &[]);
    Ok(out)
}

fn write_png_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    out.extend_from_slice(&crc32_chunk(kind, data).to_be_bytes());
}

fn crc32_chunk(kind: &[u8], data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in kind.iter().chain(data.iter()) {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}
