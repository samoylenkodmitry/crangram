// ViewModel for the dialog list sidebar with debounced search and folder filtering.

use std::{cell::RefCell, collections::HashMap, rc::Rc, sync::Arc, time::Duration};

use coroflow::{FlowExt, MainScope, MutableStateFlow, SharingStarted, StateFlow, combine4};
use crangram_client::{
    SearchPhase,
    model::{ChatId, ClientCommand, ConnectionStatus, DialogSummary, FolderPage, FolderTab},
};

use super::{
    app_messages::{AppEvent, AppMessages, NewChatStart},
    search_link::SearchLink,
    search_query::observe_search,
};
use crate::data::{DialogsSlice, TelegramRepository};

const STOP_TIMEOUT: Duration = Duration::from_secs(5);

/// One of the lists of chats that the pane shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum ChatList {
    Folder(i32),
    Search,
}

/// How far a list is scrolled: its first row on screen and how much of that row is above the edge.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct ListPlace {
    pub(crate) row: usize,
    pub(crate) offset: f32,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct DialogListUiState {
    pub(crate) folders: Arc<[FolderTab]>,
    pub(crate) active_folder_id: i32,
    /// The chats of the active folder or the results of the search.
    pub(crate) visible_dialogs: Arc<[DialogSummary]>,
    /// The chats of the other folders.
    pub(crate) folder_pages: Arc<[FolderPage]>,
    pub(crate) showing_search: bool,
    pub(crate) link: Option<SearchLink>,
    pub(crate) search_phase: SearchPhase,
    pub(crate) active_chat: Option<ChatId>,
    pub(crate) connection: ConnectionStatus,
    pub(crate) has_more_dialogs: bool,
    pub(crate) dialogs_loading: bool,
}

impl DialogListUiState {
    /// The chats of a folder, active or not.
    pub(crate) fn chats_of(&self, folder_id: i32) -> Arc<[DialogSummary]> {
        if folder_id == self.active_folder_id {
            return Arc::clone(&self.visible_dialogs);
        }
        self.folder_pages
            .iter()
            .find(|page| page.folder_id == folder_id)
            .map_or_else(Arc::default, |page| Arc::clone(&page.dialogs))
    }
}

fn build_dialog_list_state(
    dialogs: &DialogsSlice,
    active_chat: &Option<ChatId>,
    connection: &ConnectionStatus,
    query: &str,
) -> DialogListUiState {
    let query = query.trim();
    let showing_search = !query.is_empty();
    let link = SearchLink::parse(query);
    let current = dialogs.dialog_search.query == query;
    // TelegramClient already filters dialogs by active_folder_id (including custom filter rules).
    let visible_dialogs = if !showing_search {
        Arc::clone(&dialogs.dialogs)
    } else if link.is_some() {
        Arc::default()
    } else if current {
        Arc::clone(&dialogs.search_results)
    } else {
        let term = query.to_lowercase();
        dialogs
            .dialogs
            .iter()
            .filter(|dialog| dialog.matches_search(&term))
            .cloned()
            .collect()
    };
    DialogListUiState {
        folders: Arc::clone(&dialogs.folders),
        active_folder_id: dialogs.active_folder_id,
        visible_dialogs,
        folder_pages: Arc::clone(&dialogs.folder_pages),
        showing_search,
        search_phase: if link.is_some() {
            SearchPhase::Ready
        } else if current {
            dialogs.dialog_search.phase
        } else {
            SearchPhase::Loading
        },
        link,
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
    // The pane leaves the screen when a chat opens. Its lists come back to these places.
    places: RefCell<HashMap<ChatList, ListPlace>>,
    _scope: MainScope,
}

impl DialogListViewModel {
    pub(crate) fn new(
        scope: MainScope,
        telegram: TelegramRepository,
        messages: Rc<AppMessages>,
    ) -> Self {
        let query = MutableStateFlow::new(String::new());

        observe_search(
            &scope,
            query.as_state_flow().map(|text| {
                if crangram_client::TelegramDeepLink::is_telegram_url(&text) {
                    String::new()
                } else {
                    text
                }
            }),
            telegram.clone(),
            ClientCommand::Search,
        );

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
            places: RefCell::default(),
            _scope: scope,
        }
    }

    pub(crate) fn ui_state(&self) -> StateFlow<DialogListUiState> {
        self.ui_state.clone()
    }

    pub(crate) fn query(&self) -> String {
        self.query.value()
    }

    pub(crate) fn on_open_search_link(&self) {
        self.messages
            .open_link(&self.telegram, self.query().trim().to_owned());
    }

    pub(crate) fn on_retry_search(&self) {
        let query = self.query();
        if !crangram_client::TelegramDeepLink::is_telegram_url(&query) {
            self.telegram.dispatch(ClientCommand::Search(query));
        }
    }

    pub(crate) fn on_query_changed(&self, query: String) {
        if self.query.value() != query {
            self.places.borrow_mut().remove(&ChatList::Search);
        }
        self.query.set(query);
    }

    pub(crate) fn place_of(&self, list: ChatList) -> ListPlace {
        self.places.borrow().get(&list).copied().unwrap_or_default()
    }

    pub(crate) fn on_list_scrolled(&self, list: ChatList, place: ListPlace) {
        self.places.borrow_mut().insert(list, place);
    }

    pub(crate) fn on_select_folder(&self, folder_id: i32) {
        self.telegram
            .dispatch(ClientCommand::SelectFolder(folder_id));
    }

    /// The page of a folder came to rest under the finger.
    pub(crate) fn on_folder_settled(&self, folder_id: i32) {
        if self.telegram.dialogs().value().active_folder_id != folder_id {
            self.on_select_folder(folder_id);
        }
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
        self.telegram.dispatch(ClientCommand::MarkDialogRead(chat));
    }

    pub(crate) fn on_mark_unread(&self, chat: ChatId) {
        self.telegram
            .dispatch(ClientCommand::MarkDialogUnread(chat));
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
            .send(AppEvent::OpenNewChat(if highlight_secret {
                NewChatStart::Secret
            } else {
                NewChatStart::Contacts
            }));
    }
}
