//! Pending consent belongs to one visible conversation. Only expiry dispatches the payment.
use std::time::Duration;

use coroflow::{FlowExt, MainScope, MutableStateFlow, StateFlow};
use crangram_client::{ClientCommand, StarAction, StarContribution, StarStep};

use crate::data::TelegramRepository;

// Telegram Android StarsController.REACTIONS_TIMEOUT is the user-visible undo interval.
pub(crate) const UNDO_WINDOW: Duration = Duration::from_secs(5);

// A repeat confirmation after Undo must start a fresh timer even when a collector
// never observes the intermediate cancellation.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Approval {
    generation: u64,
    pub(crate) order: Option<StarContribution>,
}

pub(crate) struct StarApproval {
    pending: MutableStateFlow<Approval>,
    telegram: TelegramRepository,
}

impl StarApproval {
    pub(crate) fn new(scope: &MainScope, telegram: TelegramRepository) -> Self {
        let pending = MutableStateFlow::new(Approval::default());
        let events = pending.as_state_flow();
        let active = pending.clone();
        let client = telegram.clone();
        scope.launch(async move {
            events
                .collect_latest(async move |choice| {
                    let Some(approved) = choice.order else { return };
                    coroflow::delay(UNDO_WINDOW).await;
                    if active.value() != choice {
                        return;
                    }
                    let current = client.reactions().value().stars.review;
                    if current.as_deref().is_some_and(|r| {
                        r.id == approved.review
                            && client.active_chat().value() == Some(r.chat)
                            && matches!(r.step, StarStep::Choose(_))
                    }) {
                        client.dispatch(ClientCommand::StarReaction(StarAction::Send(approved)));
                    }
                    active.set(Approval {
                        order: None,
                        ..choice
                    });
                })
                .await;
        });
        Self { pending, telegram }
    }

    pub(crate) fn pending(&self) -> StateFlow<Approval> {
        self.pending.as_state_flow()
    }

    pub(crate) fn approve(&self, choice: StarContribution) {
        let pending = self.pending.value();
        let Some(review) = self.telegram.reactions().value().stars.review else {
            return;
        };
        let StarStep::Choose(options) = &review.step else {
            return;
        };
        if pending.order.is_none()
            && review.id == choice.review
            && self.telegram.active_chat().value() == Some(review.chat)
            && options.allows(choice.sender)
            && choice.amount.get() <= options.remaining()
        {
            self.pending.set(Approval {
                generation: pending.generation.wrapping_add(1),
                order: Some(choice),
            });
        }
    }

    pub(crate) fn undo(&self, review: u64) {
        let pending = self.pending.value();
        if pending.order.is_some_and(|choice| choice.review == review) {
            self.pending.set(Approval {
                order: None,
                ..pending
            });
        }
    }

    pub(crate) fn act(&self, action: StarAction) {
        if let StarAction::Close(id) = action {
            self.undo(id);
        }
        self.telegram.dispatch(ClientCommand::StarReaction(action));
    }
}
