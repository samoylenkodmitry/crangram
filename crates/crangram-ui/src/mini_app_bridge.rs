// Pure-Rust bidirectional Telegram Mini Apps JavaScript bridge protocol (`B02`).
//
// Translates Telegram WebApp JS events (`TelegramWebviewProxy.postEvent` / `external.notify`)
// arriving through Cranpose's `WebViewEvent::Message` into typed actions, and formats
// host-to-page `window.Telegram.WebView.receiveEvent(...)` scripts for `WebViewController::eval_js`.

use cranpose::prelude::Color;
use cranpose_services::HapticFeedback;

use crate::theme::CrangramPalette;

pub(crate) const TELEGRAM_WEBVIEW_INIT_SCRIPT: &str = r"(function(){
  if (!window.TelegramWebviewProxy) {
    window.TelegramWebviewProxy = {
      postEvent: function(eventType, eventData) {
        if (window.cranpose && typeof window.cranpose.postMessage === 'function') {
          window.cranpose.postMessage(JSON.stringify({
            eventType: String(eventType || ''),
            eventData: eventData === undefined ? null : eventData
          }));
        }
      }
    };
  }
  window.external = window.external || {};
  if (typeof window.external.notify !== 'function') {
    window.external.notify = function(payload) {
      if (window.cranpose && typeof window.cranpose.postMessage === 'function') {
        window.cranpose.postMessage(String(payload || ''));
      }
    };
  }
})();";

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct MiniAppMainButton {
    pub(crate) is_visible: bool,
    pub(crate) is_active: bool,
    pub(crate) text: String,
    pub(crate) color: Option<Color>,
    pub(crate) text_color: Option<Color>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum MiniAppBridgeEvent {
    Ready,
    Expand,
    Close,
    SetupClosingBehavior { need_confirmation: bool },
    SetupBackButton { is_visible: bool },
    SetupMainButton(MiniAppMainButton),
    TriggerHaptic(HapticFeedback),
    OpenLink { url: String },
    OpenTgLink { path_full: String },
    RequestTheme,
    RequestViewport,
    Unknown,
}

pub(crate) fn parse_bridge_message(raw: &str) -> Option<MiniAppBridgeEvent> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let event_type = json_string_field(trimmed, "eventType")?;
    let data_owned;
    let data_str = match json_raw_field(trimmed, "eventData") {
        Some(raw_val) if raw_val.starts_with('"') => {
            data_owned = decode_json_string(raw_val)?;
            data_owned.as_str()
        }
        Some(raw_val) if raw_val.starts_with('{') => raw_val,
        _ => "",
    };

    Some(match event_type.as_str() {
        "web_app_ready" => MiniAppBridgeEvent::Ready,
        "web_app_expand" => MiniAppBridgeEvent::Expand,
        "web_app_close" => MiniAppBridgeEvent::Close,
        "web_app_setup_closing_behavior" => MiniAppBridgeEvent::SetupClosingBehavior {
            need_confirmation: json_bool_field(data_str, "need_confirmation").unwrap_or(false),
        },
        "web_app_setup_back_button" => MiniAppBridgeEvent::SetupBackButton {
            is_visible: json_bool_field(data_str, "is_visible").unwrap_or(false),
        },
        "web_app_setup_main_button" => MiniAppBridgeEvent::SetupMainButton(MiniAppMainButton {
            is_visible: json_bool_field(data_str, "is_visible").unwrap_or(false),
            is_active: json_bool_field(data_str, "is_active").unwrap_or(true),
            text: json_string_field(data_str, "text")
                .filter(|label| !label.trim().is_empty())
                .unwrap_or_else(|| "Continue".to_owned()),
            color: json_string_field(data_str, "color")
                .as_deref()
                .and_then(parse_hex_color),
            text_color: json_string_field(data_str, "text_color")
                .as_deref()
                .and_then(parse_hex_color),
        }),
        "web_app_trigger_haptic_feedback" => {
            MiniAppBridgeEvent::TriggerHaptic(parse_haptic(data_str))
        }
        "web_app_open_link" => {
            let url = json_string_field(data_str, "url")?;
            if !url.starts_with("https://") && !url.starts_with("http://") {
                return Some(MiniAppBridgeEvent::Unknown);
            }
            MiniAppBridgeEvent::OpenLink { url }
        }
        "web_app_open_tg_link" => {
            let path_full = json_string_field(data_str, "path_full")?;
            if !path_full.starts_with('/') {
                return Some(MiniAppBridgeEvent::Unknown);
            }
            MiniAppBridgeEvent::OpenTgLink { path_full }
        }
        "web_app_request_theme" => MiniAppBridgeEvent::RequestTheme,
        "web_app_request_viewport" => MiniAppBridgeEvent::RequestViewport,
        _ => MiniAppBridgeEvent::Unknown,
    })
}

pub(crate) fn theme_changed_js(palette: CrangramPalette) -> String {
    let bg = hex_rgb(palette.window_bg);
    let secondary_bg = hex_rgb(palette.sidebar_bg);
    let section_bg = hex_rgb(palette.surface);
    let header_bg = hex_rgb(palette.surface_elevated);
    let text = hex_rgb(palette.text_primary);
    let hint = hex_rgb(palette.text_muted);
    let link = hex_rgb(palette.accent_text);
    let button = hex_rgb(palette.accent);
    let button_text = hex_rgb(palette.text_on_accent);
    let destructive = hex_rgb(palette.danger_red);
    let data_json = format!(
        r#"{{"theme_params":{{"bg_color":"{bg}","secondary_bg_color":"{secondary_bg}","section_bg_color":"{section_bg}","header_bg_color":"{header_bg}","text_color":"{text}","hint_color":"{hint}","link_color":"{link}","button_color":"{button}","button_text_color":"{button_text}","accent_text_color":"{link}","destructive_text_color":"{destructive}"}}}}"#
    );
    receive_event_js("theme_changed", &data_json)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct MiniAppViewport {
    pub height: f32,
    pub is_expanded: bool,
    pub is_state_stable: bool,
}

pub(crate) fn viewport_changed_js(viewport: MiniAppViewport) -> String {
    let rounded = viewport.height.max(0.0).round();
    let is_expanded = viewport.is_expanded;
    let is_state_stable = viewport.is_state_stable;
    let data_json = format!(
        r#"{{"height":{rounded},"is_expanded":{is_expanded},"is_state_stable":{is_state_stable}}}"#
    );
    receive_event_js("viewport_changed", &data_json)
}

pub(crate) fn simple_event_js(event_type: &str) -> String {
    receive_event_js(event_type, "{}")
}

fn receive_event_js(event_type: &str, data_json: &str) -> String {
    format!(
        r#"(function(){{if(window.Telegram&&window.Telegram.WebView&&typeof window.Telegram.WebView.receiveEvent==='function'){{window.Telegram.WebView.receiveEvent("{event_type}",{data_json});}}}})();"#
    )
}

fn parse_haptic(data: &str) -> HapticFeedback {
    let kind = json_string_field(data, "type").unwrap_or_default();
    match kind.as_str() {
        "notification" => match json_string_field(data, "notification_type")
            .unwrap_or_default()
            .as_str()
        {
            "success" => HapticFeedback::Success,
            "warning" => HapticFeedback::Warning,
            "error" => HapticFeedback::Error,
            _ => HapticFeedback::ImpactMedium,
        },
        "selection_change" => HapticFeedback::Selection,
        _ => match json_string_field(data, "impact_style")
            .unwrap_or_default()
            .as_str()
        {
            "light" | "soft" => HapticFeedback::ImpactLight,
            "heavy" | "rigid" => HapticFeedback::ImpactHeavy,
            _ => HapticFeedback::ImpactMedium,
        },
    }
}

fn hex_rgb(color: Color) -> String {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "channel values are clamped to 0.0..=1.0 before scaling to u8"
    )]
    let channel = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!(
        "#{:02x}{:02x}{:02x}",
        channel(color.r()),
        channel(color.g()),
        channel(color.b())
    )
}

fn parse_hex_color(raw: &str) -> Option<Color> {
    let hex = raw.trim().strip_prefix('#')?;
    if hex.len() != 6 || !hex.is_ascii() {
        return None;
    }
    let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
    let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
    let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
    Some(Color::from_rgb_u8(r, g, b))
}

fn json_string_field(json: &str, key: &str) -> Option<String> {
    let raw = json_raw_field(json, key)?;
    decode_json_string(raw)
}

fn json_bool_field(json: &str, key: &str) -> Option<bool> {
    match json_raw_field(json, key)? {
        "true" => Some(true),
        "false" => Some(false),
        _ => None,
    }
}

fn json_raw_field<'a>(json: &'a str, target_key: &str) -> Option<&'a str> {
    let bytes = json.as_bytes();
    let mut i = skip_ws(bytes, 0);
    if bytes.get(i) != Some(&b'{') {
        return None;
    }
    i += 1;
    while i < bytes.len() {
        i = skip_ws(bytes, i);
        if bytes.get(i) == Some(&b'}') {
            return None;
        }
        if bytes.get(i) == Some(&b',') {
            i += 1;
            continue;
        }
        let (key_slice, after_key) = scan_json_string(json, i)?;
        let decoded_key = decode_json_string(key_slice)?;
        i = skip_ws(bytes, after_key);
        if bytes.get(i) != Some(&b':') {
            return None;
        }
        i = skip_ws(bytes, i + 1);
        let (val_slice, after_val) = scan_json_value(json, i)?;
        if decoded_key == target_key {
            return Some(val_slice);
        }
        i = after_val;
    }
    None
}

fn skip_ws(bytes: &[u8], mut i: usize) -> usize {
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    i
}

fn scan_json_string(json: &str, start: usize) -> Option<(&str, usize)> {
    let bytes = json.as_bytes();
    if bytes.get(start) != Some(&b'"') {
        return None;
    }
    let mut i = start + 1;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i = i.checked_add(2)?,
            b'"' => return Some((&json[start..=i], i + 1)),
            _ => i += 1,
        }
    }
    None
}

fn scan_json_value(json: &str, start: usize) -> Option<(&str, usize)> {
    let bytes = json.as_bytes();
    let first = *bytes.get(start)?;
    if first == b'"' {
        return scan_json_string(json, start);
    }
    if first == b'{' || first == b'[' {
        let mut depth = 0usize;
        let mut in_str = false;
        let mut i = start;
        while i < bytes.len() {
            let b = bytes[i];
            if in_str {
                if b == b'\\' {
                    i = i.checked_add(2)?;
                    continue;
                }
                if b == b'"' {
                    in_str = false;
                }
            } else {
                match b {
                    b'"' => in_str = true,
                    b'{' | b'[' => depth += 1,
                    b'}' | b']' => {
                        depth = depth.checked_sub(1)?;
                        if depth == 0 {
                            return Some((&json[start..=i], i + 1));
                        }
                    }
                    _ => {}
                }
            }
            i += 1;
        }
        return None;
    }
    let mut i = start;
    while i < bytes.len()
        && !matches!(bytes[i], b',' | b'}' | b']')
        && !bytes[i].is_ascii_whitespace()
    {
        i += 1;
    }
    (i > start).then_some((&json[start..i], i))
}

fn decode_json_string(raw: &str) -> Option<String> {
    let inner = raw.strip_prefix('"')?.strip_suffix('"')?;
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            out.push(ch);
            continue;
        }
        match chars.next()? {
            '"' => out.push('"'),
            '\\' => out.push('\\'),
            '/' => out.push('/'),
            'b' => out.push('\u{0008}'),
            'f' => out.push('\u{000C}'),
            'n' => out.push('\n'),
            'r' => out.push('\r'),
            't' => out.push('\t'),
            'u' => {
                let mut hex = String::with_capacity(4);
                for _ in 0..4 {
                    hex.push(chars.next()?);
                }
                let code = u32::from_str_radix(&hex, 16).ok()?;
                if let Some(decoded) = char::from_u32(code) {
                    out.push(decoded);
                }
            }
            other => out.push(other),
        }
    }
    Some(out)
}
