// Liquid Glass fact-check card displayed beneath a message's original content with on-demand
// refresh for incomplete checks and non-blocking error fallback.

use crangram_client::{ChatId, MessageFactCheck};
use cranpose::{
    prelude::{
        Column, ColumnSpec, LinearArrangement, Modifier, Row, RowSpec, Text, VerticalAlignment,
        composable,
    },
    text::FontWeight,
    widgets::CircularProgressIndicator,
};
use cranpose_coroflow::Handle;

use crate::{
    message_content::RichEntityText,
    presentation::ChatViewModel,
    theme::{CrangramPalette, text_style},
    widgets::PillButton,
};

#[composable]
pub(crate) fn FactCheckCard(
    chat: ChatId,
    message_id: i64,
    fact_check: MessageFactCheck,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    let header = match &fact_check.country {
        Some(country) if !country.is_empty() => format!("Fact-check · {country}"),
        _ => "Fact-check".to_owned(),
    };
    let can_refresh = fact_check.can_refresh();
    let loading = fact_check.loading;
    let error = fact_check.error;
    let body_text = fact_check.text;
    let body_entities = fact_check.entities;

    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface)
            .rounded_corners(10.0)
            .padding_symmetric(10.0, 8.0)
            .test_tag(format!("fact-check-card-{message_id}")),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(4.0)),
        move || {
            let hdr = header.clone();
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpaceBetween)
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    Text(
                        hdr.clone(),
                        Modifier::empty(),
                        text_style(11.5, FontWeight::SEMI_BOLD, palette.accent_text),
                    );
                    if loading {
                        CircularProgressIndicator(
                            Modifier::empty().size_points(12.0, 12.0),
                            palette.accent,
                            1.8,
                        );
                    }
                },
            );

            if !body_text.is_empty() {
                RichEntityText(message_id, &body_text, &body_entities, palette, vm);
            } else if loading {
                Text(
                    "Loading fact-check…",
                    Modifier::empty(),
                    text_style(12.0, FontWeight::NORMAL, palette.text_secondary),
                );
            } else {
                Text(
                    "Fact-check details are available on demand.",
                    Modifier::empty(),
                    text_style(12.0, FontWeight::NORMAL, palette.text_secondary),
                );
            }

            if let Some(err) = error.clone() {
                Text(
                    err,
                    Modifier::empty().test_tag(format!("fact-check-error-{message_id}")),
                    text_style(11.5, FontWeight::MEDIUM, palette.danger_red),
                );
            }

            if can_refresh && !loading {
                let button_label = if error.is_some() {
                    "Retry fact-check".to_owned()
                } else {
                    "Refresh fact-check".to_owned()
                };
                PillButton(
                    button_label,
                    palette.accent_soft,
                    palette.accent_text,
                    Modifier::empty().test_tag(format!("fact-check-refresh-{message_id}")),
                    move || {
                        vm.get().on_refresh_fact_check(chat, message_id);
                    },
                );
            }
        },
    );
}
