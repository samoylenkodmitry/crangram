//! Business bot controls for one private chat.
use crangram_client::{BotChatAccess, BotChatAction as Action, BotChatStatus as Status, ChatId};
use cranpose::{
    prelude::{
        Column, ColumnSpec, LinearArrangement, Modifier, Text, composable, key,
        rememberMutableStateOf,
    },
    text::FontWeight,
};
use cranpose_coroflow::{Handle, viewModel};

use crate::{
    data::AppServices,
    presentation::ExtendedProfileViewModel,
    theme::{CrangramPalette, text_style},
    widgets::{PillButton, glass_modal_modifier},
};

#[composable]
pub(super) fn BotChatCard(
    chat: ChatId,
    access: &BotChatAccess,
    services: Handle<AppServices>,
    palette: CrangramPalette,
) {
    let vm = viewModel(chat, move |scope| {
        ExtendedProfileViewModel::new(scope, services.get().as_ref())
    });
    let revision = access.revision;
    let status = access.status;
    let review = key((chat, revision, status), || {
        rememberMutableStateOf(|| None::<Action>)
    });
    let heading = format!("Business bot · {}", access.name);
    let hint = match status {
        Status::Changing => "Updating access…",
        Status::RefreshRequired => "Telegram did not confirm the change. Refresh to check access.",
        Status::Paused => "Bot access is paused in this chat.",
        Status::Active if access.can_reply => {
            "This bot can receive messages and reply in this chat."
        }
        Status::Active => "This bot can receive messages in this chat.",
    };
    Column(
        glass_modal_modifier(
            Modifier::empty()
                .fill_max_width()
                .test_tag("bot-chat-access"),
            18.0,
            palette,
        )
        .padding(12.0),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            Text(
                heading.clone(),
                Modifier::empty(),
                text_style(16.0, FontWeight::BOLD, palette.text_primary),
            );
            Text(
                hint,
                Modifier::empty(),
                text_style(14.0, FontWeight::NORMAL, palette.text_primary),
            );
            let button = |tag: &'static str| Modifier::empty().fill_max_width().test_tag(tag);
            if status == Status::RefreshRequired {
                PillButton(
                    "Refresh".into(),
                    palette.surface,
                    palette.accent_text,
                    button("bot-chat-refresh"),
                    move || vm.get().on_refresh_chat(chat),
                );
            } else if let Some(action) = review.get() {
                let (message, label, color) = match action {
                    Action::Exclude => (
                        "The bot will lose access to this chat. You must reconnect the bot to restore access.",
                        "Confirm exclusion",
                        palette.danger_red,
                    ),
                    Action::Resume => (
                        "The bot will receive new messages from this chat again.",
                        "Confirm resume",
                        palette.accent_text,
                    ),
                    Action::Pause => return,
                };
                Text(
                    message,
                    Modifier::empty(),
                    text_style(14.0, FontWeight::NORMAL, palette.text_primary),
                );
                PillButton(
                    label.into(),
                    palette.surface,
                    color,
                    button("bot-chat-confirm"),
                    move || {
                        review.set(None);
                        vm.get().on_bot_chat(chat, revision, action);
                    },
                );
                PillButton(
                    "Cancel".into(),
                    palette.surface,
                    palette.text_primary,
                    button("bot-chat-cancel"),
                    move || review.set(None),
                );
            } else if matches!(status, Status::Active | Status::Paused) {
                if status == Status::Active {
                    PillButton(
                        "Pause bot".into(),
                        palette.surface,
                        palette.accent_text,
                        button("bot-chat-pause"),
                        move || vm.get().on_bot_chat(chat, revision, Action::Pause),
                    );
                } else {
                    PillButton(
                        "Resume bot".into(),
                        palette.surface,
                        palette.accent_text,
                        button("bot-chat-resume"),
                        move || review.set(Some(Action::Resume)),
                    );
                }
                PillButton(
                    "Exclude this chat".into(),
                    palette.surface,
                    palette.danger_red,
                    button("bot-chat-exclude"),
                    move || review.set(Some(Action::Exclude)),
                );
            }
        },
    );
}
