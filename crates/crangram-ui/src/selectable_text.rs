// Text of a message that the user can select, copy and quote.

use std::ops::Range;

use crangram_client::{ChatId, ChatMessage, TextSpan};
use cranpose::{
    clipboard_session::clipboard_write_text,
    prelude::*,
    widgets::{SelectionContainerWithActions, TextMenuItem},
};
use cranpose_coroflow::Handle;

use crate::presentation::ChatViewModel;

/// A part of the text of a message, with what a quote of it needs.
#[derive(Clone, PartialEq)]
pub(crate) struct TextSource {
    chat: ChatId,
    message_id: i64,
    external_id: Option<i32>,
    is_protected: bool,
    is_whole: bool,
    start: usize,
    /// The length of the text before the part.
    prefix_units: usize,
    text: String,
    entities: Vec<TextSpan>,
}

impl TextSource {
    /// The part of `message` in `range`. `entities` count from the start of the part.
    pub(crate) fn new(
        chat: ChatId,
        message: &ChatMessage,
        range: Range<usize>,
        entities: Vec<TextSpan>,
    ) -> Self {
        Self {
            chat,
            message_id: message.id,
            external_id: message.external_quote_id(chat),
            is_protected: message.protected,
            is_whole: range.start == 0 && range.end == message.text.len(),
            start: range.start,
            prefix_units: message.text[..range.start].encode_utf16().count(),
            text: message.text[range].to_owned(),
            entities,
        }
    }
}

#[composable]
pub(crate) fn SelectableMessageText(
    source: TextSource,
    vm: Handle<ChatViewModel>,
    body: impl Fn() + 'static,
) {
    if source.is_protected {
        body();
        return;
    }
    let TextSource {
        chat,
        message_id,
        external_id,
        is_whole,
        start,
        prefix_units,
        text,
        entities,
        ..
    } = source;
    SelectionContainerWithActions(
        Modifier::empty().test_tag(if is_whole {
            format!("message-text-{message_id}")
        } else {
            format!("message-text-{message_id}-{}", start)
        }),
        move |selection| {
            let Some(quote) = crangram_client::MessageQuote::selected_in(
                &text,
                &entities,
                prefix_units,
                selection.anchor.offset,
                selection.focus.offset,
            ) else {
                return Vec::new();
            };
            let mut actions = Vec::new();
            if let Some(url) = quote.link_target() {
                let target = url.to_owned();
                actions.push(TextMenuItem::new("Copy link", move || {
                    clipboard_write_text(&target);
                }));
            } else {
                let expanded = quote.text_with_links();
                if expanded != quote.text() {
                    actions.push(TextMenuItem::new("Copy with links", move || {
                        clipboard_write_text(&expanded);
                    }));
                }
            }
            if let Some(id) = vm.get().quote_target(chat, message_id) {
                let local = quote.clone();
                actions.push(TextMenuItem::new("Quote", move || {
                    vm.get().on_quote(id, local.clone());
                }));
            }
            if let Some(message_id) = external_id {
                let selection = crangram_client::SelectedQuote {
                    source: chat,
                    message_id,
                    excerpt: quote,
                };
                actions.push(TextMenuItem::new("Reply in…", move || {
                    vm.get().on_quote_picker(Some(selection.clone()));
                }));
            }
            actions
        },
        body,
    );
}
