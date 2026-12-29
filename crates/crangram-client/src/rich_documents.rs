//! Rich inline documents (`RichMessage`, `messages.getRichMessage`, `InputRichMessageMarkdown`),
//! editable message inline buttons (`replyInlineMarkup` + `keyboardButtonStyle`),
//! rich bot text fallbacks, and formatted date entities (`messageEntityFormattedDate`) (`B07`).

use crangram_tl::api::{enums, types};

use crate::{
    InlineButtonAction, MessageInlineKeyboard,
    model::{ChatId, FormattedDateFormat, TextSpan},
};

/// Maximum number of editable inline buttons attached to a single rich document message.
pub const MAX_EDITABLE_BUTTONS: usize = 12;

/// Visual emphasis style on an editable inline message button (`keyboardButtonStyle`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EditableButtonStyle {
    /// Standard neutral surface button.
    #[default]
    Default,
    /// Accent primary button (`bg_primary`).
    Primary,
    /// Positive success button (`bg_success`).
    Success,
    /// Destructive / warning button (`bg_danger`).
    Danger,
}

/// Action carried by an editable inline message button.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EditableButtonKind {
    /// Opens an `https://`, `http://`, or `tg://` URL (`inlineButtonTypeUrl`).
    Url(String),
    /// Copies text to the clipboard (`inlineButtonTypeCopy`).
    CopyText(String),
    /// Sends a bot callback payload (`inlineButtonTypeCallback`).
    Callback(String),
}

/// One editable inline button shown on a message or inside rich document markup.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditableMessageButton {
    /// Visible button label.
    pub label: String,
    /// Action performed when tapped.
    pub kind: EditableButtonKind,
    /// Optional visual style (`keyboardButtonStyle`).
    pub style: EditableButtonStyle,
}

/// Metadata for a message carrying a Telegram `RichMessage` inline document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RichDocumentSummary {
    /// Telegram message ID within the chat.
    pub message_id: i64,
    /// Whether Telegram only sent a partial inline preview (`richMessage.part`) requiring `messages.getRichMessage`.
    pub is_partial: bool,
    /// Whether the rich document requests right-to-left layout (`richMessage.rtl`).
    pub rtl: bool,
    /// Number of top-level `PageBlock`s in the current payload.
    pub block_count: usize,
    /// Number of embedded photos in the rich document.
    pub photo_count: usize,
    /// Number of embedded documents/files in the rich document.
    pub document_count: usize,
    /// Inline buttons extracted from `RichText::TextButton` spans, if any.
    pub inline_buttons: Vec<EditableMessageButton>,
}

/// Active full-document reader sheet state (`messages.getRichMessage`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RichDocumentReader {
    /// Chat owning the rich document message.
    pub chat: ChatId,
    /// Message ID of the rich document.
    pub message_id: i64,
    /// Whether the signed-in user can edit this message's rich document / buttons.
    pub editable: bool,
    /// Whether `messages.getRichMessage` is currently in flight.
    pub loading: bool,
    /// Whether the currently displayed payload is still partial.
    pub is_partial: bool,
    /// Whether the document requests RTL layout.
    pub rtl: bool,
    /// Extracted readable body text.
    pub text: String,
    /// Rich formatting and `FormattedDate` spans aligned to `text`.
    pub entities: Vec<TextSpan>,
    /// Number of top-level blocks in the rich document.
    pub block_count: usize,
    /// Embedded photo count.
    pub photo_count: usize,
    /// Embedded document count.
    pub document_count: usize,
    /// Inline rich buttons present in the document.
    pub inline_buttons: Vec<EditableMessageButton>,
    /// Latest fetch error, if any.
    pub error: Option<String>,
}

/// Draft payload submitted by [`crate::ClientCommand::SendRichDocument`] or
/// [`crate::ClientCommand::EditRichDocument`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RichDocumentDraft {
    /// Target cloud chat.
    pub chat: ChatId,
    /// Telegram Markdown source sent inside `InputRichMessageMarkdown` (also compiled to a plain-text fallback).
    pub markdown: String,
    /// Whether the rich document should render right-to-left (`rtl`).
    pub rtl: bool,
    /// Editable inline message buttons encoded into `reply_markup` (empty clears buttons on edit).
    pub buttons: Vec<EditableMessageButton>,
}

/// Active rich-document & editable-buttons composer state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RichDocumentComposer {
    /// Target cloud chat.
    pub chat: ChatId,
    /// Existing message ID when editing, or `None` when composing a new rich document.
    pub edit_message_id: Option<i64>,
    /// Initial Markdown source seeded into the editor.
    pub initial_markdown: String,
    /// Initial RTL setting.
    pub initial_rtl: bool,
    /// Initial editable buttons seeded from the existing message.
    pub initial_buttons: Vec<EditableMessageButton>,
    /// Whether a send or edit RPC is in flight.
    pub saving: bool,
    /// Latest validation or RPC error.
    pub error: Option<String>,
}

/// Snapshot slice for inline rich documents, rich document editor, and editable message buttons (`B07`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RichDocumentsState {
    /// Rich document summaries for messages in the currently active chat.
    pub active_chat_summaries: Vec<RichDocumentSummary>,
    /// Currently open inline document reader, if any.
    pub open_reader: Option<RichDocumentReader>,
    /// Currently open rich document / editable button composer, if any.
    pub composer: Option<RichDocumentComposer>,
    /// Latest confirmed status message.
    pub status_message: Option<String>,
    /// Latest top-level error message.
    pub error: Option<String>,
}

/// Formats a Telegram `MessageEntity::FormattedDate` or `RichText::TextDate` timestamp
/// into a readable UTC string according to its formatting flags, always preserving a
/// human-readable fallback even when no specific flags are set.
#[must_use]
pub fn format_formatted_date(date: i32, format: FormattedDateFormat, now: i32) -> String {
    if date <= 0 {
        return String::new();
    }
    if format.relative && now > 0 {
        let delta = i64::from(date) - i64::from(now);
        let abs = delta.unsigned_abs();
        let unit = if abs < 60 {
            format!("{abs}s")
        } else if abs < 3_600 {
            format!("{}m", abs / 60)
        } else if abs < 86_400 {
            format!("{}h", abs / 3_600)
        } else {
            format!("{}d", abs / 86_400)
        };
        return if delta >= 0 {
            format!("in {unit}")
        } else {
            format!("{unit} ago")
        };
    }

    let ts = i64::from(date);
    let days = ts.div_euclid(86_400);
    let secs_of_day = ts.rem_euclid(86_400);
    let hour = secs_of_day / 3_600;
    let minute = (secs_of_day % 3_600) / 60;
    let second = secs_of_day % 60;
    let (year, month, day) = civil_from_days(days);
    let weekday = weekday_short(days);

    let has_any = format.short_time
        || format.long_time
        || format.short_date
        || format.long_date
        || format.day_of_week;

    let mut parts: Vec<String> = Vec::new();
    if format.day_of_week {
        parts.push(weekday.to_owned());
    }
    if format.long_date {
        parts.push(format!("{} {day}, {year}", month_short(month)));
    } else if format.short_date || !has_any {
        parts.push(format!("{year:04}-{month:02}-{day:02}"));
    }
    if format.long_time {
        parts.push(format!("{hour:02}:{minute:02}:{second:02} UTC"));
    } else if format.short_time || !has_any {
        parts.push(format!("{hour:02}:{minute:02} UTC"));
    }
    parts.join(" ")
}

/// Parses a `tg://date?unix=<sec>&flags=<csv>` markdown link into a `(unix_date, FormattedDateFormat)` pair.
#[must_use]
pub fn parse_formatted_date_url(url: &str) -> Option<(i32, FormattedDateFormat)> {
    let query = url.strip_prefix("tg://date?")?;
    let mut unix_date: Option<i32> = None;
    let mut format = FormattedDateFormat::default();
    for pair in query.split('&') {
        let (k, v) = pair.split_once('=')?;
        match k {
            "unix" | "date" => {
                unix_date = v.parse::<i32>().ok().filter(|&d| d > 0);
            }
            "flags" => {
                for flag in v.split(',') {
                    match flag.trim() {
                        "relative" => format.relative = true,
                        "short_time" => format.short_time = true,
                        "long_time" => format.long_time = true,
                        "short_date" => format.short_date = true,
                        "long_date" => format.long_date = true,
                        "day_of_week" => format.day_of_week = true,
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    Some((unix_date?, format))
}

/// Encodes editable inline buttons into a Telegram `ReplyMarkup::ReplyInlineMarkup`.
///
/// Returns `Ok(None)` when `buttons` is empty, or `Err` if a button has invalid label/URL data.
pub fn encode_editable_buttons(
    buttons: &[EditableMessageButton],
) -> Result<Option<enums::ReplyMarkup>, &'static str> {
    if buttons.is_empty() {
        return Ok(None);
    }
    if buttons.len() > MAX_EDITABLE_BUTTONS {
        return Err("At most 12 inline buttons can be attached to one message.");
    }
    let mut rows = Vec::new();
    for btn in buttons {
        let label = btn.label.trim();
        if label.is_empty() {
            return Err("Every inline button needs a visible label.");
        }
        let r#type = match &btn.kind {
            EditableButtonKind::Url(raw) => {
                let url = raw.trim();
                if !(url.starts_with("https://")
                    || url.starts_with("http://")
                    || url.starts_with("tg://"))
                {
                    return Err("Button URLs must start with https://, http://, or tg://.");
                }
                enums::InlineButtonType::Url(types::InlineButtonTypeUrl {
                    url: url.to_owned(),
                })
            }
            EditableButtonKind::CopyText(raw) => {
                let copy_text = raw.trim();
                if copy_text.is_empty() {
                    return Err("Copy buttons need non-empty text to copy.");
                }
                enums::InlineButtonType::Copy(types::InlineButtonTypeCopy {
                    copy_text: copy_text.to_owned(),
                })
            }
            EditableButtonKind::Callback(raw) => {
                let data = raw.trim();
                if data.is_empty() || data.len() > 64 {
                    return Err("Callback payloads must be 1 to 64 bytes.");
                }
                enums::InlineButtonType::Callback(types::InlineButtonTypeCallback {
                    requires_password: false,
                    data: data.as_bytes().to_vec(),
                })
            }
        };
        let style = match btn.style {
            EditableButtonStyle::Default => None,
            EditableButtonStyle::Primary => Some(types::KeyboardButtonStyle {
                bg_primary: true,
                bg_danger: false,
                bg_success: false,
                icon: None,
            }),
            EditableButtonStyle::Success => Some(types::KeyboardButtonStyle {
                bg_primary: false,
                bg_danger: false,
                bg_success: true,
                icon: None,
            }),
            EditableButtonStyle::Danger => Some(types::KeyboardButtonStyle {
                bg_primary: false,
                bg_danger: true,
                bg_success: false,
                icon: None,
            }),
        };
        rows.push(types::KeyboardInlineButtonRow {
            buttons: vec![types::KeyboardInlineButton {
                style,
                text: label.to_owned(),
                r#type,
            }],
        });
    }
    Ok(Some(enums::ReplyMarkup::ReplyInlineMarkup(
        types::ReplyInlineMarkup {
            force_reply: false,
            rows,
        },
    )))
}

/// Converts a decoded [`MessageInlineKeyboard`] into editable message buttons for the editor.
#[must_use]
pub fn decode_editable_buttons(kb: &MessageInlineKeyboard) -> Vec<EditableMessageButton> {
    let mut out = Vec::new();
    for row in &kb.rows {
        for btn in row {
            let kind = match &btn.action {
                InlineButtonAction::Url(u) => EditableButtonKind::Url(u.clone()),
                InlineButtonAction::CopyText(t) => EditableButtonKind::CopyText(t.clone()),
                InlineButtonAction::Callback { data, .. } => {
                    EditableButtonKind::Callback(String::from_utf8_lossy(data).into_owned())
                }
                _ => continue,
            };
            out.push(EditableMessageButton {
                label: btn.text.clone(),
                kind,
                style: EditableButtonStyle::Default,
            });
            if out.len() >= MAX_EDITABLE_BUTTONS {
                return out;
            }
        }
    }
    out
}

pub(crate) fn map_rich_text_button(
    label: String,
    kind: &enums::InlineButtonType,
    style: Option<&types::RichButtonStyle>,
) -> Option<EditableMessageButton> {
    let mapped_kind = match kind {
        enums::InlineButtonType::Url(u) => EditableButtonKind::Url(u.url.clone()),
        enums::InlineButtonType::Copy(c) => EditableButtonKind::CopyText(c.copy_text.clone()),
        enums::InlineButtonType::Callback(cb) => {
            EditableButtonKind::Callback(String::from_utf8_lossy(&cb.data).into_owned())
        }
        _ => return None,
    };
    let mapped_style = match style {
        Some(s) if s.bg_danger => EditableButtonStyle::Danger,
        Some(s) if s.bg_success => EditableButtonStyle::Success,
        Some(s) if s.bg_primary => EditableButtonStyle::Primary,
        _ => EditableButtonStyle::Default,
    };
    Some(EditableMessageButton {
        label,
        kind: mapped_kind,
        style: mapped_style,
    })
}

fn civil_from_days(days_since_epoch: i64) -> (i64, u32, u32) {
    let z = days_since_epoch + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    (
        year,
        u32::try_from(m).unwrap_or(1),
        u32::try_from(d).unwrap_or(1),
    )
}

fn weekday_short(days_since_epoch: i64) -> &'static str {
    match (days_since_epoch + 4).rem_euclid(7) {
        0 => "Sun",
        1 => "Mon",
        2 => "Tue",
        3 => "Wed",
        4 => "Thu",
        5 => "Fri",
        _ => "Sat",
    }
}

fn month_short(month: u32) -> &'static str {
    match month {
        1 => "Jan",
        2 => "Feb",
        3 => "Mar",
        4 => "Apr",
        5 => "May",
        6 => "Jun",
        7 => "Jul",
        8 => "Aug",
        9 => "Sep",
        10 => "Oct",
        11 => "Nov",
        _ => "Dec",
    }
}
