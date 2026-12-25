// Shared composable primitives and formatting utilities for CranGram screens.

use std::rc::Rc;

use crangram_client::model::{ClientCommand, ConnectionStatus};
use cranpose::{
    prelude::{
        Alignment, BasicSecureTextField, BasicTextFieldDecorated, BasicTextFieldOptions, Box,
        BoxSpec, Brush, Color, KeyboardOptions, Modifier, Point, RoundedCornerShape,
        SecureTextFieldOptions, Text, TextFieldLineLimits, TextFieldState, TextObfuscationMode,
        TextOptions, TextOverflow, TextWithOptions, composable,
    },
    text::FontWeight,
};

use crate::theme::{CrangramPalette, avatar_color, text_style};

#[derive(Clone)]
pub(crate) struct Dispatch(Rc<dyn Fn(ClientCommand)>);

impl Dispatch {
    pub(crate) fn new(handler: impl Fn(ClientCommand) + 'static) -> Self {
        Self(Rc::new(handler))
    }

    pub(crate) fn send(&self, cmd: ClientCommand) {
        (self.0)(cmd);
    }
}

impl PartialEq for Dispatch {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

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
pub(crate) struct FlagCallback(Rc<dyn Fn(bool)>);

impl FlagCallback {
    pub(crate) fn new(handler: impl Fn(bool) + 'static) -> Self {
        Self(Rc::new(handler))
    }

    pub(crate) fn call(&self, value: bool) {
        (self.0)(value);
    }
}

impl PartialEq for FlagCallback {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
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

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct AvatarSpec {
    pub(crate) color_index: u8,
    pub(crate) size: f32,
    pub(crate) online: bool,
    pub(crate) is_secret: bool,
}

#[composable]
pub(crate) fn Avatar(title: String, spec: AvatarSpec, palette: CrangramPalette) {
    let bg = avatar_color(spec.color_index);
    let label = initials(&title);
    let font_size = (spec.size * 0.38).max(11.0);
    let dot_size = (spec.size * 0.28).clamp(9.0, 14.0);
    Box(
        Modifier::empty().size_points(spec.size, spec.size),
        BoxSpec::new().content_alignment(Alignment::CENTER),
        move || {
            let label_inner = label.clone();
            Box(
                Modifier::empty()
                    .size_points(spec.size, spec.size)
                    .background(bg)
                    .rounded_corners(spec.size * 0.5),
                BoxSpec::new().content_alignment(Alignment::CENTER),
                move || {
                    Text(
                        label_inner.clone(),
                        Modifier::empty(),
                        text_style(
                            font_size,
                            FontWeight::SEMI_BOLD,
                            Color::from_rgb_u8(255, 255, 255),
                        ),
                    );
                },
            );
            if spec.is_secret {
                Box(
                    Modifier::empty()
                        .align(Alignment::BOTTOM_END)
                        .size_points(dot_size + 4.0, dot_size + 4.0)
                        .background(palette.secret_green)
                        .rounded_corners((dot_size + 4.0) * 0.5)
                        .border(
                            1.5,
                            Brush::solid(palette.sidebar_bg),
                            RoundedCornerShape::uniform((dot_size + 4.0) * 0.5),
                        ),
                    BoxSpec::new().content_alignment(Alignment::CENTER),
                    move || {
                        Text(
                            "L",
                            Modifier::empty(),
                            text_style(8.0, FontWeight::BOLD, Color::from_rgb_u8(255, 255, 255)),
                        );
                    },
                );
            } else if spec.online {
                Box(
                    Modifier::empty()
                        .align(Alignment::BOTTOM_END)
                        .size_points(dot_size, dot_size)
                        .background(palette.secret_green)
                        .rounded_corners(dot_size * 0.5)
                        .border(
                            1.5,
                            Brush::solid(palette.sidebar_bg),
                            RoundedCornerShape::uniform(dot_size * 0.5),
                        ),
                    BoxSpec::new(),
                    || {},
                );
            }
        },
    );
}

#[composable]
pub(crate) fn PillButton(
    label: String,
    bg: Color,
    fg: Color,
    modifier: Modifier,
    on_click: impl Fn() + 'static,
) {
    let click = Rc::new(on_click);
    Box(
        modifier
            .background(bg)
            .rounded_corners(10.0)
            .clickable(move |_: Point| click())
            .padding_symmetric(14.0, 9.0),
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
pub(crate) fn IconChip(
    glyph: String,
    bg: Color,
    fg: Color,
    size: f32,
    on_click: impl Fn() + 'static,
) {
    let click = Rc::new(on_click);
    Box(
        Modifier::empty()
            .size_points(size, size)
            .background(bg)
            .rounded_corners(size * 0.5)
            .clickable(move |_: Point| click()),
        BoxSpec::new().content_alignment(Alignment::CENTER),
        move || {
            Text(
                glyph.clone(),
                Modifier::empty(),
                text_style((size * 0.46).max(12.0), FontWeight::MEDIUM, fg),
            );
        },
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
    Box(
        Modifier::empty()
            .size_points(8.0, 8.0)
            .background(color)
            .rounded_corners(4.0),
        BoxSpec::new(),
        || {},
    );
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
        }
    }

    pub(crate) fn with_keyboard(mut self, keyboard: KeyboardOptions) -> Self {
        self.keyboard = keyboard;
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
        }
    }
}

#[composable]
pub(crate) fn StyledTextField(
    state: TextFieldState,
    spec: InputFieldSpec,
    modifier: Modifier,
    palette: CrangramPalette,
) {
    let options = BasicTextFieldOptions {
        text_style: text_style(spec.font_size, FontWeight::NORMAL, palette.text_primary),
        cursor_color: palette.accent,
        line_limits: spec.line_limits,
        keyboard_options: spec.keyboard,
        ..BasicTextFieldOptions::default()
    };
    let placeholder = spec.placeholder;
    let font_size = spec.font_size;
    let radius = spec.radius;
    let pad_h = spec.pad_h;
    let pad_v = spec.pad_v;
    BasicTextFieldDecorated(
        state,
        modifier
            .background(palette.surface)
            .rounded_corners(radius)
            .border(
                1.0,
                Brush::solid(palette.divider),
                RoundedCornerShape::uniform(radius),
            )
            .padding_symmetric(pad_h, pad_v),
        options,
        move |scope| {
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
        },
    );
}

#[composable]
pub(crate) fn StyledSecureField(
    state: TextFieldState,
    placeholder: String,
    revealed: bool,
    modifier: Modifier,
    palette: CrangramPalette,
) {
    let obfuscation_mode = if revealed {
        TextObfuscationMode::Visible
    } else {
        TextObfuscationMode::Hidden
    };
    let options = SecureTextFieldOptions {
        field: BasicTextFieldOptions {
            text_style: text_style(14.0, FontWeight::NORMAL, palette.text_primary),
            cursor_color: palette.accent,
            ..BasicTextFieldOptions::default()
        },
        obfuscation_mode,
        obfuscation_character: '•',
    };
    Box(
        modifier
            .background(palette.surface)
            .rounded_corners(10.0)
            .border(
                1.0,
                Brush::solid(palette.divider),
                RoundedCornerShape::uniform(10.0),
            )
            .padding_symmetric(12.0, 10.0),
        BoxSpec::new().content_alignment(Alignment::CENTER_START),
        move || {
            if state.with_text(str::is_empty) {
                TextWithOptions(
                    placeholder.clone(),
                    Modifier::empty(),
                    text_style(14.0, FontWeight::NORMAL, palette.text_muted),
                    single_line_options(),
                );
            }
            BasicSecureTextField(state, Modifier::empty().fill_max_width(), options.clone());
        },
    );
}
