// Composer helpers: `:emoji:` & `@mention` autocomplete bar and Markdown formatting shortcuts/strip.

use std::collections::BTreeSet;

use crangram_client::model::{ChatId, ChatMessage, DialogSummary, SendDeliveryMode};
use cranpose::{
    prelude::{
        Alignment, Box, BoxSpec, Color, Key, KeyEvent, KeyEventType, LinearArrangement, Modifier,
        Point, Row, RowSpec, Text, TextFieldState, TextWithOptions, VerticalAlignment, composable,
    },
    text::FontWeight,
    widgets::{FlowRow, FlowSpec},
};

use crate::{
    icons::{IconKind, VectorIcon},
    theme::{CrangramPalette, text_style},
    widgets::{Callback, single_line_options},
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MentionCandidate {
    pub(crate) handle: String,
    pub(crate) label: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ComposerFormatKind {
    Bold,
    Italic,
    Strike,
    Code,
    Spoiler,
}

impl ComposerFormatKind {
    fn delimiter(self) -> &'static str {
        match self {
            Self::Bold => "**",
            Self::Italic => "__",
            Self::Strike => "~~",
            Self::Code => "`",
            Self::Spoiler => "||",
        }
    }

    fn badge(self) -> &'static str {
        match self {
            Self::Bold => "B",
            Self::Italic => "I",
            Self::Strike => "S",
            Self::Code => "<>",
            Self::Spoiler => "||",
        }
    }

    fn tag(self) -> &'static str {
        match self {
            Self::Bold => "fmt-bold",
            Self::Italic => "fmt-italic",
            Self::Strike => "fmt-strike",
            Self::Code => "fmt-code",
            Self::Spoiler => "fmt-spoiler",
        }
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
        && !query.is_empty()
        && query
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_')
    {
        return Some(CompletionTrigger::Mention {
            replace_start: token_start,
            query: query.to_ascii_lowercase(),
        });
    }
    None
}

pub(crate) fn apply_completion(text: &str, replace_start: usize, insertion: &str) -> String {
    let prefix = if replace_start <= text.len() && text.is_char_boundary(replace_start) {
        &text[..replace_start]
    } else {
        text
    };
    format!("{prefix}{insertion} ")
}

pub(crate) fn collect_mention_candidates(
    messages: &[ChatMessage],
    dialogs: &[DialogSummary],
) -> Vec<MentionCandidate> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for dialog in dialogs {
        if let Some(username) = dialog.username.as_deref().filter(|u| !u.is_empty())
            && matches!(dialog.id, ChatId::User(_) | ChatId::Channel(_))
            && seen.insert(username.to_ascii_lowercase())
        {
            out.push(MentionCandidate {
                handle: format!("@{username}"),
                label: dialog.title.clone(),
            });
        }
    }
    for msg in messages.iter().rev() {
        let sender = msg.sender_name.trim();
        if sender.is_empty() || sender == "You" {
            continue;
        }
        let compact: String = sender
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
            .collect();
        if compact.len() >= 2 && seen.insert(compact.to_ascii_lowercase()) {
            out.push(MentionCandidate {
                handle: format!("@{compact}"),
                label: sender.to_owned(),
            });
        }
        if out.len() >= 48 {
            break;
        }
    }
    out
}

pub(crate) fn insert_format_marker(state: TextFieldState, kind: ComposerFormatKind) {
    let delim = kind.delimiter();
    let current = state.text();
    state.edit(|buf| {
        if current.is_empty() {
            buf.insert(&format!("{delim}{delim}"));
        } else if let Some(last_ws) = current.rfind(char::is_whitespace) {
            let ws_len = current[last_ws..].chars().next().map_or(1, char::len_utf8);
            let word_start = last_ws + ws_len;
            let word = &current[word_start..];
            if word.is_empty() {
                buf.insert(&format!("{delim}{delim}"));
            } else {
                let wrapped = format!("{}{delim}{word}{delim}", &current[..word_start]);
                buf.clear();
                buf.insert(&wrapped);
                buf.place_cursor_at_end();
            }
        } else {
            let wrapped = format!("{delim}{current}{delim}");
            buf.clear();
            buf.insert(&wrapped);
            buf.place_cursor_at_end();
        }
    });
}

pub(crate) fn try_format_shortcut(event: &KeyEvent, state: TextFieldState) -> bool {
    if event.type_() != KeyEventType::KeyDown {
        return false;
    }
    let mods = event.modifiers();
    let primary = mods.meta || mods.ctrl;
    if !primary || mods.alt {
        return false;
    }
    let kind = match (event.key(), mods.shift) {
        (Key::B, false) => Some(ComposerFormatKind::Bold),
        (Key::I, false) => Some(ComposerFormatKind::Italic),
        (Key::X, true) => Some(ComposerFormatKind::Strike),
        (Key::M, true) => Some(ComposerFormatKind::Code),
        (Key::P, true) => Some(ComposerFormatKind::Spoiler),
        _ => None,
    };
    let Some(kind) = kind else {
        return false;
    };
    insert_format_marker(state, kind);
    true
}

#[composable]
pub(crate) fn ComposerAutocompleteBar(
    composer_state: TextFieldState,
    mentions: Vec<MentionCandidate>,
    palette: CrangramPalette,
) {
    let text = composer_state.text();
    let Some(trigger) = parse_completion_trigger(&text) else {
        return;
    };

    let mut suggestions: Vec<(String, String, usize)> = Vec::new();
    match trigger {
        CompletionTrigger::Emoji {
            replace_start,
            query,
        } => {
            for &(code, glyph) in EMOJI_SHORTCODES {
                if code.starts_with(&query) || code.contains(&query) {
                    suggestions.push((
                        format!("{glyph} :{code}:"),
                        glyph.to_owned(),
                        replace_start,
                    ));
                    if suggestions.len() >= 8 {
                        break;
                    }
                }
            }
        }
        CompletionTrigger::Mention {
            replace_start,
            query,
        } => {
            for cand in mentions {
                let handle_lower = cand.handle.trim_start_matches('@').to_ascii_lowercase();
                let label_lower = cand.label.to_ascii_lowercase();
                if handle_lower.contains(&query) || label_lower.contains(&query) {
                    let display = if cand
                        .label
                        .eq_ignore_ascii_case(cand.handle.trim_start_matches('@'))
                    {
                        cand.handle.clone()
                    } else {
                        format!("{} · {}", cand.handle, cand.label)
                    };
                    suggestions.push((display, cand.handle, replace_start));
                    if suggestions.len() >= 6 {
                        break;
                    }
                }
            }
        }
    }

    if suggestions.is_empty() {
        return;
    }

    FlowRow(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface)
            .padding_symmetric(10.0, 6.0)
            .test_tag("composer-autocomplete"),
        FlowSpec::new()
            .main_axis_spacing(6.0)
            .cross_axis_spacing(6.0),
        move || {
            for (idx, (display, insertion, replace_start)) in suggestions.iter().enumerate() {
                let disp = display.clone();
                let ins = insertion.clone();
                let start = *replace_start;
                Box(
                    Modifier::empty()
                        .background(palette.sidebar_bg)
                        .rounded_corners(10.0)
                        .clickable(move |_: Point| {
                            let current = composer_state.text();
                            let updated = apply_completion(&current, start, &ins);
                            composer_state.edit(|buf| {
                                buf.clear();
                                buf.insert(&updated);
                                buf.place_cursor_at_end();
                            });
                        })
                        .padding_symmetric(10.0, 5.0)
                        .test_tag(format!("composer-suggest-{idx}")),
                    BoxSpec::new().content_alignment(Alignment::CENTER),
                    move || {
                        TextWithOptions(
                            disp.clone(),
                            Modifier::empty(),
                            text_style(12.5, FontWeight::MEDIUM, palette.text_primary),
                            single_line_options(),
                        );
                    },
                );
            }
        },
    );
}

#[composable]
pub(crate) fn ComposerFormatStrip(
    composer_state: TextFieldState,
    delivery_mode: SendDeliveryMode,
    on_set_delivery: Option<crate::widgets::IdCallback>,
    on_toggle_silent: Callback,
    palette: CrangramPalette,
) {
    let silent = delivery_mode == SendDeliveryMode::Silent;
    let scheduled = matches!(delivery_mode, SendDeliveryMode::Scheduled(_));
    FlowRow(
        Modifier::empty()
            .fill_max_width()
            .padding_symmetric(12.0, 4.0)
            .test_tag("composer-format-strip"),
        FlowSpec::new()
            .main_axis_spacing(6.0)
            .cross_axis_spacing(6.0),
        move || {
            for kind in [
                ComposerFormatKind::Bold,
                ComposerFormatKind::Italic,
                ComposerFormatKind::Strike,
                ComposerFormatKind::Code,
                ComposerFormatKind::Spoiler,
            ] {
                Box(
                    Modifier::empty()
                        .height_in(30.0, f32::INFINITY)
                        .background(palette.surface)
                        .rounded_corners(8.0)
                        .clickable(move |_: Point| insert_format_marker(composer_state, kind))
                        .padding_symmetric(10.0, 5.0)
                        .test_tag(kind.tag()),
                    BoxSpec::new().content_alignment(Alignment::CENTER),
                    move || {
                        Text(
                            kind.badge(),
                            Modifier::empty(),
                            text_style(12.5, FontWeight::BOLD, palette.text_primary),
                        );
                    },
                );
            }
            let toggle = on_toggle_silent.clone();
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
