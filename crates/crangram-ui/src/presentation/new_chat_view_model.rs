// ViewModel for the New Chat / New Secret Chat dialog with debounced contact search.

use std::{collections::HashSet, time::Duration};

use coroflow::{FlowExt, MainScope, MutableStateFlow, SharingStarted, StateFlow};
use crangram_client::{
    SearchPhase,
    model::{ChatId, ClientCommand, ContactSummary, CreateChatKind},
};

use super::search_query::observe_search;
use crate::data::{DialogsSlice, TelegramRepository};

const STOP_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct NewChatUiState {
    pub(crate) contacts: Vec<ContactSummary>,
    pub(crate) remote_results: Vec<ContactSummary>,
    pub(crate) searching_remote: bool,
    pub(crate) phase: SearchPhase,
}

fn contact_matches_query(contact: &ContactSummary, needle_lower: &str) -> bool {
    contact.name.to_lowercase().contains(needle_lower)
        || contact
            .username
            .as_deref()
            .is_some_and(|u| u.to_lowercase().contains(needle_lower))
        || contact
            .phone
            .as_deref()
            .is_some_and(|p| p.to_lowercase().contains(needle_lower))
}

fn build_new_chat_state(dialogs: &DialogsSlice, query: &str) -> NewChatUiState {
    let trimmed = query.trim().trim_start_matches('@');
    let searching_remote = !trimmed.is_empty();
    let contacts = if searching_remote {
        let needle = trimmed.to_lowercase();
        dialogs
            .contacts
            .iter()
            .filter(|c| contact_matches_query(c, &needle))
            .cloned()
            .collect()
    } else {
        dialogs.contacts.to_vec()
    };
    let current = dialogs.contact_search.query == trimmed;
    let remote_results = if searching_remote && current {
        let mut seen: HashSet<_> = contacts.iter().map(|contact| contact.user_id).collect();
        dialogs
            .contact_search_results
            .iter()
            .filter(|contact| seen.insert(contact.user_id))
            .cloned()
            .collect()
    } else {
        Vec::new()
    };
    NewChatUiState {
        contacts,
        remote_results,
        phase: if current {
            dialogs.contact_search.phase
        } else {
            SearchPhase::Loading
        },
        searching_remote,
    }
}

pub(crate) struct NewChatViewModel {
    telegram: TelegramRepository,
    query: MutableStateFlow<String>,
    ui_state: StateFlow<NewChatUiState>,
    _scope: MainScope,
}

impl NewChatViewModel {
    pub(crate) fn new(scope: MainScope, telegram: TelegramRepository) -> Self {
        let query = MutableStateFlow::new(String::new());

        observe_search(
            &scope,
            query.as_state_flow(),
            telegram.clone(),
            ClientCommand::SearchContacts,
        );

        let initial = build_new_chat_state(&telegram.dialogs().value(), &query.value());
        let ui_state = telegram
            .dialogs()
            .combine(query.as_state_flow(), |dialogs, query| {
                build_new_chat_state(dialogs, query)
            })
            .state_in(
                &scope,
                SharingStarted::while_subscribed(STOP_TIMEOUT),
                initial,
            );

        Self {
            telegram,
            query,
            ui_state,
            _scope: scope,
        }
    }

    pub(crate) fn ui_state(&self) -> StateFlow<NewChatUiState> {
        self.ui_state.clone()
    }

    pub(crate) fn query(&self) -> String {
        self.query.value()
    }

    pub(crate) fn on_retry_search(&self) {
        self.telegram
            .dispatch(ClientCommand::SearchContacts(self.query()));
    }

    pub(crate) fn on_query_changed(&self, query: String) {
        self.query.set(query);
    }

    pub(crate) fn on_open_user_chat(&self, user_id: i64) {
        self.telegram
            .dispatch(ClientCommand::OpenChat(Some(ChatId::User(user_id))));
    }

    pub(crate) fn contacts_sync(&self) -> StateFlow<crangram_client::ContactsSyncState> {
        self.telegram.contacts_sync()
    }

    pub(crate) fn on_create_contact_by_phone(
        &self,
        phone: String,
        first_name: String,
        last_name: String,
    ) {
        self.telegram.dispatch(ClientCommand::CreateContactByPhone {
            phone,
            first_name,
            last_name,
        });
    }

    pub(crate) fn on_save_contact(
        &self,
        user_id: i64,
        access_hash: i64,
        first_name: String,
        last_name: String,
        phone: String,
    ) {
        self.telegram.dispatch(ClientCommand::SaveContact {
            user_id,
            access_hash,
            first_name,
            last_name,
            phone,
            share_phone: false,
        });
    }

    pub(crate) fn on_delete_contact(&self, user_id: i64) {
        self.telegram
            .dispatch(ClientCommand::DeleteContact { user_id });
    }

    pub(crate) fn on_start_secret_chat(&self, user_id: i64, access_hash: i64) {
        self.telegram.dispatch(ClientCommand::StartSecretChat {
            user_id,
            access_hash,
        });
    }

    pub(crate) fn on_create_group(&self, title: String, member_user_ids: Vec<i64>) {
        let title = title.trim().to_owned();
        if !title.is_empty() {
            self.telegram.dispatch(ClientCommand::CreateGroup {
                title,
                member_user_ids,
            });
        }
    }

    pub(crate) fn on_create_channel(&self, title: String, about: String, kind: CreateChatKind) {
        let title = title.trim().to_owned();
        if !title.is_empty() {
            self.telegram.dispatch(ClientCommand::CreateChannel {
                title,
                about: about.trim().to_owned(),
                kind,
            });
        }
    }

    pub(crate) fn on_open_telegram_link(&self, link: String) {
        let link = link.trim().to_owned();
        if !link.is_empty() {
            self.telegram
                .dispatch(ClientCommand::OpenTelegramLink(link));
        }
    }
}
