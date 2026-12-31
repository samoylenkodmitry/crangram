//! Account shortcuts with a review step before any delivery to a private chat.
mod owner;

use crangram_client::{
    ChatId, QuickReplyAction as Action, QuickReplyStatus as Status, ReplyReview,
};
use cranpose::{
    prelude::{
        Column, ColumnSpec, LaunchedEffect, LinearArrangement, Modifier, Point, ScrollState, Text,
        TextFieldState, composable, key, remember,
    },
    text::FontWeight,
};
use cranpose_coroflow::{Handle, StateFlowCollect, viewModel};

use crate::{
    presentation::{ChatViewModel, QuickRepliesViewModel},
    theme::{CrangramPalette, text_style},
    widgets::{
        Callback, InputFieldSpec, PillButton, PillButtonEnabled, StyledTextField,
        glass_modal_modifier,
    },
};

#[composable]
pub(crate) fn QuickRepliesSheet(
    chat: ChatId,
    parent: Handle<ChatViewModel>,
    palette: CrangramPalette,
    close: Callback,
) {
    crate::list_actions::ActionDialog(close.clone(), move |place| {
        let close = close.clone();
        let vm = viewModel(("quick-replies", chat), move |scope| {
            parent.get().quick_replies(scope, chat)
        });
        Column(
            glass_modal_modifier(
                place.width_in(280.0, 480.0).test_tag("quick-replies-sheet"),
                22.0,
                palette,
            )
            .clickable(|_: Point| {})
            .padding(16.0),
            ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
            move || {
                Text(
                    "Quick replies",
                    Modifier::empty(),
                    text_style(18.0, FontWeight::BOLD, palette.text_primary),
                );
                QuickRepliesPanel(vm, palette);
                let dismiss = close.clone();
                PillButton(
                    "Close".into(),
                    palette.surface,
                    palette.accent_text,
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag("quick-replies-close"),
                    move || dismiss.call(),
                );
            },
        );
    });
}

#[composable]
pub(crate) fn QuickRepliesPanel(vm: Handle<QuickRepliesViewModel>, palette: CrangramPalette) {
    let details = vm.get().state().collectAsStateWithLifecycle();
    let state = details.read(|profile| profile.quick_replies.clone());
    let name = remember(|| TextFieldState::new("")).with(|field| *field);
    let body = remember(|| TextFieldState::new("")).with(|field| *field);
    let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);
    LaunchedEffect((), async move |_| vm.get().on_action(Action::Load));
    if state.status == Status::Saved {
        LaunchedEffect((), async move |_| {
            body.set_text("");
            name.set_text("");
        });
    }
    Column(
        Modifier::empty()
            .fill_max_width()
            .weight(1.0)
            .vertical_scroll(scroll, false)
            .test_tag("quick-replies-list"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
        move || {
            let hint = match &state.status {
                Status::Loading | Status::Unloaded => "Loading shortcuts…",
                Status::Ready if state.entries.is_empty() => {
                    "Create a shortcut for messages you reuse."
                }
                Status::Ready => "Choose a shortcut to review its messages.",
                Status::Compose(_) => "Saving adds one message to this shortcut.",
                Status::Review(_) => "Review each message below.",
                Status::Saving => "Saving shortcut…",
                Status::Saved => "Shortcut saved.",
                Status::Sending => "Sending quick reply…",
                Status::Sent => "Quick reply sent.",
                Status::Unavailable => "Check the shortcut name or your account limits.",
                Status::SubscriptionRequired => "Telegram requires a business subscription.",
                Status::RefreshRequired => {
                    "Check the latest messages and refresh before trying again."
                }
            };
            Text(
                hint,
                Modifier::empty(),
                text_style(14.0, FontWeight::NORMAL, palette.text_secondary),
            );
            match &state.status {
                Status::Ready | Status::Saved => {
                    StyledTextField(
                        name,
                        InputFieldSpec::single_line("Find or create a shortcut"),
                        Modifier::empty()
                            .fill_max_width()
                            .test_tag("quick-reply-name"),
                        palette,
                    );
                    let query = name.text().trim().trim_start_matches('/').to_lowercase();
                    let exists = state
                        .entries
                        .iter()
                        .any(|item| item.name.to_lowercase() == query);
                    if !query.is_empty() && !exists {
                        PillButton(
                            "New shortcut".into(),
                            palette.accent,
                            palette.text_on_accent,
                            Modifier::empty()
                                .fill_max_width()
                                .test_tag("quick-reply-new"),
                            move || vm.get().on_action(Action::Prepare(name.text())),
                        );
                    }
                    for item in state
                        .entries
                        .iter()
                        .filter(|item| item.name.to_lowercase().starts_with(&query))
                    {
                        let id = item.id;
                        let count = item.count;
                        let unit = if count == 1 { "message" } else { "messages" };
                        key(id, || {
                            PillButton(
                                format!("/{} · {count} {unit}", item.name),
                                palette.surface,
                                palette.accent_text,
                                Modifier::empty()
                                    .fill_max_width()
                                    .test_tag(format!("quick-reply-{}", id.0)),
                                move || vm.get().on_action(Action::Inspect(id)),
                            );
                        });
                    }
                }
                Status::Review(review) => {
                    Review(vm, review, palette);
                    if vm.get().destination().is_none() {
                        key(review.shortcut.id, || {
                            owner::OwnerActions(vm, review, &state.entries, palette);
                        });
                    }
                }
                Status::Compose(checked) => {
                    Text(
                        format!("/{checked}"),
                        Modifier::empty(),
                        text_style(16.0, FontWeight::BOLD, palette.text_primary),
                    );
                    StyledTextField(
                        body,
                        InputFieldSpec::multiline("Message", 5),
                        Modifier::empty()
                            .fill_max_width()
                            .test_tag("quick-reply-text"),
                        palette,
                    );
                    let checked = checked.clone();
                    PillButtonEnabled(
                        "Save message".into(),
                        palette.accent,
                        palette.text_on_accent,
                        !body.text().trim().is_empty(),
                        Modifier::empty()
                            .fill_max_width()
                            .test_tag("quick-reply-save"),
                        move || {
                            vm.get().on_action(Action::Save {
                                name: checked.clone(),
                                body: body.text(),
                            });
                        },
                    );
                }
                _ => {}
            }
            if !matches!(
                state.status,
                Status::Loading | Status::Saving | Status::Sending | Status::Unloaded
            ) {
                let label = if matches!(
                    state.status,
                    Status::Review(_) | Status::Compose(_) | Status::Sent
                ) {
                    "All shortcuts"
                } else {
                    "Refresh"
                };
                PillButton(
                    label.into(),
                    palette.surface,
                    palette.accent_text,
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag("quick-replies-refresh"),
                    move || {
                        name.set_text("");
                        vm.get().on_action(Action::Load);
                    },
                );
            }
        },
    );
}

#[composable]
fn Review(vm: Handle<QuickRepliesViewModel>, review: &ReplyReview, palette: CrangramPalette) {
    let name = review.shortcut.name.clone();
    Text(
        format!("/{name}"),
        Modifier::empty(),
        text_style(16.0, FontWeight::BOLD, palette.text_primary),
    );
    for part in review.parts.iter() {
        key(part.id, || {
            let label = match &part.media {
                Some(media) if !part.text.is_empty() => format!("{media}\n{}", part.text),
                Some(media) => media.clone(),
                None => part.text.clone(),
            };
            Text(
                label,
                glass_modal_modifier(Modifier::empty().fill_max_width(), 14.0, palette)
                    .padding(10.0),
                text_style(15.0, FontWeight::NORMAL, palette.text_primary),
            );
        });
    }
    if let Some(chat) = vm.get().destination() {
        let review = review.clone();
        let count = review.parts.len();
        let label = if count == 1 {
            "Send message".into()
        } else {
            format!("Send {count} messages")
        };
        PillButton(
            label,
            palette.accent,
            palette.text_on_accent,
            Modifier::empty()
                .fill_max_width()
                .test_tag("quick-reply-send"),
            move || {
                vm.get().on_action(Action::Send {
                    chat,
                    review: review.clone(),
                });
            },
        );
    }
    PillButton(
        "Add message".into(),
        palette.surface,
        palette.accent_text,
        Modifier::empty()
            .fill_max_width()
            .test_tag("quick-reply-add"),
        move || vm.get().on_action(Action::Prepare(name.clone())),
    );
}
