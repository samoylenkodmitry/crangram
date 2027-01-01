// Shared composable primitives and formatting utilities for CranGram screens.

mod center_active_tab;
mod check_pill;
mod media_reply_banner;
mod radio_row;
mod search_input;
use std::{rc::Rc, time::Duration};

pub(crate) use center_active_tab::CenterActiveTab;
pub(crate) use check_pill::{CheckMark, CheckPill};
use coroflow::FlowExt;
use crangram_client::model::{ConnectionStatus, SharedBytes};
use cranpose::{
    AsyncImage, MutableState,
    liquid::LiquidMotion,
    prelude::{
        Alignment, AnimatedVisibility, Axis, BasicSecureTextField, BasicTextFieldDecorated,
        BasicTextFieldOptions, Box, BoxSpec, Brush, Canvas, Color, Column, ColumnSpec, Constraints,
        ContentScale, CornerRadii, FocusRequester, ImageRequest, ImeAction, Key, KeyEventType,
        KeyboardActionHandler, KeyboardOptions, LayoutModifierMeasureResult, LinearArrangement,
        Modifier, Point, PointerEventKind, RoundedCornerShape, Row, RowSpec, Scrollbar,
        ScrollbarAdapter, ScrollbarColors, ScrollbarSpec, SecureTextFieldOptions, Size, State,
        Stroke, Text, TextFieldLineLimits, TextFieldState, TextObfuscationMode, TextOptions,
        TextOverflow, TextWithOptions, VerticalAlignment, composable, fade_in, fade_out, remember,
        rememberMutableStateOf, scale_in, scale_out,
    },
    text::FontWeight,
};
use cranpose_animation::animateColorAsState;
use cranpose_coroflow::{CollectFlow, snapshotFlow};
pub(crate) use media_reply_banner::MediaReplyBanner;
pub(crate) use radio_row::RadioRow;
pub(crate) use search_input::SearchInput;

use crate::{
    icons::{IconButtonSpec, IconKind, VectorIcon, VectorIconButton},
    motion::{colour_shift, rememberBeat, rememberPresence},
    theme::{CrangramPalette, avatar_color, text_style},
};

#[derive(Clone)]
pub(crate) struct Callback(Rc<dyn Fn()>);

impl Callback {
    pub(crate) fn new(handler: impl Fn() + 'static) -> Self {
        Self(Rc::new(handler))
    }

    pub(crate) fn call(&self) {
        (self.0)();
    }
}

impl PartialEq for Callback {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

#[derive(Clone)]
pub(crate) struct IdCallback(Rc<dyn Fn(i64)>);

impl IdCallback {
    pub(crate) fn new(handler: impl Fn(i64) + 'static) -> Self {
        Self(Rc::new(handler))
    }

    pub(crate) fn call(&self, id: i64) {
        (self.0)(id);
    }
}

impl PartialEq for IdCallback {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

#[derive(Clone)]
pub(crate) struct FocusRef(Rc<FocusRequester>);

impl FocusRef {
    pub(crate) fn new() -> Self {
        Self(Rc::new(FocusRequester::new()))
    }

    pub(crate) fn request_focus(&self) {
        let _ = self.0.request_focus();
    }

    pub(crate) fn as_requester(&self) -> &FocusRequester {
        &self.0
    }
}

impl PartialEq for FocusRef {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

pub(crate) fn content_image_key(prefix: &str, bytes: &SharedBytes) -> String {
    format!("{prefix}-{}-{:016x}", bytes.len(), bytes.fingerprint())
}

pub(crate) fn format_compact_u32(count: u32) -> String {
    if count >= 1_000_000 {
        format!("{:.1}M", f64::from(count) / 1_000_000.0)
    } else if count >= 10_000 {
        format!("{}K", count / 1_000)
    } else if count >= 1_000 {
        format!("{:.1}K", f64::from(count) / 1_000.0)
    } else {
        count.to_string()
    }
}

pub(crate) fn single_line_options() -> TextOptions {
    TextOptions {
        overflow: TextOverflow::Ellipsis,
        soft_wrap: false,
        max_lines: Some(1),
        min_lines: 1,
    }
}

pub(crate) fn initials(name: &str) -> String {
    let mut chars = String::with_capacity(8);
    for word in name.split_whitespace().take(2) {
        if let Some(ch) = word.chars().next() {
            for upper in ch.to_uppercase() {
                chars.push(upper);
            }
        }
    }
    if chars.is_empty() {
        chars.push('?');
    }
    chars
}

pub(crate) fn format_duration(secs: u32) -> String {
    let mins = secs / 60;
    let rem = secs % 60;
    if mins >= 60 {
        let hrs = mins / 60;
        let rem_m = mins % 60;
        format!("{hrs}:{rem_m:02}:{rem:02}")
    } else {
        format!("{mins:02}:{rem:02}")
    }
}

pub(crate) fn format_bytes(bytes: i64) -> String {
    let b = bytes.max(0) as f64;
    if b < 1024.0 {
        format!("{bytes} B")
    } else if b < 1024.0 * 1024.0 {
        format!("{:.1} KB", b / 1024.0)
    } else if b < 1024.0 * 1024.0 * 1024.0 {
        format!("{:.1} MB", b / (1024.0 * 1024.0))
    } else {
        format!("{:.2} GB", b / (1024.0 * 1024.0 * 1024.0))
    }
}

pub(crate) fn format_ttl(secs: i32) -> String {
    match secs {
        s if s <= 0 => "Off".to_string(),
        s if s < 60 => format!("{s}s"),
        s if s < 3600 => format!("{}m", s / 60),
        s if s < 86_400 => format!("{}h", s / 3600),
        s if s < 604_800 => format!("{}d", s / 86_400),
        s => format!("{}w", s / 604_800),
    }
}

pub(crate) fn format_fingerprint_blocks(raw: &str) -> String {
    let hex: Vec<char> = raw.chars().filter(char::is_ascii_alphanumeric).collect();
    if hex.is_empty() {
        return raw.to_string();
    }
    let mut out = String::with_capacity(hex.len() + hex.len() / 4 + 4);
    for (idx, chunk) in hex.chunks(4).enumerate() {
        if idx > 0 {
            if idx.is_multiple_of(4) {
                out.push('\n');
            } else {
                out.push(' ');
            }
        }
        for &ch in chunk {
            out.push(ch.to_ascii_uppercase());
        }
    }
    out
}

pub(crate) fn day_bucket(unix_secs: i32) -> i64 {
    i64::from(unix_secs).div_euclid(86_400)
}

pub(crate) fn set_active_localization(state: crangram_client::LocalizationState) {
    ACTIVE_LOCALIZATION.with(|slot| *slot.borrow_mut() = state);
}

thread_local! {
    static ACTIVE_LOCALIZATION: std::cell::RefCell<crangram_client::LocalizationState> =
        std::cell::RefCell::new(crangram_client::LocalizationState::default());
}

pub(crate) fn format_date_divider(msg_unix: i32, now_unix: i64) -> String {
    ACTIVE_LOCALIZATION.with(|slot| slot.borrow().format_date_divider(msg_unix, now_unix))
}

pub(crate) fn mime_from_file_name(name: &str) -> &'static str {
    let ext = name.rsplit('.').next().unwrap_or("");
    if ext.eq_ignore_ascii_case("jpg") || ext.eq_ignore_ascii_case("jpeg") {
        "image/jpeg"
    } else if ext.eq_ignore_ascii_case("png") {
        "image/png"
    } else if ext.eq_ignore_ascii_case("webp") {
        "image/webp"
    } else if ext.eq_ignore_ascii_case("gif") {
        "image/gif"
    } else if ext.eq_ignore_ascii_case("heic") {
        "image/heic"
    } else if ext.eq_ignore_ascii_case("ogg") || ext.eq_ignore_ascii_case("opus") {
        "audio/ogg"
    } else if ext.eq_ignore_ascii_case("mp3") {
        "audio/mpeg"
    } else if ext.eq_ignore_ascii_case("wav") {
        "audio/wav"
    } else if ext.eq_ignore_ascii_case("flac") {
        "audio/flac"
    } else if ext.eq_ignore_ascii_case("m4a") {
        "audio/mp4"
    } else if ext.eq_ignore_ascii_case("mp4") || ext.eq_ignore_ascii_case("m4v") {
        "video/mp4"
    } else if ext.eq_ignore_ascii_case("mov") {
        "video/quicktime"
    } else if ext.eq_ignore_ascii_case("webm") {
        "video/webm"
    } else if ext.eq_ignore_ascii_case("mkv") {
        "video/x-matroska"
    } else if ext.eq_ignore_ascii_case("pdf") {
        "application/pdf"
    } else if ext.eq_ignore_ascii_case("zip") {
        "application/zip"
    } else if ext.eq_ignore_ascii_case("txt") {
        "text/plain"
    } else {
        "application/octet-stream"
    }
}

#[derive(Clone, PartialEq)]
pub(crate) struct AvatarSpec {
    pub(crate) color_index: u8,
    pub(crate) size: f32,
    pub(crate) online: bool,
    pub(crate) is_secret: bool,
    pub(crate) ring_color: Color,
    pub(crate) cache_key: Option<String>,
    pub(crate) image_bytes: Option<SharedBytes>,
}

#[composable]
pub(crate) fn Avatar(title: String, spec: AvatarSpec, palette: CrangramPalette) {
    let bg = avatar_color(spec.color_index);
    let label = initials(&title);
    let font_size = (spec.size * 0.38).max(11.0);
    let dot_size = dot_size(spec.size);
    let ring = spec.ring_color;
    let size = spec.size;
    let is_secret = spec.is_secret;
    let online = spec.online;
    let image_bytes = spec.image_bytes;
    let cache_key = spec.cache_key;

    Box(
        Modifier::empty().size_points(size, size),
        BoxSpec::new().content_alignment(Alignment::CENTER),
        move || {
            let label_inner = label.clone();
            let raw_opt = image_bytes.clone().filter(|b| !b.is_empty());
            if let Some(raw) = raw_opt {
                let prefix = cache_key.as_deref().unwrap_or("avatar");
                let key = content_image_key(prefix, &raw);
                let request = ImageRequest::bytes(key, raw.to_arc());
                let fallback_label = label_inner.clone();
                let error_label = label_inner;
                AsyncImage(
                    request,
                    Some(title.clone()),
                    Modifier::empty()
                        .size_points(size, size)
                        .rounded_corners(size * 0.5)
                        .clip_to_bounds(),
                    ContentScale::Crop,
                    move || AvatarInitials(fallback_label.clone(), size, font_size, bg),
                    move |_| AvatarInitials(error_label.clone(), size, font_size, bg),
                );
            } else {
                AvatarInitials(label_inner, size, font_size, bg);
            }

            if is_secret {
                let badge = dot_size + 5.0;
                Box(
                    Modifier::empty()
                        .align(Alignment::BOTTOM_END)
                        .size_points(badge, badge)
                        .background(palette.secret_green)
                        .rounded_corners(badge * 0.5)
                        .border(
                            1.5,
                            Brush::solid(ring),
                            RoundedCornerShape::uniform(badge * 0.5),
                        ),
                    BoxSpec::new().content_alignment(Alignment::CENTER),
                    move || {
                        VectorIcon(
                            IconKind::Lock,
                            palette.text_on_accent,
                            (dot_size * 0.72).max(7.0),
                        );
                    },
                );
            } else {
                Box(
                    Modifier::empty().align(Alignment::BOTTOM_END),
                    BoxSpec::new(),
                    move || OnlineDot(online, dot_size, ring, palette.secret_green),
                );
            }
        },
    );
}

/// The size of the dot on a picture of `size`.
pub(crate) fn dot_size(size: f32) -> f32 {
    (size * 0.28).clamp(9.0, 14.0)
}

/// The sign of a person who is online.
#[composable]
pub(crate) fn OnlineDot(online: bool, size: f32, ring: Color, fill: Color) {
    AnimatedVisibility(
        online,
        (fade_in() + scale_in(0.0)).with_animation(LiquidMotion::bouncy()),
        (fade_out() + scale_out(0.0)).with_animation(colour_shift()),
        move || {
            Box(
                Modifier::empty()
                    .size_points(size, size)
                    .background(fill)
                    .rounded_corners(size * 0.5)
                    .border(
                        1.5,
                        Brush::solid(ring),
                        RoundedCornerShape::uniform(size * 0.5),
                    ),
                BoxSpec::new(),
                || {},
            );
        },
    );
}

#[composable]
fn AvatarInitials(label: String, size: f32, font_size: f32, bg: Color) {
    let lit = crate::glass::lighter(bg, 0.26);
    Box(
        Modifier::empty()
            .size_points(size, size)
            .draw_behind(move |scope| {
                let middle = Point::new(size * 0.5, size * 0.5);
                scope.draw_circle(
                    Brush::vertical_gradient(vec![lit, bg], 0.0, size),
                    middle,
                    size * 0.5,
                );
                scope.draw_circle_stroked(
                    Brush::vertical_gradient(
                        vec![
                            Color::from_rgba_u8(255, 255, 255, 120),
                            Color::from_rgba_u8(255, 255, 255, 18),
                        ],
                        0.0,
                        size,
                    ),
                    middle,
                    size * 0.5 - 0.5,
                    Stroke::new(1.0),
                );
            }),
        BoxSpec::new().content_alignment(Alignment::CENTER),
        move || {
            Text(
                label.clone(),
                Modifier::empty(),
                text_style(
                    font_size,
                    FontWeight::SEMI_BOLD,
                    Color::from_rgb_u8(255, 255, 255),
                ),
            );
        },
    );
}

pub(crate) fn glass_modal_modifier(
    modifier: Modifier,
    radius: f32,
    palette: CrangramPalette,
) -> Modifier {
    crate::glass::raised(modifier, radius, palette)
}

#[composable]
pub(crate) fn GlassHairline(palette: CrangramPalette, indent_start: f32, indent_end: f32) {
    Box(
        Modifier::empty()
            .fill_max_width()
            .padding_each(indent_start, 0.0, indent_end, 0.0)
            .height(0.65)
            .background(palette.divider),
        BoxSpec::new(),
        || {},
    );
}

#[composable]
pub(crate) fn GlassVerticalDivider(palette: CrangramPalette, height: f32) {
    Box(
        Modifier::empty()
            .size_points(0.75, height)
            .background(palette.divider),
        BoxSpec::new(),
        || {},
    );
}

/// Adds tab semantics to controls that already handle clicks and press feedback.
pub(crate) fn tab_modifier(selected: bool) -> Modifier {
    Modifier::empty().semantics(move |config| {
        config.role = Some(cranpose::SemanticsWidgetRole::Tab);
        config.selected = Some(selected);
    })
}

#[composable]
pub(crate) fn PillButton(
    label: String,
    bg: Color,
    fg: Color,
    modifier: Modifier,
    on_click: impl Fn() + 'static,
) {
    let fg = crate::live_glass::label_ink(fg);
    Box(
        crate::glass::pill(modifier.height_in(44.0, f32::INFINITY), bg)
            .clickable(move |_: Point| on_click())
            .padding_symmetric(14.0, 8.0),
        BoxSpec::new().content_alignment(Alignment::CENTER),
        move || {
            TextWithOptions(
                label.clone(),
                Modifier::empty(),
                text_style(13.5, FontWeight::SEMI_BOLD, fg),
                single_line_options(),
            );
        },
    );
}

#[composable]
pub(crate) fn CheckOption(
    label: String,
    tag: &'static str,
    checked: bool,
    palette: CrangramPalette,
    change: impl Fn(bool) + Copy + 'static,
) {
    Row(
        Modifier::empty().fill_max_width(),
        RowSpec::new().vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            cranpose::liquid::LiquidCheckbox(
                Modifier::empty()
                    .test_tag(tag)
                    .content_description(label.clone()),
                checked,
                change,
            );
            Text(
                label.clone(),
                Modifier::empty()
                    .weight(1.0)
                    .clickable(move |_| change(!checked)),
                text_style(14.0, FontWeight::NORMAL, palette.text_primary),
            );
        },
    );
}

#[composable]
pub(crate) fn PillButtonEnabled(
    label: String,
    bg: Color,
    fg: Color,
    enabled: bool,
    modifier: Modifier,
    on_click: impl Fn() + 'static,
) {
    let eff_bg = if enabled {
        bg
    } else {
        Color(bg.0, bg.1, bg.2, bg.3 * 0.55)
    };
    let fg = crate::live_glass::label_ink(fg);
    let eff_fg = animateColorAsState(
        if enabled {
            fg
        } else {
            Color(fg.0, fg.1, fg.2, fg.3 * 0.72)
        },
        colour_shift(),
        "pill text",
    )
    .get();
    let mut mod_chain = crate::glass::pill(modifier.height_in(40.0, f32::INFINITY), eff_bg)
        .semantics(move |config| {
            config.role = Some(cranpose::SemanticsWidgetRole::Button);
            config.enabled = enabled;
        });
    if enabled {
        mod_chain = mod_chain.clickable(move |_: Point| on_click());
    }
    Box(
        mod_chain.padding_symmetric(14.0, 9.0),
        BoxSpec::new().content_alignment(Alignment::CENTER),
        move || {
            TextWithOptions(
                label.clone(),
                Modifier::empty(),
                text_style(13.5, FontWeight::SEMI_BOLD, eff_fg),
                single_line_options(),
            );
        },
    );
}

#[composable]
pub(crate) fn ConfirmActionDialog(
    visible: MutableState<bool>,
    tag: &'static str,
    prompt: &'static str,
    confirm_label: &'static str,
    palette: CrangramPalette,
    on_confirm: impl Fn() + Copy + 'static,
) {
    if visible.get() {
        let dismiss = move || visible.set(false);
        crate::list_actions::ActionDialog(Callback::new(dismiss), move |place| {
            Column(
                glass_modal_modifier(
                    place
                        .padding(16.0)
                        .width_in(0.0, 340.0)
                        .test_tag(format!("{tag}-dialog")),
                    22.0,
                    palette,
                )
                .padding(16.0),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(12.0)),
                move || {
                    Text(
                        prompt,
                        Modifier::empty(),
                        text_style(16.0, FontWeight::MEDIUM, palette.text_primary),
                    );
                    PillButton(
                        confirm_label.into(),
                        palette.danger_red,
                        palette.text_on_accent,
                        Modifier::empty().fill_max_width(),
                        move || {
                            if visible.get_non_reactive() {
                                dismiss();
                                on_confirm();
                            }
                        },
                    );
                    PillButton(
                        "Cancel".into(),
                        palette.surface,
                        palette.text_secondary,
                        Modifier::empty()
                            .fill_max_width()
                            .test_tag(format!("{tag}-cancel")),
                        dismiss,
                    );
                },
            );
        });
    }
}

#[composable]
pub(crate) fn ConfirmActionRow(
    prompt: &'static str,
    confirm_label: &'static str,
    palette: CrangramPalette,
    on_confirm: impl Fn() + 'static,
    on_cancel: impl Fn() + 'static,
) {
    let confirm = Rc::new(on_confirm);
    let cancel = Rc::new(on_cancel);
    Row(
        Modifier::empty()
            .fill_max_width()
            .background(palette.danger_soft)
            .rounded_corners(10.0)
            .border(
                1.0,
                Brush::solid(palette.danger_red),
                RoundedCornerShape::uniform(10.0),
            )
            .padding_symmetric(10.0, 8.0),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            Text(
                prompt,
                Modifier::empty().weight(1.0),
                text_style(12.5, FontWeight::MEDIUM, palette.text_primary),
            );
            let c1 = Rc::clone(&cancel);
            PillButton(
                "Cancel".to_string(),
                palette.surface_elevated,
                palette.text_secondary,
                Modifier::empty(),
                move || c1(),
            );
            let c2 = Rc::clone(&confirm);
            PillButton(
                confirm_label.to_string(),
                palette.danger_red,
                palette.text_on_accent,
                Modifier::empty(),
                move || c2(),
            );
        },
    );
}

// A list at rest shows no scrollbar after this time.
const SCROLLBAR_LINGERS: Duration = Duration::from_millis(900);

// A card around a short scrolled column keeps the height of the column: the strip of the scrollbar
// follows it.
fn as_tall_as(list: &ScrollbarAdapter, modifier: Modifier) -> Modifier {
    let ScrollbarAdapter::Scroll(scroll) = list.clone() else {
        return modifier.fill_max_height();
    };
    modifier.layout(move |_, strip, constraints| {
        let height = scroll.viewport_extent().min(constraints.max_height);
        let placed = strip.measure(Constraints {
            min_height: height,
            max_height: height,
            ..constraints
        });
        LayoutModifierMeasureResult::new(Size::new(placed.width(), height), 0.0, 0.0)
    })
}

#[composable]
pub(crate) fn CrangramVerticalScrollbar<S: Into<ScrollbarAdapter> + Clone + PartialEq + 'static>(
    state: S,
    palette: CrangramPalette,
    modifier: Modifier,
) {
    let list = state.clone().into();
    let shown = rememberMutableStateOf(|| false);
    let is_held = rememberMutableStateOf(|| false);
    let place = || {
        let list = list.clone();
        snapshotFlow(move || match &list {
            ScrollbarAdapter::Scroll(scroll) => (0, scroll.value()),
            ScrollbarAdapter::LazyList(list) => (
                list.first_visible_item_index(),
                list.first_visible_item_scroll_offset(),
            ),
        })
        .distinct_until_changed()
    };
    let mut has_started = false;
    CollectFlow((), place(), move |_| {
        // The place where the list starts is no motion.
        if std::mem::replace(&mut has_started, true) {
            shown.set(true);
        }
    });
    CollectFlow((), place().debounce(SCROLLBAR_LINGERS), move |_| {
        if !is_held.get_non_reactive() {
            shown.set(false);
        }
    });
    // A strip of 22 dp takes the pointer. The pill lies on its outer edge.
    Box(
        as_tall_as(&list, modifier)
            .padding_each(0.0, 6.0, 2.0, 6.0)
            .width(22.0),
        BoxSpec::new(),
        move || {
            let state = state.clone();
            AnimatedVisibility(shown.get(), fade_in(), fade_out(), move || {
                ShownScrollbar(state.clone(), is_held, shown, palette);
            });
        },
    );
}

// A pointer on the bar keeps it on the screen.
#[composable]
fn ShownScrollbar<S: Into<ScrollbarAdapter> + Clone + PartialEq + 'static>(
    state: S,
    is_held: MutableState<bool>,
    shown: MutableState<bool>,
    palette: CrangramPalette,
) {
    let base = palette.text_muted;
    let colors = ScrollbarColors {
        track: Color::TRANSPARENT,
        thumb: Color(base.0, base.1, base.2, 0.40),
        dragged_thumb: Color(palette.accent.0, palette.accent.1, palette.accent.2, 0.90),
    };
    let spec = ScrollbarSpec::default()
        .thickness(3.5)
        .min_thumb_extent(38.0)
        .colors(colors);
    Scrollbar(
        Modifier::empty()
            .fill_max_size()
            .test_tag("list-scrollbar")
            .pointer_input((), move |scope| async move {
                scope
                    .await_pointer_event_scope(|events| async move {
                        loop {
                            match events.await_pointer_event().await.kind {
                                PointerEventKind::Exit
                                | PointerEventKind::Up
                                | PointerEventKind::Cancel => {
                                    is_held.set(false);
                                    shown.set(false);
                                }
                                _ => is_held.set(true),
                            }
                        }
                    })
                    .await;
            }),
        state,
        Axis::Vertical,
        spec,
    );
}

#[composable]
pub(crate) fn ConnectionDot(status: ConnectionStatus, palette: CrangramPalette) {
    let color = match status {
        ConnectionStatus::Connected => palette.secret_green,
        ConnectionStatus::Connecting | ConnectionStatus::Syncing => palette.warning_amber,
        ConnectionStatus::Error(_) => palette.danger_red,
        ConnectionStatus::Disconnected => palette.text_muted,
    };
    let color = animateColorAsState(color, colour_shift(), "connection").get();
    if matches!(
        status,
        ConnectionStatus::Connecting | ConnectionStatus::Syncing | ConnectionStatus::Error(_)
    ) {
        PulseDot(color, 8.0);
    } else {
        Box(
            Modifier::empty()
                .size_points(8.0, 8.0)
                .background(color)
                .rounded_corners(4.0),
            BoxSpec::new(),
            || {},
        );
    }
}

/// A dot that sends out rings while something goes on.
#[composable]
pub(crate) fn PulseDot(color: Color, size: f32) {
    let beat = rememberBeat(Duration::from_millis(1400));
    Canvas(Modifier::empty().size_points(size, size), move |scope| {
        let beat = beat.get();
        let middle = Point::new(size * 0.5, size * 0.5);
        let faded = Color(
            color.0,
            color.1,
            color.2,
            0.55 * (1.0 - beat) * (1.0 - beat),
        );
        scope.draw_circle(Brush::solid(faded), middle, size * (0.5 + 0.75 * beat));
        scope.draw_circle(Brush::solid(color), middle, size * 0.5);
    });
}

pub(crate) fn connection_label(status: &ConnectionStatus) -> &'static str {
    match status {
        ConnectionStatus::Disconnected => "Offline",
        ConnectionStatus::Connecting => "Connecting…",
        ConnectionStatus::Syncing => "Syncing…",
        ConnectionStatus::Connected => "Online",
        ConnectionStatus::Error(_) => "Reconnecting…",
    }
}

#[derive(Clone, PartialEq)]
pub(crate) struct InputFieldSpec {
    pub(crate) placeholder: String,
    pub(crate) line_limits: TextFieldLineLimits,
    pub(crate) keyboard: KeyboardOptions,
    pub(crate) font_size: f32,
    pub(crate) radius: f32,
    pub(crate) pad_h: f32,
    pub(crate) pad_v: f32,
    /// The room after the text for a button inside the field.
    pub(crate) end_room: f32,
    pub(crate) on_submit: Option<Callback>,
    pub(crate) on_up_when_empty: Option<Callback>,
    pub(crate) focus_requester: Option<FocusRef>,
}

impl InputFieldSpec {
    pub(crate) fn single_line(placeholder: impl Into<String>) -> Self {
        Self {
            placeholder: placeholder.into(),
            line_limits: TextFieldLineLimits::SingleLine,
            keyboard: KeyboardOptions::default(),
            font_size: 14.0,
            radius: 10.0,
            pad_h: 12.0,
            pad_v: 10.0,
            end_room: 0.0,
            on_submit: None,
            on_up_when_empty: None,
            focus_requester: None,
        }
    }

    pub(crate) fn with_keyboard(mut self, keyboard: KeyboardOptions) -> Self {
        self.keyboard = keyboard;
        self
    }

    pub(crate) fn with_ime_action(mut self, ime_action: ImeAction) -> Self {
        self.keyboard.ime_action = ime_action;
        self
    }

    pub(crate) fn with_submit(mut self, on_submit: Callback) -> Self {
        self.on_submit = Some(on_submit);
        self
    }

    pub(crate) fn with_up_when_empty(mut self, on_up: Callback) -> Self {
        self.on_up_when_empty = Some(on_up);
        self
    }

    pub(crate) fn with_focus(mut self, focus: FocusRef) -> Self {
        self.focus_requester = Some(focus);
        self
    }

    pub(crate) fn multiline(placeholder: impl Into<String>, max_lines: usize) -> Self {
        Self {
            placeholder: placeholder.into(),
            line_limits: TextFieldLineLimits::MultiLine {
                min_lines: 1,
                max_lines,
            },
            keyboard: KeyboardOptions::default(),
            font_size: 14.0,
            radius: 18.0,
            pad_h: 14.0,
            pad_v: 9.0,
            end_room: 0.0,
            on_submit: None,
            on_up_when_empty: None,
            focus_requester: None,
        }
    }
}

fn wire_key_handlers(
    mut modifier: Modifier,
    state: TextFieldState,
    on_submit: Option<Callback>,
    on_up_when_empty: Option<Callback>,
    focus_requester: Option<&FocusRef>,
) -> Modifier {
    if let Some(requester) = focus_requester {
        modifier = modifier.focus_requester(requester.as_requester());
    }
    if on_submit.is_some() || on_up_when_empty.is_some() {
        modifier = modifier.on_preview_key_event(move |event| {
            if event.type_() != KeyEventType::KeyDown {
                return false;
            }
            let no_mods =
                !event.is_ctrl_pressed() && !event.is_alt_pressed() && !event.is_meta_pressed();
            if let Some(submit) = &on_submit
                && matches!(event.key(), Key::Enter | Key::NumPadEnter)
                && no_mods
                && !event.is_shift_pressed()
            {
                submit.call();
                return true;
            }
            if let Some(up) = &on_up_when_empty
                && event.key() == Key::DirectionUp
                && no_mods
                && !event.is_shift_pressed()
                && state.with_text(str::is_empty)
            {
                up.call();
                return true;
            }
            false
        });
    }
    modifier
}

/// The accent light around a text field that has the focus.
#[derive(Clone, Copy)]
struct FieldGlow {
    focused: MutableState<bool>,
    presence: State<f32>,
}

#[composable]
fn rememberFieldGlow() -> FieldGlow {
    let focused = rememberMutableStateOf(|| false);
    FieldGlow {
        focused,
        presence: rememberPresence(focused.get()),
    }
}

impl FieldGlow {
    fn lit(self, modifier: Modifier, radius: f32, palette: CrangramPalette) -> Modifier {
        let accent = palette.accent;
        modifier
            .on_focus_changed(move |state| self.focused.set(state.has_focus()))
            .draw_behind(move |scope| {
                let presence = self.presence.get();
                if presence < 0.004 {
                    return;
                }
                let radii = CornerRadii::uniform(radius.min(scope.size().height * 0.5));
                for (width, alpha) in [(7.0, 0.10), (4.0, 0.18), (1.6, 0.85)] {
                    scope.draw_round_rect_stroked(
                        Brush::solid(Color(accent.0, accent.1, accent.2, alpha * presence)),
                        radii,
                        Stroke::new(width),
                    );
                }
            })
    }
}

#[composable]
pub(crate) fn StyledTextField(
    state: TextFieldState,
    spec: InputFieldSpec,
    modifier: Modifier,
    palette: CrangramPalette,
) {
    let on_keyboard_action = spec.on_submit.clone().map(|cb| {
        KeyboardActionHandler::new(move |_| {
            cb.call();
        })
    });
    let options = BasicTextFieldOptions {
        text_style: text_style(spec.font_size, FontWeight::NORMAL, palette.text_primary),
        cursor_color: palette.accent,
        line_limits: spec.line_limits,
        keyboard_options: spec.keyboard,
        on_keyboard_action,
        ..BasicTextFieldOptions::default()
    };
    let placeholder = spec.placeholder;
    let font_size = spec.font_size;
    let radius = spec.radius;
    let pad_h = spec.pad_h;
    let pad_v = spec.pad_v;
    let end_room = spec.end_room;
    let glow = rememberFieldGlow();
    let field_mod = wire_key_handlers(
        glow.lit(
            crate::glass::input(modifier.height_in(44.0, f32::INFINITY), radius, palette),
            radius,
            palette,
        )
        .padding_each(pad_h, pad_v, pad_h + end_room, pad_v),
        state,
        spec.on_submit,
        spec.on_up_when_empty,
        spec.focus_requester.as_ref(),
    );
    BasicTextFieldDecorated(state, field_mod, options, move |scope| {
        let placeholder_inner = placeholder.clone();
        Box(
            Modifier::empty().fill_max_width(),
            BoxSpec::new().content_alignment(Alignment::CENTER_START),
            move || {
                if state.with_text(str::is_empty) {
                    TextWithOptions(
                        placeholder_inner.clone(),
                        Modifier::empty(),
                        text_style(font_size, FontWeight::NORMAL, palette.text_muted),
                        single_line_options(),
                    );
                }
                scope.inner_text_field();
            },
        );
    });
}

#[composable]
pub(crate) fn StyledSearchField(
    input: SearchInput,
    placeholder: String,
    focus: Option<FocusRef>,
    modifier: Modifier,
    palette: CrangramPalette,
    on_clear: Option<Callback>,
    on_submit: Option<Callback>,
) {
    let state = input.field;
    let options = BasicTextFieldOptions {
        on_keyboard_action: on_submit.map(|cb| {
            KeyboardActionHandler::new(move |_| {
                input.accept();
                cb.call();
            })
        }),
        text_style: text_style(14.0, FontWeight::NORMAL, palette.text_primary),
        cursor_color: palette.accent,
        line_limits: TextFieldLineLimits::SingleLine,
        keyboard_options: KeyboardOptions {
            ime_action: ImeAction::Search,
            ..KeyboardOptions::default()
        },
        ..BasicTextFieldOptions::default()
    };
    let search_tint = if palette.is_dark {
        Color(
            palette.surface.0,
            palette.surface.1,
            palette.surface.2,
            0.39,
        )
    } else {
        Color(
            palette.surface.0,
            palette.surface.1,
            palette.surface.2,
            0.41,
        )
    };
    let fallback_focus = remember(FocusRef::new).with(Clone::clone);
    let focus = focus.unwrap_or(fallback_focus);
    let escape_focus = focus.clone();
    let clear_key = on_clear.clone();
    let glow = rememberFieldGlow();
    search_input::SearchSpeech(input, focus.clone(), placeholder.clone());
    // Single-line text fields route Enter to their IME action. A preview handler
    // here would submit a result when Enter targets the trailing button.
    let field_mod = glow
        .lit(
            crate::glass::field(
                modifier
                    .content_description(placeholder.clone())
                    .on_preview_key_event(move |event| {
                        if event.type_() == KeyEventType::KeyDown && event.key() == Key::Escape {
                            if input.dismiss(&escape_focus) {
                                return true;
                            }
                            if !state.with_text(str::is_empty)
                                && let Some(clear) = &clear_key
                            {
                                clear.call();
                                escape_focus.request_focus();
                                return true;
                            }
                        }
                        false
                    })
                    .height_in(44.0, f32::INFINITY),
                search_tint,
            ),
            22.0,
            palette,
        )
        .padding_each(12.0, 0.0, 8.0, 0.0)
        .focus_requester(focus.as_requester());
    BasicTextFieldDecorated(state, field_mod, options, move |scope| {
        let focus = focus.clone();
        let placeholder_inner = placeholder.clone();
        let clear_cb = on_clear.clone();
        let scope_rc = Rc::new(scope);
        Row(
            Modifier::empty().fill_max_width(),
            RowSpec::new()
                .horizontal_arrangement(LinearArrangement::SpacedBy(7.0))
                .vertical_alignment(VerticalAlignment::CenterVertically),
            move || {
                VectorIcon(IconKind::Search, palette.text_muted, 15.0);
                let ph = placeholder_inner.clone();
                let sc = Rc::clone(&scope_rc);
                Box(
                    Modifier::empty().weight(1.0),
                    BoxSpec::new().content_alignment(Alignment::CENTER_START),
                    move || {
                        if state.with_text(str::is_empty) {
                            let status = input.status();
                            let modifier = if status.is_some() {
                                Modifier::empty()
                                    .test_tag("search-speech-status")
                                    .live_region(cranpose::LiveRegionMode::Polite)
                            } else {
                                Modifier::empty()
                            };
                            TextWithOptions(
                                status.map_or_else(|| ph.clone(), str::to_owned),
                                modifier,
                                text_style(
                                    14.0,
                                    FontWeight::NORMAL,
                                    if status.is_some() {
                                        palette.text_primary
                                    } else {
                                        palette.text_muted
                                    },
                                ),
                                single_line_options(),
                            );
                        }
                        sc.inner_text_field();
                    },
                );
                search_input::SearchAction(
                    input,
                    palette,
                    placeholder_inner.clone(),
                    clear_cb.clone(),
                    focus.clone(),
                );
            },
        );
    });
}

#[derive(Clone, PartialEq)]
pub(crate) struct SecureFieldSpec {
    pub(crate) placeholder: String,
    pub(crate) obfuscation_mode: TextObfuscationMode,
    pub(crate) ime_action: ImeAction,
    pub(crate) on_submit: Option<Callback>,
    pub(crate) focus_requester: Option<FocusRef>,
    pub(crate) reveal_toggle: Option<MutableState<bool>>,
}

impl SecureFieldSpec {
    pub(crate) fn new(
        placeholder: impl Into<String>,
        obfuscation_mode: TextObfuscationMode,
    ) -> Self {
        Self {
            placeholder: placeholder.into(),
            obfuscation_mode,
            ime_action: ImeAction::Done,
            on_submit: None,
            focus_requester: None,
            reveal_toggle: None,
        }
    }

    pub(crate) fn with_submit(mut self, on_submit: Callback) -> Self {
        self.on_submit = Some(on_submit);
        self
    }

    pub(crate) fn with_focus(mut self, focus: FocusRef) -> Self {
        self.focus_requester = Some(focus);
        self
    }

    pub(crate) fn with_reveal_toggle(mut self, revealed: MutableState<bool>) -> Self {
        self.reveal_toggle = Some(revealed);
        self
    }
}

#[composable]
pub(crate) fn StyledSecureField(
    state: TextFieldState,
    spec: SecureFieldSpec,
    modifier: Modifier,
    palette: CrangramPalette,
) {
    let fallback_focus = remember(FocusRef::new).with(Clone::clone);
    let focus = spec.focus_requester.unwrap_or(fallback_focus);
    let reveal_toggle = spec.reveal_toggle;
    let obfuscation_mode = spec.obfuscation_mode;
    let on_keyboard_action = spec.on_submit.clone().map(|cb| {
        KeyboardActionHandler::new(move |_| {
            cb.call();
        })
    });
    let options = SecureTextFieldOptions {
        field: BasicTextFieldOptions {
            text_style: text_style(14.0, FontWeight::NORMAL, palette.text_primary),
            cursor_color: palette.accent,
            keyboard_options: KeyboardOptions {
                ime_action: spec.ime_action,
                auto_correct: false,
                ..KeyboardOptions::default()
            },
            on_keyboard_action,
            ..BasicTextFieldOptions::default()
        },
        obfuscation_mode,
        obfuscation_character: '•',
    };
    let tap_focus = focus.clone();
    let placeholder = spec.placeholder;
    let on_submit = spec.on_submit;
    let box_pad = if reveal_toggle.is_some() {
        modifier
            .height_in(40.0, f32::INFINITY)
            .background(palette.surface)
            .rounded_corners(10.0)
            .border(
                1.0,
                Brush::solid(palette.divider),
                RoundedCornerShape::uniform(10.0),
            )
            .clickable(move |_: Point| {
                tap_focus.request_focus();
            })
            .padding_each(12.0, 4.0, 6.0, 4.0)
    } else {
        modifier
            .height_in(40.0, f32::INFINITY)
            .background(palette.surface)
            .rounded_corners(10.0)
            .border(
                1.0,
                Brush::solid(palette.divider),
                RoundedCornerShape::uniform(10.0),
            )
            .clickable(move |_: Point| {
                tap_focus.request_focus();
            })
            .padding_symmetric(12.0, 10.0)
    };
    // Wrapping BasicSecureTextField preserves secure=true (no clipboard copy/cut or accessibility leak)
    // because OutputTransformation is not re-exported from cranpose. Tapping padding delegates focus.
    Box(
        box_pad,
        BoxSpec::new().content_alignment(Alignment::CENTER_START),
        move || {
            let ph = placeholder.clone();
            let sub = on_submit.clone();
            let foc = focus.clone();
            let opts = options.clone();
            if let Some(toggle) = reveal_toggle {
                Row(
                    Modifier::empty().fill_max_width(),
                    RowSpec::new()
                        .horizontal_arrangement(LinearArrangement::SpacedBy(4.0))
                        .vertical_alignment(VerticalAlignment::CenterVertically),
                    move || {
                        let ph_inner = ph.clone();
                        let sub_inner = sub.clone();
                        let foc_inner = foc.clone();
                        let opts_inner = opts.clone();
                        Box(
                            Modifier::empty().weight(1.0),
                            BoxSpec::new().content_alignment(Alignment::CENTER_START),
                            move || {
                                if state.with_text(str::is_empty) {
                                    TextWithOptions(
                                        ph_inner.clone(),
                                        Modifier::empty(),
                                        text_style(14.0, FontWeight::NORMAL, palette.text_muted),
                                        single_line_options(),
                                    );
                                }
                                let inner_mod = wire_key_handlers(
                                    Modifier::empty().fill_max_width(),
                                    state,
                                    sub_inner.clone(),
                                    None,
                                    Some(&foc_inner),
                                );
                                BasicSecureTextField(state, inner_mod, opts_inner.clone());
                            },
                        );
                        VectorIconButton(
                            if toggle.get() {
                                IconKind::EyeOff
                            } else {
                                IconKind::Eye
                            },
                            IconButtonSpec::compact(
                                Color::from_rgba_u8(0, 0, 0, 0),
                                palette.text_secondary,
                                28.0,
                            ),
                            move || toggle.set(!toggle.get()),
                        );
                    },
                );
            } else {
                if state.with_text(str::is_empty) {
                    TextWithOptions(
                        ph,
                        Modifier::empty(),
                        text_style(14.0, FontWeight::NORMAL, palette.text_muted),
                        single_line_options(),
                    );
                }
                let inner_mod = wire_key_handlers(
                    Modifier::empty().fill_max_width(),
                    state,
                    sub,
                    None,
                    Some(&foc),
                );
                BasicSecureTextField(state, inner_mod, opts);
            }
        },
    );
}
