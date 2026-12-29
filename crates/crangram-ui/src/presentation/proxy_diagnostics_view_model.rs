// Store-scoped ViewModel for proxy configuration, per-network policy,
// connection diagnostics, and visible stale access recovery (X05).

use std::sync::Arc;

use coroflow::{MainScope, StateFlow};
use crangram_client::{
    ClientCommand, ProxyDiagnosticsState, ProxyDraft, ProxyEnableAction, ProxyNetworkProfile,
};

use crate::data::TelegramRepository;

pub(crate) struct ProxyDiagnosticsViewModel {
    telegram: TelegramRepository,
}

impl ProxyDiagnosticsViewModel {
    pub(crate) fn new(_scope: MainScope, telegram: TelegramRepository) -> Self {
        Self { telegram }
    }

    pub(crate) fn state(&self) -> StateFlow<Arc<ProxyDiagnosticsState>> {
        self.telegram.proxy_diagnostics()
    }

    pub(crate) fn on_add_proxy(&self, draft: ProxyDraft) {
        self.telegram.dispatch(ClientCommand::AddProxy(draft));
    }

    pub(crate) fn on_remove_proxy(&self, proxy_id: u64) {
        self.telegram.dispatch(ClientCommand::RemoveProxy(proxy_id));
    }

    pub(crate) fn on_select_proxy(&self, proxy_id: u64) {
        self.telegram.dispatch(ClientCommand::SelectProxy(proxy_id));
    }

    pub(crate) fn on_set_use_proxy(&self, action: ProxyEnableAction) {
        self.telegram.dispatch(ClientCommand::SetUseProxy(action));
    }

    pub(crate) fn on_set_network_profile(&self, profile: ProxyNetworkProfile) {
        self.telegram
            .dispatch(ClientCommand::SetProxyNetworkProfile(profile));
    }

    pub(crate) fn on_probe_proxy(&self, proxy_id: u64) {
        self.telegram.dispatch(ClientCommand::ProbeProxy(proxy_id));
    }

    pub(crate) fn on_run_diagnostics(&self) {
        self.telegram
            .dispatch(ClientCommand::RunConnectionDiagnostics);
    }

    pub(crate) fn on_recover_stale_access(&self) {
        self.telegram.dispatch(ClientCommand::RecoverStaleAccess);
    }
}
