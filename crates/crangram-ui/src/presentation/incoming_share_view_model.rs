//! The sender reviews a fixed batch. New shares wait for a separate decision.
use std::{cell::Cell, collections::VecDeque};

use coroflow::{Job, MainScope, MutableStateFlow, StateFlow};
use crangram_client::{
    AccountKey, AccountProfile, AttachmentOptions, ChatId, ClientCommand, DialogSummary,
    client::{DispatchFeedback, DraftTarget},
};

use super::AttachmentTarget;
use crate::data::{IncomingFile, SharedItem, TelegramRepository};

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Destination {
    pub(crate) chat: ChatId,
    pub(crate) title: String,
    owner: Option<AccountKey>,
    saved: bool,
}

#[derive(Clone, Default, PartialEq, Eq)]
pub(crate) struct ShareReview {
    items: VecDeque<SharedItem>,
    // The first selection freezes this batch even if the sender goes back to search.
    waiting: Option<VecDeque<SharedItem>>,
    editing: Option<usize>,
    pub(crate) destination: Option<Destination>,
    pub(crate) error: Option<&'static str>,
    pub(crate) sending: bool,
}

impl ShareReview {
    pub(crate) fn items(&self) -> impl ExactSizeIterator<Item = &SharedItem> {
        self.items.iter()
    }

    pub(crate) fn editing_text(&self) -> Option<&str> {
        match self.items.get(self.editing?)? {
            SharedItem::Text(text) => Some(text),
            SharedItem::File(_) => None,
        }
    }

    fn can_edit(&self) -> bool {
        !self.sending && self.destination.is_some() && self.editing.is_none()
    }

    pub(crate) fn changing_recipient(&self) -> bool {
        self.waiting.is_some() && self.destination.is_none()
    }

    pub(crate) fn waiting_count(&self) -> usize {
        self.waiting.as_ref().map_or(0, VecDeque::len)
    }

    fn advance(&mut self) {
        self.items = self.waiting.take().unwrap_or_default();
        self.editing = None;
        self.sending = false;
        self.error = None;
        self.destination = None;
    }

    fn remove(&mut self, index: usize) {
        self.items.remove(index);
        if index == 0 {
            self.error = None;
        }
        if self.items.is_empty() {
            self.advance();
        }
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
        if let Some(waiting) = &mut review.waiting {
            waiting.push_back(item);
        } else {
            review.items.push_back(item);
        }
        self.review.set(review);
    }

    pub(crate) fn on_select(&self, chat: ChatId) {
        let mut review = self.review.value();
        if review.destination.is_some() || review.items.is_empty() {
            return;
        }
        let owner = self.telegram.accounts().value().active_account;
        let saved = saved_chat(owner, self.telegram.profile().value().as_ref()) == Some(chat);
        let title = if saved {
            DialogSummary::SAVED.into()
        } else {
            let dialogs = self.telegram.dialogs().value();
            let Some(dialog) = dialogs.find_dialog(chat).filter(|d| available(d)) else {
                return;
            };
            recipient_label(dialog)
        };
        review.waiting.get_or_insert_with(VecDeque::new);
        review.destination = Some(Destination {
            chat,
            title,
            owner,
            saved,
        });
        self.review.set(review);
    }

    pub(crate) fn on_change(&self) {
        let mut review = self.review.value();
        if review.can_edit() {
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
        review.advance();
        self.review.set(review);
    }

    pub(crate) fn on_remove(&self, index: usize) {
        let mut review = self.review.value();
        if review.can_edit() && index < review.items.len() {
            review.remove(index);
            self.review.set(review);
        }
    }

    pub(crate) fn on_edit(&self, index: usize) {
        let mut review = self.review.value();
        if review.can_edit() && matches!(review.items.get(index), Some(SharedItem::Text(_))) {
            review.editing = Some(index);
            self.review.set(review);
        }
    }

    pub(crate) fn on_finish_edit(&self, text: Option<String>) {
        let mut review = self.review.value();
        let Some(index) = review.editing.take() else {
            return;
        };
        if let Some(text) = text {
            let Some(SharedItem::Text(original)) = review.items.get_mut(index) else {
                return;
            };
            if text.trim().is_empty() {
                return;
            }
            *original = text.trim().into();
            if index == 0 {
                review.error = None;
            }
        }
        self.review.set(review);
    }

    pub(crate) fn on_confirm(&self) {
        let mut review = self.review.value();
        if !review.can_edit() {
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
                let prepared = match validate(&telegram, &target) {
                    Ok(()) => prepare(target.chat, item).await,
                    Err(reason) => Err(reason),
                };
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
                current.remove(0);
                if current.destination.is_none() {
                    state.set(current);
                    telegram.dispatch(ClientCommand::OpenChat(Some(target.chat)));
                    return;
                }
                state.set(current);
            }
        });
        self.transfer.set(Some(job));
    }
}

pub(crate) fn saved_chat(
    owner: Option<AccountKey>,
    profile: Option<&AccountProfile>,
) -> Option<ChatId> {
    owner
        .map(|key| key.user_id)
        .or_else(|| profile.map(|me| me.user_id))
        .filter(|id| *id > 0)
        .map(ChatId::User)
}

pub(crate) fn recipient_label(dialog: &DialogSummary) -> String {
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

fn validate(telegram: &TelegramRepository, destination: &Destination) -> Result<(), &'static str> {
    let owner = telegram.accounts().value().active_account;
    let saved = saved_chat(owner, telegram.profile().value().as_ref()) == Some(destination.chat);
    if owner != destination.owner || saved != destination.saved {
        return Err("The account changed. Select a recipient again.");
    }
    if saved {
        return Ok(());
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
    Ok(())
}

fn deliver(
    telegram: &TelegramRepository,
    destination: &Destination,
    command: ClientCommand,
) -> Result<(), &'static str> {
    validate(telegram, destination)?;
    match telegram.dispatch_with_feedback(command) {
        DispatchFeedback::Handled => Ok(()),
        DispatchFeedback::KeepDraft => {
            Err("CranGram could not queue this item. Check the chat and try again.")
        }
    }
}
