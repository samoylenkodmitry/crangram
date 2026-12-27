// ViewModel for the dialog list sidebar with debounced search and folder filtering.

use std::{cell::RefCell, rc::Rc, sync::Arc, time::Duration};

use coroflow::{FlowExt, MainScope, MutableStateFlow, SharingStarted, StateFlow, combine4};
use crangram_client::model::{ChatId, ClientCommand, ConnectionStatus, DialogSummary, FolderTab};

use super::app_messages::{AppEvent, AppMessages};
use crate::data::{DialogsSlice, TelegramRepository};

const STOP_TIMEOUT: Duration = Duration::from_secs(5);
const SEARCH_DEBOUNCE: Duration = Duration::from_millis(250);

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct DialogListUiState {
    pub(crate) folders: Arc<[FolderTab]>,
    pub(crate) active_folder_id: i32,
    pub(crate) visible_dialogs: Arc<[DialogSummary]>,
    pub(crate) showing_search: bool,
    pub(crate) active_chat: Option<ChatId>,
    pub(crate) connection: ConnectionStatus,
    pub(crate) has_more_dialogs: bool,
    pub(crate) dialogs_loading: bool,
}

fn build_dialog_list_state(
    dialogs: &DialogsSlice,
    active_chat: &Option<ChatId>,
    connection: &ConnectionStatus,
    query: &str,
) -> DialogListUiState {
    let showing_search = !query.trim().is_empty();
    // TelegramClient already filters dialogs by active_folder_id (including custom filter rules).
    let visible_dialogs = if showing_search {
        Arc::clone(&dialogs.search_results)
    } else {
        Arc::clone(&dialogs.dialogs)
    };
    DialogListUiState {
        folders: Arc::clone(&dialogs.folders),
        active_folder_id: dialogs.active_folder_id,
        visible_dialogs,
        showing_search,
        active_chat: *active_chat,
        connection: connection.clone(),
        has_more_dialogs: !showing_search && dialogs.has_more_dialogs,
        dialogs_loading: dialogs.dialogs_loading,
    }
}

pub(crate) struct DialogListViewModel {
    telegram: TelegramRepository,
    messages: Rc<AppMessages>,
    query: MutableStateFlow<String>,
    ui_state: StateFlow<DialogListUiState>,
    _scope: MainScope,
}

impl DialogListViewModel {
    pub(crate) fn new(
        scope: MainScope,
        telegram: TelegramRepository,
        messages: Rc<AppMessages>,
    ) -> Self {
        let query = MutableStateFlow::new(String::new());

        let search_repo = telegram.clone();
        let query_flow = query.as_state_flow();
        let last_sent = Rc::new(RefCell::new(String::new()));
        scope.launch(async move {
            query_flow
                .transform_latest(async move |text: String, emitter| {
                    if text.trim().is_empty() {
                        emitter.emit(String::new()).await;
                    } else {
                        coroflow::delay(SEARCH_DEBOUNCE).await;
                        emitter.emit(text).await;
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
                        search_repo.dispatch(ClientCommand::Search(next_query));
                    }
                })
                .await;
        });

        let initial = build_dialog_list_state(
            &telegram.dialogs().value(),
            &telegram.active_chat().value(),
            &telegram.connection().value(),
            &query.value(),
        );
        let ui_state = combine4(
            telegram.dialogs(),
            telegram.active_chat(),
            telegram.connection(),
            query.as_state_flow(),
            |dialogs, active_chat, connection, query| {
                build_dialog_list_state(dialogs, active_chat, connection, query)
            },
        )
        .state_in(
            &scope,
            SharingStarted::while_subscribed(STOP_TIMEOUT),
            initial,
        );

        Self {
            telegram,
            messages,
            query,
            ui_state,
            _scope: scope,
        }
    }

    pub(crate) fn ui_state(&self) -> StateFlow<DialogListUiState> {
        self.ui_state.clone()
    }

    pub(crate) fn query(&self) -> String {
        self.query.value()
    }

    pub(crate) fn on_query_changed(&self, query: String) {
        self.query.set(query);
    }

    pub(crate) fn on_select_folder(&self, folder_id: i32) {
        self.telegram
            .dispatch(ClientCommand::SelectFolder(folder_id));
    }

    pub(crate) fn on_open_chat(&self, chat: ChatId) {
        self.telegram.dispatch(ClientCommand::OpenChat(Some(chat)));
    }

    pub(crate) fn on_open_chat_info(&self, chat: ChatId) {
        self.telegram.dispatch(ClientCommand::OpenChatInfo(chat));
    }

    pub(crate) fn on_send_attachment(
        &self,
        chat: ChatId,
        file_name: String,
        mime_type: String,
        bytes: Vec<u8>,
    ) {
        self.telegram.dispatch(ClientCommand::SendAttachment {
            chat,
            file_name,
            mime_type,
            bytes,
            caption: String::new(),
        });
    }

    pub(crate) fn on_load_more_dialogs(&self) {
        self.telegram.dispatch(ClientCommand::LoadMoreDialogs);
    }

    fn find_dialog(&self, chat: ChatId) -> Option<DialogSummary> {
        let slice = self.telegram.dialogs().value();
        slice
            .dialogs
            .iter()
            .chain(slice.search_results.iter())
            .find(|d| d.id == chat)
            .cloned()
    }

    pub(crate) fn on_toggle_pin(&self, chat: ChatId) {
        let currently_pinned = self.find_dialog(chat).is_some_and(|d| d.pinned);
        self.telegram.dispatch(ClientCommand::PinDialog {
            chat,
            pinned: !currently_pinned,
        });
    }

    pub(crate) fn on_toggle_mute(&self, chat: ChatId) {
        let currently_muted = self.find_dialog(chat).is_some_and(|d| d.muted);
        self.telegram.dispatch(ClientCommand::MuteDialog {
            chat,
            muted: !currently_muted,
        });
    }

    pub(crate) fn on_toggle_archive(&self, chat: ChatId) {
        let currently_archived = self.find_dialog(chat).is_some_and(|d| d.folder_id == 1);
        self.telegram.dispatch(ClientCommand::ArchiveDialog {
            chat,
            archived: !currently_archived,
        });
    }

    pub(crate) fn on_mark_read(&self, chat: ChatId) {
        self.telegram
            .dispatch(ClientCommand::MarkRead { chat, max_id: 0 });
    }

    pub(crate) fn on_accept_secret(&self, chat_id: i32) {
        self.telegram
            .dispatch(ClientCommand::AcceptSecretChat { chat_id });
    }

    pub(crate) fn on_decline_secret(&self, chat_id: i32) {
        self.telegram
            .dispatch(ClientCommand::DiscardSecretChat { chat_id });
    }

    pub(crate) fn on_open_settings(&self) {
        self.messages.send(AppEvent::OpenSettings);
    }

    pub(crate) fn on_open_new_chat(&self, highlight_secret: bool) {
        self.messages
            .send(AppEvent::OpenNewChat { highlight_secret });
    }
}
