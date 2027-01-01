// Telegram-inspired dark and light palettes driven by Cranpose's system theme service.

use std::cell::Cell;

use crangram_client::AppearanceAccent;
use cranpose::{
    liquid::{LiquidColors, LiquidPalette, LiquidThemeSpec},
    prelude::{
        Color, SpanStyle, SystemBarIcons, SystemTheme, TextStyle, ThemeSystemBarAppearance,
        composable, local_system_theme,
    },
    text::{FontFamily, FontWeight, ParagraphStyle, TextAlign, TextDecoration, TextUnit},
};

use crate::{
    data::{Appearance, Backdrop, GlassTint},
    dye,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct CrangramPalette {
    pub(crate) is_dark: bool,
    pub(crate) window_bg: Color,
    pub(crate) sidebar_bg: Color,
    pub(crate) surface: Color,
    pub(crate) surface_elevated: Color,
    pub(crate) divider: Color,
    pub(crate) accent: Color,
    pub(crate) accent_text: Color,
    pub(crate) accent_soft: Color,
    pub(crate) bubble_in: Color,
    pub(crate) bubble_out: Color,
    pub(crate) bubble_out_meta: Color,
    pub(crate) bubble_out_link: Color,
    pub(crate) bubble_out_forwarded: Color,
    pub(crate) bubble_out_code_bg: Color,
    pub(crate) bubble_out_reply_bg: Color,
    pub(crate) bubble_out_reply_bar: Color,
    pub(crate) bubble_out_doc_bg: Color,
    pub(crate) bubble_out_doc_icon_bg: Color,
    pub(crate) bubble_out_spoiler_cover: Color,
    pub(crate) bubble_out_spoiler_dot: Color,
    pub(crate) text_primary: Color,
    pub(crate) text_secondary: Color,
    pub(crate) text_muted: Color,
    pub(crate) text_on_accent: Color,
    pub(crate) secret_green: Color,
    pub(crate) secret_text: Color,
    pub(crate) secret_soft: Color,
    pub(crate) danger_red: Color,
    pub(crate) danger_soft: Color,
    pub(crate) warning_amber: Color,
    pub(crate) code_bg: Color,
    pub(crate) spoiler_cover: Color,
    pub(crate) spoiler_dot: Color,
    pub(crate) badge_muted: Color,
    pub(crate) selected_chat: Color,
    pub(crate) scrim: Color,
    pub(crate) reaction_bg: Color,
    /// The cloth of the silk wallpaper.
    pub(crate) silk: Color,
    /// Active UI text scale multiplier (`0.85..=1.50`).
    pub(crate) text_scale: f32,
}

impl CrangramPalette {
    /// The theme of the controls, over a page in the colour of the window.
    pub(crate) fn liquid_theme(self) -> LiquidThemeSpec {
        let colors = if self.is_dark {
            LiquidColors::dark(self.accent)
        } else {
            LiquidColors::light(self.accent)
        };
        LiquidThemeSpec {
            palette: LiquidPalette::Custom(LiquidColors {
                background: self.window_bg,
                ..colors
            }),
            ..LiquidThemeSpec::default()
        }
    }

    pub(crate) const fn dark() -> Self {
        Self {
            is_dark: true,
            window_bg: Color::from_rgb_u8(0x02, 0x0E, 0x22),
            sidebar_bg: Color::from_rgb_u8(0x0A, 0x24, 0x41),
            surface: Color::from_rgb_u8(0x11, 0x32, 0x54),
            surface_elevated: Color::from_rgb_u8(0x15, 0x3F, 0x68),
            divider: Color::from_rgba_u8(135, 196, 242, 53),
            accent: Color::from_rgb_u8(0x00, 0x9D, 0xFC),
            accent_text: Color::from_rgb_u8(0x53, 0xD8, 0xFF),
            accent_soft: Color::from_rgba_u8(0x2A, 0xAB, 0xEE, 0x2E),
            bubble_in: Color::from_rgb_u8(0x0A, 0x2C, 0x46),
            bubble_out: Color::from_rgb_u8(0x0E, 0x62, 0xC4),
            bubble_out_meta: Color::from_rgb_u8(0xB8, 0xD4, 0xF0),
            bubble_out_link: Color::from_rgb_u8(0xD8, 0xEC, 0xFF),
            bubble_out_forwarded: Color::from_rgb_u8(0xB8, 0xDB, 0xFF),
            bubble_out_code_bg: Color::from_rgba_u8(0xFF, 0xFF, 0xFF, 0x22),
            bubble_out_reply_bg: Color::from_rgba_u8(0xFF, 0xFF, 0xFF, 0x18),
            bubble_out_reply_bar: Color::from_rgb_u8(0xB8, 0xDB, 0xFF),
            bubble_out_doc_bg: Color::from_rgba_u8(0xFF, 0xFF, 0xFF, 0x16),
            bubble_out_doc_icon_bg: Color::from_rgba_u8(0xFF, 0xFF, 0xFF, 0x24),
            bubble_out_spoiler_cover: Color::from_rgba_u8(0xFF, 0xFF, 0xFF, 0x2E),
            bubble_out_spoiler_dot: Color::from_rgba_u8(0xE8, 0xF3, 0xFF, 0x58),
            text_primary: Color::from_rgb_u8(0xF4, 0xF9, 0xFF),
            text_secondary: Color::from_rgb_u8(0xBB, 0xCF, 0xE6),
            text_muted: Color::from_rgb_u8(0xA7, 0xC0, 0xDA),
            text_on_accent: Color::from_rgb_u8(0xFF, 0xFF, 0xFF),
            secret_green: Color::from_rgb_u8(0x2E, 0xBD, 0x54),
            secret_text: Color::from_rgb_u8(0x4C, 0xD9, 0x70),
            secret_soft: Color::from_rgba_u8(0x34, 0xC7, 0x59, 0x2A),
            danger_red: Color::from_rgb_u8(0xEF, 0x53, 0x50),
            danger_soft: Color::from_rgba_u8(0xEF, 0x53, 0x50, 0x28),
            warning_amber: Color::from_rgb_u8(0xF5, 0xA6, 0x23),
            code_bg: Color::from_rgba_u8(0x9C, 0xC8, 0xF0, 0x1F),
            spoiler_cover: Color::from_rgb_u8(0x3D, 0x4F, 0x61),
            spoiler_dot: Color::from_rgba_u8(0xC8, 0xD8, 0xE8, 0x50),
            badge_muted: Color::from_rgb_u8(0x4A, 0x5F, 0x74),
            selected_chat: Color::from_rgb_u8(0x10, 0x6E, 0xC0),
            scrim: Color::from_rgba_u8(0x00, 0x00, 0x00, 0xA8),
            reaction_bg: Color::from_rgba_u8(0x8C, 0xD0, 0xFF, 0x20),
            silk: Color::from_rgb_u8(0x27, 0x55, 0x95),
            text_scale: 1.0,
        }
    }

    pub(crate) const fn light() -> Self {
        Self {
            is_dark: false,
            window_bg: Color::from_rgb_u8(0xD2, 0xE7, 0xF7),
            sidebar_bg: Color::from_rgb_u8(0xF6, 0xFB, 0xFF),
            surface: Color::from_rgb_u8(0xEC, 0xF5, 0xFC),
            surface_elevated: Color::from_rgb_u8(0xFF, 0xFF, 0xFF),
            divider: Color::from_rgba_u8(0x28, 0x5A, 0x84, 0x26),
            accent: Color::from_rgb_u8(0x00, 0x91, 0xEA),
            accent_text: Color::from_rgb_u8(0x06, 0x6F, 0xB8),
            accent_soft: Color::from_rgba_u8(0x00, 0x98, 0xF0, 0x24),
            bubble_in: Color::from_rgb_u8(0xF7, 0xFB, 0xFF),
            bubble_out: Color::from_rgb_u8(0xA9, 0xDC, 0xFF),
            bubble_out_meta: Color::from_rgb_u8(0x1E, 0x5B, 0x86),
            bubble_out_link: Color::from_rgb_u8(0x0A, 0x4E, 0x8A),
            bubble_out_forwarded: Color::from_rgb_u8(0x11, 0x63, 0x9C),
            bubble_out_code_bg: Color::from_rgba_u8(0x0D, 0x57, 0x8C, 0x1A),
            bubble_out_reply_bg: Color::from_rgba_u8(0x0D, 0x57, 0x8C, 0x16),
            bubble_out_reply_bar: Color::from_rgb_u8(0x00, 0x91, 0xEA),
            bubble_out_doc_bg: Color::from_rgba_u8(0x0D, 0x57, 0x8C, 0x14),
            bubble_out_doc_icon_bg: Color::from_rgba_u8(0x0D, 0x57, 0x8C, 0x22),
            bubble_out_spoiler_cover: Color::from_rgba_u8(0x0D, 0x57, 0x8C, 0x2C),
            bubble_out_spoiler_dot: Color::from_rgba_u8(0x0A, 0x4E, 0x8A, 0x48),
            text_primary: Color::from_rgb_u8(0x11, 0x18, 0x20),
            text_secondary: Color::from_rgb_u8(0x4E, 0x5A, 0x67),
            text_muted: Color::from_rgb_u8(0x5F, 0x6C, 0x7A),
            text_on_accent: Color::from_rgb_u8(0xFF, 0xFF, 0xFF),
            secret_green: Color::from_rgb_u8(0x24, 0x99, 0x3F),
            secret_text: Color::from_rgb_u8(0x1C, 0x7A, 0x33),
            secret_soft: Color::from_rgba_u8(0x28, 0xA7, 0x45, 0x22),
            danger_red: Color::from_rgb_u8(0xC9, 0x2A, 0x2A),
            danger_soft: Color::from_rgba_u8(0xC9, 0x2A, 0x2A, 0x1A),
            warning_amber: Color::from_rgb_u8(0xB8, 0x70, 0x00),
            code_bg: Color::from_rgba_u8(0x0D, 0x57, 0x8C, 0x16),
            spoiler_cover: Color::from_rgb_u8(0xBA, 0xC4, 0xCE),
            spoiler_dot: Color::from_rgba_u8(0x4E, 0x5A, 0x67, 0x48),
            badge_muted: Color::from_rgb_u8(0x70, 0x7D, 0x8B),
            selected_chat: Color::from_rgb_u8(0x2D, 0x88, 0xC4),
            scrim: Color::from_rgba_u8(0x00, 0x00, 0x00, 0x7A),
            reaction_bg: Color::from_rgba_u8(0xFF, 0xFF, 0xFF, 0xA0),
            silk: Color::from_rgb_u8(0x7C, 0xB3, 0xDD),
            text_scale: 1.0,
        }
    }

    // The colours that look like `tint` instead of blue. Red, green and amber keep their meaning.
    fn tinted(mut self, tint: GlassTint) -> Self {
        for glass in [
            &mut self.sidebar_bg,
            &mut self.surface,
            &mut self.surface_elevated,
            &mut self.divider,
            &mut self.bubble_in,
            &mut self.text_primary,
            &mut self.text_secondary,
            &mut self.text_muted,
            &mut self.code_bg,
            &mut self.spoiler_cover,
            &mut self.spoiler_dot,
            &mut self.badge_muted,
            &mut self.reaction_bg,
            &mut self.silk,
        ] {
            *glass = dye::glass(*glass, tint);
        }
        for accent in [
            &mut self.accent,
            &mut self.accent_text,
            &mut self.accent_soft,
            &mut self.bubble_out,
            &mut self.bubble_out_meta,
            &mut self.bubble_out_link,
            &mut self.bubble_out_forwarded,
            &mut self.bubble_out_code_bg,
            &mut self.bubble_out_reply_bg,
            &mut self.bubble_out_reply_bar,
            &mut self.bubble_out_doc_bg,
            &mut self.bubble_out_doc_icon_bg,
            &mut self.bubble_out_spoiler_cover,
            &mut self.bubble_out_spoiler_dot,
            &mut self.selected_chat,
        ] {
            *accent = dye::accent(*accent, tint);
        }
        self
    }

    // The colours of this theme over `look`.
    fn over(self, look: Appearance) -> Self {
        let [night, day] = Self::ground(look.backdrop);
        let ground = if self.is_dark { night } else { day };
        let window_bg = match look.backdrop {
            Backdrop::Silk => dye::glass(ground, look.tint),
            _ => ground,
        };
        Self {
            window_bg,
            ..self.tinted(look.tint)
        }
    }

    pub(crate) fn with_accent_and_scale(
        mut self,
        preset: AppearanceAccent,
        text_scale: f32,
    ) -> Self {
        self.text_scale = text_scale;
        if preset == AppearanceAccent::Default {
            return self;
        }
        for accent in [
            &mut self.accent,
            &mut self.accent_text,
            &mut self.accent_soft,
            &mut self.bubble_out,
            &mut self.bubble_out_meta,
            &mut self.bubble_out_link,
            &mut self.bubble_out_forwarded,
            &mut self.bubble_out_code_bg,
            &mut self.bubble_out_reply_bg,
            &mut self.bubble_out_reply_bar,
            &mut self.bubble_out_doc_bg,
            &mut self.bubble_out_doc_icon_bg,
            &mut self.bubble_out_spoiler_cover,
            &mut self.bubble_out_spoiler_dot,
            &mut self.selected_chat,
        ] {
            *accent = dye::accent_theme(*accent, preset);
        }
        self
    }

    /// The colours over clear glass. The small text there comes closer to the main text, since the
    /// background shows through.
    pub(crate) fn on_clear_glass(mut self) -> Self {
        let ink = self.text_primary;
        for (text, share) in [
            (&mut self.text_secondary, 0.35),
            (&mut self.text_muted, 0.45),
        ] {
            *text = crate::glass::mix(*text, ink, share);
        }
        // Both sides of a chat speak through the same water. A trace of the accent marks the own
        // side.
        Self {
            bubble_out: crate::glass::mix(self.bubble_in, self.accent, 0.12),
            bubble_out_meta: self.text_secondary,
            bubble_out_link: self.accent_text,
            bubble_out_forwarded: self.accent_text,
            bubble_out_code_bg: self.code_bg,
            bubble_out_reply_bg: self.code_bg,
            bubble_out_reply_bar: self.accent_text,
            bubble_out_doc_bg: self.accent_soft,
            bubble_out_doc_icon_bg: self.accent_soft,
            bubble_out_spoiler_cover: self.spoiler_cover,
            bubble_out_spoiler_dot: self.spoiler_dot,
            ..self
        }
    }

    // The colour of a wallpaper by night and by day: its mean, darker by night and lighter by day,
    // so text over it stays readable.
    const fn ground(backdrop: Backdrop) -> [Color; 2] {
        match backdrop {
            Backdrop::Water => [
                Color::from_rgb_u8(0x02, 0x0E, 0x22),
                Color::from_rgb_u8(0xD2, 0xE7, 0xF7),
            ],
            Backdrop::Silk => [
                Color::from_rgb_u8(0x0C, 0x12, 0x20),
                Color::from_rgb_u8(0xB6, 0xCE, 0xDB),
            ],
            Backdrop::Marble => [
                Color::from_rgb_u8(0x19, 0x19, 0x1A),
                Color::from_rgb_u8(0xE5, 0xE6, 0xE7),
            ],
            Backdrop::Mercury => [
                Color::from_rgb_u8(0x16, 0x1A, 0x24),
                Color::from_rgb_u8(0xE1, 0xE4, 0xE7),
            ],
            Backdrop::Pearl => [
                Color::from_rgb_u8(0x17, 0x1D, 0x25),
                Color::from_rgb_u8(0xE2, 0xE1, 0xE1),
            ],
            Backdrop::Walnut => [
                Color::from_rgb_u8(0x2E, 0x1C, 0x11),
                Color::from_rgb_u8(0xE7, 0xDD, 0xCA),
            ],
            Backdrop::Leather => [
                Color::from_rgb_u8(0x18, 0x10, 0x0D),
                Color::from_rgb_u8(0xDC, 0xCB, 0xB6),
            ],
            Backdrop::Sand => [
                Color::from_rgb_u8(0x13, 0x19, 0x27),
                Color::from_rgb_u8(0xE4, 0xDB, 0xCB),
            ],
            Backdrop::Amethyst => [
                Color::from_rgb_u8(0x27, 0x15, 0x36),
                Color::from_rgb_u8(0xEC, 0xE9, 0xEF),
            ],
            Backdrop::Ice => [
                Color::from_rgb_u8(0x0D, 0x23, 0x2E),
                Color::from_rgb_u8(0xD6, 0xE7, 0xEB),
            ],
            Backdrop::Lava => [
                Color::from_rgb_u8(0x17, 0x0F, 0x0A),
                Color::from_rgb_u8(0xDC, 0xD3, 0xCB),
            ],
            Backdrop::Rain => [
                Color::from_rgb_u8(0x16, 0x1E, 0x2E),
                Color::from_rgb_u8(0xE8, 0xEA, 0xEC),
            ],
            Backdrop::Tiles => [
                Color::from_rgb_u8(0x0F, 0x18, 0x2C),
                Color::from_rgb_u8(0xEA, 0xEA, 0xEB),
            ],
            Backdrop::Mosaic => [
                Color::from_rgb_u8(0x16, 0x17, 0x1B),
                Color::from_rgb_u8(0xE0, 0xE1, 0xDC),
            ],
            Backdrop::Snow => [
                Color::from_rgb_u8(0x1B, 0x25, 0x35),
                Color::from_rgb_u8(0xE4, 0xE9, 0xEC),
            ],
            Backdrop::Christmas => [
                Color::from_rgb_u8(0x1B, 0x15, 0x17),
                Color::from_rgb_u8(0xE0, 0xE1, 0xE0),
            ],
            Backdrop::Lake => [
                Color::from_rgb_u8(0x0F, 0x18, 0x28),
                Color::from_rgb_u8(0xD3, 0xDF, 0xE1),
            ],
        }
    }

    /// Glass in `tint` for the choice of tints: its light upper edge and its body.
    pub(crate) fn swatch(tint: GlassTint) -> [Color; 2] {
        let blue = [
            Color::from_rgb_u8(0x7C, 0xCB, 0xFF),
            Color::from_rgb_u8(0x00, 0x91, 0xEA),
        ];
        blue.map(|color| dye::glass(color, tint))
    }
}

/// The colours of the app in the theme of the system, unless `override_dark` names another one.
pub(crate) fn palette(override_dark: Option<bool>, look: Appearance) -> CrangramPalette {
    let is_dark = override_dark
        .unwrap_or_else(|| matches!(local_system_theme().current(), SystemTheme::Dark));
    let shipped = if is_dark {
        CrangramPalette::dark()
    } else {
        CrangramPalette::light()
    };
    shipped.over(look)
}

#[composable]
pub(crate) fn ApplySystemBars(is_dark: bool) {
    let icons = if is_dark {
        SystemBarIcons::Light
    } else {
        SystemBarIcons::Dark
    };
    ThemeSystemBarAppearance(icons);
}

pub(crate) fn avatar_color(index: u8) -> Color {
    const PALETTE: [Color; 8] = [
        Color::from_rgb_u8(0xE1, 0x70, 0x76),
        Color::from_rgb_u8(0xEE, 0xA5, 0x67),
        Color::from_rgb_u8(0x8E, 0x7D, 0xD6),
        Color::from_rgb_u8(0x65, 0xA8, 0x5B),
        Color::from_rgb_u8(0x52, 0xB4, 0xC2),
        Color::from_rgb_u8(0x5B, 0x9B, 0xD5),
        Color::from_rgb_u8(0xDE, 0x6F, 0xA1),
        Color::from_rgb_u8(0x6E, 0x89, 0xA4),
    ];
    PALETTE[usize::from(index) % PALETTE.len()]
}

pub(crate) fn identicon_shade(level: u8) -> Color {
    match level & 3 {
        0 => Color::from_rgb_u8(0xFF, 0xFF, 0xFF),
        1 => Color::from_rgb_u8(0xD5, 0xE6, 0xF3),
        2 => Color::from_rgb_u8(0x2D, 0x57, 0x75),
        _ => Color::from_rgb_u8(0x2F, 0x28, 0x2F),
    }
}

thread_local! {
    static ACTIVE_TEXT_SCALE: Cell<f32> = const { Cell::new(1.0) };
    // The shade behind words on clear glass.
    static ACTIVE_SHADE: Cell<Option<Color>> = const { Cell::new(None) };
}

pub(crate) fn set_active_text_scale(scale: f32) {
    let clamped = scale.clamp(0.85, 1.50);
    ACTIVE_TEXT_SCALE.with(|slot| slot.set(clamped));
}

pub(crate) fn active_text_scale() -> f32 {
    ACTIVE_TEXT_SCALE.with(Cell::get)
}

/// Sets the type for clear glass over a page of the colour `page`, or for any other glass.
///
/// The background shows between the letters there. Heavier strokes and a soft shade in the colour
/// of the page keep them readable over a bright spot.
pub(crate) fn set_type_on_clear_glass(page: Option<Color>) {
    ACTIVE_SHADE.with(|slot| slot.set(page.map(|page| page.with_alpha(0.55))));
}

fn span_style(size: f32, weight: FontWeight, color: Color) -> SpanStyle {
    const TIGHT: f32 = -0.012;
    let plain = SpanStyle {
        color: Some(color),
        font_size: TextUnit::Sp(size * active_text_scale()),
        font_weight: Some(weight),
        ..SpanStyle::default()
    };
    let Some(shade) = ACTIVE_SHADE.with(Cell::get) else {
        return plain;
    };
    SpanStyle {
        font_weight: Some(if weight == FontWeight::NORMAL {
            FontWeight::MEDIUM
        } else {
            weight
        }),
        letter_spacing: TextUnit::Em(TIGHT),
        shadow: Some(cranpose::text::Shadow {
            color: shade,
            offset: cranpose::prelude::Point::new(0.0, 1.0),
            // A blurred shade takes a picture of its own for every text, and a list has many.
            blur_radius: 0.0,
        }),
        ..plain
    }
}

pub(crate) fn text_style(size: f32, weight: FontWeight, color: Color) -> TextStyle {
    TextStyle::from_span_style(span_style(size, weight, color))
}

pub(crate) fn centered_text_style(size: f32, weight: FontWeight, color: Color) -> TextStyle {
    TextStyle::new(
        span_style(size, weight, color),
        ParagraphStyle {
            text_align: TextAlign::Center,
            ..ParagraphStyle::default()
        },
    )
}

pub(crate) fn mono_style(size: f32, color: Color) -> TextStyle {
    TextStyle::from_span_style(SpanStyle {
        color: Some(color),
        font_size: TextUnit::Sp(size * active_text_scale()),
        font_family: Some(FontFamily::Monospace),
        ..SpanStyle::default()
    })
}

pub(crate) fn link_style(size: f32, color: Color) -> TextStyle {
    TextStyle::from_span_style(SpanStyle {
        color: Some(color),
        font_size: TextUnit::Sp(size * active_text_scale()),
        text_decoration: Some(TextDecoration::UNDERLINE),
        ..SpanStyle::default()
    })
}
