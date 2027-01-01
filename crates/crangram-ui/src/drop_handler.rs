// Cross-platform drag-and-drop delivery and visual drop-zone overlay built on Cranpose's service.

use coroflow::MainScope;
use crangram_client::model::ChatId;
use cranpose::{
    prelude::{
        Alignment, Box, BoxSpec, Color, Column, ColumnSpec, DragDataKind, DragHover, DroppedData,
        HorizontalAlignment, IncomingContent, LinearArrangement, Modifier, RoundedCornerShape,
        Text, TextFieldState, composable,
    },
    text::FontWeight,
};
use cranpose_coroflow::Handle;

use crate::{
    data::{IncomingFile, SharedItem},
    icons::{IconKind, VectorIcon},
    presentation::IncomingShareViewModel,
    theme::{CrangramPalette, text_style},
    widgets::FocusRef,
};

pub(crate) fn review_drop(
    vm: Handle<IncomingShareViewModel>,
    recipient: Option<ChatId>,
    data: &DroppedData,
) -> bool {
    if !data.items.is_empty() {
        vm.get()
            .on_drop(recipient, data.items.iter().cloned().map(SharedItem::new));
    } else if let Some(text) = dropped_text_payload(data) {
        vm.get().on_drop(recipient, [SharedItem::Text(text.into())]);
    } else {
        return false;
    }
    true
}

pub(crate) fn send_dropped_items(
    scope: Handle<MainScope>,
    items: Vec<IncomingContent>,
    send: impl Fn(Result<IncomingFile, &'static str>) -> bool + 'static,
) {
    scope.get().launch(async move {
        for item in items {
            if !send(IncomingFile::read(&item).await) {
                break;
            }
        }
    });
}

pub(crate) fn dropped_text_payload(data: &DroppedData) -> Option<String> {
    if let Some(text) = data
        .text
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return Some(text.to_owned());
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

pub(crate) fn append_text_to_composer(composer: TextFieldState, text: &str, focus: &FocusRef) {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return;
    }
    let needs_space = composer.with_text(|s| !s.is_empty() && !s.ends_with([' ', '\n']));
    composer.edit(|buf| {
        buf.place_cursor_at_end();
        if needs_space {
            buf.insert(" ");
        }
        buf.insert(trimmed);
        buf.place_cursor_at_end();
    });
    focus.request_focus();
}

#[composable]
pub(crate) fn DropZoneOverlay(chat_title: String, hover: DragHover, palette: CrangramPalette) {
    let icon = if hover.has_kind(DragDataKind::Image) && !hover.has_kind(DragDataKind::Files) {
        IconKind::Photo
    } else if hover.has_files() {
        IconKind::Attach
    } else {
        IconKind::Compose
    };
    let subtitle = if hover.has_files() {
        "Release to send files or photos immediately"
    } else {
        "Release to insert text or links into the composer"
    };
    let headline = if chat_title.is_empty() {
        "Drop to send".to_owned()
    } else {
        format!("Drop to send to {chat_title}")
    };
    let scrim = Color(
        palette.window_bg.0,
        palette.window_bg.1,
        palette.window_bg.2,
        0.88,
    );

    Box(
        Modifier::empty()
            .fill_max_size()
            .background(scrim)
            .padding(24.0),
        BoxSpec::new().content_alignment(Alignment::CENTER),
        move || {
            let title_text = headline.clone();
            Box(
                Modifier::empty()
                    .width_in(240.0, 380.0)
                    .background(palette.sidebar_bg)
                    .border(2.0, palette.accent, RoundedCornerShape::uniform(18.0))
                    .rounded_corners(18.0)
                    .padding_symmetric(28.0, 26.0),
                BoxSpec::new().content_alignment(Alignment::CENTER),
                move || {
                    let heading = title_text.clone();
                    Column(
                        Modifier::empty(),
                        ColumnSpec::new()
                            .vertical_arrangement(LinearArrangement::SpacedBy(10.0))
                            .horizontal_alignment(HorizontalAlignment::CenterHorizontally),
                        move || {
                            Box(
                                Modifier::empty()
                                    .size_points(56.0, 56.0)
                                    .background(palette.accent_soft)
                                    .rounded_corners(28.0),
                                BoxSpec::new().content_alignment(Alignment::CENTER),
                                move || {
                                    VectorIcon(icon, palette.accent_text, 26.0);
                                },
                            );
                            Text(
                                heading.clone(),
                                Modifier::empty(),
                                text_style(16.0, FontWeight::BOLD, palette.text_primary),
                            );
                            Text(
                                subtitle,
                                Modifier::empty(),
                                text_style(13.0, FontWeight::NORMAL, palette.text_secondary),
                            );
                        },
                    );
                },
            );
        },
    );
}
