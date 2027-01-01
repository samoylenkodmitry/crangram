//! A selection belongs to one measured report, even when taps race a refresh.

use std::{collections::BTreeSet, sync::Arc};

use coroflow::StateFlow;
use crangram_client::{
    ChatId, ClientCommand,
    client::storage_usage::{FileCacheLimit, StorageKind, StorageUsage},
};

use super::SettingsViewModel;
use crate::presentation::SettingsPage;

#[derive(Clone, PartialEq, Eq)]
pub(crate) enum StorageState {
    Loading,
    Ready(StorageBrowser),
    Review(StorageBrowser),
    Limit {
        browser: StorageBrowser,
        failed: bool,
    },
    ConfirmClear {
        report: Arc<StorageUsage>,
        chat: ChatId,
    },
    Unavailable,
}

impl StorageState {
    pub(super) fn report(&self) -> Option<&StorageUsage> {
        match self {
            Self::Ready(browser) | Self::Review(browser) | Self::Limit { browser, .. } => {
                Some(&browser.report)
            }
            Self::ConfirmClear { report, .. } => Some(report),
            Self::Loading | Self::Unavailable => None,
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct StorageBrowser {
    pub(crate) report: Arc<StorageUsage>,
    pub(crate) kind: Option<StorageKind>,
    pub(crate) visible: Arc<[usize]>,
    pub(crate) sizes: [u64; 4],
    pub(crate) selected: Arc<BTreeSet<usize>>,
}

impl StorageBrowser {
    fn new(report: Arc<StorageUsage>, kind: Option<StorageKind>) -> Self {
        let mut sizes = [0_u64; 4];
        for item in &report.items {
            let slot = match item.kind() {
                StorageKind::Media => 1,
                StorageKind::Files => 2,
                StorageKind::Music => 3,
            };
            sizes[slot] += item.bytes();
        }
        sizes[0] = report.total_bytes().saturating_sub(sizes.iter().sum());
        let mut browser = Self {
            sizes,
            report,
            kind: None,
            visible: Arc::default(),
            selected: Arc::default(),
        };
        browser.show(kind);
        browser
    }

    fn show(&mut self, kind: Option<StorageKind>) {
        self.kind = kind;
        self.visible = self
            .report
            .items
            .iter()
            .enumerate()
            .filter_map(|(index, item)| (Some(item.kind()) == kind).then_some(index))
            .collect();
    }

    pub(crate) fn selected_bytes(&self) -> u64 {
        self.selected
            .iter()
            .map(|&i| self.report.items[i].bytes())
            .sum()
    }
}

impl SettingsViewModel {
    pub(crate) fn storage(&self) -> StateFlow<StorageState> {
        self.storage.as_state_flow()
    }

    pub(crate) fn on_open_storage(&self) {
        self.page.set(SettingsPage::Storage);
        self.on_refresh_storage();
    }

    pub(crate) fn on_refresh_storage(&self) {
        let kind = match self.storage.value() {
            StorageState::Loading => return,
            StorageState::Ready(browser) | StorageState::Review(browser) => browser.kind,
            _ => None,
        };
        self.measure_storage(kind, None);
    }

    pub(crate) fn on_edit_file_limit(&self) {
        if let StorageState::Ready(browser) = self.storage.value()
            && browser.selected.is_empty()
            && browser.report.files.is_some()
        {
            self.storage.set(StorageState::Limit {
                browser,
                failed: false,
            });
        }
    }

    pub(crate) fn on_cancel_file_limit(&self) {
        if let StorageState::Limit { browser, .. } = self.storage.value() {
            self.storage.set(StorageState::Ready(browser));
        }
    }

    pub(crate) fn on_apply_file_limit(&self, limit: FileCacheLimit) {
        if let StorageState::Limit { browser, .. } = self.storage.value()
            && browser
                .report
                .files
                .is_some_and(|files| files.limit != limit)
            && browser.report.account == self.telegram.accounts().value().active_account
        {
            self.measure_storage(browser.kind, Some((limit, browser)));
        }
    }

    fn measure_storage(
        &self,
        kind: Option<StorageKind>,
        change: Option<(FileCacheLimit, StorageBrowser)>,
    ) {
        self.storage.set(StorageState::Loading);
        let target = self.storage.clone();
        let page = self.page.clone();
        let repo = self.telegram.clone();
        self.scope.launch(async move {
            let usage = repo
                .storage_usage(change.as_ref().map(|(limit, _)| *limit))
                .await;
            let active = repo.accounts().value().active_account;
            let next = if page.value() != SettingsPage::Storage {
                StorageState::Unavailable
            } else if let Some(report) = usage.filter(|report| report.account == active) {
                StorageState::Ready(StorageBrowser::new(report, kind))
            } else if let Some((_, browser)) = change
                && browser.report.account == active
            {
                StorageState::Limit {
                    browser,
                    failed: true,
                }
            } else {
                StorageState::Unavailable
            };
            target.set(next);
        });
    }

    pub(crate) fn on_request_clear_chat(&self, chat: ChatId) {
        if let StorageState::Ready(browser) = self.storage.value()
            && browser.kind.is_none()
            && browser.selected.is_empty()
            && !chat.is_secret()
            && browser.report.account == self.telegram.accounts().value().active_account
            && browser.report.chats.iter().any(|row| row.chat == chat)
        {
            self.storage.set(StorageState::ConfirmClear {
                report: browser.report,
                chat,
            });
        }
    }

    pub(crate) fn on_cancel_clear_chat(&self) {
        if let StorageState::ConfirmClear { report, .. } = self.storage.value() {
            self.storage
                .set(StorageState::Ready(StorageBrowser::new(report, None)));
        }
    }

    pub(crate) fn on_confirm_clear_chat(&self, selected: ChatId) {
        if let StorageState::ConfirmClear { report, chat } = self.storage.value()
            && chat == selected
        {
            if report.account == self.telegram.accounts().value().active_account {
                self.telegram.dispatch(ClientCommand::ClearChatCache(chat));
            }
            self.on_refresh_storage();
        }
    }

    pub(crate) fn on_storage_tab(&self, kind: Option<StorageKind>) {
        if let StorageState::Ready(mut browser) = self.storage.value() {
            browser.show(kind);
            self.storage.set(StorageState::Ready(browser));
        }
    }

    pub(crate) fn on_select_cached(&self, report: &Arc<StorageUsage>, index: usize) {
        if let StorageState::Ready(mut browser) = self.storage.value()
            && Arc::ptr_eq(&browser.report, report)
            && browser.visible.binary_search(&index).is_ok()
        {
            let selection = Arc::make_mut(&mut browser.selected);
            if !selection.remove(&index) {
                selection.insert(index);
            }
            self.storage.set(StorageState::Ready(browser));
        }
    }

    pub(crate) fn on_review_cached(&self) {
        if let StorageState::Ready(browser) = self.storage.value()
            && !browser.selected.is_empty()
        {
            self.storage.set(StorageState::Review(browser));
        }
    }

    pub(crate) fn on_cancel_cached(&self) {
        match self.storage.value() {
            StorageState::Review(browser) => self.storage.set(StorageState::Ready(browser)),
            StorageState::Ready(mut browser) => {
                browser.selected = Arc::default();
                self.storage.set(StorageState::Ready(browser));
            }
            _ => {}
        }
    }

    pub(crate) fn on_remove_cached(&self, shown: &StorageBrowser) {
        if let StorageState::Review(browser) = self.storage.value()
            && Arc::ptr_eq(&browser.report, &shown.report)
            && browser.selected == shown.selected
            && !browser.selected.is_empty()
            && browser.report.account == self.telegram.accounts().value().active_account
        {
            let items = browser
                .selected
                .iter()
                .map(|&i| browser.report.items[i].clone())
                .collect();
            self.telegram
                .dispatch(ClientCommand::ClearCachedItems(items));
            self.on_refresh_storage();
        }
    }
}
