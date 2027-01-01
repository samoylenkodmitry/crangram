// Bidirectional Telegram Mini App WebView JS bridge protocol (`B02`).
//
// Translates `window.TelegramWebviewProxy.postEvent(eventType, eventData)` and
// `window.external.notify(...)` calls from the embedded WebView into typed Rust events, and
// generates `window.Telegram.WebView.receiveEvent(eventType, data)` scripts pushed back via
// Cranpose's `WebViewController`.

use cranpose_services::HapticFeedback;
use cranpose_ui_graphics::Color;
use serde_json::{Value, json};

/// Bootstrap script injected at document start so standard Telegram Mini App SDKs
/// (`telegram-web-app.js`) route `postEvent` calls into Cranpose's `window.cranpose.postMessage`.
pub(crate) const TELEGRAM_WEBVIEW_INIT_SCRIPT: &str = r"(function(){
  if (!window.TelegramWebviewProxy) {
    window.TelegramWebviewProxy = {
      postEvent: function(eventType, eventData) {
        if (window.cranpose && typeof window.cranpose.postMessage === 'function') {
          window.cranpose.postMessage(JSON.stringify({
            eventType: String(eventType || ''),
            eventData: eventData === undefined ? '' : eventData
          }));
        }
      }
    };
  }
  if (!window.external || typeof window.external.notify !== 'function') {
    window.external = Object.assign({}, window.external || {}, {
      notify: function(msg) {
        if (window.cranpose && typeof window.cranpose.postMessage === 'function') {
          window.cranpose.postMessage(String(msg || ''));
        }
      }
    });
  }
})();";

/// Native Main CTA button state configured by a Mini App via `web_app_setup_main_button`.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct MiniAppMainButton {
    pub is_visible: bool,
    pub is_active: bool,
    pub is_progress_visible: bool,
    pub text: String,
    pub color: Option<Color>,
    pub text_color: Option<Color>,
}

/// Measured WebView viewport geometry reported via `viewport_changed`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct MiniAppViewport {
    pub height: f32,
    pub is_expanded: bool,
    pub is_state_stable: bool,
}

/// Typed inbound event sent from a Telegram Mini App page to the CranGram host.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum MiniAppBridgeEvent {
    Ready,
    Expand,
    VerifyAge,
    Close,
    SetupClosingBehavior { need_confirmation: bool },
    SetupBackButton { is_visible: bool },
    SetupMainButton(MiniAppMainButton),
    TriggerHaptic(HapticFeedback),
    OpenLink { url: String },
    OpenTgLink { path_full: String },
    RequestTheme,
    RequestViewport,
    AddToHomeScreen,
    CheckHomeScreenStatus,
    CheckLocation,
    RequestLocation,
    StartDeviceMotion,
    StopDeviceMotion,
    OpenFilePicker,
    Unknown,
}

/// Parses a JSON message received from `WebViewEvent::Message`.
pub(crate) fn parse_bridge_message(payload: &str) -> Option<MiniAppBridgeEvent> {
    let trimmed = payload.trim();
    if trimmed.is_empty() {
        return None;
    }
    let outer: Value = serde_json::from_str(trimmed).ok()?;
    let event_type = outer.get("eventType")?.as_str()?;
    let data = match outer.get("eventData") {
        Some(Value::String(raw)) => serde_json::from_str(raw).unwrap_or(Value::Null),
        Some(other) => other.clone(),
        None => Value::Null,
    };

    Some(match event_type {
        "web_app_ready" => MiniAppBridgeEvent::Ready,
        "web_app_expand" => MiniAppBridgeEvent::Expand,
        "web_app_verify_age" => MiniAppBridgeEvent::VerifyAge,
        "web_app_close" => MiniAppBridgeEvent::Close,
        "web_app_setup_closing_behavior" => MiniAppBridgeEvent::SetupClosingBehavior {
            need_confirmation: json_bool(&data, "need_confirmation").unwrap_or(false),
        },
        "web_app_setup_back_button" => MiniAppBridgeEvent::SetupBackButton {
            is_visible: json_bool(&data, "is_visible").unwrap_or(false),
        },
        "web_app_setup_main_button" => MiniAppBridgeEvent::SetupMainButton(MiniAppMainButton {
            is_visible: json_bool(&data, "is_visible").unwrap_or(false),
            is_active: json_bool(&data, "is_active").unwrap_or(true),
            is_progress_visible: json_bool(&data, "is_progress_visible").unwrap_or(false),
            text: json_str(&data, "text").unwrap_or_default().to_owned(),
            color: json_str(&data, "color").and_then(parse_hex_color),
            text_color: json_str(&data, "text_color").and_then(parse_hex_color),
        }),
        "web_app_trigger_haptic_feedback" => MiniAppBridgeEvent::TriggerHaptic(parse_haptic(&data)),
        "web_app_open_link" => {
            let url = json_str(&data, "url")?.trim();
            if url.starts_with("https://") || url.starts_with("http://") {
                MiniAppBridgeEvent::OpenLink {
                    url: url.to_owned(),
                }
            } else {
                MiniAppBridgeEvent::Unknown
            }
        }
        "web_app_open_tg_link" => {
            let path_full = json_str(&data, "path_full")?.trim();
            if path_full.is_empty() {
                MiniAppBridgeEvent::Unknown
            } else {
                MiniAppBridgeEvent::OpenTgLink {
                    path_full: path_full.to_owned(),
                }
            }
        }
        "web_app_request_theme" => MiniAppBridgeEvent::RequestTheme,
        "web_app_request_viewport" => MiniAppBridgeEvent::RequestViewport,
        "web_app_add_to_home_screen" => MiniAppBridgeEvent::AddToHomeScreen,
        "web_app_check_home_screen" => MiniAppBridgeEvent::CheckHomeScreenStatus,
        "web_app_check_location" => MiniAppBridgeEvent::CheckLocation,
        "web_app_request_location" => MiniAppBridgeEvent::RequestLocation,
        "web_app_start_accelerometer"
        | "web_app_start_gyroscope"
        | "web_app_start_device_orientation" => MiniAppBridgeEvent::StartDeviceMotion,
        "web_app_stop_accelerometer"
        | "web_app_stop_gyroscope"
        | "web_app_stop_device_orientation" => MiniAppBridgeEvent::StopDeviceMotion,
        "web_app_open_file_picker" => MiniAppBridgeEvent::OpenFilePicker,
        _ => MiniAppBridgeEvent::Unknown,
    })
}

pub(crate) fn theme_changed_js(palette: crate::theme::CrangramPalette) -> String {
    let payload = json!({
        "theme_params": {
            "bg_color": hex_rgb(palette.window_bg),
            "secondary_bg_color": hex_rgb(palette.sidebar_bg),
            "section_bg_color": hex_rgb(palette.surface),
            "header_bg_color": hex_rgb(palette.surface_elevated),
            "text_color": hex_rgb(palette.text_primary),
            "hint_color": hex_rgb(palette.text_muted),
            "link_color": hex_rgb(palette.accent_text),
            "button_color": hex_rgb(palette.accent),
            "button_text_color": hex_rgb(palette.text_on_accent),
            "accent_text_color": hex_rgb(palette.accent_text),
            "destructive_text_color": hex_rgb(palette.danger_red),
        }
    });
    receive_event_js("theme_changed", &payload)
}

pub(crate) fn viewport_changed_js(viewport: MiniAppViewport) -> String {
    let payload = json!({
        "height": viewport.height.max(0.0).round() as i64,
        "is_expanded": viewport.is_expanded,
        "is_state_stable": viewport.is_state_stable,
    });
    receive_event_js("viewport_changed", &payload)
}

pub(crate) fn simple_event_js(event_type: &str) -> String {
    receive_event_js(event_type, &json!({}))
}

pub(crate) fn home_screen_checked_js(status: &str) -> String {
    receive_event_js("home_screen_checked", &json!({ "status": status }))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BridgeAvailability {
    Available,
    Unavailable,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BridgeAccess {
    Granted,
    Denied,
}

pub(crate) fn location_data_js(
    availability: BridgeAvailability,
    access: BridgeAccess,
    coords: Option<(f64, f64)>,
) -> String {
    let available = matches!(availability, BridgeAvailability::Available);
    let access_granted = matches!(access, BridgeAccess::Granted);
    let payload = match coords {
        Some((lat, lon)) if access_granted => json!({
            "available": available,
            "access_requested": true,
            "access_granted": true,
            "latitude": lat,
            "longitude": lon,
        }),
        _ => json!({
            "available": available,
            "access_requested": true,
            "access_granted": access_granted,
        }),
    };
    receive_event_js("location_requested", &payload)
}

pub(crate) fn device_motion_status_js(
    availability: BridgeAvailability,
    access: BridgeAccess,
) -> String {
    let available = matches!(availability, BridgeAvailability::Available);
    let started = matches!(access, BridgeAccess::Granted);
    if started && available {
        receive_event_js("device_orientation_started", &json!({}))
    } else if !started {
        receive_event_js("device_orientation_stopped", &json!({}))
    } else {
        receive_event_js(
            "device_orientation_failed",
            &json!({ "error": "UNSUPPORTED" }),
        )
    }
}

pub(crate) fn file_picker_result_js(file_name: Option<&str>) -> String {
    match file_name {
        Some(name) => receive_event_js("file_picked", &json!({ "ok": true, "file_name": name })),
        None => receive_event_js("file_picked", &json!({ "ok": false })),
    }
}

fn receive_event_js(event_type: &str, data: &Value) -> String {
    let event_json = serde_json::to_string(event_type).unwrap_or_else(|_| "\"\"".to_owned());
    let data_json = serde_json::to_string(data).unwrap_or_else(|_| "{}".to_owned());
    format!(
        r"(function(){{if(window.Telegram&&window.Telegram.WebView&&typeof window.Telegram.WebView.receiveEvent==='function'){{window.Telegram.WebView.receiveEvent({event_json},{data_json});}}}})();"
    )
}

fn parse_haptic(data: &Value) -> HapticFeedback {
    match json_str(data, "type").unwrap_or_default() {
        "notification" => match json_str(data, "notification_type").unwrap_or_default() {
            "success" => HapticFeedback::Success,
            "warning" => HapticFeedback::Warning,
            "error" => HapticFeedback::Error,
            _ => HapticFeedback::ImpactMedium,
        },
        "selection_change" => HapticFeedback::Selection,
        _ => match json_str(data, "impact_style").unwrap_or_default() {
            "light" | "soft" => HapticFeedback::ImpactLight,
            "heavy" | "rigid" => HapticFeedback::ImpactHeavy,
            _ => HapticFeedback::ImpactMedium,
        },
    }
}

fn json_str<'a>(data: &'a Value, key: &str) -> Option<&'a str> {
    data.get(key)?.as_str()
}

fn json_bool(data: &Value, key: &str) -> Option<bool> {
    data.get(key)?.as_bool()
}

fn hex_rgb(color: Color) -> String {
    let r = (color.r().clamp(0.0, 1.0) * 255.0).round() as u8;
    let g = (color.g().clamp(0.0, 1.0) * 255.0).round() as u8;
    let b = (color.b().clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("#{r:02x}{g:02x}{b:02x}")
}

fn parse_hex_color(raw: &str) -> Option<Color> {
    let hex = raw.trim().strip_prefix('#')?;
    if hex.len() != 6 {
        return None;
    }
    let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
    let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
    let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
    Some(Color::from_rgba_u8(r, g, b, 255))
}
