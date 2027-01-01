//! The sender reviews a fixed batch. New shares wait for a separate decision.
use std::{cell::Cell, collections::VecDeque};

use coroflow::{Job, MainScope, MutableStateFlow, StateFlow};
use crangram_client::{
    AccountKey, AttachmentOptions, ChatId, ClientCommand, DialogSummary,
    client::{DispatchFeedback, DraftTarget},
};

use super::AttachmentTarget;
use crate::data::{IncomingFile, SharedItem, TelegramRepository};

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Destination {
    pub(crate) chat: ChatId,
    pub(crate) title: String,
    owner: Option<AccountKey>,
    remaining: usize,
}

#[derive(Clone, Default, PartialEq, Eq)]
pub(crate) struct ShareReview {
    items: VecDeque<SharedItem>,
    pub(crate) destination: Option<Destination>,
    pub(crate) error: Option<&'static str>,
    pub(crate) sending: bool,
}

impl ShareReview {
    pub(crate) fn items(&self) -> impl ExactSizeIterator<Item = &SharedItem> {
        self.items.iter().take(
            self.destination
                .as_ref()
                .map_or(self.items.len(), |d| d.remaining),
        )
    }
}

pub(crate) struct IncomingShareViewModel {
    scope: MainScope,
    telegram: TelegramRepository,
    review: MutableStateFlow<ShareReview>,
    transfer: Cell<Option<Job>>,
}

impl IncomingShareViewModel {
    pub(crate) fn new(scope: MainScope, telegram: TelegramRepository) -> Self {
        Self {
            scope,
            telegram,
            review: MutableStateFlow::new(ShareReview::default()),
            transfer: Cell::new(None),
        }
    }

    pub(crate) fn state(&self) -> StateFlow<ShareReview> {
        self.review.as_state_flow()
    }

    pub(crate) fn on_item(&self, item: SharedItem) {
        let mut review = self.review.value();
        review.items.push_back(item);
        self.review.set(review);
    }

    pub(crate) fn on_select(&self, chat: ChatId) {
        let mut review = self.review.value();
        if review.destination.is_some() || review.items.is_empty() {
            return;
        }
        let dialogs = self.telegram.dialogs().value();
        let Some(dialog) = dialogs.find_dialog(chat).filter(|d| available(d)) else {
            return;
        };
        review.destination = Some(Destination {
            chat,
            title: recipient_label(dialog),
            owner: self.telegram.accounts().value().active_account,
            remaining: review.items.len(),
        });
        self.review.set(review);
    }

    pub(crate) fn on_change(&self) {
        let mut review = self.review.value();
        if !review.sending {
            review.destination = None;
            review.error = None;
            self.review.set(review);
        }
    }

    pub(crate) fn on_cancel(&self) {
        if let Some(job) = self.transfer.take() {
            job.cancel();
        }
        let mut review = self.review.value();
        let count = review.items().len();
        review.items.drain(..count);
        review.sending = false;
        review.error = None;
        review.destination = None;
        self.review.set(review);
    }

    pub(crate) fn on_remove_failed(&self) {
        let mut review = self.review.value();
        if review.error.take().is_some()
            && let Some(target) = &mut review.destination
        {
            review.items.pop_front();
            target.remaining -= 1;
            if target.remaining == 0 {
                review.destination = None;
            }
            self.review.set(review);
        }
    }

    pub(crate) fn on_confirm(&self) {
        let mut review = self.review.value();
        if review.sending || review.destination.is_none() {
            return;
        }
        review.sending = true;
        review.error = None;
        self.review.set(review);
        let state = self.review.clone();
        let telegram = self.telegram.clone();
        let job = self.scope.launch(async move {
            while let Some(target) = state.value().destination {
                let Some(item) = state.value().items.pop_front() else {
                    return;
                };
                let prepared = prepare(target.chat, item).await;
                let mut current = state.value();
                if !current.sending || current.destination.as_ref() != Some(&target) {
                    return;
                }
                if let Err(reason) = prepared.and_then(|cmd| deliver(&telegram, &target, cmd)) {
                    current.error = Some(reason);
                    current.sending = false;
                    state.set(current);
                    return;
                }
                // Remove only accepted items. A retry must never duplicate the first file.
                current.items.pop_front();
                if target.remaining == 1 {
                    current.destination = None;
                    current.sending = false;
                    state.set(current);
                    telegram.dispatch(ClientCommand::OpenChat(Some(target.chat)));
                    return;
                }
                current.destination = Some(Destination {
                    remaining: target.remaining - 1,
                    ..target
                });
                state.set(current);
            }
        });
        self.transfer.set(Some(job));
    }
}

fn recipient_label(dialog: &DialogSummary) -> String {
    if dialog.id.is_secret() {
        return format!("{} (Secret Chat)", dialog.title);
    }
    match dialog.username.as_deref().filter(|name| !name.is_empty()) {
        Some(name) => format!("{} (@{})", dialog.title, name.trim_start_matches('@')),
        None => dialog.title.clone(),
    }
}

pub(crate) fn available(dialog: &DialogSummary) -> bool {
    dialog.can_post && !dialog.pending_secret_request
}

async fn prepare(chat: ChatId, item: SharedItem) -> Result<ClientCommand, &'static str> {
    Ok(match item {
        SharedItem::Text(text) => ClientCommand::SendSharedText {
            chat,
            text: text.to_string(),
        },
        SharedItem::File(item) => {
            let file = IncomingFile::read(&item).await?;
            AttachmentTarget::Chat(DraftTarget {
                chat,
                topic_id: None,
            })
            .send(
                AttachmentOptions::default(),
                file.name,
                file.mime,
                file.bytes,
            )
        }
    })
}

fn deliver(
    telegram: &TelegramRepository,
    destination: &Destination,
    command: ClientCommand,
) -> Result<(), &'static str> {
    if telegram.accounts().value().active_account != destination.owner {
        return Err("The account changed. Select a recipient again.");
    }
    let dialogs = telegram.dialogs().value();
    let Some(dialog) = dialogs
        .find_dialog(destination.chat)
        .filter(|d| available(d))
    else {
        return Err("This chat no longer accepts messages. Choose another chat.");
    };
    if recipient_label(dialog) != destination.title {
        return Err("The chat name changed. Select the recipient again.");
    }
    match telegram.dispatch_with_feedback(command) {
        DispatchFeedback::Handled => Ok(()),
        DispatchFeedback::KeepDraft => {
            Err("CranGram could not queue this item. Check the chat and try again.")
        }
    }
}
