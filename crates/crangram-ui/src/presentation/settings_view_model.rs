// ViewModel for the Settings dialog: profile, connection metadata, active sessions, theme, and API credentials.

use std::{sync::Arc, time::Duration};

use coroflow::{FlowExt, MainScope, MutableStateFlow, SharingStarted, StateFlow, combine4};
use crangram_client::model::{
    AccountProfile, ActiveSessionSummary, BlockAction, BlockedPeers, ChatId, ClientCommand,
    ConnectionStatus,
};
use crangram_mtproto::Environment;

use crate::data::{
    AppServices, Appearance, AppearanceRepository, AuthSlice, Backdrop, GlassTint, SessionsSlice,
    TelegramRepository,
};

const STOP_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct SettingsViewData {
    pub(crate) profile: Option<AccountProfile>,
    pub(crate) connection: ConnectionStatus,
    pub(crate) active_dc_id: i16,
    pub(crate) active_layer: i32,
    pub(crate) saved_api_id: Option<i32>,
    pub(crate) dark_theme_override: Option<bool>,
    pub(crate) sessions: Arc<[ActiveSessionSummary]>,
    pub(crate) sessions_loading: bool,
    pub(crate) websites: Arc<crangram_client::WebsiteAccess>,
}

fn build_settings_state(
    profile: &Option<AccountProfile>,
    connection: &ConnectionStatus,
    auth: &AuthSlice,
    sessions: &SessionsSlice,
) -> SettingsViewData {
    SettingsViewData {
        profile: profile.clone(),
        connection: connection.clone(),
        active_dc_id: auth.active_dc_id,
        active_layer: auth.active_layer,
        saved_api_id: auth.saved_api_id,
        dark_theme_override: auth.dark_theme_override,
        sessions: Arc::clone(&sessions.sessions),
        sessions_loading: sessions.loading,
        websites: Arc::clone(&sessions.websites),
    }
}

pub(crate) struct SettingsViewModel {
    telegram: TelegramRepository,
    appearance: AppearanceRepository,
    ui_state: StateFlow<SettingsViewData>,
    page: MutableStateFlow<super::SettingsPage>,
    _scope: MainScope,
}

impl SettingsViewModel {
    pub(crate) fn new(scope: MainScope, services: &AppServices) -> Self {
        let telegram = services.telegram.clone();
        let initial = build_settings_state(
            &telegram.profile().value(),
            &telegram.connection().value(),
            &telegram.auth().value(),
            &telegram.sessions().value(),
        );
        let ui_state = combine4(
            telegram.profile(),
            telegram.connection(),
            telegram.auth(),
            telegram.sessions(),
            build_settings_state,
        )
        .state_in(
            &scope,
            SharingStarted::while_subscribed(STOP_TIMEOUT),
            initial,
        );

        Self {
            page: MutableStateFlow::new(super::SettingsPage::Overview),
            telegram,
            appearance: services.appearance.clone(),
            ui_state,
            _scope: scope,
        }
    }

    pub(crate) fn ui_state(&self) -> StateFlow<SettingsViewData> {
        self.ui_state.clone()
    }

    pub(crate) fn appearance(&self) -> StateFlow<Appearance> {
        self.appearance.look()
    }

    pub(crate) fn on_backdrop(&self, backdrop: Backdrop) {
        let look = self.appearance.look().value();
        self.appearance.choose(Appearance { backdrop, ..look });
    }

    pub(crate) fn on_tint(&self, tint: GlassTint) {
        let look = self.appearance.look().value();
        self.appearance.choose(Appearance { tint, ..look });
    }

    pub(crate) fn on_set_theme(&self, override_dark: Option<bool>) {
        self.telegram
            .dispatch(ClientCommand::SetThemeOverride(override_dark));
    }

    pub(crate) fn on_update_profile(&self, first_name: String, last_name: String, about: String) {
        self.telegram.dispatch(ClientCommand::UpdateProfile {
            first_name,
            last_name,
            about,
        });
    }

    pub(crate) fn on_save_api_credentials(&self, api_id: i32, api_hash: String, env: Environment) {
        self.telegram.dispatch(ClientCommand::SetApiCredentials {
            api_id,
            api_hash,
            env,
        });
    }

    pub(crate) fn on_open_saved_messages(&self, user_id: i64) {
        self.telegram
            .dispatch(ClientCommand::OpenChat(Some(ChatId::User(user_id))));
    }

    pub(crate) fn page(&self) -> StateFlow<super::SettingsPage> {
        self.page.as_state_flow()
    }

    pub(crate) fn on_open_websites(&self) {
        self.page.set(super::SettingsPage::Websites);
        self.on_refresh_websites();
    }

    pub(crate) fn on_refresh_websites(&self) {
        if !self.telegram.sessions().value().websites.status.busy() {
            self.telegram.dispatch(ClientCommand::LoadWebsites);
        }
    }

    pub(crate) fn on_revoke_website(&self, target: crangram_client::WebsiteRevocation) {
        let current = self.telegram.sessions().value();
        if self.page.value() == super::SettingsPage::Websites && !current.websites.status.busy() {
            self.telegram.dispatch(ClientCommand::RevokeWebsite(target));
        }
    }

    pub(crate) fn blocked(&self) -> StateFlow<Arc<BlockedPeers>> {
        self.telegram.blocked()
    }

    pub(crate) fn on_open_blocked(&self) {
        self.page.set(super::SettingsPage::Blocked);
        self.on_refresh_blocked();
    }

    pub(crate) fn on_overview(&self) {
        self.page.set(super::SettingsPage::Overview);
    }

    pub(crate) fn on_refresh_blocked(&self) {
        self.telegram.dispatch(ClientCommand::LoadBlocked);
    }

    pub(crate) fn on_more_blocked(&self) {
        self.telegram.dispatch(ClientCommand::LoadMoreBlocked);
    }

    pub(crate) fn on_unblock(&self, chat: ChatId) {
        let list = self.blocked().value();
        if !list.status.busy() && list.peers.iter().any(|p| p.chat == chat) {
            self.telegram.dispatch(ClientCommand::UpdateUserBlock {
                chat,
                action: BlockAction::Unblock,
            });
        }
    }

    pub(crate) fn reactions(&self) -> StateFlow<crate::data::ReactionsSlice> {
        self.telegram.reactions()
    }

    pub(crate) fn on_load_reaction_catalog(&self) {
        self.telegram.dispatch(ClientCommand::LoadReactionCatalog);
    }

    pub(crate) fn on_set_default_reaction(&self, reaction: crangram_client::ReactionKind) {
        self.telegram
            .dispatch(ClientCommand::SetDefaultReaction(reaction));
    }

    pub(crate) fn on_load_sessions(&self) {
        self.telegram.dispatch(ClientCommand::LoadActiveSessions);
    }

    pub(crate) fn on_device_setting(&self, hash: i64, setting: crangram_client::DeviceSetting) {
        self.telegram
            .dispatch(ClientCommand::ChangeDevice { hash, setting });
    }

    pub(crate) fn on_terminate_session(&self, hash: i64) {
        self.telegram
            .dispatch(ClientCommand::TerminateSession(hash));
    }

    pub(crate) fn on_terminate_other_sessions(&self) {
        self.telegram
            .dispatch(ClientCommand::TerminateOtherSessions);
    }

    pub(crate) fn on_clear_cache(&self) {
        self.telegram.dispatch(ClientCommand::ClearCache);
    }

    pub(crate) fn top_peers(&self) -> StateFlow<crangram_client::TopPeersState> {
        self.telegram.top_peers()
    }

    pub(crate) fn on_set_top_peers_enabled(&self, enabled: bool) {
        self.telegram
            .dispatch(ClientCommand::SetTopPeersEnabled(enabled));
    }

    pub(crate) fn on_clear_all_top_peers(&self) {
        self.telegram.dispatch(ClientCommand::ClearAllTopPeers);
    }

    pub(crate) fn on_refresh_top_peers(&self) {
        self.telegram.dispatch(ClientCommand::RefreshTopPeers);
    }

    pub(crate) fn on_log_out(&self) {
        self.telegram.dispatch(ClientCommand::LogOut);
    }
}
