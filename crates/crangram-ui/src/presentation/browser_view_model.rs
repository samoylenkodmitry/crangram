// Pure-Rust ViewModel for per-link browser selection (L989) and reopenable in-app
// browser tabs with history, downloads, reader handoff, and Mini App links (L990).

use coroflow::{MainScope, MutableStateFlow, StateFlow};
use crangram_client::{BrowserDownloadStatus, BrowserTabSource, ClientCommand, InAppBrowserState};

use crate::data::TelegramRepository;

pub(crate) struct BrowserViewModel {
    telegram: TelegramRepository,
    state: MutableStateFlow<InAppBrowserState>,
    _scope: MainScope,
}

impl BrowserViewModel {
    pub(crate) fn new(scope: MainScope, telegram: TelegramRepository) -> Self {
        Self {
            telegram,
            state: MutableStateFlow::new(InAppBrowserState::default()),
            _scope: scope,
        }
    }

    pub(crate) fn state(&self) -> StateFlow<InAppBrowserState> {
        self.state.as_state_flow()
    }

    fn mutate(&self, f: impl FnOnce(&mut InAppBrowserState)) {
        let mut next = self.state.value();
        f(&mut next);
        self.state.set(next);
    }

    pub(crate) fn on_open_chooser(
        &self,
        url: &str,
        title: Option<String>,
        source: BrowserTabSource,
    ) {
        self.mutate(|st| st.open_chooser(url, title, source));
    }

    pub(crate) fn on_dismiss_chooser(&self) {
        self.mutate(InAppBrowserState::dismiss_chooser);
    }

    pub(crate) fn on_open_in_app_tab(
        &self,
        url: &str,
        title: Option<String>,
        source: BrowserTabSource,
    ) {
        self.mutate(|st| {
            let _ = st.open_tab(url, title, source);
        });
    }

    pub(crate) fn on_handoff_to_reader(&self, url: String) {
        self.mutate(|st| {
            st.chooser = None;
            st.active_tab_id = None;
            st.status_message = Some("Opened link in Instant View Reader".into());
        });
        self.telegram.dispatch(ClientCommand::OpenInstantView {
            url,
            page_id: None,
            anchor: None,
        });
    }

    pub(crate) fn on_external_handoff_ok(&self, browser_name: String) {
        self.mutate(|st| {
            st.chooser = None;
            st.error = None;
            st.status_message = Some(format!("Opened link in {browser_name}"));
        });
    }

    pub(crate) fn on_external_handoff_error(&self, reason: String) {
        self.mutate(|st| {
            st.error = Some(reason);
        });
    }

    pub(crate) fn on_minimize_active(&self) {
        self.mutate(InAppBrowserState::minimize_active);
    }

    pub(crate) fn on_reopen_tab(&self, tab_id: u64) {
        self.mutate(|st| st.reopen_tab(tab_id));
    }

    pub(crate) fn on_close_tab(&self, tab_id: u64) {
        self.mutate(|st| st.close_tab(tab_id));
    }

    pub(crate) fn on_navigate_active(&self, url: String, title: Option<String>) {
        self.mutate(|st| st.navigate_active(url, title));
    }

    pub(crate) fn on_go_back(&self) -> Option<String> {
        let mut target = None;
        self.mutate(|st| {
            target = st.go_back_active();
        });
        target
    }

    pub(crate) fn on_go_forward(&self) -> Option<String> {
        let mut target = None;
        self.mutate(|st| {
            target = st.go_forward_active();
        });
        target
    }

    pub(crate) fn on_record_download(
        &self,
        tab_id: u64,
        file_name: String,
        url: String,
        size_bytes: u64,
        status: BrowserDownloadStatus,
    ) {
        self.mutate(|st| st.record_download(tab_id, file_name, url, size_bytes, status));
    }
}
