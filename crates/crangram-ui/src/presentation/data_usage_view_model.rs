// Store-scoped ViewModel for automatic media download rules per network
// and local data usage totals / reset (M13).

use std::sync::Arc;

use coroflow::{MainScope, StateFlow};
use crangram_client::{
    AutoDownloadRuleSet, CacheRetention, ClientCommand, DataUsageSettingsState, NetworkKind,
};

use crate::data::TelegramRepository;

pub(crate) struct DataUsageViewModel {
    telegram: TelegramRepository,
}

impl DataUsageViewModel {
    pub(crate) fn new(_scope: MainScope, telegram: TelegramRepository) -> Self {
        Self { telegram }
    }

    pub(crate) fn state(&self) -> StateFlow<Arc<DataUsageSettingsState>> {
        self.telegram.data_usage()
    }

    pub(crate) fn on_load(&self) {
        self.telegram
            .dispatch(ClientCommand::LoadAutoDownloadSettings);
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
