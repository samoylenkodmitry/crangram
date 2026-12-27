// The picker reads the open folder without changing the active chat or its draft.

use std::{sync::Arc, time::Duration};

use coroflow::{FlowExt, MainScope, MutableStateFlow, SharingStarted, StateFlow};
use crangram_client::model::{ChatId, ClientCommand};

use crate::data::{DialogsSlice, TelegramRepository};

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Recipient {
    pub(crate) id: ChatId,
    pub(crate) name: String,
}

fn recipients(dialogs: &DialogsSlice, query: &str) -> Arc<[Recipient]> {
    let needle = query.trim().trim_start_matches('@').to_lowercase();
    dialogs
        .dialogs
        .iter()
        .filter(|d| d.accepts_forwards())
        .filter(|d| {
            needle.is_empty()
                || d.title.to_lowercase().contains(&needle)
                || d.username
                    .as_ref()
                    .is_some_and(|name| name.to_lowercase().contains(&needle))
        })
        .map(|d| Recipient {
            id: d.id,
            name: d.username.as_ref().map_or_else(
                || d.title.clone(),
                |username| format!("{} (@{username})", d.title),
            ),
        })
        .collect()
}

pub(crate) struct ForwardViewModel {
    telegram: TelegramRepository,
    source: ChatId,
    message_ids: Vec<i32>,
    query: MutableStateFlow<String>,
    recipients: StateFlow<Arc<[Recipient]>>,
    _scope: MainScope,
}

impl ForwardViewModel {
    pub(crate) fn new(
        scope: MainScope,
        source: ChatId,
        message_ids: Vec<i32>,
        telegram: TelegramRepository,
    ) -> Self {
        let query = MutableStateFlow::new(String::new());
        let dialogs = telegram.dialogs();
        let initial = recipients(&dialogs.value(), "");
        let recipients = dialogs
            .combine(query.as_state_flow(), |dialogs, text| {
                recipients(dialogs, text)
            })
            .state_in(
                &scope,
                SharingStarted::while_subscribed(Duration::ZERO),
                initial,
            );
        Self {
            telegram,
            source,
            message_ids,
            query,
            recipients,
            _scope: scope,
        }
    }

    pub(crate) fn message_count(&self) -> usize {
        self.message_ids.len()
    }

    pub(crate) fn recipients(&self) -> StateFlow<Arc<[Recipient]>> {
        self.recipients.clone()
    }

    pub(crate) fn on_search(&self, query: String) {
        self.query.set(query);
    }

    pub(crate) fn on_confirm(&self, destination: ChatId) {
        if !self
            .recipients
            .value()
            .iter()
            .any(|row| row.id == destination)
        {
            return;
        }
        match self.message_ids.as_slice() {
            [] => {}
            [single] => self.telegram.dispatch(ClientCommand::ForwardMessage {
                source: self.source,
                message_id: *single,
                destination,
            }),
            many => self.telegram.dispatch(ClientCommand::ForwardMessages {
                source: self.source,
                message_ids: many.to_vec(),
                destination,
            }),
        }
    }
}
