//! Explicit review of Star payments and leaderboard visibility.
use std::{num::NonZeroU32, sync::Arc};

use crangram_client::{
    ChatId, StarAction, StarContribution, StarOptions, StarReview, StarSender, StarStep,
};
use cranpose::{
    DisposableEffect, MutableState,
    prelude::{
        Alignment, Column, ColumnSpec, ImeAction, KeyboardOptions, KeyboardType, LinearArrangement,
        Modifier, ScrollState, Text, TextFieldState, composable, key, mutableStateOf, remember,
    },
    text::FontWeight,
    widgets::DialogSpec,
};
use cranpose_coroflow::{Handle, StateFlowCollect};

use crate::{
    checkout::Detail,
    presentation::{ChatViewModel, UNDO_WINDOW},
    theme::{CrangramPalette, text_style},
    widgets::{
        InputFieldSpec, PillButton, PillButtonEnabled, StyledTextField, glass_modal_modifier,
    },
};

type Chat = Handle<ChatViewModel>;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Decision {
    Send(StarContribution),
    Change(StarSender),
}

#[derive(Clone, Copy, PartialEq)]
struct Editor {
    sender: MutableState<Option<StarSender>>,
    amount: TextFieldState,
    decision: MutableState<Option<Decision>>,
}

#[composable]
pub(crate) fn ReviewSlot(chat: ChatId, vm: Chat, palette: CrangramPalette) {
    let state = vm.get().reactions().collectAsStateWithLifecycle().get();
    let Some(review) = state.stars.review.filter(|r| r.chat == chat) else {
        return;
    };
    let id = review.id;
    key(id, move || {
        DisposableEffect(id, move |scope| {
            scope.on_dispose(move || vm.get().star_approval.undo(id))
        });
        let pending = vm
            .get()
            .star_approval
            .pending()
            .collectAsStateWithLifecycle()
            .get()
            .order
            .filter(|p| p.review == id);
        let review = Arc::clone(&review);
        crate::glass::GlassDialog(
            DialogSpec::default().with_alignment(Alignment::CENTER),
            move |_| vm.get().star_approval.act(StarAction::Close(id)),
            move || {
                let review = Arc::clone(&review);
                let scroll = remember(|| ScrollState::new(0.)).with(|s| *s);
                Column(
                    glass_modal_modifier(
                        Modifier::empty()
                            .width_in(0., 420.)
                            .fill_max_width()
                            .test_tag("star-reaction-dialog"),
                        22.,
                        palette,
                    )
                    .vertical_scroll(scroll, false)
                    .padding(16.),
                    ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.)),
                    move || {
                        Text(
                            "Star reaction",
                            Modifier::empty(),
                            text_style(19., FontWeight::BOLD, palette.text_primary),
                        );
                        Detail(format!("{} · {}", review.title, review.preview), palette);
                        match &review.step {
                            StarStep::Loading => Detail("Loading Star options…".into(), palette),
                            StarStep::Submitting => Detail("Waiting for Telegram…".into(), palette),
                            StarStep::Result(text) => Detail(text.clone(), palette),
                            StarStep::Choose(options) => {
                                let editor = remember(|| Editor {
                                    sender: mutableStateOf(options.preferred),
                                    amount: TextFieldState::new(""),
                                    decision: mutableStateOf(None),
                                })
                                .with(|e| *e);
                                if let Some(order) = pending {
                                    Detail(
                                        format!(
                                            "Sending {} Stars as {}",
                                            order.amount,
                                            identity(order.sender, options)
                                        ),
                                        palette,
                                    );
                                    PillButton(
                                        "Undo".into(),
                                        palette.accent,
                                        palette.text_on_accent,
                                        Modifier::empty()
                                            .fill_max_width()
                                            .test_tag("star-reaction-undo"),
                                        move || vm.get().star_approval.undo(id),
                                    );
                                } else {
                                    Choose(&review, options, editor, vm, palette);
                                }
                            }
                        }
                        PillButton(
                            if pending.is_some() {
                                "Cancel and close"
                            } else {
                                "Close"
                            }
                            .into(),
                            palette.surface_elevated,
                            palette.accent_text,
                            Modifier::empty().test_tag("star-reaction-close"),
                            move || vm.get().star_approval.act(StarAction::Close(id)),
                        );
                    },
                );
            },
        );
    });
}

fn identity(sender: StarSender, options: &StarOptions) -> String {
    match sender {
        StarSender::Anonymous => "Anonymous".into(),
        StarSender::Account => "My account".into(),
        StarSender::Channel(id) => options
            .channels
            .iter()
            .find(|c| c.id == id)
            .map_or_else(String::new, |c| format!("{} · Channel", c.title)),
    }
}

#[composable]
fn Choose(
    review: &StarReview,
    options: &StarOptions,
    editor: Editor,
    vm: Chat,
    palette: CrangramPalette,
) {
    if let Some(decision) = editor.decision.get() {
        Confirm(review.id, options, editor, decision, vm, palette);
        return;
    }
    if let Some(mine) = options.mine {
        Detail(format!("You have sent {mine} Stars to this post."), palette);
    }
    if options.remaining() > 0 {
        Detail(
            format!("Choose up to {} Stars", options.remaining()),
            palette,
        );
        StyledTextField(
            editor.amount,
            InputFieldSpec::single_line("Number of Stars").with_keyboard(KeyboardOptions {
                keyboard_type: KeyboardType::Number,
                ime_action: ImeAction::Done,
                auto_correct: false,
                ..KeyboardOptions::default()
            }),
            Modifier::empty()
                .fill_max_width()
                .test_tag("star-reaction-amount"),
            palette,
        );
    } else {
        Detail("You reached this post’s Star limit.".into(), palette);
    }
    Detail("Show on the leaderboard as".into(), palette);
    let sender = editor.sender.get();
    let identities = [StarSender::Anonymous, StarSender::Account]
        .into_iter()
        .chain(options.channels.iter().map(|c| StarSender::Channel(c.id)));
    for who in identities {
        let selected = sender == Some(who);
        let tag = match who {
            StarSender::Anonymous => "anonymous".to_owned(),
            StarSender::Account => "account".to_owned(),
            StarSender::Channel(id) => format!("channel-{id}"),
        };
        let label = identity(who, options);
        PillButton(
            if selected {
                format!("✓ {label}")
            } else {
                label
            },
            if selected {
                palette.accent
            } else {
                palette.surface_elevated
            },
            if selected {
                palette.text_on_accent
            } else {
                palette.text_primary
            },
            Modifier::empty().test_tag(format!("star-sender-{tag}")),
            move || editor.sender.set(Some(who)),
        );
    }
    if options.remaining() > 0 {
        let amount = editor
            .amount
            .with_text(|text| text.trim().parse::<NonZeroU32>().ok())
            .filter(|n| n.get() <= options.remaining());
        let order = amount.zip(sender).map(|(amount, sender)| StarContribution {
            review: review.id,
            amount,
            sender,
        });
        PillButtonEnabled(
            "Review payment".into(),
            palette.accent,
            palette.text_on_accent,
            order.is_some(),
            Modifier::empty()
                .fill_max_width()
                .test_tag("star-reaction-review"),
            move || {
                if let Some(order) = order {
                    editor.decision.set(Some(Decision::Send(order)));
                }
            },
        );
    }
    if options.contributed {
        PillButtonEnabled(
            "Change visibility only".into(),
            palette.surface_elevated,
            palette.accent_text,
            sender.is_some(),
            Modifier::empty().test_tag("star-visibility-review"),
            move || editor.decision.set(sender.map(Decision::Change)),
        );
    }
}

#[composable]
fn Confirm(
    id: u64,
    options: &StarOptions,
    editor: Editor,
    decision: Decision,
    vm: Chat,
    palette: CrangramPalette,
) {
    let (sender, button) = match decision {
        Decision::Send(order) => {
            Detail(
                format!(
                    "This payment sends {} Stars to the channel. You have {} seconds to undo.",
                    order.amount,
                    UNDO_WINDOW.as_secs()
                ),
                palette,
            );
            (order.sender, format!("Send {} Stars", order.amount))
        }
        Decision::Change(sender) => {
            Detail(
                "This changes the visibility of your existing reaction without sending more Stars."
                    .into(),
                palette,
            );
            (sender, "Save visibility".into())
        }
    };
    Detail(
        format!("Leaderboard identity · {}", identity(sender, options)),
        palette,
    );
    Detail(
        "Telegram also saves this choice for future Star reactions.".into(),
        palette,
    );
    PillButton(
        button,
        palette.accent,
        palette.text_on_accent,
        Modifier::empty()
            .fill_max_width()
            .test_tag("star-reaction-confirm"),
        move || match decision {
            Decision::Send(order) => {
                editor.decision.set(None);
                vm.get().star_approval.approve(order);
            }
            Decision::Change(sender) => vm
                .get()
                .star_approval
                .act(StarAction::Visibility(id, sender)),
        },
    );
    PillButton(
        "Edit".into(),
        palette.surface_elevated,
        palette.accent_text,
        Modifier::empty().test_tag("star-reaction-edit"),
        move || editor.decision.set(None),
    );
}
