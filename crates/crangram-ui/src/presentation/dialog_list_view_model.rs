// ViewModel for the dialog list sidebar with debounced search and folder filtering.

use std::{cell::RefCell, collections::HashMap, rc::Rc, sync::Arc, time::Duration};

use coroflow::{FlowExt, MainScope, MutableStateFlow, SharingStarted, StateFlow, combine4};
use crangram_client::{
    ArchivedMentionSummary, DialogSnoozeDeadline, GlobalCursor, GlobalFilters, GlobalHit,
    PublicPostPrompt, SearchPeers, SearchPhase, SnoozeDuration,
    model::{ChatId, ClientCommand, ConnectionStatus, DialogSummary, FolderPage, FolderTab},
};

use super::{
    app_messages::{AppEvent, AppMessages, NewChatStart},
    search_link::SearchLink,
    search_query::scoped_queries,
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
    pub(crate) shared_folders: Arc<crangram_client::SharedFoldersState>,
    pub(crate) active_folder_id: i32,
    /// The chats of the active folder or the results of the search.
    pub(crate) visible_dialogs: Arc<[DialogSummary]>,
    pub(crate) placements: Arc<Vec<crangram_client::SponsoredPeer>>,
    /// Visible labels for every chat, in folder order.
    pub(crate) folder_tags: crate::data::FolderTags,
    /// The chats of the other folders.
    pub(crate) folder_pages: Arc<[FolderPage]>,
    pub(crate) dialog_batch: Option<crangram_client::DialogBatchSummary>,
    pub(crate) recent_searches: Arc<[crangram_client::RecentPeer]>,
    query: Arc<str>,
    pub(crate) link: Option<SearchLink>,
    pub(crate) search_phase: SearchPhase,
    pub(crate) public_prompt: Option<PublicPostPrompt>,
    pub(crate) filters: GlobalFilters,
    pub(crate) hits: Arc<Vec<GlobalHit>>,
    pub(crate) next: Option<GlobalCursor>,
    pub(crate) active_chat: Option<ChatId>,
    pub(crate) connection: ConnectionStatus,
    pub(crate) has_more_dialogs: bool,
    pub(crate) dialogs_loading: bool,
    pub(crate) archived_mentions: Arc<[ArchivedMentionSummary]>,
    pub(crate) dialog_snooze_deadlines: Arc<[DialogSnoozeDeadline]>,
}

/// Direction of keyboard navigation in the result list.
#[derive(Clone, Copy)]
pub(crate) enum SearchStep {
    Previous,
    Next,
}

/// A message and its conversation occupy different rows in the same list.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum SearchRow {
    Chat(ChatId),
    Message(ChatId, i64),
}

impl DialogListUiState {
    fn result_at(&self, index: usize) -> Option<SearchRow> {
        if let Some(dialog) = self.visible_dialogs.get(index) {
            return Some(SearchRow::Chat(dialog.id));
        }
        self.hits
            .get(index - self.visible_dialogs.len())
            .map(|hit| SearchRow::Message(hit.dialog.id, hit.message_id))
    }

    pub(crate) fn result_index(&self, selected: SearchRow) -> Option<usize> {
        match selected {
            SearchRow::Chat(chat) => self.visible_dialogs.iter().position(|d| d.id == chat),
            SearchRow::Message(chat, id) => self
                .hits
                .iter()
                .position(|hit| hit.dialog.id == chat && hit.message_id == id)
                .map(|index| self.visible_dialogs.len() + index),
        }
    }

    pub(crate) fn showing_search(&self) -> bool {
        !self.query.is_empty()
    }

    pub(crate) fn can_submit_search(&self) -> bool {
        if let Some(link) = &self.link {
            return link.can_open;
        }
        self.showing_search()
            && (!self.hits.is_empty()
                || (self.filters.peers != SearchPeers::PublicPosts
                    && !self.visible_dialogs.is_empty()))
    }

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
    input: &(String, GlobalFilters),
) -> DialogListUiState {
    let query = input.0.trim();
    let filters = input.1;
    let showing_search = !query.is_empty();
    let link = SearchLink::parse(query);
    let current = dialogs.dialog_search.query == query && dialogs.dialog_search.filters == filters;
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
            .filter(|dialog| filters.includes_dialog(dialog) && dialog.matches_search(&term))
            .cloned()
            .collect()
    };
    DialogListUiState {
        folders: Arc::clone(&dialogs.folders),
        shared_folders: Arc::clone(&dialogs.shared_folders),
        active_folder_id: dialogs.active_folder_id,
        visible_dialogs,
        placements: if current && showing_search && link.is_none() {
            Arc::clone(&dialogs.dialog_search.placements)
        } else {
            Arc::default()
        },
        recent_searches: Arc::clone(&dialogs.recent_searches),
        folder_tags: dialogs.folder_tags.clone(),
        folder_pages: Arc::clone(&dialogs.folder_pages),
        dialog_batch: dialogs.dialog_batch.clone(),
        query: Arc::from(query),
        filters,
        hits: if showing_search && current && link.is_none() {
            Arc::clone(&dialogs.dialog_search.hits)
        } else {
            Arc::default()
        },
        next: if showing_search && current && link.is_none() {
            dialogs.dialog_search.next
        } else {
            None
        },
        public_prompt: if showing_search && current && link.is_none() {
            dialogs.dialog_search.public_prompt
        } else {
            None
        },
        search_phase: if link.is_some() {
            SearchPhase::Ready
        } else if current {
            let search = &dialogs.dialog_search;
            match search.directory {
                Some(phase)
                    if search.phase == SearchPhase::Ready
                        && dialogs.search_results.is_empty()
                        && search.hits.is_empty() =>
                {
                    phase
                }
                _ => search.phase,
            }
        } else {
            SearchPhase::Loading
        },
        link,
        active_chat: *active_chat,
        connection: connection.clone(),
        has_more_dialogs: !showing_search && dialogs.has_more_dialogs,
        dialogs_loading: dialogs.dialogs_loading,
        archived_mentions: Arc::clone(&dialogs.archived_mentions),
        dialog_snooze_deadlines: Arc::clone(&dialogs.dialog_snooze_deadlines),
    }
}

fn search_command(query: String, filters: GlobalFilters) -> ClientCommand {
    if filters == GlobalFilters::default() {
        ClientCommand::Search(query)
    } else {
        ClientCommand::SearchScoped { query, filters }
    }
}

pub(crate) struct DialogListViewModel {
    telegram: TelegramRepository,
    messages: Rc<AppMessages>,
    query: MutableStateFlow<(String, GlobalFilters)>,
    search_row: MutableStateFlow<Option<SearchRow>>,
    archive_hidden: MutableStateFlow<bool>,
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
        let query = MutableStateFlow::new((String::new(), GlobalFilters::default()));
        let input = query.as_state_flow().map(|(text, filters)| {
            if text.trim().is_empty()
                || crangram_client::TelegramDeepLink::is_telegram_url(text.trim())
            {
                (String::new(), GlobalFilters::default())
            } else {
                (text, filters)
            }
        });
        let repo = telegram.clone();
        scope.launch(async move {
            scoped_queries(input)
                .collect(move |(text, filters)| repo.dispatch(search_command(text, filters)))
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
            search_row: MutableStateFlow::new(None),
            archive_hidden: MutableStateFlow::new(false),
            ui_state,
            places: RefCell::default(),
            _scope: scope,
        }
    }

    pub(crate) fn ui_state(&self) -> StateFlow<DialogListUiState> {
        self.ui_state.clone()
    }

    pub(crate) fn archive_hidden(&self) -> StateFlow<bool> {
        self.archive_hidden.as_state_flow()
    }

    pub(crate) fn on_set_archive_hidden(&self, hidden: bool) {
        self.archive_hidden.set(hidden);
    }

    pub(crate) fn chat_peek(&self) -> StateFlow<Option<Arc<crangram_client::ChatPeekState>>> {
        self.telegram.chat_peek()
    }

    pub(crate) fn on_peek_chat(&self, chat: Option<ChatId>) {
        self.telegram.dispatch(ClientCommand::PeekChat(chat));
    }

    pub(crate) fn query(&self) -> String {
        self.query.value().0
    }

    pub(crate) fn on_open_search_link(&self) {
        self.messages
            .open_link(&self.telegram, self.query().trim().to_owned());
    }

    pub(crate) fn search_row(&self) -> StateFlow<Option<SearchRow>> {
        self.search_row.as_state_flow()
    }

    pub(crate) fn on_clear_search_row(&self) {
        self.search_row.set(None);
    }

    fn current_search(&self, text: &str) -> Option<DialogListUiState> {
        let state = self.ui_state.value();
        let (query, filters) = self.query.value();
        // The field, the debounced request and the displayed results may change on different frames.
        (text.trim() == state.query.as_ref()
            && query.trim() == state.query.as_ref()
            && filters == state.filters
            && state.can_submit_search())
        .then_some(state)
    }

    pub(crate) fn on_move_search(&self, text: &str, step: SearchStep) -> bool {
        let Some(state) = self.current_search(text).filter(|s| s.link.is_none()) else {
            return false;
        };
        let last = (state.visible_dialogs.len() + state.hits.len()).saturating_sub(1);
        let selected = self
            .search_row
            .value()
            .and_then(|row| state.result_index(row));
        let next = match (selected, step) {
            (None, SearchStep::Next) => 0,
            (None, SearchStep::Previous) => last,
            (Some(index), SearchStep::Next) => (index + 1).min(last),
            (Some(index), SearchStep::Previous) => index.saturating_sub(1),
        };
        self.search_row.set(state.result_at(next));
        true
    }

    pub(crate) fn on_submit_search(&self, text: &str) {
        let Some(state) = self.current_search(text) else {
            return;
        };
        if state.link.is_some() {
            self.on_open_search_link();
            return;
        }
        // A refresh may move or remove a result between the arrow key and Enter.
        let row = match self.search_row.value() {
            Some(row) => state.result_index(row).map(|_| row),
            None => state.result_at(0),
        };
        match row {
            Some(SearchRow::Chat(chat)) => self.on_open_search_chat(chat),
            Some(SearchRow::Message(chat, id)) => self.on_open_hit(chat, id),
            None => {}
        }
    }

    pub(crate) fn on_retry_search(&self) {
        let (query, filters) = self.query.value();
        if crangram_client::TelegramDeepLink::is_telegram_url(&query) || query.trim().is_empty() {
            return;
        }
        let slice = self.telegram.dialogs().value();
        let state = &slice.dialog_search;
        if state.query == query.trim()
            && state.filters == filters
            && let Some(next) = state.next
        {
            self.on_more_results(next);
        } else {
            self.telegram.dispatch(search_command(query, filters));
        }
    }

    pub(crate) fn on_confirm_public_search(&self) {
        let (text, filters) = self.query.value();
        if filters.peers == SearchPeers::PublicPosts {
            self.telegram
                .dispatch(ClientCommand::ConfirmPublicPostSearch(
                    text.trim().to_owned(),
                ));
        }
    }

    pub(crate) fn on_more_results(&self, cursor: GlobalCursor) {
        let (query, filters) = self.query.value();
        let slice = self.telegram.dialogs().value();
        let state = &slice.dialog_search;
        if state.query == query.trim() && state.filters == filters && state.next == Some(cursor) {
            self.telegram
                .dispatch(ClientCommand::LoadMoreGlobal(cursor));
        }
    }

    pub(crate) fn on_placement(
        &self,
        key: &crangram_client::SponsoredKey,
        action: crangram_client::SponsoredAction,
    ) {
        if self
            .ui_state
            .value()
            .placements
            .iter()
            .any(|placement| placement.key == *key)
        {
            self.telegram
                .dispatch(ClientCommand::Sponsored(key.clone(), action));
        }
    }

    pub(crate) fn on_open_search_chat(&self, chat: ChatId) {
        if let Some(placement) = self
            .ui_state
            .value()
            .placements
            .iter()
            .find(|p| p.key.chat == chat)
        {
            self.on_placement(
                &placement.key,
                crangram_client::SponsoredAction::Open(crangram_client::SponsoredTarget::Link),
            );
        }
        self.telegram.dispatch(ClientCommand::OpenSearchChat(chat));
    }

    pub(crate) fn on_forget_search(&self, chat: ChatId) {
        self.telegram
            .dispatch(ClientCommand::ForgetRecentSearch(chat));
    }

    pub(crate) fn on_clear_recent_searches(&self) {
        self.telegram.dispatch(ClientCommand::ClearRecentSearches);
    }

    pub(crate) fn on_open_hit(&self, chat: ChatId, message_id: i64) {
        self.telegram
            .dispatch(ClientCommand::OpenGlobalHit { chat, message_id });
    }

    pub(crate) fn on_query_changed(&self, query: String) {
        let (previous, filters) = self.query.value();
        if previous != query {
            self.on_clear_search_row();
            self.places.borrow_mut().remove(&ChatList::Search);
            // Public searches always require an explicit action for the new text.
            let filters = if filters.peers == SearchPeers::PublicPosts {
                GlobalFilters::default()
            } else {
                filters
            };
            self.query.set((query, filters));
        }
    }

    pub(crate) fn on_filters(&self, filters: GlobalFilters) {
        let (text, previous) = self.query.value();
        if previous != filters && filters.dates.valid() {
            self.on_clear_search_row();
            self.places.borrow_mut().remove(&ChatList::Search);
            self.query.set((text, filters));
        }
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

    pub(crate) fn on_open_similar_channels(&self, channel: Option<ChatId>) {
        self.telegram
            .dispatch(ClientCommand::OpenSimilarChannels { channel });
    }

    pub(crate) fn top_peers(&self) -> StateFlow<crangram_client::TopPeersState> {
        self.telegram.top_peers()
    }

    pub(crate) fn on_top_peer_visible(&self, chat: ChatId) {
        self.telegram
            .dispatch(ClientCommand::LoadTopPeerAvatar(chat));
    }

    pub(crate) fn on_remove_top_peer(
        &self,
        chat: ChatId,
        category: crangram_client::TopPeerCategoryKind,
    ) {
        self.telegram
            .dispatch(ClientCommand::RemoveTopPeer { chat, category });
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
            target: crangram_client::client::DraftTarget {
                chat,
                topic_id: None,
            },
            options: crangram_client::AttachmentOptions::default(),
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
        slice.find_dialog(chat).cloned()
    }

    pub(crate) fn on_toggle_pin(&self, chat: ChatId) {
        let dialogs = self.telegram.dialogs().value();
        let folder_id = dialogs.active_folder_id;
        if folder_id >= 2 {
            if let Some(dialog) = dialogs.dialogs.iter().find(|dialog| dialog.id == chat)
                && !chat.is_secret()
            {
                self.telegram.dispatch(ClientCommand::SetFolderPin {
                    folder_id,
                    chat,
                    pinned: !dialog.pinned,
                });
            }
        } else if let Some(dialog) = dialogs.find_dialog(chat) {
            self.telegram.dispatch(ClientCommand::PinDialog {
                chat,
                pinned: !dialog.pinned,
            });
        }
    }

    pub(crate) fn on_reorder_pinned(&self, folder_id: i32, order: Vec<ChatId>) {
        self.telegram
            .dispatch(ClientCommand::ReorderPinnedDialogs { folder_id, order });
    }

    pub(crate) fn on_batch_dialogs(
        &self,
        action: crangram_client::DialogBatchAction,
        chats: Vec<ChatId>,
    ) {
        self.telegram
            .dispatch(ClientCommand::BatchDialogs { action, chats });
    }

    pub(crate) fn on_dismiss_batch_summary(&self) {
        self.telegram
            .dispatch(ClientCommand::DismissDialogBatchSummary);
    }

    pub(crate) fn on_toggle_mute(&self, chat: ChatId) {
        let currently_muted = self.find_dialog(chat).is_some_and(|d| d.muted);
        self.telegram.dispatch(ClientCommand::MuteDialog {
            chat,
            muted: !currently_muted,
        });
    }

    pub(crate) fn on_snooze(&self, chat: ChatId, duration: SnoozeDuration) {
        self.telegram
            .dispatch(ClientCommand::SnoozeDialog { chat, duration });
    }

    pub(crate) fn snooze_until(&self, chat: ChatId) -> Option<i32> {
        self.telegram
            .dialogs()
            .value()
            .dialog_snooze_deadlines
            .iter()
            .find(|entry| entry.chat == chat)
            .map(|entry| entry.mute_until)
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

    pub(crate) fn on_open_new_chat(&self, highlight_secret: bool) {
        self.messages
            .send(AppEvent::OpenNewChat(if highlight_secret {
                NewChatStart::Secret
            } else {
                NewChatStart::Contacts
            }));
    }

    pub(crate) fn on_load_folder_invites(&self, filter_id: i32) {
        self.telegram
            .dispatch(ClientCommand::LoadFolderInvites(filter_id));
    }

    pub(crate) fn on_export_folder_invite(
        &self,
        filter_id: i32,
        title: String,
        peers: Vec<ChatId>,
    ) {
        self.telegram.dispatch(ClientCommand::ExportFolderInvite {
            filter_id,
            title,
            peers,
        });
    }

    pub(crate) fn on_delete_folder_invite(&self, filter_id: i32, slug: String) {
        self.telegram
            .dispatch(ClientCommand::DeleteFolderInvite { filter_id, slug });
    }

    pub(crate) fn on_preview_folder_invite(&self, raw: String) {
        self.telegram
            .dispatch(ClientCommand::PreviewFolderInvite(raw));
    }

    pub(crate) fn on_join_folder_invite(&self, slug: String, peers: Vec<ChatId>) {
        self.telegram
            .dispatch(ClientCommand::JoinFolderInvite { slug, peers });
    }

    pub(crate) fn on_dismiss_folder_invite_preview(&self) {
        self.telegram
            .dispatch(ClientCommand::DismissFolderInvitePreview);
    }

    pub(crate) fn on_check_folder_updates(&self, filter_id: i32) {
        self.telegram
            .dispatch(ClientCommand::CheckFolderUpdates(filter_id));
    }

    pub(crate) fn on_join_folder_updates(&self, filter_id: i32, peers: Vec<ChatId>) {
        self.telegram
            .dispatch(ClientCommand::JoinFolderUpdates { filter_id, peers });
    }

    pub(crate) fn on_hide_folder_updates(&self, filter_id: i32) {
        self.telegram
            .dispatch(ClientCommand::HideFolderUpdates(filter_id));
    }

    pub(crate) fn on_load_leave_folder_suggestions(&self, filter_id: i32) {
        self.telegram
            .dispatch(ClientCommand::LoadLeaveFolderSuggestions(filter_id));
    }

    pub(crate) fn on_leave_shared_folder(&self, filter_id: i32, peers: Vec<ChatId>) {
        self.telegram
            .dispatch(ClientCommand::LeaveSharedFolder { filter_id, peers });
    }
}
