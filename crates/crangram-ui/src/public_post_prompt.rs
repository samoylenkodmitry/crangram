//! Ask before using a daily search slot. No payment action is available.
use crangram_client::{PublicPostPrompt, SearchPhase};
use cranpose::{
    prelude::{Column, ColumnSpec, LinearArrangement, Modifier, Text, composable},
    text::FontWeight,
};
use cranpose_coroflow::Handle;

use crate::{
    presentation::DialogListViewModel,
    schedule_picker::delivery_label,
    theme::{CrangramPalette, text_style},
    widgets::PillButton,
};

#[composable]
pub(crate) fn PublicPostPromptView(
    prompt: Option<PublicPostPrompt>,
    phase: SearchPhase,
    palette: CrangramPalette,
    vm: Handle<DialogListViewModel>,
) {
    let Some(prompt) = prompt else {
        let label = match phase {
            SearchPhase::Loading => "Searching public posts…",
            SearchPhase::Ready => "No public posts found",
            SearchPhase::Offline => "Connect to search public posts",
            SearchPhase::Failed => "Public post search failed",
        };
        Text(
            label,
            Modifier::empty(),
            text_style(16.0, FontWeight::MEDIUM, palette.text_primary),
        );
        return;
    };
    Column(
        crate::glass::row(Modifier::empty().fill_max_width(), 20.0, palette.surface).padding(16.0),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(12.0)),
        move || {
            let label = match prompt {
                PublicPostPrompt::UseSlot { remaining, total } => format!(
                    "You have {remaining} of {total} free searches left today. This search uses one."
                ),
                PublicPostPrompt::Limit { wait_till } => wait_till.map_or_else(
                    || "No free searches remain today.".to_owned(),
                    |time| format!("Free searches resume at {}.", delivery_label(time)),
                ),
                PublicPostPrompt::PremiumRequired => {
                    "Telegram requires Premium for this search.".to_owned()
                }
            };
            Text(
                label,
                Modifier::empty().test_tag("public-post-prompt"),
                text_style(16.0, FontWeight::MEDIUM, palette.text_primary),
            );
            match prompt {
                PublicPostPrompt::UseSlot { .. } => PillButton(
                    "Use one free search".into(),
                    palette.accent,
                    palette.text_on_accent,
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag("use-free-search"),
                    move || vm.get().on_confirm_public_search(),
                ),
                PublicPostPrompt::Limit { .. } => PillButton(
                    "Check again".into(),
                    palette.surface,
                    palette.accent_text,
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag("check-search-limit"),
                    move || vm.get().on_retry_search(),
                ),
                PublicPostPrompt::PremiumRequired => {}
            }
        },
    );
}
