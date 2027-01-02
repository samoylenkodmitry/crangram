// Store-scoped ViewModel for automatic media download rules per network
// and local data usage totals / reset (M13).

use std::sync::Arc;

use coroflow::{FlowExt, MainScope, MutableStateFlow, SharingStarted, StateFlow, combine3};
use crangram_client::{
    AutoDownloadRuleSet, CacheRetention, CacheScope, ChatId, ClientCommand, DataUsageSettingsState,
    NetworkKind,
};

use crate::data::TelegramRepository;

#[derive(Clone, PartialEq)]
pub(crate) struct RetentionChat {
    pub(crate) chat: ChatId,
    pub(crate) title: String,
    pub(crate) window: Option<CacheRetention>,
    pub(crate) inherited: Option<CacheRetention>,
}

pub(crate) struct DataUsageViewModel {
    telegram: TelegramRepository,
    query: MutableStateFlow<String>,
    chats: StateFlow<Arc<[RetentionChat]>>,
    _scope: MainScope,
}

impl DataUsageViewModel {
    pub(crate) fn new(scope: MainScope, telegram: TelegramRepository) -> Self {
        let query = MutableStateFlow::new(String::new());
        let chats = combine3(
            telegram.dialogs(),
            telegram.data_usage(),
            query.as_state_flow(),
            |dialogs, usage, query| {
                let filter = query.trim().to_lowercase();
                let mut rows = Vec::new();
                let mut seen = std::collections::HashSet::new();
                for dialog in dialogs.dialogs.iter() {
                    if dialog.id.is_secret() || !seen.insert(dialog.id) {
                        continue;
                    }
                    if filter.is_empty() || dialog.title.to_lowercase().contains(&filter) {
                        rows.push(RetentionChat {
                            chat: dialog.id,
                            title: dialog.title.clone(),
                            window: usage
                                .cache_exceptions
                                .get(&CacheScope::Chat(dialog.id))
                                .copied(),
                            inherited: CacheScope::for_dialog(dialog)
                                .map(|kind| usage.category_retention(kind)),
                        });
                    }
                }
                // An unloaded chat must still allow an existing exception to be removed.
                if filter.is_empty() {
                    for (&scope, &window) in &usage.cache_exceptions {
                        if let CacheScope::Chat(chat) = scope
                            && !seen.contains(&chat)
                        {
                            rows.push(RetentionChat {
                                chat,
                                title: "Unavailable chat".into(),
                                window: Some(window),
                                inherited: None,
                            });
                        }
                    }
                }
                rows.sort_by_key(|entry| entry.window.is_none());
                Arc::<[RetentionChat]>::from(rows)
            },
        )
        .state_in(
            &scope,
            SharingStarted::while_subscribed(std::time::Duration::ZERO),
            Arc::from([]),
        );
        Self {
            telegram,
            query,
            chats,
            _scope: scope,
        }
    }

    pub(crate) fn chats(&self) -> StateFlow<Arc<[RetentionChat]>> {
        self.chats.clone()
    }

    pub(crate) fn on_filter(&self, text: String) {
        self.query.set(text);
    }

    pub(crate) fn on_exception(&self, scope: CacheScope, retention: Option<CacheRetention>) {
        self.telegram
            .dispatch(ClientCommand::SetCacheException { scope, retention });
    }

    pub(crate) fn state(&self) -> StateFlow<Arc<DataUsageSettingsState>> {
        self.telegram.data_usage()
    }

    pub(crate) fn on_load(&self) {
        self.telegram
            .dispatch(ClientCommand::LoadAutoDownloadSettings);
    }

    pub(crate) fn on_autoplay(&self, change: crangram_client::AutoplayMedia) {
        self.telegram
            .dispatch(ClientCommand::SetMediaAutoplay(change));
    }

    pub(crate) fn on_set_active_network(&self, network: NetworkKind) {
        self.telegram
            .dispatch(ClientCommand::SetActiveNetwork(network));
    }

    pub(crate) fn on_save_rules(&self, network: NetworkKind, rules: AutoDownloadRuleSet) {
        self.telegram
            .dispatch(ClientCommand::SaveAutoDownloadRules { network, rules });
    }

    pub(crate) fn on_reset_usage(&self) {
        self.telegram.dispatch(ClientCommand::ResetDataUsage);
    }

    pub(crate) fn on_set_cache_retention(&self, retention: CacheRetention) {
        self.telegram
            .dispatch(ClientCommand::SetCacheRetention(retention));
    }

    pub(crate) fn on_prune_expired_cache(&self) {
        self.telegram.dispatch(ClientCommand::PruneExpiredCache);
    }
}
