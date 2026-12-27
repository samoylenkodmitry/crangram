// ViewModel for the New Chat / New Secret Chat dialog with debounced contact search.

use std::{cell::RefCell, rc::Rc, time::Duration};

use coroflow::{FlowExt, MainScope, MutableStateFlow, SharingStarted, StateFlow};
use crangram_client::model::{ChatId, ClientCommand, ContactSummary, CreateChatKind};

use crate::data::{DialogsSlice, TelegramRepository};

const STOP_TIMEOUT: Duration = Duration::from_secs(5);
const SEARCH_DEBOUNCE: Duration = Duration::from_millis(250);

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct NewChatUiState {
    pub(crate) contacts: Vec<ContactSummary>,
    pub(crate) remote_results: Vec<ContactSummary>,
    pub(crate) searching_remote: bool,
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
    let trimmed = query.trim();
    let searching_remote = !trimmed.is_empty();
    let contacts = if searching_remote {
        let needle = trimmed.trim_start_matches('@').to_lowercase();
        dialogs
            .contacts
            .iter()
            .filter(|c| contact_matches_query(c, &needle))
            .cloned()
            .collect()
    } else {
        dialogs.contacts.to_vec()
    };
    NewChatUiState {
        contacts,
        remote_results: dialogs.contact_search_results.to_vec(),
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

        let search_repo = telegram.clone();
        let query_flow = query.as_state_flow();
        let last_sent = Rc::new(RefCell::new(String::new()));
        scope.launch(async move {
            query_flow
                .transform_latest(async move |text: String, emitter| {
                    let trimmed = text.trim().to_string();
                    if trimmed.is_empty() {
                        emitter.emit(String::new()).await;
                    } else {
                        coroflow::delay(SEARCH_DEBOUNCE).await;
                        emitter.emit(trimmed).await;
                    }
                })
                .collect(move |next_query| {
                    let changed = {
                        let mut prev = last_sent.borrow_mut();
                        if *prev == next_query {
                            false
                        } else {
                            prev.clone_from(&next_query);
                            true
                        }
                    };
                    if changed {
                        search_repo.dispatch(ClientCommand::SearchContacts(next_query));
                    }
                })
                .await;
        });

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

    pub(crate) fn on_query_changed(&self, query: String) {
        self.query.set(query);
    }

    pub(crate) fn on_open_user_chat(&self, user_id: i64) {
        self.telegram
            .dispatch(ClientCommand::OpenChat(Some(ChatId::User(user_id))));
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
