//! Profile tabs and paging for one open profile.
use std::{collections::BTreeSet, sync::Arc};

use coroflow::{MainScope, MutableStateFlow, StateFlow};
use crangram_client::{ChatId, ClientCommand, HistoryDay, SharedMediaTab};

use crate::data::TelegramRepository;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum InfoTabMode {
    Shared,
    Members,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) enum MediaAction {
    Browse,
    Date(HistoryDay),
    Select(Arc<BTreeSet<i32>>),
    Forward(Arc<BTreeSet<i32>>),
}

pub(crate) struct SharedMediaViewModel {
    action: MutableStateFlow<MediaAction>,
    _scope: MainScope,
    chat: ChatId,
    telegram: TelegramRepository,
    mode: MutableStateFlow<InfoTabMode>,
}

impl SharedMediaViewModel {
    pub(crate) fn new(scope: MainScope, chat: ChatId, telegram: TelegramRepository) -> Self {
        Self {
            _scope: scope,
            action: MutableStateFlow::new(MediaAction::Browse),
            chat,
            telegram,
            mode: MutableStateFlow::new(InfoTabMode::Shared),
        }
    }

    pub(crate) fn mode(&self) -> StateFlow<InfoTabMode> {
        self.mode.as_state_flow()
    }

    pub(crate) fn action(&self) -> StateFlow<MediaAction> {
        self.action.as_state_flow()
    }
    pub(crate) fn on_browse(&self) {
        self.action.set(MediaAction::Browse);
    }
    pub(crate) fn calendar(
        &self,
        scope: MainScope,
        tab: SharedMediaTab,
    ) -> super::CalendarViewModel {
        super::CalendarViewModel::new(
            scope,
            crangram_client::CalendarSource::Shared(self.chat, tab),
            self.telegram.clone(),
        )
    }
    pub(crate) fn on_calendar(&self, current: Option<HistoryDay>) {
        if let Some(day) =
            current.or_else(|| HistoryDay::from_unix_seconds(crangram_client::schedule_now()))
        {
            self.action.set(MediaAction::Date(day));
        }
    }
    pub(crate) fn on_through(&self, tab: SharedMediaTab, through: Option<HistoryDay>) {
        self.on_browse();
        self.telegram.dispatch(ClientCommand::SharedMediaThrough {
            chat: self.chat,
            tab,
            through,
        });
    }
    pub(crate) fn on_select(&self) {
        self.action.set(MediaAction::Select(Arc::default()));
    }
    pub(crate) fn on_toggle(&self, id: i32) {
        if let MediaAction::Select(mut selected) = self.action.value() {
            let ids = Arc::make_mut(&mut selected);
            if !ids.insert(id) {
                ids.remove(&id);
            }
            self.action.set(MediaAction::Select(selected));
        }
    }
    pub(crate) fn on_forward(&self) {
        if let MediaAction::Select(ids) = self.action.value()
            && !ids.is_empty()
        {
            self.action.set(MediaAction::Forward(ids));
        }
    }
    pub(crate) fn on_members(&self) {
        self.on_browse();
        self.mode.set(InfoTabMode::Members);
    }

    pub(crate) fn on_tab(&self, tab: SharedMediaTab) {
        self.on_browse();
        self.mode.set(InfoTabMode::Shared);
        self.telegram.dispatch(ClientCommand::LoadSharedMedia {
            chat: self.chat,
            tab,
        });
    }

    pub(crate) fn on_more(&self, tab: SharedMediaTab) {
        if self.mode.value() == InfoTabMode::Shared {
            self.telegram.dispatch(ClientCommand::LoadOlderSharedMedia {
                chat: self.chat,
                tab,
            });
        }
    }
}
