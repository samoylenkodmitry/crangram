// Composer helpers: `:emoji:` & `@mention` autocomplete bar and Markdown formatting shortcuts/strip.

use crangram_client::{
    model::SendDeliveryMode,
    rich_text::{ComposeSyntax, InlineFormat},
};
use cranpose::{
    prelude::{
        Alignment, Box, BoxSpec, Color, Key, KeyEvent, KeyEventType, LinearArrangement, Modifier,
        Point, Row, RowSpec, ScrollState, Text, TextFieldState, TextRange, VerticalAlignment,
        composable, key, remember, rememberMutableStateOf,
    },
    text::FontWeight,
    widgets::{FlowRow, FlowSpec},
};
use cranpose_coroflow::Handle;

use crate::{
    icons::{IconKind, VectorIcon},
    theme::{CrangramPalette, text_style},
    widgets::{Callback, PillButton},
};

const EMOJI_SHORTCODES: &[(&str, &str)] = &[
    ("smile", "😀"),
    ("grin", "😁"),
    ("joy", "😂"),
    ("rofl", "🤣"),
    ("wink", "😉"),
    ("blush", "😊"),
    ("love", "🥰"),
    ("heart_eyes", "😍"),
    ("cool", "😎"),
    ("thinking", "🤔"),
    ("party", "🥳"),
    ("mindblown", "🤯"),
    ("cry", "😢"),
    ("sob", "😭"),
    ("angry", "😠"),
    ("melting", "🫠"),
    ("salute", "🫡"),
    ("shrug", "🤷"),
    ("heart", "❤️"),
    ("fire", "🔥"),
    ("thumbsup", "👍"),
    ("thumbsdown", "👎"),
    ("clap", "👏"),
    ("wave", "👋"),
    ("pray", "🙏"),
    ("ok", "👌"),
    ("muscle", "💪"),
    ("eyes", "👀"),
    ("brain", "🧠"),
    ("tada", "🎉"),
    ("confetti", "🎊"),
    ("sparkles", "✨"),
    ("star", "⭐"),
    ("100", "💯"),
    ("check", "✅"),
    ("cross", "❌"),
    ("warning", "⚠️"),
    ("info", "ℹ️"),
    ("question", "❓"),
    ("rocket", "🚀"),
    ("lightning", "⚡"),
    ("trophy", "🏆"),
    ("crown", "👑"),
    ("gem", "💎"),
    ("gift", "🎁"),
    ("bug", "🐛"),
    ("code", "💻"),
    ("crab", "🦀"),
    ("rust", "🦀"),
    ("robot", "🤖"),
    ("wrench", "🔧"),
    ("gear", "⚙️"),
    ("lock", "🔒"),
    ("key", "🔑"),
    ("shield", "🛡️"),
    ("bell", "🔔"),
    ("pin", "📌"),
    ("search", "🔍"),
    ("link", "🔗"),
    ("folder", "📁"),
    ("memo", "📝"),
    ("book", "📖"),
    ("clock", "🕒"),
    ("calendar", "📅"),
    ("chart", "📈"),
    ("camera", "📷"),
    ("video", "🎬"),
    ("music", "🎵"),
    ("coffee", "☕"),
    ("pizza", "🍕"),
    ("sun", "☀️"),
    ("moon", "🌙"),
    ("cloud", "☁️"),
    ("rain", "🌧️"),
    ("snow", "❄️"),
    ("globe", "🌍"),
    ("cat", "🐱"),
    ("dog", "🐶"),
    ("fox", "🦊"),
    ("owl", "🦉"),
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum CompletionTrigger {
    Emoji { replace_start: usize, query: String },
    Mention { replace_start: usize, query: String },
}

fn format_button(style: InlineFormat) -> (&'static str, &'static str, &'static str) {
    match style {
        InlineFormat::Bold => ("B", "Bold", "fmt-bold"),
        InlineFormat::Italic => ("I", "Italic", "fmt-italic"),
        InlineFormat::Underline => ("U", "Underline", "fmt-underline"),
        InlineFormat::Strike => ("S", "Strikethrough", "fmt-strike"),
        InlineFormat::Code => ("<>", "Code", "fmt-code"),
        InlineFormat::Spoiler => ("||", "Spoiler", "fmt-spoiler"),
    }
}

pub(crate) fn parse_completion_trigger(text: &str) -> Option<CompletionTrigger> {
    if text.is_empty() || text.ends_with(char::is_whitespace) {
        return None;
    }
    let token_start = text.rfind(char::is_whitespace).map_or(0, |idx| {
        idx + text[idx..].chars().next().map_or(1, char::len_utf8)
    });
    let token = &text[token_start..];
    if let Some(query) = token.strip_prefix(':') {
        if query.len() >= 2
            && query
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        {
            return Some(CompletionTrigger::Emoji {
                replace_start: token_start,
                query: query.to_ascii_lowercase(),
            });
        }
    } else if let Some(query) = token.strip_prefix('@')
        && query.chars().all(|c| c.is_alphanumeric() || c == '_')
    {
        return Some(CompletionTrigger::Mention {
            replace_start: token_start,
            query: query.to_lowercase(),
        });
    }
    None
}

fn apply_completion(state: TextFieldState, range: TextRange, token: &str, insertion: &str) {
    state.edit(|buf| {
        if buf.selection() != TextRange::cursor(range.end)
            || buf.text().get(range.start..range.end) != Some(token)
        {
            return;
        }
        let suffix = buf.text()[range.end..].chars().next();
        buf.replace(range, insertion);
        match suffix {
            None => buf.insert(" "),
            Some(' ') => buf.move_cursor_right(),
            Some(_) => {}
        }
    });
}

pub(crate) fn insert_format_marker(state: TextFieldState, kind: InlineFormat) {
    let (open, close) = kind.markers();
    state.edit(|buf| {
        let selection = buf.selection();
        let end = selection.max();
        let start = if selection.collapsed() {
            buf.text()[..end]
                .char_indices()
                .rev()
                .find(|(_, c)| c.is_whitespace())
                .map_or(0, |(i, c)| i + c.len_utf8())
        } else {
            selection.min()
        };
        let selected = &buf.text()[start..end];
        let start = start + selected.len() - selected.trim_start().len();
        let inner = selected.trim();
        let end = start + inner.len();
        let (from, to) =
            if buf.text()[..start].ends_with(open) && buf.text()[end..].starts_with(close) {
                buf.replace(TextRange::new(end, end + close.len()), "");
                buf.replace(TextRange::new(start - open.len(), start), "");
                (start - open.len(), end - open.len())
            } else if inner.len() >= open.len() + close.len()
                && inner.starts_with(open)
                && inner.ends_with(close)
            {
                buf.replace(TextRange::new(end - close.len(), end), "");
                buf.replace(TextRange::new(start, start + open.len()), "");
                (start, end - close.len() - open.len())
            } else {
                let marked = format!("{open}{inner}{close}");
                buf.replace(TextRange::new(start, end), &marked);
                (start + open.len(), end + open.len())
            };
        if from == to {
            buf.place_cursor_before_char(from);
        } else if !selection.collapsed() {
            // Preserve direction so a second style or Shift+Arrow uses the same selection.
            let range = if selection.start > selection.end {
                TextRange::new(to, from)
            } else {
                TextRange::new(from, to)
            };
            buf.select(range);
        } else if to <= end {
            buf.place_cursor_before_char(to);
        }
    });
}

pub(crate) fn try_format_shortcut(event: &KeyEvent, state: TextFieldState) -> bool {
    try_format_shortcut_for(event, state, ComposeSyntax::Message)
}

pub(crate) fn try_format_shortcut_for(
    event: &KeyEvent,
    state: TextFieldState,
    syntax: ComposeSyntax,
) -> bool {
    if event.type_() != KeyEventType::KeyDown {
        return false;
    }
    let mods = event.modifiers();
    let primary = mods.meta || mods.ctrl;
    if !primary || mods.alt {
        return false;
    }
    let kind = match (event.key(), mods.shift) {
        (Key::B, false) => Some(InlineFormat::Bold),
        (Key::I, false) => Some(InlineFormat::Italic),
        (Key::U, false) => Some(InlineFormat::Underline),
        (Key::X, true) => Some(InlineFormat::Strike),
        (Key::M, true) => Some(InlineFormat::Code),
        (Key::P, true) => Some(InlineFormat::Spoiler),
        _ => None,
    };
    let Some(kind) = kind.filter(|style| style.supported(syntax)) else {
        return false;
    };
    insert_format_marker(state, kind);
    true
}

#[composable]
pub(crate) fn ComposerAutocompleteBar(
    composer_state: TextFieldState,
    vm: Handle<crate::presentation::ChatViewModel>,
    palette: CrangramPalette,
) {
    let text = composer_state.text();
    let selection = composer_state.selection();
    let end = selection.end;
    if !selection.collapsed()
        || text
            .get(end..)
            .and_then(|suffix| suffix.chars().next())
            .is_some_and(|c| c.is_alphanumeric() || c == '_')
    {
        return;
    }
    let Some(trigger) = text.get(..end).and_then(parse_completion_trigger) else {
        return;
    };

    let last_loaded = rememberMutableStateOf(|| None::<(crangram_client::ChatId, String)>);
    let mut suggestions = Vec::new();
    let start = match trigger {
        CompletionTrigger::Emoji {
            replace_start,
            query,
        } => {
            for &(code, glyph) in EMOJI_SHORTCODES {
                if code.starts_with(&query) || code.contains(&query) {
                    suggestions.push((format!("{glyph} :{code}:"), glyph.to_owned()));
                    if suggestions.len() >= 8 {
                        break;
                    }
                }
            }
            replace_start
        }
        CompletionTrigger::Mention {
            replace_start,
            query,
        } => {
            if let Some(active_chat) = vm.get().active_chat()
                && matches!(
                    active_chat,
                    crangram_client::ChatId::Group(_) | crangram_client::ChatId::Channel(_)
                )
            {
                let req_key = (active_chat, query.clone());
                if last_loaded.get_non_reactive().as_ref() != Some(&req_key) {
                    last_loaded.set(Some(req_key));
                    vm.get()
                        .on_load_mention_candidates(active_chat, query.clone());
                }
            }
            for (display, insertion) in vm.get().mention_candidates(&query) {
                if insertion == text[replace_start..end] && end < text.len() {
                    return;
                }
                suggestions.push((display, insertion));
            }
            replace_start
        }
    };

    if suggestions.is_empty() {
        return;
    }

    let token = &text[start..end];
    let scroll = key((start, token), || {
        remember(|| ScrollState::new(0.0)).with(|s| *s)
    });
    Row(
        Modifier::empty()
            .fill_max_width()
            .test_tag("composer-autocomplete")
            .horizontal_scroll(scroll, false)
            .padding_symmetric(10.0, 6.0),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            for (idx, (display, insertion)) in suggestions.iter().enumerate() {
                let ins = insertion.clone();
                let token = text[start..end].to_owned();
                PillButton(
                    display.clone(),
                    palette.sidebar_bg,
                    palette.text_primary,
                    Modifier::empty().test_tag(format!("composer-suggest-{idx}")),
                    move || {
                        apply_completion(composer_state, TextRange::new(start, end), &token, &ins);
                    },
                );
            }
        },
    );
}

#[composable]
pub(crate) fn ComposerFormatStrip(
    composer_state: TextFieldState,
    syntax: ComposeSyntax,
    delivery_mode: SendDeliveryMode,
    on_set_delivery: Option<crate::widgets::IdCallback>,
    on_toggle_silent: Option<Callback>,
    palette: CrangramPalette,
) {
    let silent = delivery_mode == SendDeliveryMode::Silent;
    let scheduled = matches!(
        delivery_mode.schedule_date(),
        Some(crangram_client::ScheduleDate::At(_))
    );
    FlowRow(
        Modifier::empty()
            .fill_max_width()
            .padding_symmetric(12.0, 4.0)
            .test_tag("composer-format-strip"),
        FlowSpec::new()
            .main_axis_spacing(6.0)
            .cross_axis_spacing(6.0),
        move || {
            for kind in InlineFormat::ALL
                .into_iter()
                .filter(|style| style.supported(syntax))
            {
                let (badge, label, tag) = format_button(kind);
                Box(
                    Modifier::empty()
                        .height_in(30.0, f32::INFINITY)
                        .background(palette.surface)
                        .rounded_corners(8.0)
                        .content_description(label)
                        .semantics(|config| {
                            config.role = Some(cranpose::SemanticsWidgetRole::Button)
                        })
                        .clickable(move |_: Point| insert_format_marker(composer_state, kind))
                        .padding_symmetric(10.0, 5.0)
                        .test_tag(tag),
                    BoxSpec::new().content_alignment(Alignment::CENTER),
                    move || {
                        Text(
                            badge,
                            Modifier::empty(),
                            text_style(12.5, FontWeight::BOLD, palette.text_primary),
                        );
                    },
                );
            }
            if let Some(toggle) = on_toggle_silent.clone() {
                let bg = if silent {
                    palette.accent_soft
                } else {
                    palette.surface
                };
                let fg: Color = if silent {
                    palette.accent_text
                } else {
                    palette.text_secondary
                };
                Row(
                    Modifier::empty()
                        .height_in(30.0, f32::INFINITY)
                        .background(bg)
                        .rounded_corners(8.0)
                        .clickable(move |_: Point| toggle.call())
                        .padding_symmetric(10.0, 5.0)
                        .test_tag("composer-silent-toggle"),
                    RowSpec::new()
                        .horizontal_arrangement(LinearArrangement::SpacedBy(5.0))
                        .vertical_alignment(VerticalAlignment::CenterVertically),
                    move || {
                        VectorIcon(
                            if silent {
                                IconKind::Muted
                            } else {
                                IconKind::Speaker
                            },
                            fg,
                            14.0,
                        );
                        Text(
                            if silent { "Silent ON" } else { "Silent" },
                            Modifier::empty(),
                            text_style(12.0, FontWeight::SEMI_BOLD, fg),
                        );
                    },
                );
            }
            let Some(on_set_delivery) = &on_set_delivery else {
                return;
            };
            for (label, delta_secs, tag) in [
                ("+15m", 15_i64 * 60, "composer-schedule-15m"),
                ("+1h", 60_i64 * 60, "composer-schedule-1h"),
                ("+24h", 24_i64 * 60 * 60, "composer-schedule-24h"),
            ] {
                let set_sched = on_set_delivery.clone();
                let s_bg = if scheduled {
                    palette.accent_soft
                } else {
                    palette.surface
                };
                let s_fg = if scheduled {
                    palette.accent_text
                } else {
                    palette.text_secondary
                };
                Box(
                    Modifier::empty()
                        .height_in(30.0, f32::INFINITY)
                        .background(s_bg)
                        .rounded_corners(8.0)
                        .clickable(move |_: Point| {
                            let target = crangram_client::schedule_now() + delta_secs;
                            set_sched.call(target);
                        })
                        .padding_symmetric(9.0, 5.0)
                        .test_tag(tag),
                    BoxSpec::new().content_alignment(Alignment::CENTER),
                    move || {
                        Text(
                            label,
                            Modifier::empty(),
                            text_style(12.0, FontWeight::SEMI_BOLD, s_fg),
                        );
                    },
                );
            }
        },
    );
}
