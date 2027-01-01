// Pure-Canvas vector UI chrome icons so every platform including CranOS PixelsRenderer renders crisply.

use std::f32::consts::PI;

use cranpose::prelude::{
    Alignment, AnimatedContent, Box, BoxSpec, Brush, Canvas, Color, DrawScope, DrawStyle, Modifier,
    Path, Point, Rect, Size, Stroke, StrokeCap, StrokeJoin, composable, fade_in, fade_out,
    scale_in, scale_out,
};
use cranpose_animation::animateColorAsState;

use crate::{
    glass::{ACCENT_RIM, accent_circle, panel, pebble},
    line_icons::LineIcon,
    live_glass::{Ground, current_ground},
    motion::{colour_shift, rememberTouch},
    theme::CrangramPalette,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum IconKind {
    Menu,
    Lock,
    Compose,
    Close,
    ClearSearch,
    Search,
    Back,
    Phone,
    PhoneHangup,
    Video,
    Shield,
    Mic,
    MicOff,
    Speaker,
    Attach,
    Emoji,
    Send,
    Play,
    Pause,
    Pin,
    Muted,
    Archive,
    Check,
    DoubleCheck,
    Unread,
    Clock,
    Filter,
    Calendar,
    OlderMatch,
    NewerMatch,
    Alert,
    Download,
    Share,
    Refresh,
    Photo,
    Document,
    Location,
    ArrowDown,
    Flame,
    Stats,
    Eye,
    EyeOff,
    Copy,
    Reply,
    Forward,
    Edit,
    Trash,
    More,
    SwitchCamera,
    ChevronRight,
    ChevronDown,
    At,
    Heart,
    ArrowRight,
    QrCode,
    Passkey,
    Gear,
    Line(LineIcon),
}

impl IconKind {
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Menu => "Menu",
            Self::Lock => "Secret chat",
            Self::Compose => "New chat",
            Self::Close => "Close",
            Self::ClearSearch => "Clear search",
            Self::Search => "Search",
            Self::Back => "Back",
            Self::Phone => "Voice call",
            Self::PhoneHangup => "End call",
            Self::Video => "Video call",
            Self::Shield => "Verification",
            Self::Mic => "Microphone",
            Self::MicOff => "Unmute microphone",
            Self::Speaker => "Speaker",
            Self::Attach => "Attach file",
            Self::Emoji => "Emoji",
            Self::Send => "Send",
            Self::Play => "Play",
            Self::Pause => "Pause",
            Self::Pin => "Pin",
            Self::Muted => "Muted",
            Self::Archive => "Archive",
            Self::Check => "Sent",
            Self::DoubleCheck => "Read",
            Self::Unread => "Unread",
            Self::Clock => "Pending",
            Self::Filter => "Search filters",
            Self::Calendar => "Jump to date",
            Self::OlderMatch => "Older match",
            Self::NewerMatch => "Newer match",
            Self::Alert => "Alert",
            Self::Share => "Share",
            Self::Refresh => "Refresh",
            Self::Download => "Download",
            Self::Photo => "Photo",
            Self::Document => "Document",
            Self::Location => "Location",
            Self::ArrowDown => "Scroll to bottom",
            Self::Flame => "Self-destruct timer",
            Self::Stats => "Statistics",
            Self::Eye => "Views",
            Self::EyeOff => "Hidden",
            Self::Copy => "Copy",
            Self::Reply => "Reply",
            Self::Forward => "Forward",
            Self::Edit => "Edit",
            Self::Trash => "Delete",
            Self::More => "More options",
            Self::SwitchCamera => "Switch camera",
            Self::ChevronRight => "Open",
            Self::ChevronDown => "More",
            Self::At => "Mentions",
            Self::Heart => "Reactions",
            Self::ArrowRight => "Continue",
            Self::QrCode => "QR code",
            Self::Passkey => "Passkey",
            Self::Gear => "Settings",
            Self::Line(icon) => icon.label(),
        }
    }
}

#[composable]
pub(crate) fn VectorIcon(kind: IconKind, color: Color, size: f32) {
    Canvas(Modifier::empty().size_points(size, size), move |scope| {
        draw_icon(scope, kind, color);
    });
}

#[composable]
pub(crate) fn BrandMark(size: f32) {
    Canvas(Modifier::empty().size_points(size, size), move |scope| {
        let s = scope.size().width.min(scope.size().height);
        if s <= 0.0 {
            return;
        }
        let radii = cranpose::prelude::CornerRadii::uniform(s * 0.24);
        let bg = Brush::linear_gradient(vec![
            Color::from_rgb_u8(0x24, 0xB8, 0xF6),
            Color::from_rgb_u8(0x14, 0x79, 0xE8),
            Color::from_rgb_u8(0x0B, 0x3B, 0x8C),
        ]);
        scope.draw_round_rect(bg, radii);

        // Subtle inner highlight border
        scope.draw_round_rect_stroked(
            Brush::solid(Color::from_rgba_u8(255, 255, 255, 48)),
            radii,
            Stroke::new((s * 0.025).clamp(0.8, 1.8)),
        );
        draw_plane(scope, s);
    });
}

fn draw_plane(scope: &mut dyn DrawScope, s: f32) {
    // Origami paper airplane upper wing
    let mut upper = Path::new();
    upper.move_to(pt(s, 0.17, 0.49));
    upper.line_to(pt(s, 0.81, 0.23));
    upper.line_to(pt(s, 0.39, 0.59));
    upper.close();
    scope.draw_path(
        &upper,
        Brush::solid(Color::from_rgb_u8(255, 255, 255)),
        DrawStyle::Fill,
    );

    // Lower right wing
    let mut right_wing = Path::new();
    right_wing.move_to(pt(s, 0.81, 0.23));
    right_wing.line_to(pt(s, 0.63, 0.77));
    right_wing.line_to(pt(s, 0.45, 0.63));
    right_wing.close();
    scope.draw_path(
        &right_wing,
        Brush::solid(Color::from_rgb_u8(240, 248, 255)),
        DrawStyle::Fill,
    );

    // Shaded inner fold
    let mut fold = Path::new();
    fold.move_to(pt(s, 0.39, 0.59));
    fold.line_to(pt(s, 0.45, 0.63));
    fold.line_to(pt(s, 0.38, 0.77));
    fold.close();
    scope.draw_path(
        &fold,
        Brush::solid(Color::from_rgb_u8(184, 218, 248)),
        DrawStyle::Fill,
    );

    // Signature copper/amber Rust accent crease
    let mut crease = Path::new();
    crease.move_to(pt(s, 0.81, 0.23));
    crease.line_to(pt(s, 0.45, 0.63));
    crease.line_to(pt(s, 0.38, 0.77));
    crease.line_to(pt(s, 0.39, 0.59));
    crease.close();
    scope.draw_path(
        &crease,
        Brush::solid(Color::from_rgb_u8(0xD9, 0x5A, 0x1B)),
        DrawStyle::Fill,
    );
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct IconButtonSpec {
    pub(crate) bg: Color,
    pub(crate) fg: Color,
    pub(crate) visual_size: f32,
    pub(crate) hit_size: f32,
}

impl IconButtonSpec {
    pub(crate) const fn round(bg: Color, fg: Color, size: f32) -> Self {
        Self {
            bg,
            fg,
            visual_size: size,
            hit_size: if size < 44.0 { 44.0 } else { size },
        }
    }

    pub(crate) const fn compact(bg: Color, fg: Color, size: f32) -> Self {
        Self {
            bg,
            fg,
            visual_size: size,
            hit_size: size,
        }
    }
}

#[composable]
pub(crate) fn VectorIconButton(
    kind: IconKind,
    spec: IconButtonSpec,
    on_click: impl Fn() + 'static,
) {
    VectorIconButtonWithModifier(kind, spec, Modifier::empty(), on_click);
}

#[composable]
pub(crate) fn VectorIconButtonWithModifier(
    kind: IconKind,
    spec: IconButtonSpec,
    modifier: Modifier,
    on_click: impl Fn() + 'static,
) {
    let touch = rememberTouch();
    let icon_size = (spec.visual_size * 0.50).max(12.0);
    Box(
        touch.clickable(
            Modifier::empty()
                .content_description(kind.label())
                .then(modifier)
                .size_points(spec.hit_size, spec.hit_size),
            move |_: Point| on_click(),
        ),
        BoxSpec::new().content_alignment(Alignment::CENTER),
        move || {
            let radius = spec.visual_size * 0.5;
            let visual_mod = Modifier::empty().size_points(spec.visual_size, spec.visual_size);
            let has_ground = spec.bg.3 > 0.01;
            let visual_mod = if has_ground && current_ground() == Ground::Page {
                panel(visual_mod, radius, spec.bg)
            } else {
                // Only glass answers a finger by itself.
                let lifted = touch.lift(visual_mod, 0.13);
                let surface = if has_ground {
                    panel(lifted, radius, spec.bg)
                } else {
                    lifted
                };
                touch.wash(surface, radius, spec.fg.with_alpha(0.16))
            };
            Box(
                visual_mod,
                BoxSpec::new().content_alignment(Alignment::CENTER),
                move || MorphingIcon(kind, spec.fg, icon_size),
            );
        },
    );
}

/// A round button filled with colour. The colour shifts when its meaning changes.
#[composable]
pub(crate) fn AccentIconButton(
    kind: IconKind,
    spec: IconButtonSpec,
    on_click: impl Fn() + 'static,
) {
    AccentIconButtonEnabled(kind, spec, Modifier::empty(), true, on_click);
}

#[composable]
pub(crate) fn AccentIconButtonEnabled(
    kind: IconKind,
    spec: IconButtonSpec,
    modifier: Modifier,
    enabled: bool,
    on_click: impl Fn() + 'static,
) {
    let size = spec.visual_size;
    let fill = animateColorAsState(spec.bg, colour_shift(), "button fill").get();
    let labeled = Modifier::empty()
        .content_description(kind.label())
        .then(modifier);
    let mut surface = accent_circle(labeled, size, fill).semantics(move |config| {
        config.role = Some(cranpose::SemanticsWidgetRole::Button);
        config.enabled = enabled;
    });
    if enabled {
        surface = surface.clickable(move |_: Point| on_click());
    }
    Box(
        surface,
        BoxSpec::new().content_alignment(Alignment::CENTER),
        move || MorphingIcon(kind, spec.fg, size * 0.46),
    );
}

/// The play button of a bubble. It lies on glass, so it has no lens of its own.
#[composable]
pub(crate) fn PlayButton(
    modifier: Modifier,
    kind: IconKind,
    description: &'static str,
    size: f32,
    palette: CrangramPalette,
    on_click: impl Fn() + 'static,
) {
    let touch = rememberTouch();
    let surface = pebble(
        touch
            .lift(modifier, 0.13)
            .size_points(size, size)
            .content_description(description),
        size * 0.5,
        palette.accent,
        ACCENT_RIM,
    );
    Box(
        touch.clickable(surface, move |_: Point| on_click()),
        BoxSpec::new().content_alignment(Alignment::CENTER),
        move || MorphingIcon(kind, palette.text_on_accent, size * 0.48),
    );
}

/// An icon that turns into the next one when its kind changes.
#[composable]
pub(crate) fn MorphingIcon(kind: IconKind, color: Color, size: f32) {
    AnimatedContent(
        kind,
        |_, _| (fade_in() + scale_in(0.4)).together_with(fade_out() + scale_out(0.4)),
        move |kind| VectorIcon(kind, color, size),
    );
}

fn round_stroke(width: f32) -> Stroke {
    Stroke::new(width)
        .with_cap(StrokeCap::Round)
        .with_join(StrokeJoin::Round)
}

fn pt(s: f32, x: f32, y: f32) -> Point {
    Point { x: x * s, y: y * s }
}

fn rect_of(s: f32, x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::from_origin_size(
        pt(s, x, y),
        Size {
            width: w * s,
            height: h * s,
        },
    )
}

// A person who holds a key.
fn draw_passkey(scope: &mut dyn DrawScope, s: f32, brush: Brush, stroke: Stroke) {
    scope.draw_circle_stroked(brush.clone(), pt(s, 0.42, 0.27), s * 0.17, stroke);
    let mut shoulders = Path::new();
    shoulders.move_to(pt(s, 0.10, 0.90));
    shoulders.cubic_to(pt(s, 0.10, 0.66), pt(s, 0.22, 0.56), pt(s, 0.40, 0.56));
    shoulders.line_to(pt(s, 0.50, 0.56));
    scope.draw_path(&shoulders, brush.clone(), DrawStyle::Stroke(stroke));
    scope.draw_circle_stroked(brush.clone(), pt(s, 0.77, 0.58), s * 0.12, stroke);
    let mut shaft = Path::new();
    for (index, (x, y)) in [(0.68, 0.67), (0.50, 0.86), (0.59, 0.93), (0.64, 0.87)]
        .into_iter()
        .enumerate()
    {
        if index == 0 {
            shaft.move_to(pt(s, x, y));
        } else {
            shaft.line_to(pt(s, x, y));
        }
    }
    scope.draw_path(&shaft, brush, DrawStyle::Stroke(stroke));
}

fn draw_gear(scope: &mut dyn DrawScope, s: f32, brush: Brush, stroke: Stroke) {
    const TEETH: usize = 8;
    let turn = PI / TEETH as f32;
    let mut rim = Path::new();
    for tooth in 0..TEETH {
        let middle = 2.0 * turn * tooth as f32;
        for (index, (way, reach)) in [(-0.62, 0.32), (-0.36, 0.43), (0.36, 0.43), (0.62, 0.32)]
            .into_iter()
            .enumerate()
        {
            let (sin, cos) = (middle + way * turn).sin_cos();
            let corner = pt(s, 0.5 + reach * cos, 0.5 + reach * sin);
            if tooth == 0 && index == 0 {
                rim.move_to(corner);
            } else {
                rim.line_to(corner);
            }
        }
    }
    rim.close();
    scope.draw_path(&rim, brush.clone(), DrawStyle::Stroke(stroke));
    scope.draw_circle_stroked(brush, pt(s, 0.5, 0.5), s * 0.14, stroke);
}

fn draw_icon(scope: &mut dyn DrawScope, kind: IconKind, color: Color) {
    let s = scope.size().width.min(scope.size().height);
    if s <= 0.0 {
        return;
    }
    let brush = Brush::solid(color);
    let sw = (s * 0.095).clamp(1.2, 2.6);
    let stroke = round_stroke(sw);
    let thin = round_stroke((sw * 0.85).max(1.0));
    let radii = cranpose::prelude::CornerRadii::uniform(s * 0.10);

    match kind {
        IconKind::Share => {
            for (a, b, c, d) in [
                (0.50, 0.59, 0.50, 0.07),
                (0.50, 0.07, 0.31, 0.26),
                (0.50, 0.07, 0.69, 0.26),
                (0.32, 0.42, 0.16, 0.42),
                (0.16, 0.42, 0.16, 0.89),
                (0.16, 0.89, 0.84, 0.89),
                (0.84, 0.89, 0.84, 0.42),
                (0.84, 0.42, 0.68, 0.42),
            ] {
                scope.draw_line(brush.clone(), pt(s, a, b), pt(s, c, d), thin);
            }
        }
        IconKind::Refresh => {
            scope.draw_arc(
                brush.clone(),
                pt(s, 0.5, 0.54),
                s * 0.35,
                -PI * 0.30,
                PI * 1.86,
                stroke,
            );
            scope.draw_line(brush.clone(), pt(s, 0.44, 0.055), pt(s, 0.61, 0.19), thin);
            scope.draw_line(brush, pt(s, 0.61, 0.19), pt(s, 0.45, 0.34), thin);
        }
        IconKind::Menu => {
            for y in [0.26, 0.50, 0.74] {
                scope.draw_line(brush.clone(), pt(s, 0.16, y), pt(s, 0.84, y), stroke);
            }
        }
        IconKind::Lock => {
            scope.draw_arc(brush.clone(), pt(s, 0.50, 0.40), s * 0.19, PI, PI, stroke);
            scope.draw_round_rect_at(
                rect_of(s, 0.22, 0.42, 0.56, 0.44),
                brush,
                cranpose::prelude::CornerRadii::uniform(s * 0.10),
            );
        }
        IconKind::Compose | IconKind::Edit => {
            let mut path = Path::new();
            path.move_to(pt(s, 0.22, 0.78));
            path.line_to(pt(s, 0.28, 0.56));
            path.line_to(pt(s, 0.68, 0.16));
            path.line_to(pt(s, 0.84, 0.32));
            path.line_to(pt(s, 0.44, 0.72));
            path.close();
            scope.draw_path(&path, brush.clone(), DrawStyle::Stroke(thin));
            scope.draw_line(brush, pt(s, 0.58, 0.26), pt(s, 0.74, 0.42), thin);
        }
        IconKind::Close | IconKind::ClearSearch => {
            scope.draw_line(brush.clone(), pt(s, 0.24, 0.24), pt(s, 0.76, 0.76), stroke);
            scope.draw_line(brush, pt(s, 0.76, 0.24), pt(s, 0.24, 0.76), stroke);
        }
        IconKind::Search => {
            scope.draw_circle_stroked(brush.clone(), pt(s, 0.43, 0.43), s * 0.25, stroke);
            scope.draw_line(brush, pt(s, 0.62, 0.62), pt(s, 0.84, 0.84), stroke);
        }
        IconKind::Back => {
            let mut path = Path::new();
            path.move_to(pt(s, 0.62, 0.14));
            path.line_to(pt(s, 0.27, 0.50));
            path.line_to(pt(s, 0.62, 0.86));
            scope.draw_path(&path, brush, DrawStyle::Stroke(stroke));
        }
        IconKind::ArrowDown => {
            scope.draw_line(brush.clone(), pt(s, 0.50, 0.20), pt(s, 0.50, 0.78), stroke);
            scope.draw_line(brush.clone(), pt(s, 0.24, 0.54), pt(s, 0.50, 0.80), stroke);
            scope.draw_line(brush, pt(s, 0.76, 0.54), pt(s, 0.50, 0.80), stroke);
        }
        IconKind::Phone => {
            let mut path = Path::new();
            path.move_to(pt(s, 0.24, 0.18));
            path.line_to(pt(s, 0.40, 0.32));
            path.line_to(pt(s, 0.34, 0.42));
            path.line_to(pt(s, 0.58, 0.66));
            path.line_to(pt(s, 0.68, 0.60));
            path.line_to(pt(s, 0.82, 0.76));
            path.line_to(pt(s, 0.70, 0.86));
            path.line_to(pt(s, 0.46, 0.76));
            path.line_to(pt(s, 0.24, 0.54));
            path.line_to(pt(s, 0.14, 0.30));
            path.close();
            scope.draw_path(&path, brush, DrawStyle::Fill);
        }
        IconKind::PhoneHangup => {
            scope.draw_arc(
                brush.clone(),
                pt(s, 0.50, 0.64),
                s * 0.30,
                PI * 1.15,
                PI * 0.70,
                round_stroke(sw * 1.35),
            );
            scope.draw_circle(brush.clone(), pt(s, 0.22, 0.54), s * 0.08);
            scope.draw_circle(brush, pt(s, 0.78, 0.54), s * 0.08);
        }
        IconKind::Video => {
            scope.draw_round_rect_at_stroked(
                rect_of(s, 0.12, 0.28, 0.52, 0.44),
                brush.clone(),
                radii,
                thin,
            );
            let mut lens = Path::new();
            lens.move_to(pt(s, 0.66, 0.44));
            lens.line_to(pt(s, 0.88, 0.30));
            lens.line_to(pt(s, 0.88, 0.70));
            lens.line_to(pt(s, 0.66, 0.56));
            lens.close();
            scope.draw_path(&lens, brush, DrawStyle::Stroke(thin));
        }
        IconKind::Shield => {
            let mut path = Path::new();
            path.move_to(pt(s, 0.50, 0.12));
            path.line_to(pt(s, 0.82, 0.24));
            path.line_to(pt(s, 0.78, 0.56));
            path.line_to(pt(s, 0.50, 0.88));
            path.line_to(pt(s, 0.22, 0.56));
            path.line_to(pt(s, 0.18, 0.24));
            path.close();
            scope.draw_path(&path, brush.clone(), DrawStyle::Stroke(thin));
            scope.draw_line(brush.clone(), pt(s, 0.36, 0.50), pt(s, 0.46, 0.60), thin);
            scope.draw_line(brush, pt(s, 0.46, 0.60), pt(s, 0.65, 0.38), thin);
        }
        IconKind::Mic | IconKind::MicOff => {
            scope.draw_round_rect_at_stroked(
                rect_of(s, 0.36, 0.14, 0.28, 0.42),
                brush.clone(),
                cranpose::prelude::CornerRadii::uniform(s * 0.14),
                thin,
            );
            scope.draw_arc(brush.clone(), pt(s, 0.50, 0.48), s * 0.26, 0.0, PI, thin);
            scope.draw_line(brush.clone(), pt(s, 0.50, 0.74), pt(s, 0.50, 0.86), thin);
            scope.draw_line(brush.clone(), pt(s, 0.34, 0.86), pt(s, 0.66, 0.86), thin);
            if kind == IconKind::MicOff {
                scope.draw_line(brush, pt(s, 0.18, 0.18), pt(s, 0.82, 0.82), stroke);
            }
        }
        IconKind::Speaker | IconKind::Muted => {
            let mut cone = Path::new();
            cone.move_to(pt(s, 0.14, 0.38));
            cone.line_to(pt(s, 0.32, 0.38));
            cone.line_to(pt(s, 0.52, 0.20));
            cone.line_to(pt(s, 0.52, 0.80));
            cone.line_to(pt(s, 0.32, 0.62));
            cone.line_to(pt(s, 0.14, 0.62));
            cone.close();
            scope.draw_path(&cone, brush.clone(), DrawStyle::Fill);
            if kind == IconKind::Speaker {
                scope.draw_arc(brush.clone(), pt(s, 0.56, 0.50), s * 0.16, -0.8, 1.6, thin);
                scope.draw_arc(brush, pt(s, 0.56, 0.50), s * 0.28, -0.8, 1.6, thin);
            } else {
                scope.draw_line(brush.clone(), pt(s, 0.64, 0.36), pt(s, 0.86, 0.64), thin);
                scope.draw_line(brush, pt(s, 0.86, 0.36), pt(s, 0.64, 0.64), thin);
            }
        }
        IconKind::Attach => {
            scope.draw_line(brush.clone(), pt(s, 0.30, 0.66), pt(s, 0.62, 0.26), thin);
            scope.draw_arc(
                brush.clone(),
                pt(s, 0.68, 0.30),
                s * 0.12,
                -PI * 0.75,
                PI * 1.15,
                thin,
            );
            scope.draw_line(brush.clone(), pt(s, 0.76, 0.38), pt(s, 0.42, 0.78), thin);
            scope.draw_arc(
                brush.clone(),
                pt(s, 0.32, 0.70),
                s * 0.14,
                PI * 0.25,
                PI * 1.1,
                thin,
            );
            scope.draw_line(brush, pt(s, 0.22, 0.60), pt(s, 0.52, 0.24), thin);
        }
        IconKind::Emoji => {
            scope.draw_circle_stroked(brush.clone(), pt(s, 0.50, 0.50), s * 0.36, thin);
            scope.draw_circle(brush.clone(), pt(s, 0.38, 0.41), s * 0.05);
            scope.draw_circle(brush.clone(), pt(s, 0.62, 0.41), s * 0.05);
            scope.draw_arc(
                brush,
                pt(s, 0.50, 0.49),
                s * 0.18,
                PI * 0.18,
                PI * 0.64,
                thin,
            );
        }
        IconKind::Send => {
            let mut plane = Path::new();
            plane.move_to(pt(s, 0.14, 0.20));
            plane.line_to(pt(s, 0.88, 0.50));
            plane.line_to(pt(s, 0.14, 0.80));
            plane.line_to(pt(s, 0.28, 0.50));
            plane.close();
            scope.draw_path(&plane, brush, DrawStyle::Fill);
        }
        IconKind::Play => {
            let mut tri = Path::new();
            tri.move_to(pt(s, 0.30, 0.18));
            tri.line_to(pt(s, 0.82, 0.50));
            tri.line_to(pt(s, 0.30, 0.82));
            tri.close();
            scope.draw_path(&tri, brush, DrawStyle::Fill);
        }
        IconKind::Pause => {
            let r = cranpose::prelude::CornerRadii::uniform(s * 0.06);
            scope.draw_round_rect_at(rect_of(s, 0.26, 0.20, 0.18, 0.60), brush.clone(), r);
            scope.draw_round_rect_at(rect_of(s, 0.56, 0.20, 0.18, 0.60), brush, r);
        }
        IconKind::Pin => {
            scope.draw_line(brush.clone(), pt(s, 0.34, 0.22), pt(s, 0.66, 0.22), stroke);
            scope.draw_line(brush.clone(), pt(s, 0.40, 0.22), pt(s, 0.36, 0.52), thin);
            scope.draw_line(brush.clone(), pt(s, 0.60, 0.22), pt(s, 0.64, 0.52), thin);
            scope.draw_line(brush.clone(), pt(s, 0.26, 0.54), pt(s, 0.74, 0.54), stroke);
            scope.draw_line(brush, pt(s, 0.50, 0.54), pt(s, 0.50, 0.86), stroke);
        }
        IconKind::Archive => {
            scope.draw_round_rect_at_stroked(
                rect_of(s, 0.14, 0.20, 0.72, 0.18),
                brush.clone(),
                radii,
                thin,
            );
            scope.draw_round_rect_at_stroked(
                rect_of(s, 0.20, 0.38, 0.60, 0.44),
                brush.clone(),
                radii,
                thin,
            );
            scope.draw_line(brush, pt(s, 0.40, 0.56), pt(s, 0.60, 0.56), thin);
        }
        IconKind::Check => {
            scope.draw_line(brush.clone(), pt(s, 0.20, 0.54), pt(s, 0.40, 0.74), stroke);
            scope.draw_line(brush, pt(s, 0.40, 0.74), pt(s, 0.82, 0.26), stroke);
        }
        IconKind::Unread => {
            scope.draw_round_rect_at_stroked(
                rect_of(s, 0.10, 0.23, 0.80, 0.54),
                brush.clone(),
                radii,
                thin,
            );
            scope.draw_line(brush.clone(), pt(s, 0.12, 0.28), pt(s, 0.50, 0.53), thin);
            scope.draw_line(brush, pt(s, 0.50, 0.53), pt(s, 0.88, 0.28), thin);
        }
        IconKind::DoubleCheck => {
            scope.draw_line(brush.clone(), pt(s, 0.10, 0.54), pt(s, 0.28, 0.72), thin);
            scope.draw_line(brush.clone(), pt(s, 0.28, 0.72), pt(s, 0.62, 0.28), thin);
            scope.draw_line(brush.clone(), pt(s, 0.38, 0.62), pt(s, 0.48, 0.72), thin);
            scope.draw_line(brush, pt(s, 0.48, 0.72), pt(s, 0.88, 0.28), thin);
        }
        IconKind::Filter => {
            for (y, inset) in [(0.24, 0.10), (0.50, 0.23), (0.76, 0.39)] {
                scope.draw_line(brush.clone(), pt(s, inset, y), pt(s, 1.0 - inset, y), thin);
            }
        }
        IconKind::Calendar => {
            scope.draw_round_rect_at_stroked(
                rect_of(s, 0.13, 0.20, 0.74, 0.66),
                brush.clone(),
                radii,
                thin,
            );
            for x in [0.32, 0.68] {
                scope.draw_line(brush.clone(), pt(s, x, 0.11), pt(s, x, 0.28), thin);
            }
            scope.draw_line(brush.clone(), pt(s, 0.13, 0.42), pt(s, 0.87, 0.42), thin);
            scope.draw_circle(brush, pt(s, 0.38, 0.63), s * 0.07);
        }
        IconKind::Clock => {
            scope.draw_circle_stroked(brush.clone(), pt(s, 0.50, 0.50), s * 0.35, thin);
            scope.draw_line(brush.clone(), pt(s, 0.50, 0.50), pt(s, 0.50, 0.28), thin);
            scope.draw_line(brush, pt(s, 0.50, 0.50), pt(s, 0.67, 0.58), thin);
        }
        IconKind::Alert => {
            scope.draw_line(brush.clone(), pt(s, 0.50, 0.18), pt(s, 0.50, 0.58), stroke);
            scope.draw_circle(brush, pt(s, 0.50, 0.78), s * 0.07);
        }
        IconKind::Download => {
            scope.draw_line(brush.clone(), pt(s, 0.50, 0.16), pt(s, 0.50, 0.66), stroke);
            scope.draw_line(brush.clone(), pt(s, 0.30, 0.48), pt(s, 0.50, 0.68), stroke);
            scope.draw_line(brush.clone(), pt(s, 0.70, 0.48), pt(s, 0.50, 0.68), stroke);
            scope.draw_line(brush, pt(s, 0.20, 0.82), pt(s, 0.80, 0.82), stroke);
        }
        IconKind::Photo => {
            scope.draw_round_rect_at_stroked(
                rect_of(s, 0.14, 0.20, 0.72, 0.60),
                brush.clone(),
                radii,
                thin,
            );
            scope.draw_circle(brush.clone(), pt(s, 0.36, 0.40), s * 0.07);
            scope.draw_line(brush.clone(), pt(s, 0.20, 0.72), pt(s, 0.42, 0.52), thin);
            scope.draw_line(brush.clone(), pt(s, 0.42, 0.52), pt(s, 0.56, 0.64), thin);
            scope.draw_line(brush.clone(), pt(s, 0.56, 0.64), pt(s, 0.68, 0.48), thin);
            scope.draw_line(brush, pt(s, 0.68, 0.48), pt(s, 0.82, 0.70), thin);
        }
        IconKind::Document => {
            scope.draw_round_rect_at_stroked(
                rect_of(s, 0.20, 0.14, 0.60, 0.72),
                brush.clone(),
                radii,
                thin,
            );
            scope.draw_line(brush.clone(), pt(s, 0.34, 0.40), pt(s, 0.66, 0.40), thin);
            scope.draw_line(brush.clone(), pt(s, 0.34, 0.56), pt(s, 0.66, 0.56), thin);
            scope.draw_line(brush, pt(s, 0.34, 0.70), pt(s, 0.54, 0.70), thin);
        }
        IconKind::Location => {
            let mut pin = Path::new();
            pin.move_to(pt(s, 0.50, 0.88));
            pin.line_to(pt(s, 0.24, 0.50));
            pin.line_to(pt(s, 0.26, 0.28));
            pin.line_to(pt(s, 0.50, 0.14));
            pin.line_to(pt(s, 0.74, 0.28));
            pin.line_to(pt(s, 0.76, 0.50));
            pin.close();
            scope.draw_path(&pin, brush.clone(), DrawStyle::Stroke(thin));
            scope.draw_circle(brush, pt(s, 0.50, 0.40), s * 0.09);
        }
        IconKind::Flame => {
            let mut flame = Path::new();
            flame.move_to(pt(s, 0.50, 0.12));
            flame.line_to(pt(s, 0.76, 0.48));
            flame.line_to(pt(s, 0.70, 0.76));
            flame.line_to(pt(s, 0.50, 0.88));
            flame.line_to(pt(s, 0.30, 0.76));
            flame.line_to(pt(s, 0.24, 0.48));
            flame.close();
            scope.draw_path(&flame, brush, DrawStyle::Fill);
        }
        IconKind::Stats => {
            let r = cranpose::prelude::CornerRadii::uniform(s * 0.05);
            scope.draw_round_rect_at(rect_of(s, 0.18, 0.54, 0.16, 0.30), brush.clone(), r);
            scope.draw_round_rect_at(rect_of(s, 0.42, 0.22, 0.16, 0.62), brush.clone(), r);
            scope.draw_round_rect_at(rect_of(s, 0.66, 0.38, 0.16, 0.46), brush, r);
        }
        IconKind::Eye | IconKind::EyeOff => {
            scope.draw_arc(
                brush.clone(),
                pt(s, 0.50, 0.74),
                s * 0.42,
                -PI * 0.76,
                PI * 0.52,
                thin,
            );
            scope.draw_arc(
                brush.clone(),
                pt(s, 0.50, 0.26),
                s * 0.42,
                PI * 0.24,
                PI * 0.52,
                thin,
            );
            scope.draw_circle(brush.clone(), pt(s, 0.50, 0.50), s * 0.10);
            if kind == IconKind::EyeOff {
                scope.draw_line(brush, pt(s, 0.20, 0.20), pt(s, 0.80, 0.80), stroke);
            }
        }
        IconKind::Copy => {
            scope.draw_round_rect_at_stroked(
                rect_of(s, 0.34, 0.16, 0.48, 0.52),
                brush.clone(),
                radii,
                thin,
            );
            scope.draw_round_rect_at_stroked(
                rect_of(s, 0.18, 0.32, 0.48, 0.52),
                brush,
                radii,
                thin,
            );
        }
        IconKind::Reply => {
            scope.draw_line(brush.clone(), pt(s, 0.42, 0.26), pt(s, 0.18, 0.48), stroke);
            scope.draw_line(brush.clone(), pt(s, 0.42, 0.70), pt(s, 0.18, 0.48), stroke);
            scope.draw_line(brush.clone(), pt(s, 0.20, 0.48), pt(s, 0.64, 0.48), stroke);
            scope.draw_arc(
                brush,
                pt(s, 0.64, 0.66),
                s * 0.18,
                -PI * 0.5,
                PI * 0.5,
                stroke,
            );
        }
        IconKind::Forward => {
            scope.draw_line(brush.clone(), pt(s, 0.58, 0.26), pt(s, 0.82, 0.48), stroke);
            scope.draw_line(brush.clone(), pt(s, 0.58, 0.70), pt(s, 0.82, 0.48), stroke);
            scope.draw_line(brush.clone(), pt(s, 0.80, 0.48), pt(s, 0.36, 0.48), stroke);
            scope.draw_arc(brush, pt(s, 0.36, 0.66), s * 0.18, PI, PI * 0.5, stroke);
        }
        IconKind::ArrowRight => {
            for (a, b, c, d) in [
                (0.12, 0.50, 0.86, 0.50),
                (0.60, 0.25, 0.86, 0.50),
                (0.60, 0.75, 0.86, 0.50),
            ] {
                scope.draw_line(brush.clone(), pt(s, a, b), pt(s, c, d), stroke);
            }
        }
        IconKind::QrCode => {
            for (x, y) in [(0.10, 0.10), (0.56, 0.10), (0.10, 0.56), (0.56, 0.56)] {
                scope.draw_round_rect_at_stroked(
                    rect_of(s, x, y, 0.34, 0.34),
                    brush.clone(),
                    radii,
                    thin,
                );
            }
        }
        IconKind::Passkey => draw_passkey(scope, s, brush, thin),
        IconKind::Gear => draw_gear(scope, s, brush, thin),
        IconKind::Line(icon) => icon.draw(scope, color),
        IconKind::ChevronRight => {
            scope.draw_line(brush.clone(), pt(s, 0.36, 0.24), pt(s, 0.64, 0.50), stroke);
            scope.draw_line(brush, pt(s, 0.64, 0.50), pt(s, 0.36, 0.76), stroke);
        }
        IconKind::OlderMatch => {
            scope.draw_line(brush.clone(), pt(s, 0.24, 0.62), pt(s, 0.50, 0.36), stroke);
            scope.draw_line(brush, pt(s, 0.50, 0.36), pt(s, 0.76, 0.62), stroke);
        }
        IconKind::NewerMatch | IconKind::ChevronDown => {
            scope.draw_line(brush.clone(), pt(s, 0.24, 0.38), pt(s, 0.50, 0.64), stroke);
            scope.draw_line(brush, pt(s, 0.50, 0.64), pt(s, 0.76, 0.38), stroke);
        }
        IconKind::Trash => {
            scope.draw_line(brush.clone(), pt(s, 0.18, 0.28), pt(s, 0.82, 0.28), thin);
            scope.draw_line(brush.clone(), pt(s, 0.38, 0.18), pt(s, 0.62, 0.18), thin);
            scope.draw_round_rect_at_stroked(
                rect_of(s, 0.26, 0.28, 0.48, 0.56),
                brush.clone(),
                radii,
                thin,
            );
            scope.draw_line(brush.clone(), pt(s, 0.42, 0.44), pt(s, 0.42, 0.72), thin);
            scope.draw_line(brush, pt(s, 0.58, 0.44), pt(s, 0.58, 0.72), thin);
        }
        IconKind::More => {
            for x in [0.24, 0.50, 0.76] {
                scope.draw_circle(brush.clone(), pt(s, x, 0.50), s * 0.08);
            }
        }
        IconKind::SwitchCamera => {
            scope.draw_arc(
                brush.clone(),
                pt(s, 0.50, 0.50),
                s * 0.30,
                -PI * 0.85,
                PI * 0.72,
                thin,
            );
            scope.draw_line(brush.clone(), pt(s, 0.78, 0.24), pt(s, 0.78, 0.42), thin);
            scope.draw_line(brush.clone(), pt(s, 0.62, 0.40), pt(s, 0.78, 0.42), thin);
            scope.draw_arc(
                brush.clone(),
                pt(s, 0.50, 0.50),
                s * 0.30,
                PI * 0.15,
                PI * 0.72,
                thin,
            );
            scope.draw_line(brush.clone(), pt(s, 0.22, 0.76), pt(s, 0.22, 0.58), thin);
            scope.draw_line(brush, pt(s, 0.38, 0.60), pt(s, 0.22, 0.58), thin);
        }
        IconKind::At => {
            // Inner letter ring and open outer sweep of '@'.
            scope.draw_circle_stroked(brush.clone(), pt(s, 0.49, 0.51), s * 0.14, thin);
            scope.draw_line(brush.clone(), pt(s, 0.63, 0.37), pt(s, 0.63, 0.58), thin);
            scope.draw_arc(brush.clone(), pt(s, 0.71, 0.58), s * 0.08, 0.0, PI, thin);
            scope.draw_arc(
                brush,
                pt(s, 0.50, 0.50),
                s * 0.32,
                PI * 0.28,
                -PI * 1.72,
                thin,
            );
        }
        IconKind::Heart => {
            let mut heart = Path::new();
            heart.move_to(pt(s, 0.50, 0.80));
            heart.line_to(pt(s, 0.22, 0.52));
            heart.line_to(pt(s, 0.19, 0.37));
            heart.line_to(pt(s, 0.29, 0.24));
            heart.line_to(pt(s, 0.43, 0.26));
            heart.line_to(pt(s, 0.50, 0.35));
            heart.line_to(pt(s, 0.57, 0.26));
            heart.line_to(pt(s, 0.71, 0.24));
            heart.line_to(pt(s, 0.81, 0.37));
            heart.line_to(pt(s, 0.78, 0.52));
            heart.close();
            scope.draw_path(&heart, brush, DrawStyle::Fill);
        }
    }
}
