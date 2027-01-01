//! The album and photo editor can detach a quote without changing the text draft.
use crangram_client::DraftReply;
use cranpose::{
    prelude::{Modifier, Row, RowSpec, TextWithOptions, VerticalAlignment, composable},
    text::FontWeight,
};

use super::{Callback, PillButtonEnabled, single_line_options};
use crate::theme::{CrangramPalette, text_style};

#[composable]
pub(crate) fn MediaReplyBanner(
    reply: &DraftReply,
    tag: &'static str,
    enabled: bool,
    palette: CrangramPalette,
    remove: Callback,
) {
    let label = reply.quote().map_or_else(
        || "Replying to a message".to_owned(),
        |quote| format!("Replying to “{}”", quote.preview()),
    );
    Row(
        Modifier::empty().fill_max_width(),
        RowSpec::new().vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            TextWithOptions(
                label.clone(),
                Modifier::empty().weight(1.0).test_tag(tag),
                text_style(13.0, FontWeight::MEDIUM, palette.accent_text),
                single_line_options(),
            );
            let remove = remove.clone();
            PillButtonEnabled(
                "Remove".into(),
                palette.surface,
                palette.text_secondary,
                enabled,
                Modifier::empty().test_tag("remove-media-reply"),
                move || remove.call(),
            );
        },
    );
}
