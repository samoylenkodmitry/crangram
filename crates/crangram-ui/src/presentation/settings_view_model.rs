// ViewModel for the Settings dialog: profile, connection metadata, active sessions, theme, and API credentials.

use std::{sync::Arc, time::Duration};

use coroflow::{FlowExt, MainScope, MutableStateFlow, SharingStarted, StateFlow, combine4};
use crangram_client::model::{
    AccountProfile, ActiveSessionSummary, BlockAction, BlockedPeers, ChatId, ClientCommand,
    ConnectionStatus, DownloadAction, DownloadBatch, FileProgress,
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

use super::InactivityEditor;

#[derive(Clone, PartialEq, Eq)]
pub(crate) enum StorageState {
    Loading,
    Ready(Arc<crangram_client::client::storage_usage::StorageUsage>),
    ConfirmClear {
        report: Arc<crangram_client::client::storage_usage::StorageUsage>,
        chat: ChatId,
    },
    Unavailable,
}

pub(crate) struct SettingsViewModel {
    storage: MutableStateFlow<StorageState>,
    inactivity_editor: MutableStateFlow<InactivityEditor>,
    telegram: TelegramRepository,
    appearance: AppearanceRepository,
    ui_state: StateFlow<SettingsViewData>,
    page: MutableStateFlow<super::SettingsPage>,
    showing_folders: MutableStateFlow<bool>,
    contacts_import_error: MutableStateFlow<Option<String>>,
    showing_privacy: MutableStateFlow<bool>,
    scope: MainScope,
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

        let storage = MutableStateFlow::new(StorageState::Unavailable);
        let visible = storage.clone();
        let accounts = telegram.accounts();
        scope.launch(async move {
            accounts
                .map(|accounts| accounts.active_account)
                .distinct_until_changed()
                .collect(move |account| {
                    if let StorageState::Ready(report) | StorageState::ConfirmClear { report, .. } =
                        visible.value()
                        && report.account != account
                    {
                        visible.set(StorageState::Unavailable);
                    }
                })
                .await;
        });

        Self {
            page: MutableStateFlow::new(super::SettingsPage::Overview),
            showing_folders: MutableStateFlow::new(false),
            contacts_import_error: MutableStateFlow::new(None),
            showing_privacy: MutableStateFlow::new(false),
            telegram,
            appearance: services.appearance.clone(),
            inactivity_editor: MutableStateFlow::new(InactivityEditor::Closed),
            ui_state,
            storage,
            scope,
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

    pub(crate) fn on_open_link(&self, page: crangram_client::SettingsLink) {
        use crangram_client::SettingsLink as Link;
        match page {
            Link::Section(section) => {
                self.page.set(super::SettingsPage::Section(section));
                if section == crangram_client::SettingsSection::Devices {
                    self.on_load_sessions();
                }
            }
            Link::Storage => self.on_open_storage(),
            Link::Folders => self.on_open_folders(),
            Link::Blocked => self.on_open_blocked(),
            Link::Privacy => self.on_open_privacy(),
            Link::Websites => self.on_open_websites(),
            Link::Stars => self.on_open_stars_history(),
            _ => {}
        }
    }

    pub(crate) fn on_open_saved_messages(&self, user_id: i64) {
        self.telegram
            .dispatch(ClientCommand::OpenChat(Some(ChatId::User(user_id))));
    }

    pub(crate) fn page(&self) -> StateFlow<super::SettingsPage> {
        self.page.as_state_flow()
    }

    pub(crate) fn storage(&self) -> StateFlow<StorageState> {
        self.storage.as_state_flow()
    }

    pub(crate) fn on_open_storage(&self) {
        self.page.set(super::SettingsPage::Storage);
        self.on_refresh_storage();
    }

    pub(crate) fn on_refresh_storage(&self) {
        if self.storage.value() == StorageState::Loading {
            return;
        }
        self.storage.set(StorageState::Loading);
        let target = self.storage.clone();
        let repo = self.telegram.clone();
        self.scope.launch(async move {
            let usage = repo
                .storage_usage()
                .await
                .filter(|report| report.account == repo.accounts().value().active_account);
            target.set(usage.map_or(StorageState::Unavailable, StorageState::Ready));
        });
    }

    pub(crate) fn on_request_clear_chat(&self, chat: ChatId) {
        if let StorageState::Ready(report) = self.storage.value()
            && !chat.is_secret()
            && report.account == self.telegram.accounts().value().active_account
            && report.chats.iter().any(|row| row.chat == chat)
        {
            self.storage
                .set(StorageState::ConfirmClear { report, chat });
        }
    }

    pub(crate) fn on_cancel_clear_chat(&self) {
        if let StorageState::ConfirmClear { report, .. } = self.storage.value() {
            self.storage.set(StorageState::Ready(report));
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

    pub(crate) fn on_open_downloads(&self) {
        self.page.set(super::SettingsPage::Downloads);
    }

    pub(crate) fn downloads(&self) -> StateFlow<Arc<[FileProgress]>> {
        self.telegram.downloads()
    }

    pub(crate) fn on_download_batch(&self, files: Arc<[FileProgress]>, action: DownloadBatch) {
        if self.page.value() == super::SettingsPage::Downloads {
            self.telegram
                .dispatch(ClientCommand::ManageDownloads { files, action });
        }
    }

    pub(crate) fn on_download(
        &self,
        chat: ChatId,
        message_id: i64,
        document_id: i64,
        action: DownloadAction,
    ) {
        if self.page.value() == super::SettingsPage::Downloads {
            self.telegram.dispatch(ClientCommand::ManageDownload {
                chat,
                message_id,
                document_id,
                action,
            });
        }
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

    pub(crate) fn showing_folders(&self) -> StateFlow<bool> {
        self.showing_folders.as_state_flow()
    }

    pub(crate) fn dialogs(&self) -> StateFlow<crate::data::DialogsSlice> {
        self.telegram.dialogs()
    }

    pub(crate) fn on_open_folders(&self) {
        self.showing_folders.set(true);
        self.on_load_account_limits();
    }

    pub(crate) fn on_close_folders(&self) {
        self.showing_folders.set(false);
    }

    pub(crate) fn on_set_default_launch_folder(&self, folder_id: Option<i32>) {
        self.telegram
            .dispatch(ClientCommand::SetDefaultLaunchFolder(folder_id));
    }

    pub(crate) fn on_folder_tags_enabled(&self, enabled: bool) {
        self.telegram
            .dispatch(ClientCommand::SetFolderTags(if enabled {
                crangram_client::FolderTagVisibility::Show
            } else {
                crangram_client::FolderTagVisibility::Hide
            }));
    }

    pub(crate) fn on_save_folder(
        &self,
        original: Option<Arc<crangram_client::FolderRule>>,
        rule: crangram_client::FolderRule,
    ) {
        self.telegram.dispatch(match original {
            Some(original) => ClientCommand::EditFolder { original, rule },
            None => ClientCommand::SaveFolder(rule),
        });
    }

    pub(crate) fn on_delete_folder(&self, id: i32) {
        self.telegram.dispatch(ClientCommand::DeleteFolder(id));
    }

    pub(crate) fn on_reorder_folders(&self, order: Vec<i32>) {
        self.telegram.dispatch(ClientCommand::ReorderFolders(order));
    }

    pub(crate) fn showing_privacy(&self) -> StateFlow<bool> {
        self.showing_privacy.as_state_flow()
    }

    pub(crate) fn privacy_settings(&self) -> StateFlow<crangram_client::PrivacySettingsState> {
        self.telegram.privacy_settings()
    }

    pub(crate) fn dialogs_slice(&self) -> StateFlow<crate::data::DialogsSlice> {
        self.telegram.dialogs()
    }

    /// Keep server exceptions available even after a dialog or contact disappears locally.
    pub(crate) fn privacy_choices(
        rule: &crangram_client::PrivacyRuleView,
        dialogs: &crate::data::DialogsSlice,
    ) -> Vec<crangram_client::PrivacyPeerEntry> {
        use crangram_client::PrivacyPeerEntry;
        let mut seen = std::collections::HashSet::new();
        let mut rows = Vec::new();
        let mut add = |id, is_chat, name: &str| {
            if seen.insert((is_chat, id)) {
                rows.push(PrivacyPeerEntry {
                    id,
                    is_chat,
                    name: name.to_owned(),
                });
            }
        };
        for entry in rule
            .always_allow_users
            .iter()
            .chain(&rule.never_allow_users)
            .chain(&rule.always_allow_chats)
            .chain(&rule.never_allow_chats)
        {
            add(entry.id, entry.is_chat, &entry.name);
        }
        for contact in dialogs.contacts.iter() {
            add(contact.user_id, false, &contact.name);
        }
        for dialog in dialogs.dialogs.iter() {
            match dialog.id {
                ChatId::User(id) => add(id, false, &dialog.title),
                ChatId::Group(id) | ChatId::Channel(id) => add(id, true, &dialog.title),
                ChatId::Secret(_) => {}
            }
        }
        rows
    }

    pub(crate) fn on_open_privacy(&self) {
        self.showing_privacy.set(true);
        self.on_load_privacy_settings();
    }

    pub(crate) fn on_close_privacy(&self) {
        self.showing_privacy.set(false);
    }

    pub(crate) fn on_load_privacy_settings(&self) {
        self.telegram.dispatch(ClientCommand::LoadPrivacySettings);
    }

    pub(crate) fn on_load_privacy_setting(&self, kind: crangram_client::PrivacySettingKind) {
        self.telegram
            .dispatch(ClientCommand::LoadPrivacySetting(kind));
    }

    pub(crate) fn on_set_privacy_setting(&self, update: crangram_client::PrivacyRuleUpdate) {
        self.telegram
            .dispatch(ClientCommand::SetPrivacySetting(update));
    }

    pub(crate) fn blocked(&self) -> StateFlow<Arc<BlockedPeers>> {
        self.telegram.blocked()
    }

    pub(crate) fn on_open_blocked(&self) {
        self.page.set(super::SettingsPage::Blocked);
        self.on_refresh_blocked();
    }

    pub(crate) fn on_overview(&self) {
        if self.page.value() == super::SettingsPage::StarsSubscriptions
            && let Some(review) = self.account_details().value().subscription_review
            && review.phase == crangram_client::SubscriptionPhase::Review
        {
            self.on_subscription(crangram_client::SubscriptionIntent::Cancel(review.key));
        }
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

    pub(crate) fn account_details(&self) -> StateFlow<crangram_client::SelfExtendedProfileState> {
        self.telegram.self_extended_profile()
    }

    pub(crate) fn on_change_business_link(
        &self,
        original: crangram_client::BusinessLink,
        change: crangram_client::BusinessLinkChange,
    ) {
        self.telegram
            .dispatch(ClientCommand::ChangeBusinessLink { original, change });
    }

    pub(crate) fn on_open_business_hours(&self) {
        self.page.set(super::SettingsPage::BusinessHours);
        self.telegram
            .dispatch(ClientCommand::LoadSelfExtendedProfile);
        self.telegram.dispatch(ClientCommand::LoadBusinessTimezones);
    }

    pub(crate) fn business_hours_editor(
        &self,
        scope: MainScope,
        previous: Option<crangram_client::BusinessSchedule>,
    ) -> super::BusinessHoursEditor {
        super::BusinessHoursEditor::new(scope, self.telegram.clone(), previous)
    }

    pub(crate) fn on_open_business_address(&self) {
        self.page.set(super::SettingsPage::BusinessAddress);
        self.telegram
            .dispatch(ClientCommand::LoadSelfExtendedProfile);
    }

    pub(crate) fn business_address_editor(
        &self,
        scope: MainScope,
        previous: Option<crangram_client::BusinessAddress>,
    ) -> super::BusinessAddressEditor {
        super::BusinessAddressEditor::new(scope, self.telegram.clone(), previous)
    }

    pub(crate) fn on_open_business_replies(&self) {
        self.page.set(super::SettingsPage::BusinessReplies);
        self.telegram
            .dispatch(ClientCommand::LoadSelfExtendedProfile);
        self.telegram.dispatch(ClientCommand::QuickReply(
            crangram_client::QuickReplyAction::Load,
        ));
    }

    pub(crate) fn business_reply_editor(
        &self,
        scope: MainScope,
        kind: super::ReplyKind,
        previous: Option<crangram_client::BusinessReply>,
    ) -> super::BusinessReplyEditor {
        super::BusinessReplyEditor::new(scope, self.telegram.clone(), kind, previous)
    }

    pub(crate) fn on_open_quick_replies(&self) {
        self.page.set(super::SettingsPage::QuickReplies);
    }

    pub(crate) fn quick_replies(&self, scope: MainScope) -> super::QuickRepliesViewModel {
        super::QuickRepliesViewModel::new(scope, self.telegram.clone(), None)
    }

    pub(crate) fn on_find_business_bot(&self, username: String, revision: u64) {
        self.telegram
            .dispatch(ClientCommand::FindBusinessBot { username, revision });
    }

    pub(crate) fn business_grant_editor(
        &self,
        scope: MainScope,
        bot: i64,
        revision: u64,
        initial: Option<crangram_client::BusinessBotGrant>,
    ) -> super::BusinessGrantEditor {
        super::BusinessGrantEditor::new(scope, self.telegram.clone(), bot, revision, initial)
    }

    pub(crate) fn on_open_business_bots(&self) {
        self.page.set(super::SettingsPage::BusinessBots);
        self.telegram.dispatch(ClientCommand::LoadBusinessBots);
    }

    pub(crate) fn on_disconnect_business_bot(&self, bot: i64, revision: u64) {
        self.telegram
            .dispatch(ClientCommand::DisconnectBusinessBot { bot, revision });
    }

    pub(crate) fn on_open_business_links(&self) {
        self.page.set(super::SettingsPage::BusinessLinks);
        self.telegram.dispatch(ClientCommand::LoadBusinessLinks);
    }

    pub(crate) fn on_create_business_link(&self, title: String, message: String) {
        self.telegram
            .dispatch(ClientCommand::CreateBusinessLink { title, message });
    }

    pub(crate) fn on_open_stars_history(&self) {
        self.page.set(super::SettingsPage::StarsHistory);
        self.on_load_stars_history(crangram_client::StarsPage::Latest);
    }

    pub(crate) fn on_open_stars_subscriptions(&self) {
        self.page.set(super::SettingsPage::StarsSubscriptions);
        self.on_load_stars_history(crangram_client::StarsPage::Latest);
    }

    pub(crate) fn on_subscription(&self, intent: crangram_client::SubscriptionIntent) {
        if self.page.value() == super::SettingsPage::StarsSubscriptions {
            self.telegram
                .dispatch(ClientCommand::ManageSubscription(intent));
        }
    }

    pub(crate) fn on_load_stars_history(&self, page: crangram_client::StarsPage) {
        let command = match self.page.value() {
            super::SettingsPage::StarsHistory => ClientCommand::LoadStarsHistory(page),
            super::SettingsPage::StarsSubscriptions => ClientCommand::LoadStarsSubscriptions(page),
            _ => return,
        };
        self.telegram.dispatch(command);
    }

    pub(crate) fn on_load_account_limits(&self) {
        self.telegram.dispatch(ClientCommand::LoadAccountLimits);
    }

    pub(crate) fn on_load_stars(&self) {
        self.telegram.dispatch(ClientCommand::LoadStarsBalance);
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

    pub(crate) fn on_accept_login_token(&self, uri: String) {
        self.telegram.dispatch(ClientCommand::AcceptLoginToken(uri));
    }

    pub(crate) fn inactivity_editor(&self) -> StateFlow<InactivityEditor> {
        self.inactivity_editor.as_state_flow()
    }

    pub(crate) fn inactivity(&self) -> StateFlow<crangram_client::AccountInactivity> {
        self.telegram.inactivity()
    }

    pub(crate) fn on_open_inactivity(&self) {
        self.inactivity_editor.set(InactivityEditor::Edit);
        self.telegram.dispatch(ClientCommand::LoadInactivity);
    }

    pub(crate) fn on_cancel_inactivity(&self) {
        self.inactivity_editor
            .set(match self.inactivity_editor.value() {
                InactivityEditor::Review { .. } => InactivityEditor::Edit,
                _ => InactivityEditor::Closed,
            });
    }

    pub(crate) fn proposed_days(&self, input: &str) -> Option<crangram_client::InactivityDays> {
        let current = self.inactivity().value().period()?;
        let clean = input.trim();
        if !clean.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        crangram_client::InactivityDays::new(clean.parse().ok()?).filter(|days| *days != current)
    }

    pub(crate) fn on_review_inactivity(&self, input: &str) {
        if self.inactivity_editor.value() == InactivityEditor::Edit
            && let Some(current) = self.inactivity().value().period()
            && let Some(requested) = self.proposed_days(input)
        {
            self.inactivity_editor
                .set(InactivityEditor::Review { current, requested });
        }
    }

    pub(crate) fn on_save_inactivity(&self) {
        if let InactivityEditor::Review { current, requested } = self.inactivity_editor.value() {
            self.inactivity_editor.set(InactivityEditor::Edit);
            if self.inactivity().value().period() == Some(current) {
                self.telegram
                    .dispatch(ClientCommand::SetInactivity { current, requested });
            }
        }
    }

    pub(crate) fn on_clear_cache(&self) {
        self.telegram.dispatch(ClientCommand::ClearCache);
    }

    pub(crate) fn contacts_sync(&self) -> StateFlow<crangram_client::ContactsSyncState> {
        self.telegram.contacts_sync()
    }

    pub(crate) fn contacts_import_error(&self) -> StateFlow<Option<String>> {
        self.contacts_import_error.as_state_flow()
    }

    pub(crate) fn on_set_address_book_sync_enabled(&self, enabled: bool) {
        self.contacts_import_error.set(None);
        self.telegram
            .dispatch(ClientCommand::SetAddressBookSyncEnabled(enabled));
    }

    pub(crate) fn contacts_owner(&self) -> Option<crangram_client::AccountKey> {
        self.telegram.accounts().value().active_account
    }

    pub(crate) fn on_contacts_import_status(&self, error: Option<String>) {
        self.contacts_import_error.set(error);
    }

    pub(crate) fn on_import_contacts_handle(
        &self,
        account: crangram_client::AccountKey,
        handle: cranpose_services::ContentHandle,
    ) {
        if self.contacts_owner() != Some(account)
            || !self.telegram.contacts_sync().value().sync_enabled
        {
            return;
        }
        let repo = self.telegram.clone();
        let error_flow = self.contacts_import_error.clone();
        error_flow.set(None);
        self.scope.launch(async move {
            let meta = handle.metadata();
            let file_name = if meta.name.is_empty() {
                "contacts.vcf".to_owned()
            } else {
                meta.name
            };
            let result = handle.read_all().await;
            if repo.accounts().value().active_account != Some(account)
                || !repo.contacts_sync().value().sync_enabled
            {
                return;
            }
            match result {
                Ok(bytes) => match crangram_client::parse_contacts_file(&file_name, &bytes) {
                    Ok(contacts) => {
                        repo.dispatch(ClientCommand::ImportContactFile { account, contacts })
                    }
                    Err(msg) => error_flow.set(Some(msg)),
                },
                Err(err) => error_flow.set(Some(format!("Could not read contacts file: {err}"))),
            }
        });
    }

    pub(crate) fn on_load_saved_contacts(&self) {
        self.contacts_import_error.set(None);
        self.telegram.dispatch(ClientCommand::LoadSavedContacts);
    }

    pub(crate) fn on_delete_synced_contacts(&self) {
        self.contacts_import_error.set(None);
        self.telegram.dispatch(ClientCommand::DeleteSyncedContacts);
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
