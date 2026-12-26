// Rich clipboard paste handling (images, videos, files, rich HTML text, URIs, and plain text)
// built strictly on Cranpose's unified clipboard service API.

use coroflow::MainScope;
use crangram_client::{model::ChatId, parse_clipboard_html};
use cranpose::prelude::{
    ClipboardData, Key, KeyEvent, KeyEventType, TextFieldState, clipboard_capabilities,
    read_clipboard, request_clipboard_paste,
};
use cranpose_coroflow::Handle;

use crate::{
    drop_handler::{append_text_to_composer, send_dropped_items},
    presentation::ChatViewModel,
    widgets::FocusRef,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum PasteOrigin {
    FocusedComposer,
    PaneShortcut,
    PlatformEvent,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ShortcutKind {
    PlatformNative,
    NonNative,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum PasteOutcome {
    Consumed,
    PassToNativeTextField,
}

#[derive(Clone)]
pub(crate) struct PasteContext {
    pub(crate) chat_id: ChatId,
    pub(crate) scope: Handle<MainScope>,
    pub(crate) composer_state: TextFieldState,
    pub(crate) composer_focus: FocusRef,
    pub(crate) vm: Handle<ChatViewModel>,
}

pub(crate) fn is_paste_shortcut(event: &KeyEvent) -> bool {
    event.type_() == KeyEventType::KeyDown
        && event.key() == Key::V
        && (event.is_meta_pressed() || event.is_ctrl_pressed())
        && !event.is_alt_pressed()
        && !event.is_shift_pressed()
}

pub(crate) fn try_shortcut_paste(
    event: &KeyEvent,
    origin: PasteOrigin,
    ctx: &PasteContext,
) -> bool {
    if !is_paste_shortcut(event) {
        return false;
    }
    if !clipboard_capabilities().can_read_sync {
        return false;
    }
    let Ok(data) = read_clipboard() else {
        return false;
    };
    let shortcut = if event.modifiers().command_or_ctrl() {
        ShortcutKind::PlatformNative
    } else {
        ShortcutKind::NonNative
    };
    matches!(
        handle_clipboard_payload(data, origin, shortcut, ctx),
        PasteOutcome::Consumed
    )
}

pub(crate) fn trigger_menu_paste(ctx: &PasteContext) {
    let caps = clipboard_capabilities();
    if caps.can_read_sync {
        if let Ok(data) = read_clipboard() {
            let _ = handle_clipboard_payload(
                data,
                PasteOrigin::PlatformEvent,
                ShortcutKind::NonNative,
                ctx,
            );
        }
    } else if caps.emits_paste_events
        && let Err(err) = request_clipboard_paste()
    {
        log::info!("async clipboard paste unavailable: {err}");
    }
}

pub(crate) fn handle_clipboard_payload(
    data: ClipboardData,
    origin: PasteOrigin,
    shortcut: ShortcutKind,
    ctx: &PasteContext,
) -> PasteOutcome {
    if !data.items.is_empty() {
        let vm = ctx.vm;
        send_dropped_items(
            ctx.scope,
            ctx.chat_id,
            data.items,
            move |chat, name, mime, bytes| {
                vm.get().on_send_attachment(chat, name, mime, bytes);
            },
        );
        return PasteOutcome::Consumed;
    }

    if let Some(html) = data.html.as_deref() {
        let parsed = parse_clipboard_html(html);
        if !parsed.entities.is_empty() && !parsed.text.is_empty() {
            insert_pasted_text(
                ctx.composer_state,
                &parsed.text,
                origin,
                &ctx.composer_focus,
            );
            ctx.vm.get().on_set_pasted_rich(parsed);
            return PasteOutcome::Consumed;
        }
    }

    let plain = extract_plain_or_uri(&data);
    let Some(text) = plain else {
        return PasteOutcome::PassToNativeTextField;
    };
    if origin == PasteOrigin::FocusedComposer && shortcut == ShortcutKind::PlatformNative {
        return PasteOutcome::PassToNativeTextField;
    }
    insert_pasted_text(ctx.composer_state, &text, origin, &ctx.composer_focus);
    PasteOutcome::Consumed
}

fn extract_plain_or_uri(data: &ClipboardData) -> Option<String> {
    if let Some(text) = data.text.as_deref().filter(|s| !s.is_empty()) {
        return Some(text.to_owned());
    }
    if let Some(html) = data.html.as_deref() {
        let parsed = parse_clipboard_html(html);
        if !parsed.text.is_empty() {
            return Some(parsed.text);
        }
    }
    let uris: Vec<&str> = data
        .uris
        .iter()
        .map(String::as_str)
        .map(str::trim)
        .filter(|uri| !uri.is_empty())
        .collect();
    if uris.is_empty() {
        None
    } else {
        Some(uris.join("\n"))
    }
}

fn insert_pasted_text(composer: TextFieldState, text: &str, origin: PasteOrigin, focus: &FocusRef) {
    match origin {
        PasteOrigin::FocusedComposer => {
            composer.edit(|buf| {
                buf.insert(text);
            });
            focus.request_focus();
        }
        PasteOrigin::PaneShortcut | PasteOrigin::PlatformEvent => {
            append_text_to_composer(composer, text, focus);
        }
    }
}
