//! Inspect a business bot's actual audience before confirming removal.
use crangram_client::{BusinessBot, BusinessBotsStatus as Status};
use cranpose::{
    prelude::{
        Column, ColumnSpec, LinearArrangement, Modifier, ScrollState, Text, composable, key,
        remember, rememberMutableStateOf,
    },
    text::FontWeight,
};
use cranpose_coroflow::{Handle, StateFlowCollect};

use crate::{
    presentation::SettingsViewModel,
    theme::{CrangramPalette, text_style},
    widgets::{PillButton, glass_modal_modifier},
};

#[composable]
pub(super) fn BusinessBotsPage(vm: Handle<SettingsViewModel>, palette: CrangramPalette) {
    let details = vm.get().account_details().collectAsStateWithLifecycle();
    let bots = details.read(|s| s.business_bots.clone());
    super::AccountPage(
        "Connected business bots",
        "business-bots-back",
        vm,
        palette,
        move || {
            let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);
            let page = bots.clone();
            Column(
                Modifier::empty()
                    .fill_max_width()
                    .weight(1.0)
                    .vertical_scroll(scroll, false)
                    .test_tag("business-bots-list"),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
                move || {
                    let status = match page.status {
                        Status::Unloaded | Status::Loading => "Loading connected bots…",
                        Status::Finding => "Checking business bot…",
                        Status::Unavailable => {
                            "Enter the username of a bot that supports business connections."
                        }
                        Status::Connecting if !page.entries.is_empty() => "Updating bot access…",
                        Status::Connecting => "Connecting business bot…",
                        Status::Disconnecting => "Disconnecting bot…",
                        Status::RefreshRequired => {
                            "Access could not be verified. Refresh the list before making changes."
                        }
                        Status::Ready if page.entries.is_empty() => "No business bots connected",
                        Status::Ready => {
                            "Connected bots can receive messages from the chats listed below."
                        }
                    };
                    Text(
                        status,
                        Modifier::empty(),
                        text_style(15.0, FontWeight::NORMAL, palette.text_primary),
                    );
                    if matches!(page.status, Status::Ready | Status::RefreshRequired) {
                        PillButton(
                            "Refresh".into(),
                            palette.surface,
                            palette.accent_text,
                            Modifier::empty().test_tag("business-bots-refresh"),
                            move || vm.get().on_open_business_bots(),
                        );
                    }
                    if matches!(page.status, Status::Ready | Status::Unavailable)
                        && page.entries.is_empty()
                    {
                        super::business_grant::Grant(vm, &page, palette);
                    }
                    if page.status == Status::Ready {
                        for bot in page.entries.iter() {
                            key((bot.id, page.revision), || {
                                BotCard(bot, page.revision, vm, palette);
                            });
                        }
                    }
                },
            );
        },
    );
}

#[composable]
fn BotCard(
    bot: &BusinessBot,
    revision: u64,
    vm: Handle<SettingsViewModel>,
    palette: CrangramPalette,
) {
    let editing = rememberMutableStateOf(|| false);
    let confirm = rememberMutableStateOf(|| false);
    if editing.get() {
        super::business_grant::EditGrant(
            vm,
            bot,
            palette,
            crate::widgets::Callback::new(move || editing.set(false)),
        );
        return;
    }
    let row = bot.clone();
    Column(
        glass_modal_modifier(Modifier::empty().fill_max_width(), 18.0, palette).padding(12.0),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            let id = row.id;
            Text(
                row.name.clone(),
                Modifier::empty(),
                text_style(18.0, FontWeight::BOLD, palette.text_primary),
            );
            Text(
                row.audience.clone(),
                Modifier::empty(),
                text_style(15.0, FontWeight::NORMAL, palette.text_primary),
            );
            Text(
                if row.permissions.is_empty() {
                    "No additional permissions"
                } else {
                    "Permissions"
                },
                Modifier::empty(),
                text_style(15.0, FontWeight::MEDIUM, palette.accent_text),
            );
            for &permission in &row.permissions {
                Text(
                    permission,
                    Modifier::empty(),
                    text_style(15.0, FontWeight::NORMAL, palette.text_primary),
                );
            }
            if !row.can_disconnect {
                Text(
                    "Bot details unavailable. Refresh to try again.",
                    Modifier::empty(),
                    text_style(15.0, FontWeight::NORMAL, palette.text_secondary),
                );
            } else if confirm.get() {
                Text(
                    format!("Disconnect {} from all chats?", row.name),
                    Modifier::empty(),
                    text_style(15.0, FontWeight::MEDIUM, palette.text_primary),
                );
                PillButton(
                    "Confirm disconnect".into(),
                    palette.danger_soft,
                    palette.danger_red,
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag("business-bot-confirm"),
                    move || {
                        confirm.set(false);
                        vm.get().on_disconnect_business_bot(id, revision);
                    },
                );
                PillButton(
                    "Cancel".into(),
                    palette.surface,
                    palette.text_primary,
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag("business-bot-cancel"),
                    move || confirm.set(false),
                );
            } else {
                PillButton(
                    "Edit access".into(),
                    palette.surface,
                    palette.accent_text,
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag(format!("business-bot-edit-{id}")),
                    move || editing.set(true),
                );
                PillButton(
                    "Disconnect".into(),
                    palette.danger_soft,
                    palette.danger_red,
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag(format!("business-bot-disconnect-{id}")),
                    move || confirm.set(true),
                );
            }
        },
    );
}
