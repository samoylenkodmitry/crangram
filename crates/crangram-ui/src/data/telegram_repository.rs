// Reactive repository bridging TelegramClient ticks and commands into fine-grained coroflow streams.

use std::{cell::RefCell, rc::Rc, sync::Arc, time::Duration};

use coroflow::{MainScope, MutableSharedFlow, MutableStateFlow, SharedFlow, StateFlow};
use crangram_client::{
    AllowedReactions, ArchiveSettingsState, ArchivedMentionSummary, BlockedPeers,
    DialogSnoozeDeadline, DirectorySearch, Discussion, EffectsDiceEmojiState, EphemeralMediaViewer,
    FolderEditorState, FolderRule, MessageReactionsListView, NotifySettingsState,
    ReactionCatalogView, ReportFlow, ScheduledOutbox, ScheduledSend, TelegramClient,
    client::{
        DispatchFeedback,
        storage_usage::{FileCacheLimit, StorageUsage},
    },
    model::{
        AccountProfile, ActiveSessionSummary, AppSnapshot, AuthStage, ChatId, ChatInfoView,
        ChatMessage, ClientCommand, ConnectionStatus, ContactSummary, DialogSummary, DirtySlices,
        ExpressionPickerState, FileProgress, FolderPage, FolderTab, ForumTopicSummary,
        InChatSearchState, MediaExport, MessageReadByState, PinnedListState, PinnedMessageSummary,
        SecretChatInfo, UnreadAlertsState, VoipCallView,
    },
};

const EXPORT_BUFFER: usize = 8;

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct AuthSlice {
    pub(crate) auth: AuthStage,
    pub(crate) saved_api_id: Option<i32>,
    pub(crate) auth_busy: bool,
    pub(crate) auth_error: Option<String>,
    pub(crate) active_dc_id: i16,
    pub(crate) active_layer: i32,
    pub(crate) dark_theme_override: Option<bool>,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct DialogsSlice {
    pub(crate) folders: Arc<[FolderTab]>,
    pub(crate) folder_tags: super::FolderTags,
    pub(crate) folder_rules: Arc<[FolderRule]>,
    pub(crate) folder_editor: FolderEditorState,
    pub(crate) shared_folders: Arc<crangram_client::SharedFoldersState>,
    pub(crate) active_folder_id: i32,
    pub(crate) default_folder_id: Option<i32>,
    pub(crate) dialogs: Arc<[DialogSummary]>,
    pub(crate) folder_pages: Arc<[FolderPage]>,
    pub(crate) dialog_batch: Option<crangram_client::DialogBatchSummary>,
    pub(crate) recent_searches: Arc<[crangram_client::RecentPeer]>,
    pub(crate) dialog_search: crangram_client::GlobalSearch,
    pub(crate) contact_search: DirectorySearch,
    pub(crate) search_results: Arc<[DialogSummary]>,
    pub(crate) contacts: Arc<[ContactSummary]>,
    pub(crate) contact_search_results: Arc<[ContactSummary]>,
    pub(crate) has_more_dialogs: bool,
    pub(crate) dialogs_loading: bool,
    pub(crate) archived_mentions: Arc<[ArchivedMentionSummary]>,
    pub(crate) dialog_snooze_deadlines: Arc<[DialogSnoozeDeadline]>,
}

impl DialogsSlice {
    pub(crate) fn find_dialog(&self, chat: ChatId) -> Option<&DialogSummary> {
        self.dialogs
            .iter()
            .chain(self.search_results.iter())
            .chain(self.dialog_search.hits.iter().map(|hit| &hit.dialog))
            .find(|d| d.id == chat)
    }
}

/// Permissions for the open timeline and the optional linked discussion.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct DeletionScopes {
    active: Option<(ChatId, crangram_client::MessageDeletionRights)>,
    comments: Option<(ChatId, crangram_client::MessageDeletionRights)>,
}

impl DeletionScopes {
    fn from_snapshot(snap: &AppSnapshot, client: Option<&TelegramClient>) -> Self {
        let scope = |chat| {
            let rights = client
                .map(|client| client.message_deletion_rights(chat))
                .unwrap_or_else(|| {
                    let can_revoke = snap
                        .chat_info
                        .as_ref()
                        .filter(|info| info.chat == chat)
                        .is_some_and(|info| info.history_cleanup.can_revoke_for_everyone);
                    crangram_client::MessageDeletionRights {
                        for_me: !matches!(chat, ChatId::Channel(_)),
                        for_everyone: can_revoke,
                        own_messages: matches!(chat, ChatId::Group(_)),
                    }
                });
            (chat, rights)
        };
        Self {
            active: snap.active_chat.map(scope),
            comments: snap
                .discussion
                .as_ref()
                .and_then(|d| d.group_chat)
                .map(scope),
        }
    }

    pub(crate) fn for_chat(self, chat: ChatId) -> crangram_client::MessageDeletionRights {
        self.active
            .into_iter()
            .chain(self.comments)
            .find_map(|(peer, rights)| (peer == chat).then_some(rights))
            .unwrap_or_default()
    }
}

#[derive(Clone, PartialEq)]
pub(crate) struct MessagesSlice {
    pub(crate) source: Option<ChatId>,
    pub(crate) has_discussion: bool,
    pub(crate) active_messages: Arc<[ChatMessage]>,
    pub(crate) slow_mode_until_ms: Option<u64>,
    pub(crate) stale_paid_previews: Arc<[i64]>,
    pub(crate) interrupted_edits: Arc<[crangram_client::InterruptedEdit]>,
    pub(crate) active_draft_reply: Option<crangram_client::AttachmentReply>,
    pub(crate) active_draft_external: Option<crangram_client::SelectedQuote>,
    pub(crate) active_draft_preview: crangram_client::DraftPreviewPreference,
    pub(crate) retry_draft: Option<crangram_client::client::DraftTarget>,
    pub(crate) draft_conflict: Option<Arc<crangram_client::client::DraftConflict>>,
    pub(crate) active_secret_info: Option<SecretChatInfo>,
    pub(crate) history_loading: bool,
    pub(crate) history_error: Option<String>,
    pub(crate) has_more_history: bool,
    pub(crate) first_unread_id: Option<i64>,
    pub(crate) read_inbox_max_id: i64,
    pub(crate) voice_playback_speed: f32,
    pub(crate) sponsored: Option<Arc<crangram_client::SponsoredCard>>,
    pub(crate) sponsored_history: Option<crangram_client::SponsoredHistory>,
    pub(crate) sponsored_video: Option<Arc<crangram_client::VideoSchedule>>,
    pub(crate) pinned_messages: Arc<[PinnedMessageSummary]>,
    pub(crate) pinned_list: PinnedListState,
    pub(crate) in_chat_search: Option<InChatSearchState>,
    pub(crate) saved_chat: Option<ChatId>,
    pub(crate) saved_browser: Option<crangram_client::SavedBrowser>,
    pub(crate) member_directory: Option<crangram_client::MemberDirectory>,
    pub(crate) active_chat_participants: Arc<[crangram_client::MentionCandidate]>,
    pub(crate) jump_target_message_id: Option<i64>,
    pub(crate) jump_media_time: Option<Duration>,
    pub(crate) message_read_by: Option<MessageReadByState>,
    pub(crate) unread_alerts: UnreadAlertsState,
    pub(crate) forum_topics: Arc<[ForumTopicSummary]>,
    pub(crate) share_forum: Option<Arc<crangram_client::ShareForum>>,
    pub(crate) forum_paging: crangram_client::ForumPaging,
    pub(crate) forum_manage: crangram_client::ForumManageState,
    pub(crate) active_forum_topic_id: Option<i32>,
    pub(crate) forum_topic_layout: crangram_client::ForumTopicLayout,
    pub(crate) active_private_no_forwards: Option<crangram_client::PrivateNoForwardsState>,
    pub(crate) active_contact_policy: crangram_client::ContactPolicy,
    pub(crate) private_text: crangram_client::PrivateTextState,
    pub(crate) forward_payment: Option<Arc<crangram_client::ForwardPayment>>,
    pub(crate) interactive_emoji: Option<crangram_client::InteractiveEmojiPlayback>,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct SessionsSlice {
    pub(crate) sessions: Arc<[ActiveSessionSummary]>,
    pub(crate) websites: Arc<crangram_client::WebsiteAccess>,
    pub(crate) loading: bool,
}

fn sessions_slice_from(snap: &AppSnapshot) -> SessionsSlice {
    SessionsSlice {
        sessions: Arc::from(snap.active_sessions.as_slice()),
        loading: snap.sessions_loading,
        websites: Arc::clone(&snap.websites),
    }
}

#[derive(Clone, PartialEq)]
pub(crate) struct RecordingSlice {
    pub(crate) recording_voice: bool,
    pub(crate) recording_secs: u32,
    pub(crate) recording_level: f32,
    pub(crate) voice_recorder: crangram_client::VoiceRecorderSnapshot,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct ReactionsSlice {
    pub(crate) premium: bool,
    pub(crate) active_chat_reactions: AllowedReactions,
    pub(crate) stars: crangram_client::StarReactionState,
    pub(crate) catalog: ReactionCatalogView,
    pub(crate) message_reactions: Option<MessageReactionsListView>,
}

fn auth_slice_from(snap: &AppSnapshot) -> AuthSlice {
    AuthSlice {
        auth: snap.auth.clone(),
        saved_api_id: snap.saved_api_id,
        auth_busy: snap.auth_busy,
        auth_error: snap.auth_error.clone(),
        active_dc_id: snap.active_dc_id,
        active_layer: snap.active_layer,
        dark_theme_override: snap.dark_theme_override,
    }
}

fn dialogs_slice_from(snap: &AppSnapshot) -> DialogsSlice {
    DialogsSlice {
        folders: Arc::from(snap.folders.as_slice()),
        folder_tags: super::FolderTags::from_snapshot(snap),
        folder_rules: Arc::from(snap.folder_rules.as_slice()),
        folder_editor: snap.folder_editor.clone(),
        shared_folders: Arc::new(snap.shared_folders.clone()),
        active_folder_id: snap.active_folder_id,
        default_folder_id: snap.default_folder_id,
        dialogs: Arc::from(snap.dialogs.as_slice()),
        folder_pages: Arc::from(snap.folder_pages.as_slice()),
        dialog_batch: snap.dialog_batch.clone(),
        recent_searches: Arc::clone(&snap.recent_searches),
        dialog_search: snap.dialog_search.clone(),
        contact_search: snap.contact_search.clone(),
        search_results: Arc::from(snap.search_results.as_slice()),
        contacts: Arc::from(snap.contacts.as_slice()),
        contact_search_results: Arc::from(snap.contact_search_results.as_slice()),
        has_more_dialogs: snap.has_more_dialogs,
        dialogs_loading: snap.dialogs_loading,
        archived_mentions: Arc::from(snap.archived_mentions.as_slice()),
        dialog_snooze_deadlines: Arc::from(snap.dialog_snooze_deadlines.as_slice()),
    }
}

impl MessagesSlice {
    pub(crate) fn offer(
        &self,
        key: &crangram_client::SponsoredKey,
    ) -> Option<&crangram_client::SponsoredCard> {
        self.sponsored
            .iter()
            .chain(self.sponsored_history.iter().flat_map(|h| h.cards.iter()))
            .find(|card| card.key == *key)
            .map(Arc::as_ref)
    }
}

fn messages_slice_from(snap: &AppSnapshot, client: Option<&TelegramClient>) -> MessagesSlice {
    MessagesSlice {
        source: snap.active_chat,
        has_discussion: snap.has_discussion,
        stale_paid_previews: Arc::from(snap.stale_paid_previews.as_slice()),
        active_messages: Arc::from(snap.active_messages.as_slice()),
        slow_mode_until_ms: client.and_then(|client| client.slow_mode_until_ms(snap.active_chat?)),
        active_draft_reply: snap.active_draft_reply.clone(),
        active_draft_external: snap.active_draft_external.clone(),
        interrupted_edits: Arc::clone(&snap.interrupted_edits),
        active_draft_preview: snap.active_draft_preview,
        retry_draft: client.and_then(TelegramClient::retryable_draft),
        draft_conflict: client.and_then(TelegramClient::draft_conflict),
        active_secret_info: snap.active_secret_info.clone(),
        history_loading: snap.history_loading,
        history_error: snap.history_error.clone(),
        has_more_history: snap.has_more_history,
        first_unread_id: snap.first_unread_id,
        read_inbox_max_id: snap.read_inbox_max_id,
        voice_playback_speed: snap.voice_playback_speed,
        sponsored: snap.sponsored.clone(),
        sponsored_history: snap.sponsored_history.clone(),
        sponsored_video: snap.sponsored_video.clone(),
        pinned_messages: Arc::from(snap.pinned_messages.as_slice()),
        pinned_list: snap.pinned_list.clone(),
        in_chat_search: snap.in_chat_search.clone(),
        saved_chat: snap
            .profile
            .as_ref()
            .map(|profile| ChatId::User(profile.user_id)),
        saved_browser: snap.saved_browser.clone(),
        member_directory: snap.member_directory.clone(),
        active_chat_participants: Arc::from(snap.active_chat_participants.as_slice()),
        jump_target_message_id: snap.jump_target_message_id,
        jump_media_time: snap.jump_media_time,
        message_read_by: snap.message_read_by.clone(),
        unread_alerts: snap.unread_alerts.clone(),
        forum_topics: Arc::from(snap.forum_topics.as_slice()),
        share_forum: snap.share_forum.clone(),
        forum_paging: snap.forum_paging,
        forum_manage: snap.forum_manage.clone(),
        active_forum_topic_id: snap.active_forum_topic_id,
        forum_topic_layout: snap.forum_topic_layout,
        active_private_no_forwards: snap.active_private_no_forwards,
        active_contact_policy: snap.active_contact_policy,
        private_text: snap.private_text,
        forward_payment: snap.forward_payment.clone(),
        interactive_emoji: snap.interactive_emoji.clone(),
    }
}

fn recording_slice_from(snap: &AppSnapshot) -> RecordingSlice {
    RecordingSlice {
        recording_voice: snap.recording_voice,
        recording_secs: snap.recording_secs,
        recording_level: snap.recording_level,
        voice_recorder: snap.voice_recorder.clone(),
    }
}

fn reactions_slice_from(snap: &AppSnapshot) -> ReactionsSlice {
    ReactionsSlice {
        premium: snap.profile.as_ref().is_some_and(|account| account.premium),
        active_chat_reactions: snap.active_chat_reactions.clone(),
        stars: snap.star_reactions.clone(),
        catalog: snap.reaction_catalog.clone(),
        message_reactions: snap.message_reactions.clone(),
    }
}

/// Identifies one uninterrupted foreground account. A rapid switch away and back
/// must invalidate old actions even when the UI sees only the last snapshot.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct AccountVisit {
    account: Option<crangram_client::AccountKey>,
    pub(crate) authorized: bool,
    revision: u64,
}

impl AccountVisit {
    fn new(snapshot: &AppSnapshot) -> Self {
        Self {
            account: snapshot.accounts.active_account,
            authorized: matches!(snapshot.auth, AuthStage::Authorized),
            revision: 0,
        }
    }

    fn advance(self, snapshot: &AppSnapshot) -> Self {
        let next = Self::new(snapshot);
        if self.account == next.account && self.authorized == next.authorized {
            return self;
        }
        Self {
            revision: self.revision.wrapping_add(1),
            ..next
        }
    }
}

struct TelegramRepositoryInner {
    visit: MutableStateFlow<AccountVisit>,
    client: RefCell<Option<TelegramClient>>,
    auth: MutableStateFlow<AuthSlice>,
    connection: MutableStateFlow<ConnectionStatus>,
    profile: MutableStateFlow<Option<AccountProfile>>,
    dialogs: MutableStateFlow<DialogsSlice>,
    contacts_sync: MutableStateFlow<crangram_client::ContactsSyncState>,
    top_peers: MutableStateFlow<crangram_client::TopPeersState>,
    active_chat: MutableStateFlow<Option<ChatId>>,
    chat_peek: MutableStateFlow<Option<Arc<crangram_client::ChatPeekState>>>,
    discussion: MutableStateFlow<Option<Arc<Discussion>>>,
    deletion_scopes: MutableStateFlow<DeletionScopes>,
    outbox: MutableStateFlow<Option<Arc<ScheduledOutbox>>>,
    poll_voters: MutableStateFlow<Option<crangram_client::PollVotersState>>,
    send_as: MutableStateFlow<Option<crangram_client::SendAsState>>,
    instant_view: MutableStateFlow<crangram_client::InstantViewState>,
    composer_card: MutableStateFlow<Option<crangram_client::ComposerCard>>,
    scheduled_send: MutableStateFlow<ScheduledSend>,
    can_send_when_online: MutableStateFlow<bool>,
    chat_info: MutableStateFlow<Option<ChatInfoView>>,
    channel_boost: MutableStateFlow<Option<crangram_client::ChannelBoost>>,
    report_flow: MutableStateFlow<Option<ReportFlow>>,
    // Several panes may observe one offer during a layout change.
    viewed_sponsor: RefCell<std::collections::HashSet<crangram_client::SponsoredKey>>,
    chat_settings: MutableStateFlow<crangram_client::ChatSettingsState>,
    chat_invites: MutableStateFlow<Option<crangram_client::ChatInvitesState>>,
    admin_log: MutableStateFlow<crangram_client::AdminLogState>,
    chat_stats: MutableStateFlow<Arc<crangram_client::ChatStatsState>>,
    community_discovery: MutableStateFlow<Arc<crangram_client::CommunityDiscoveryState>>,
    channel_feed: MutableStateFlow<Arc<crangram_client::ChannelFeedState>>,
    bot_management: MutableStateFlow<Arc<crangram_client::BotManagementState>>,
    ai_assist: MutableStateFlow<Arc<crangram_client::AiAssistState>>,
    stories: MutableStateFlow<Arc<crangram_client::StoriesState>>,
    group_moderation: MutableStateFlow<crangram_client::GroupModerationState>,
    member_actions: MutableStateFlow<crangram_client::MemberActionsState>,
    sessions: MutableStateFlow<SessionsSlice>,
    inactivity: MutableStateFlow<crangram_client::AccountInactivity>,
    account_lifecycle: MutableStateFlow<crangram_client::AccountLifecycleState>,
    blocked: MutableStateFlow<Arc<BlockedPeers>>,
    self_extended_profile: MutableStateFlow<crangram_client::SelfExtendedProfileState>,
    default_history_ttl: MutableStateFlow<crangram_client::DefaultHistoryTtlState>,
    privacy_settings: MutableStateFlow<crangram_client::PrivacySettingsState>,
    notify_settings: MutableStateFlow<NotifySettingsState>,
    two_step: MutableStateFlow<crangram_client::TwoStepState>,
    profile_media: MutableStateFlow<crangram_client::ProfileMediaState>,
    archive_settings: MutableStateFlow<ArchiveSettingsState>,
    appearance_prefs: MutableStateFlow<crangram_client::AppearancePrefsState>,
    localization: MutableStateFlow<crangram_client::LocalizationState>,
    mini_apps: MutableStateFlow<crangram_client::MiniAppsState>,
    passkeys: MutableStateFlow<crangram_client::PasskeysState>,
    passport: MutableStateFlow<crangram_client::PassportState>,
    accounts: MutableStateFlow<crangram_client::AccountsState>,
    rich_documents: MutableStateFlow<Arc<crangram_client::RichDocumentsState>>,
    album_composer: MutableStateFlow<Arc<crangram_client::AlbumComposerState>>,
    channel_direct_messages: MutableStateFlow<Arc<crangram_client::ChannelDirectMessagesState>>,
    group_ephemeral: MutableStateFlow<Arc<crangram_client::GroupEphemeralState>>,
    venue_search: MutableStateFlow<Arc<crangram_client::VenueSearchState>>,
    expression_picker: MutableStateFlow<Arc<ExpressionPickerState>>,
    bot_chat: MutableStateFlow<Arc<crangram_client::BotChatState>>,
    bot_inline_keyboards: MutableStateFlow<Arc<[(i64, crangram_client::MessageInlineKeyboard)]>>,
    bot_extensions: MutableStateFlow<Arc<crangram_client::BotExtensionsState>>,
    sticker_gif_catalog: MutableStateFlow<Arc<crangram_client::StickerGifCatalogState>>,
    emoji_suggestions: MutableStateFlow<Arc<crangram_client::EmojiSuggestionsState>>,
    data_usage: MutableStateFlow<Arc<crangram_client::DataUsageSettingsState>>,
    proxy_diagnostics: MutableStateFlow<Arc<crangram_client::ProxyDiagnosticsState>>,
    data_portability: MutableStateFlow<Arc<crangram_client::DataPortabilityState>>,
    watch_companion: MutableStateFlow<Arc<crangram_client::WatchCompanionState>>,
    messages: MutableStateFlow<MessagesSlice>,
    device_locations: MutableStateFlow<crangram_client::client::DeviceLocations>,
    reactions: MutableStateFlow<ReactionsSlice>,
    call: MutableStateFlow<Option<VoipCallView>>,
    call_audio: MutableStateFlow<bool>,
    call_history: MutableStateFlow<crangram_client::CallHistoryState>,
    group_call: MutableStateFlow<crangram_client::GroupCallState>,
    recording: MutableStateFlow<RecordingSlice>,
    banner: MutableStateFlow<Option<String>>,
    exports: MutableSharedFlow<MediaExport>,
    calendar: MutableStateFlow<Option<Arc<crangram_client::CalendarPage>>>,
    downloads: MutableStateFlow<Arc<[FileProgress]>>,
    deep_link_preview: MutableStateFlow<crangram_client::DeepLinkPreviewState>,
    transcribe_translate: MutableStateFlow<crangram_client::TranscribeTranslateState>,
    ephemeral_viewer: MutableStateFlow<Option<EphemeralMediaViewer>>,
    effects_dice_emoji: MutableStateFlow<Arc<EffectsDiceEmojiState>>,
}

#[derive(Clone)]
pub(crate) struct TelegramRepository {
    // The app driver owns the unscoped repository. Screens carry their original visit.
    origin: Option<AccountVisit>,
    inner: Rc<TelegramRepositoryInner>,
    #[cfg(feature = "preview")]
    observer: crate::preview::PreviewCommands,
}

impl TelegramRepository {
    pub(crate) fn live() -> Self {
        let mut client = TelegramClient::new();
        let _ = client.take_dirty_slices();
        let auth = auth_slice_from(client.snapshot_ref());
        let connection = client.snapshot_ref().connection.clone();
        let profile = client.snapshot_ref().profile.clone();
        let dialogs = dialogs_slice_from(client.snapshot_ref());
        let contacts_sync = client.snapshot_ref().contacts_sync.clone();
        let top_peers = client.snapshot_ref().top_peers.clone();
        let active_chat = client.snapshot_ref().active_chat;
        let chat_peek = client.snapshot_ref().chat_peek.clone().map(Arc::new);
        let outbox = client.snapshot_ref().outbox.clone();
        let poll_voters = client.snapshot_ref().poll_voters.clone();
        let send_as = client.snapshot_ref().send_as.clone();
        let instant_view = client.snapshot_ref().instant_view.clone();
        let composer_card = client.snapshot_ref().composer_card.clone();
        let scheduled_send = client.snapshot_ref().scheduled_send;
        let can_send_when_online = client.snapshot_ref().can_send_when_online;
        let discussion = client.snapshot_ref().discussion.clone();
        let deletion_scopes = DeletionScopes::from_snapshot(client.snapshot_ref(), Some(&client));
        let chat_info = client.snapshot_ref().chat_info.clone();
        let channel_boost = client.snapshot_ref().channel_boost.clone();
        let report_flow = client.snapshot_ref().report_flow.clone();
        let chat_settings = client.snapshot_ref().chat_settings.clone();
        let chat_invites = client.snapshot_ref().chat_invites.clone();
        let admin_log = client.snapshot_ref().admin_log.clone();
        let chat_stats = Arc::new(client.snapshot_ref().chat_stats.clone());
        let community_discovery = Arc::new(client.snapshot_ref().community_discovery.clone());
        let channel_feed = Arc::new(client.snapshot_ref().channel_feed.clone());
        let bot_management = Arc::new(client.snapshot_ref().bot_management.clone());
        let ai_assist = Arc::new(client.snapshot_ref().ai_assist.clone());
        let stories = Arc::new(client.snapshot_ref().stories.clone());
        let group_moderation = client.snapshot_ref().group_moderation.clone();
        let member_actions = client.snapshot_ref().member_actions.clone();
        let sessions = sessions_slice_from(client.snapshot_ref());
        let blocked = Arc::clone(&client.snapshot_ref().blocked);
        let self_extended_profile = client.snapshot_ref().self_extended_profile.clone();
        let default_history_ttl = client.snapshot_ref().default_history_ttl.clone();
        let privacy_settings = client.snapshot_ref().privacy_settings.clone();
        let notify_settings = client.snapshot_ref().notify_settings.clone();
        let two_step = client.snapshot_ref().two_step.clone();
        let profile_media = client.snapshot_ref().profile_media.clone();
        let archive_settings = client.snapshot_ref().archive_settings.clone();
        let appearance_prefs = client.snapshot_ref().appearance_prefs.clone();
        let localization = client.snapshot_ref().localization.clone();
        let mini_apps = client.snapshot_ref().mini_apps.clone();
        let passkeys = client.snapshot_ref().passkeys.clone();
        let passport = client.snapshot_ref().passport.clone();
        let accounts = client.snapshot_ref().accounts.clone();
        let rich_documents = Arc::new(client.snapshot_ref().rich_documents.clone());
        let album_composer = Arc::new(client.snapshot_ref().album_composer.clone());
        let channel_direct_messages =
            Arc::new(client.snapshot_ref().channel_direct_messages.clone());
        let group_ephemeral = Arc::new(client.snapshot_ref().group_ephemeral.clone());
        let venue_search = Arc::new(client.snapshot_ref().venue_search.clone());
        let expression_picker = Arc::new(client.snapshot_ref().expression_picker.clone());
        let bot_chat = Arc::new(client.snapshot_ref().bot_chat.clone());
        let bot_inline_keyboards: Arc<[(i64, crangram_client::MessageInlineKeyboard)]> =
            Arc::from(client.snapshot_ref().bot_inline_keyboards.clone());
        let bot_extensions = Arc::new(client.snapshot_ref().bot_extensions.clone());
        let sticker_gif_catalog = Arc::new(client.snapshot_ref().sticker_gif_catalog.clone());
        let emoji_suggestions = Arc::new(client.snapshot_ref().emoji_suggestions.clone());
        let data_usage = Arc::new(client.snapshot_ref().data_usage.clone());
        let proxy_diagnostics = Arc::new(client.snapshot_ref().proxy_diagnostics.clone());
        let data_portability = Arc::new(client.snapshot_ref().data_portability.clone());
        let watch_companion = Arc::new(client.snapshot_ref().watch_companion.clone());
        let device_locations = client.device_locations().clone();
        let messages = messages_slice_from(client.snapshot_ref(), Some(&client));
        let reactions = reactions_slice_from(client.snapshot_ref());
        let call = client.snapshot_ref().active_call.clone();
        let call_audio = client.snapshot_ref().call_owns_audio();
        let recording = recording_slice_from(client.snapshot_ref());
        let banner = client.snapshot_ref().status_banner.clone();
        let deep_link_preview = client.snapshot_ref().deep_link_preview.clone();
        let transcribe_translate = client.snapshot_ref().transcribe_translate.clone();
        Self {
            origin: None,
            #[cfg(feature = "preview")]
            observer: crate::preview::PreviewCommands::default(),
            inner: Rc::new(TelegramRepositoryInner {
                visit: MutableStateFlow::new(AccountVisit::new(client.snapshot_ref())),
                client: RefCell::new(Some(client)),
                auth: MutableStateFlow::new(auth),
                connection: MutableStateFlow::new(connection),
                profile: MutableStateFlow::new(profile),
                dialogs: MutableStateFlow::new(dialogs),
                contacts_sync: MutableStateFlow::new(contacts_sync),
                top_peers: MutableStateFlow::new(top_peers),
                active_chat: MutableStateFlow::new(active_chat),
                chat_peek: MutableStateFlow::new(chat_peek),
                discussion: MutableStateFlow::new(discussion),
                deletion_scopes: MutableStateFlow::new(deletion_scopes),
                outbox: MutableStateFlow::new(outbox),
                poll_voters: MutableStateFlow::new(poll_voters),
                send_as: MutableStateFlow::new(send_as),
                instant_view: MutableStateFlow::new(instant_view),
                composer_card: MutableStateFlow::new(composer_card),
                scheduled_send: MutableStateFlow::new(scheduled_send),
                can_send_when_online: MutableStateFlow::new(can_send_when_online),
                chat_info: MutableStateFlow::new(chat_info),
                channel_boost: MutableStateFlow::new(channel_boost),
                report_flow: MutableStateFlow::new(report_flow),
                viewed_sponsor: RefCell::default(),
                chat_settings: MutableStateFlow::new(chat_settings),
                chat_invites: MutableStateFlow::new(chat_invites),
                admin_log: MutableStateFlow::new(admin_log),
                chat_stats: MutableStateFlow::new(chat_stats),
                community_discovery: MutableStateFlow::new(community_discovery),
                channel_feed: MutableStateFlow::new(channel_feed),
                bot_management: MutableStateFlow::new(bot_management),
                ai_assist: MutableStateFlow::new(ai_assist),
                stories: MutableStateFlow::new(stories),
                group_moderation: MutableStateFlow::new(group_moderation),
                member_actions: MutableStateFlow::new(member_actions),
                sessions: MutableStateFlow::new(sessions),
                inactivity: MutableStateFlow::new(Default::default()),
                account_lifecycle: MutableStateFlow::new(Default::default()),
                blocked: MutableStateFlow::new(blocked),
                self_extended_profile: MutableStateFlow::new(self_extended_profile),
                default_history_ttl: MutableStateFlow::new(default_history_ttl),
                privacy_settings: MutableStateFlow::new(privacy_settings),
                notify_settings: MutableStateFlow::new(notify_settings),
                two_step: MutableStateFlow::new(two_step),
                profile_media: MutableStateFlow::new(profile_media),
                archive_settings: MutableStateFlow::new(archive_settings),
                appearance_prefs: MutableStateFlow::new(appearance_prefs),
                localization: MutableStateFlow::new(localization),
                mini_apps: MutableStateFlow::new(mini_apps),
                passkeys: MutableStateFlow::new(passkeys),
                passport: MutableStateFlow::new(passport),
                accounts: MutableStateFlow::new(accounts),
                rich_documents: MutableStateFlow::new(rich_documents),
                album_composer: MutableStateFlow::new(album_composer),
                channel_direct_messages: MutableStateFlow::new(channel_direct_messages),
                group_ephemeral: MutableStateFlow::new(group_ephemeral),
                venue_search: MutableStateFlow::new(venue_search),
                expression_picker: MutableStateFlow::new(expression_picker),
                bot_chat: MutableStateFlow::new(bot_chat),
                bot_inline_keyboards: MutableStateFlow::new(bot_inline_keyboards),
                bot_extensions: MutableStateFlow::new(bot_extensions),
                sticker_gif_catalog: MutableStateFlow::new(sticker_gif_catalog),
                emoji_suggestions: MutableStateFlow::new(emoji_suggestions),
                data_usage: MutableStateFlow::new(data_usage),
                proxy_diagnostics: MutableStateFlow::new(proxy_diagnostics),
                data_portability: MutableStateFlow::new(data_portability),
                watch_companion: MutableStateFlow::new(watch_companion),
                messages: MutableStateFlow::new(messages),
                device_locations: MutableStateFlow::new(device_locations),
                reactions: MutableStateFlow::new(reactions),
                call: MutableStateFlow::new(call),
                call_audio: MutableStateFlow::new(call_audio),
                call_history: MutableStateFlow::new(crangram_client::CallHistoryState::default()),
                group_call: MutableStateFlow::new(crangram_client::GroupCallState::default()),
                recording: MutableStateFlow::new(recording),
                banner: MutableStateFlow::new(banner),
                exports: MutableSharedFlow::new(0, EXPORT_BUFFER),
                calendar: MutableStateFlow::new(None),
                downloads: MutableStateFlow::new(Arc::default()),
                deep_link_preview: MutableStateFlow::new(deep_link_preview),
                transcribe_translate: MutableStateFlow::new(transcribe_translate),
                ephemeral_viewer: MutableStateFlow::new(None),
                effects_dice_emoji: MutableStateFlow::new(Arc::new(
                    EffectsDiceEmojiState::default(),
                )),
            }),
        }
    }

    #[cfg(feature = "preview")]
    pub(crate) fn from_snapshot(
        initial: AppSnapshot,
        observer: crate::preview::PreviewCommands,
    ) -> Self {
        Self {
            origin: None,
            observer,
            inner: Rc::new(TelegramRepositoryInner {
                visit: MutableStateFlow::new(AccountVisit::new(&initial)),
                client: RefCell::new(None),
                auth: MutableStateFlow::new(auth_slice_from(&initial)),
                connection: MutableStateFlow::new(initial.connection.clone()),
                profile: MutableStateFlow::new(initial.profile.clone()),
                dialogs: MutableStateFlow::new(dialogs_slice_from(&initial)),
                contacts_sync: MutableStateFlow::new(initial.contacts_sync.clone()),
                top_peers: MutableStateFlow::new(initial.top_peers.clone()),
                active_chat: MutableStateFlow::new(initial.active_chat),
                chat_peek: MutableStateFlow::new(initial.chat_peek.clone().map(Arc::new)),
                discussion: MutableStateFlow::new(initial.discussion.clone()),
                deletion_scopes: MutableStateFlow::new(DeletionScopes::from_snapshot(
                    &initial, None,
                )),
                outbox: MutableStateFlow::new(initial.outbox.clone()),
                poll_voters: MutableStateFlow::new(initial.poll_voters.clone()),
                send_as: MutableStateFlow::new(initial.send_as.clone()),
                instant_view: MutableStateFlow::new(initial.instant_view.clone()),
                composer_card: MutableStateFlow::new(initial.composer_card.clone()),
                scheduled_send: MutableStateFlow::new(initial.scheduled_send),
                can_send_when_online: MutableStateFlow::new(initial.can_send_when_online),
                chat_info: MutableStateFlow::new(initial.chat_info.clone()),
                channel_boost: MutableStateFlow::new(initial.channel_boost.clone()),
                report_flow: MutableStateFlow::new(initial.report_flow.clone()),
                viewed_sponsor: RefCell::default(),
                chat_settings: MutableStateFlow::new(initial.chat_settings.clone()),
                chat_invites: MutableStateFlow::new(initial.chat_invites.clone()),
                admin_log: MutableStateFlow::new(initial.admin_log.clone()),
                chat_stats: MutableStateFlow::new(Arc::new(initial.chat_stats.clone())),
                community_discovery: MutableStateFlow::new(Arc::new(
                    initial.community_discovery.clone(),
                )),
                channel_feed: MutableStateFlow::new(Arc::new(initial.channel_feed.clone())),
                bot_management: MutableStateFlow::new(Arc::new(initial.bot_management.clone())),
                ai_assist: MutableStateFlow::new(Arc::new(initial.ai_assist.clone())),
                stories: MutableStateFlow::new(Arc::new(initial.stories.clone())),
                group_moderation: MutableStateFlow::new(initial.group_moderation.clone()),
                member_actions: MutableStateFlow::new(initial.member_actions.clone()),
                sessions: MutableStateFlow::new(sessions_slice_from(&initial)),
                inactivity: MutableStateFlow::new(initial.inactivity),
                account_lifecycle: MutableStateFlow::new(initial.account_lifecycle.clone()),
                blocked: MutableStateFlow::new(Arc::clone(&initial.blocked)),
                self_extended_profile: MutableStateFlow::new(initial.self_extended_profile.clone()),
                default_history_ttl: MutableStateFlow::new(initial.default_history_ttl.clone()),
                privacy_settings: MutableStateFlow::new(initial.privacy_settings.clone()),
                notify_settings: MutableStateFlow::new(initial.notify_settings.clone()),
                two_step: MutableStateFlow::new(initial.two_step.clone()),
                profile_media: MutableStateFlow::new(initial.profile_media.clone()),
                archive_settings: MutableStateFlow::new(initial.archive_settings.clone()),
                appearance_prefs: MutableStateFlow::new(initial.appearance_prefs.clone()),
                localization: MutableStateFlow::new(initial.localization.clone()),
                mini_apps: MutableStateFlow::new(initial.mini_apps.clone()),
                passkeys: MutableStateFlow::new(initial.passkeys.clone()),
                passport: MutableStateFlow::new(initial.passport.clone()),
                accounts: MutableStateFlow::new(initial.accounts.clone()),
                rich_documents: MutableStateFlow::new(Arc::new(initial.rich_documents.clone())),
                album_composer: MutableStateFlow::new(Arc::new(initial.album_composer.clone())),
                channel_direct_messages: MutableStateFlow::new(Arc::new(
                    initial.channel_direct_messages.clone(),
                )),
                group_ephemeral: MutableStateFlow::new(Arc::new(initial.group_ephemeral.clone())),
                venue_search: MutableStateFlow::new(Arc::new(initial.venue_search.clone())),
                expression_picker: MutableStateFlow::new(Arc::new(
                    initial.expression_picker.clone(),
                )),
                bot_chat: MutableStateFlow::new(Arc::new(initial.bot_chat.clone())),
                bot_inline_keyboards: MutableStateFlow::new(Arc::from(
                    initial.bot_inline_keyboards.clone(),
                )),
                bot_extensions: MutableStateFlow::new(Arc::new(initial.bot_extensions.clone())),
                sticker_gif_catalog: MutableStateFlow::new(Arc::new(
                    initial.sticker_gif_catalog.clone(),
                )),
                emoji_suggestions: MutableStateFlow::new(Arc::new(
                    initial.emoji_suggestions.clone(),
                )),
                data_usage: MutableStateFlow::new(Arc::new(initial.data_usage.clone())),
                proxy_diagnostics: MutableStateFlow::new(Arc::new(
                    initial.proxy_diagnostics.clone(),
                )),
                data_portability: MutableStateFlow::new(Arc::new(initial.data_portability.clone())),
                watch_companion: MutableStateFlow::new(Arc::new(initial.watch_companion.clone())),
                messages: MutableStateFlow::new(messages_slice_from(&initial, None)),
                device_locations: MutableStateFlow::new(Default::default()),
                reactions: MutableStateFlow::new(reactions_slice_from(&initial)),
                call: MutableStateFlow::new(initial.active_call.clone()),
                call_audio: MutableStateFlow::new(initial.call_owns_audio()),
                call_history: MutableStateFlow::new(initial.call_history.clone()),
                group_call: MutableStateFlow::new(initial.group_call.clone()),
                recording: MutableStateFlow::new(recording_slice_from(&initial)),
                banner: MutableStateFlow::new(initial.status_banner.clone()),
                exports: MutableSharedFlow::new(0, EXPORT_BUFFER),
                calendar: MutableStateFlow::new(initial.calendar.clone()),
                downloads: MutableStateFlow::new(Arc::clone(&initial.downloads)),
                deep_link_preview: MutableStateFlow::new(initial.deep_link_preview.clone()),
                transcribe_translate: MutableStateFlow::new(initial.transcribe_translate.clone()),
                ephemeral_viewer: MutableStateFlow::new(initial.ephemeral_viewer.clone()),
                effects_dice_emoji: MutableStateFlow::new(Arc::new(
                    initial.effects_dice_emoji.clone(),
                )),
            }),
        }
    }

    pub(crate) fn start(&self, scope: &MainScope) {
        if self.inner.client.borrow().is_none() {
            #[cfg(feature = "preview")]
            if let Some(snapshots) = self.observer.snapshots.clone() {
                use coroflow::FlowExt;
                let repo = self.clone();
                scope.launch(async move {
                    snapshots
                        .collect(move |snap| {
                            let _ = repo.publish_dirty_slices(&snap, DirtySlices::ALL, None);
                        })
                        .await;
                });
            }
            return;
        }
        super::notification_clips::start(self.clone(), scope);
        super::conference_refresh::start(self.clone(), scope);
        self.start_room_audio(scope);
        if let Some(lock) = self.app_lock() {
            use coroflow::FlowExt;
            let visits = lock.visits();
            let mut handled = visits.value().0;
            let mut restored = handled;
            let mut protected = lock.state().value().hides_alerts();
            let visibility = visits.combine(lock.state(), |&(generation, active), access| {
                (
                    generation,
                    active && access.admits_content(),
                    access.hides_alerts(),
                )
            });
            let repo = self.clone();
            scope.launch(async move {
                visibility
                    .collect(move |(generation, visible, private)| {
                        if private && !protected {
                            repo.dispatch(ClientCommand::ProtectNotificationPreviews);
                        }
                        protected = private;
                        if generation != handled {
                            handled = generation;
                            repo.dispatch(ClientCommand::Interrupted);
                        }
                        if visible
                            && restored != generation
                            && lock.state().value().admits_content()
                            && lock.visits().value() == (generation, true)
                        {
                            restored = generation;
                            repo.dispatch(ClientCommand::RestoreForeground);
                        }
                    })
                    .await;
            });
        }
        let repo = self.clone();
        scope.launch(async move {
            while let Some(signal) = repo.advance() {
                signal.wait().await;
            }
        });
    }

    fn start_room_audio(&self, scope: &MainScope) {
        use coroflow::FlowExt;

        let visits = self
            .group_call()
            .map(|state| state.audio.map(|audio| audio.visit))
            .distinct_until_changed();
        let repo = self.clone();
        scope.launch(async move {
            visits
                .collect_latest(move |visit| async move {
                    let Some(visit) = visit else { return };
                    while let Some(signal) = repo.drive_group_audio(visit) {
                        signal.wait().await;
                    }
                })
                .await;
        });
    }

    fn drive_group_audio(&self, visit: u64) -> Option<crangram_client::client::GroupAudioWake> {
        let (signal, pending_export) = {
            let mut guard = self.inner.client.borrow_mut();
            let client = guard.as_mut()?;
            let signal = client.drive_group_audio(visit);
            let dirty = client.take_dirty_slices();
            if dirty.is_empty() {
                return signal;
            }
            (
                signal,
                self.publish_dirty_slices(client.snapshot_ref(), dirty, Some(client)),
            )
        };
        if let Some(payload) = pending_export {
            self.emit_and_clear_export(payload);
        }
        signal
    }

    fn advance(&self) -> Option<crangram_client::client::ClientWake> {
        let (signal, pending_export) = {
            let mut guard = self.inner.client.borrow_mut();
            let client = guard.as_mut()?;
            client.tick();
            let dirty = client.take_dirty_slices();
            let signal = client.next_wake();
            if dirty.is_empty() {
                return Some(signal);
            }
            (
                signal,
                self.publish_dirty_slices(client.snapshot_ref(), dirty, Some(client)),
            )
        };
        if let Some(payload) = pending_export {
            self.emit_and_clear_export(payload);
        }
        Some(signal)
    }

    pub(crate) fn visit(&self) -> StateFlow<AccountVisit> {
        self.inner.visit.as_state_flow()
    }

    pub(super) fn for_visit(&self, visit: AccountVisit) -> Self {
        Self {
            origin: Some(visit),
            ..self.clone()
        }
    }

    pub(crate) fn dispatch(&self, cmd: ClientCommand) {
        let _ = self.dispatch_with_feedback(cmd);
    }

    pub(crate) fn dispatch_with_feedback(&self, cmd: ClientCommand) -> DispatchFeedback {
        // A coroutine, IME action or file picker can finish between the client
        // publishing the new account and Cranpose disposing the previous view.
        if self
            .origin
            .is_some_and(|visit| visit != self.inner.visit.value())
        {
            return DispatchFeedback::KeepDraft;
        }
        if let ClientCommand::Sponsored(key, crangram_client::SponsoredAction::Viewed) = &cmd
            && !self.inner.viewed_sponsor.borrow_mut().insert(key.clone())
        {
            return DispatchFeedback::Handled;
        }
        let feedback;
        let pending_export = {
            let mut guard = self.inner.client.borrow_mut();
            let Some(client) = guard.as_mut() else {
                #[cfg(feature = "preview")]
                {
                    drop(guard);
                    let result = self.observer.record(cmd);
                    if let Some(snapshots) = &self.observer.snapshots {
                        let _ =
                            self.publish_dirty_slices(&snapshots.value(), DirtySlices::ALL, None);
                    }
                    return result;
                }
                #[cfg(not(feature = "preview"))]
                return DispatchFeedback::Handled;
            };
            feedback = client.dispatch_with_feedback(cmd);
            client.tick();
            let dirty = client.take_dirty_slices();
            if dirty.is_empty() {
                return feedback;
            }
            self.publish_dirty_slices(client.snapshot_ref(), dirty, Some(client))
        };
        if let Some(payload) = pending_export {
            self.emit_and_clear_export(payload);
        }
        feedback
    }

    fn emit_and_clear_export(&self, export: MediaExport) {
        let _ = self.inner.exports.try_emit(export);
        let mut guard = self.inner.client.borrow_mut();
        if let Some(client) = guard.as_mut() {
            client.dispatch(ClientCommand::ClearPendingExport);
            client.tick();
            let dirty = client.take_dirty_slices();
            if !dirty.is_empty() {
                let _ = self.publish_dirty_slices(client.snapshot_ref(), dirty, Some(client));
            }
        }
    }

    fn publish_dirty_slices(
        &self,
        snap: &AppSnapshot,
        dirty: DirtySlices,
        client: Option<&TelegramClient>,
    ) -> Option<MediaExport> {
        // Revoke commands from previous views before publishing any account data.
        if dirty.intersects(DirtySlices::AUTH.union(DirtySlices::PROFILE)) {
            let current = self.inner.visit.value();
            let next = current.advance(snap);
            if current != next {
                self.inner.visit.set(next);
            }
        }
        // A completed download in this same update must see the incoming call first.
        if dirty.intersects(DirtySlices::CALL) {
            self.inner.call_audio.set(snap.call_owns_audio());
        }
        if dirty.intersects(DirtySlices::AUTH.union(DirtySlices::MESSAGES))
            && let Some(client) = client
        {
            self.inner
                .device_locations
                .set(client.device_locations().clone());
        }
        if dirty.intersects(DirtySlices::AUTH) {
            self.inner.auth.set(auth_slice_from(snap));
            self.inner.passkeys.set(snap.passkeys.clone());
            self.inner.passport.set(snap.passport.clone());
            self.inner.accounts.set(snap.accounts.clone());
        }
        if dirty.intersects(DirtySlices::CONNECTION) {
            self.inner.connection.set(snap.connection.clone());
        }
        if dirty.intersects(DirtySlices::PROFILE) {
            self.inner.profile.set(snap.profile.clone());
            self.inner.accounts.set(snap.accounts.clone());
        }
        if dirty.intersects(DirtySlices::DIALOGS) {
            self.inner.dialogs.set(dialogs_slice_from(snap));
            self.inner.contacts_sync.set(snap.contacts_sync.clone());
            self.inner.top_peers.set(snap.top_peers.clone());
            self.inner
                .chat_peek
                .set(snap.chat_peek.clone().map(Arc::new));
        }
        if dirty.intersects(DirtySlices::ACTIVE_CHAT) {
            self.inner.active_chat.set(snap.active_chat);
        }
        if dirty.intersects(DirtySlices::MESSAGES) {
            let messages = messages_slice_from(snap, client);
            self.inner
                .viewed_sponsor
                .borrow_mut()
                .retain(|key| messages.offer(key).is_some());
            self.inner.messages.set(messages);
            self.inner.poll_voters.set(snap.poll_voters.clone());
            self.inner.report_flow.set(snap.report_flow.clone());
            self.inner.send_as.set(snap.send_as.clone());
            self.inner.bot_chat.set(Arc::new(snap.bot_chat.clone()));
            self.inner
                .bot_inline_keyboards
                .set(Arc::from(snap.bot_inline_keyboards.clone()));
            self.inner
                .rich_documents
                .set(Arc::new(snap.rich_documents.clone()));
            self.inner
                .album_composer
                .set(Arc::new(snap.album_composer.clone()));
            self.inner
                .group_ephemeral
                .set(Arc::new(snap.group_ephemeral.clone()));
            self.inner
                .venue_search
                .set(Arc::new(snap.venue_search.clone()));
        }
        if dirty.intersects(
            DirtySlices::REACTIONS
                .union(DirtySlices::ACTIVE_CHAT)
                .union(DirtySlices::MESSAGES),
        ) {
            self.inner.reactions.set(reactions_slice_from(snap));
        }
        if dirty.intersects(DirtySlices::SCHEDULED) {
            self.inner.outbox.set(snap.outbox.clone());
            self.inner.scheduled_send.set(snap.scheduled_send);
            self.inner
                .can_send_when_online
                .set(snap.can_send_when_online);
        }
        if dirty.intersects(
            DirtySlices::MESSAGES
                .union(DirtySlices::DISCUSSION)
                .union(DirtySlices::ACTIVE_CHAT)
                .union(DirtySlices::DIALOGS)
                .union(DirtySlices::AUTH),
        ) {
            self.inner
                .deletion_scopes
                .set(DeletionScopes::from_snapshot(snap, client));
        }
        if dirty.intersects(DirtySlices::DISCUSSION) {
            self.inner.discussion.set(snap.discussion.clone());
        }
        if dirty.intersects(DirtySlices::CHAT_INFO) {
            self.inner.chat_info.set(snap.chat_info.clone());
            self.inner.channel_boost.set(snap.channel_boost.clone());
            self.inner.chat_settings.set(snap.chat_settings.clone());
            self.inner.chat_invites.set(snap.chat_invites.clone());
            self.inner.admin_log.set(snap.admin_log.clone());
            self.inner
                .group_moderation
                .set(snap.group_moderation.clone());
            self.inner.member_actions.set(snap.member_actions.clone());
            self.inner
                .channel_direct_messages
                .set(Arc::new(snap.channel_direct_messages.clone()));
        }
        if dirty.intersects(DirtySlices::ACCOUNT_SETTINGS.union(DirtySlices::DIALOGS)) {
            self.inner
                .watch_companion
                .set(Arc::new(snap.watch_companion.clone()));
        }
        if dirty.intersects(DirtySlices::ACCOUNT_SETTINGS) {
            self.inner
                .data_portability
                .set(Arc::new(snap.data_portability.clone()));
            self.inner.inactivity.set(snap.inactivity);
            self.inner.blocked.set(Arc::clone(&snap.blocked));
            self.inner.two_step.set(snap.two_step.clone());
            self.inner.profile_media.set(snap.profile_media.clone());
            self.inner.sessions.set(sessions_slice_from(snap));
            self.inner
                .self_extended_profile
                .set(snap.self_extended_profile.clone());
            self.inner
                .default_history_ttl
                .set(snap.default_history_ttl.clone());
            self.inner
                .privacy_settings
                .set(snap.privacy_settings.clone());
            self.inner.notify_settings.set(snap.notify_settings.clone());
            self.inner
                .archive_settings
                .set(snap.archive_settings.clone());
            self.inner
                .appearance_prefs
                .set(snap.appearance_prefs.clone());
            self.inner.localization.set(snap.localization.clone());
            self.inner.mini_apps.set(snap.mini_apps.clone());
            self.inner
                .bot_management
                .set(Arc::new(snap.bot_management.clone()));
            self.inner.passkeys.set(snap.passkeys.clone());
            self.inner.passport.set(snap.passport.clone());
        }
        if dirty.intersects(DirtySlices::EXPRESSION) {
            self.inner
                .expression_picker
                .set(Arc::new(snap.expression_picker.clone()));
            self.inner
                .sticker_gif_catalog
                .set(Arc::new(snap.sticker_gif_catalog.clone()));
        }
        if dirty.intersects(DirtySlices::CALL) {
            self.inner.call.set(snap.active_call.clone());
            self.inner.call_history.set(snap.call_history.clone());
            self.inner.group_call.set(snap.group_call.clone());
        }
        if dirty.intersects(DirtySlices::RECORDING) {
            self.inner.recording.set(recording_slice_from(snap));
        }
        if dirty.intersects(DirtySlices::BANNER) {
            self.inner.banner.set(snap.status_banner.clone());
        }
        if dirty.intersects(DirtySlices::CALENDAR) {
            self.inner.calendar.set(snap.calendar.clone());
        }
        if dirty.intersects(DirtySlices::INSTANT_VIEW) {
            self.inner.instant_view.set(snap.instant_view.clone());
        }
        if dirty.intersects(DirtySlices::COMPOSER_CARD) {
            self.inner.composer_card.set(snap.composer_card.clone());
        }
        if dirty.intersects(DirtySlices::DOWNLOADS) {
            self.inner.downloads.set(Arc::clone(&snap.downloads));
        }
        if dirty.intersects(DirtySlices::DEEP_LINK) {
            self.inner
                .deep_link_preview
                .set(snap.deep_link_preview.clone());
        }
        if dirty.intersects(DirtySlices::TRANSCRIBE_TRANSLATE.union(DirtySlices::ACTIVE_CHAT)) {
            self.inner
                .transcribe_translate
                .set(snap.transcribe_translate.clone());
            self.inner.ai_assist.set(Arc::new(snap.ai_assist.clone()));
        }
        if dirty.intersects(DirtySlices::EPHEMERAL_MEDIA) {
            self.inner
                .ephemeral_viewer
                .set(snap.ephemeral_viewer.clone());
        }
        if dirty.intersects(DirtySlices::EFFECTS_DICE_EMOJI.union(DirtySlices::ACTIVE_CHAT)) {
            self.inner
                .effects_dice_emoji
                .set(Arc::new(snap.effects_dice_emoji.clone()));
        }
        if dirty.intersects(DirtySlices::CHAT_STATS) {
            self.inner.chat_stats.set(Arc::new(snap.chat_stats.clone()));
        }
        if dirty.intersects(DirtySlices::COMMUNITY_DISCOVERY) {
            self.inner
                .community_discovery
                .set(Arc::new(snap.community_discovery.clone()));
            self.inner
                .channel_feed
                .set(Arc::new(snap.channel_feed.clone()));
        }
        if dirty.intersects(DirtySlices::ACCOUNT_LIFECYCLE) {
            self.inner
                .account_lifecycle
                .set(snap.account_lifecycle.clone());
        }
        if dirty.intersects(DirtySlices::STORIES) {
            self.inner.stories.set(Arc::new(snap.stories.clone()));
        }
        if dirty.intersects(DirtySlices::BOT_EXTENSIONS) {
            self.inner
                .bot_extensions
                .set(Arc::new(snap.bot_extensions.clone()));
        }
        if dirty.intersects(DirtySlices::EMOJI_SUGGESTIONS) {
            self.inner
                .emoji_suggestions
                .set(Arc::new(snap.emoji_suggestions.clone()));
        }
        if dirty.intersects(DirtySlices::DATA_USAGE) {
            self.inner.data_usage.set(Arc::new(snap.data_usage.clone()));
        }
        if dirty.intersects(DirtySlices::PROXY_DIAGNOSTICS) {
            self.inner
                .proxy_diagnostics
                .set(Arc::new(snap.proxy_diagnostics.clone()));
        }
        if dirty.intersects(DirtySlices::EXPORT) {
            snap.pending_export.clone()
        } else {
            None
        }
    }

    pub(crate) fn app_lock(&self) -> Option<crangram_client::AppLock> {
        #[cfg(feature = "preview")]
        if self.inner.client.borrow().is_none() {
            return self.observer.app_lock.clone();
        }
        self.inner
            .client
            .borrow()
            .as_ref()
            .map(TelegramClient::app_lock)
    }

    pub(crate) fn auth(&self) -> StateFlow<AuthSlice> {
        self.inner.auth.as_state_flow()
    }

    pub(crate) fn connection(&self) -> StateFlow<ConnectionStatus> {
        self.inner.connection.as_state_flow()
    }

    pub(crate) fn profile(&self) -> StateFlow<Option<AccountProfile>> {
        self.inner.profile.as_state_flow()
    }

    pub(crate) fn dialogs(&self) -> StateFlow<DialogsSlice> {
        self.inner.dialogs.as_state_flow()
    }

    pub(crate) fn chat_peek(&self) -> StateFlow<Option<Arc<crangram_client::ChatPeekState>>> {
        self.inner.chat_peek.as_state_flow()
    }

    pub(crate) fn venue_search(&self) -> StateFlow<Arc<crangram_client::VenueSearchState>> {
        self.inner.venue_search.as_state_flow()
    }

    pub(crate) fn contacts_sync(&self) -> StateFlow<crangram_client::ContactsSyncState> {
        self.inner.contacts_sync.as_state_flow()
    }

    pub(crate) fn top_peers(&self) -> StateFlow<crangram_client::TopPeersState> {
        self.inner.top_peers.as_state_flow()
    }

    pub(crate) fn active_chat(&self) -> StateFlow<Option<ChatId>> {
        self.inner.active_chat.as_state_flow()
    }

    pub(crate) fn outbox(&self) -> StateFlow<Option<Arc<ScheduledOutbox>>> {
        self.inner.outbox.as_state_flow()
    }

    pub(crate) fn poll_voters(&self) -> StateFlow<Option<crangram_client::PollVotersState>> {
        self.inner.poll_voters.as_state_flow()
    }

    pub(crate) fn send_as(&self) -> StateFlow<Option<crangram_client::SendAsState>> {
        self.inner.send_as.as_state_flow()
    }

    pub(crate) fn instant_view(&self) -> StateFlow<crangram_client::InstantViewState> {
        self.inner.instant_view.as_state_flow()
    }

    pub(crate) fn composer_card(&self) -> StateFlow<Option<crangram_client::ComposerCard>> {
        self.inner.composer_card.as_state_flow()
    }

    pub(crate) fn can_send_when_online(&self) -> StateFlow<bool> {
        self.inner.can_send_when_online.as_state_flow()
    }

    pub(crate) fn scheduled_send(&self) -> StateFlow<ScheduledSend> {
        self.inner.scheduled_send.as_state_flow()
    }

    pub(crate) fn chat_dialog_open(&self) -> bool {
        self.inner.outbox.value().is_some()
            || self.inner.discussion.value().is_some()
            || self.inner.report_flow.value().is_some()
    }

    pub(crate) fn deletion_scopes(&self) -> StateFlow<DeletionScopes> {
        self.inner.deletion_scopes.as_state_flow()
    }

    pub(crate) fn discussion(&self) -> StateFlow<Option<Arc<Discussion>>> {
        self.inner.discussion.as_state_flow()
    }

    pub(crate) fn channel_boost(&self) -> StateFlow<Option<crangram_client::ChannelBoost>> {
        self.inner.channel_boost.as_state_flow()
    }

    pub(crate) fn chat_info(&self) -> StateFlow<Option<ChatInfoView>> {
        self.inner.chat_info.as_state_flow()
    }

    pub(crate) fn inactivity(&self) -> StateFlow<crangram_client::AccountInactivity> {
        self.inner.inactivity.as_state_flow()
    }

    pub(crate) fn account_lifecycle(&self) -> StateFlow<crangram_client::AccountLifecycleState> {
        self.inner.account_lifecycle.as_state_flow()
    }

    pub(crate) fn chat_settings(&self) -> StateFlow<crangram_client::ChatSettingsState> {
        self.inner.chat_settings.as_state_flow()
    }

    pub(crate) fn chat_invites(&self) -> StateFlow<Option<crangram_client::ChatInvitesState>> {
        self.inner.chat_invites.as_state_flow()
    }

    pub(crate) fn admin_log(&self) -> StateFlow<crangram_client::AdminLogState> {
        self.inner.admin_log.as_state_flow()
    }

    pub(crate) fn chat_stats(&self) -> StateFlow<Arc<crangram_client::ChatStatsState>> {
        self.inner.chat_stats.as_state_flow()
    }

    pub(crate) fn community_discovery(
        &self,
    ) -> StateFlow<Arc<crangram_client::CommunityDiscoveryState>> {
        self.inner.community_discovery.as_state_flow()
    }

    pub(crate) fn channel_feed(&self) -> StateFlow<Arc<crangram_client::ChannelFeedState>> {
        self.inner.channel_feed.as_state_flow()
    }

    pub(crate) fn bot_management(&self) -> StateFlow<Arc<crangram_client::BotManagementState>> {
        self.inner.bot_management.as_state_flow()
    }

    pub(crate) fn ai_assist(&self) -> StateFlow<Arc<crangram_client::AiAssistState>> {
        self.inner.ai_assist.as_state_flow()
    }

    pub(crate) fn stories(&self) -> StateFlow<Arc<crangram_client::StoriesState>> {
        self.inner.stories.as_state_flow()
    }

    pub(crate) fn group_moderation(&self) -> StateFlow<crangram_client::GroupModerationState> {
        self.inner.group_moderation.as_state_flow()
    }

    pub(crate) fn member_actions(&self) -> StateFlow<crangram_client::MemberActionsState> {
        self.inner.member_actions.as_state_flow()
    }

    pub(crate) fn blocked(&self) -> StateFlow<Arc<BlockedPeers>> {
        self.inner.blocked.as_state_flow()
    }

    pub(crate) fn report_flow(&self) -> StateFlow<Option<ReportFlow>> {
        self.inner.report_flow.as_state_flow()
    }
    pub(crate) fn privacy_settings(&self) -> StateFlow<crangram_client::PrivacySettingsState> {
        self.inner.privacy_settings.as_state_flow()
    }

    pub(crate) fn notify_settings(&self) -> StateFlow<NotifySettingsState> {
        self.inner.notify_settings.as_state_flow()
    }

    pub(crate) fn two_step(&self) -> StateFlow<crangram_client::TwoStepState> {
        self.inner.two_step.as_state_flow()
    }

    pub(crate) fn profile_media(&self) -> StateFlow<crangram_client::ProfileMediaState> {
        self.inner.profile_media.as_state_flow()
    }

    pub(crate) fn archive_settings(&self) -> StateFlow<ArchiveSettingsState> {
        self.inner.archive_settings.as_state_flow()
    }

    pub(crate) fn appearance_prefs(&self) -> StateFlow<crangram_client::AppearancePrefsState> {
        self.inner.appearance_prefs.as_state_flow()
    }

    pub(crate) fn localization(&self) -> StateFlow<crangram_client::LocalizationState> {
        self.inner.localization.as_state_flow()
    }

    pub(crate) fn mini_apps(&self) -> StateFlow<crangram_client::MiniAppsState> {
        self.inner.mini_apps.as_state_flow()
    }

    pub(crate) fn passkeys(&self) -> StateFlow<crangram_client::PasskeysState> {
        self.inner.passkeys.as_state_flow()
    }

    pub(crate) fn passport(&self) -> StateFlow<crangram_client::PassportState> {
        self.inner.passport.as_state_flow()
    }

    pub(crate) fn rich_documents(&self) -> StateFlow<Arc<crangram_client::RichDocumentsState>> {
        self.inner.rich_documents.as_state_flow()
    }

    pub(crate) fn album_composer(&self) -> StateFlow<Arc<crangram_client::AlbumComposerState>> {
        self.inner.album_composer.as_state_flow()
    }

    pub(crate) fn channel_direct_messages(
        &self,
    ) -> StateFlow<Arc<crangram_client::ChannelDirectMessagesState>> {
        self.inner.channel_direct_messages.as_state_flow()
    }

    pub(crate) fn group_ephemeral(&self) -> StateFlow<Arc<crangram_client::GroupEphemeralState>> {
        self.inner.group_ephemeral.as_state_flow()
    }

    pub(crate) fn sessions(&self) -> StateFlow<SessionsSlice> {
        self.inner.sessions.as_state_flow()
    }

    pub(crate) fn self_extended_profile(
        &self,
    ) -> StateFlow<crangram_client::SelfExtendedProfileState> {
        self.inner.self_extended_profile.as_state_flow()
    }

    pub(crate) fn default_history_ttl(&self) -> StateFlow<crangram_client::DefaultHistoryTtlState> {
        self.inner.default_history_ttl.as_state_flow()
    }

    pub(crate) fn expression_picker(&self) -> StateFlow<Arc<ExpressionPickerState>> {
        self.inner.expression_picker.as_state_flow()
    }

    pub(crate) fn bot_chat(&self) -> StateFlow<Arc<crangram_client::BotChatState>> {
        self.inner.bot_chat.as_state_flow()
    }

    pub(crate) fn bot_inline_keyboards(
        &self,
    ) -> StateFlow<Arc<[(i64, crangram_client::MessageInlineKeyboard)]>> {
        self.inner.bot_inline_keyboards.as_state_flow()
    }

    pub(crate) fn bot_extensions(&self) -> StateFlow<Arc<crangram_client::BotExtensionsState>> {
        self.inner.bot_extensions.as_state_flow()
    }

    pub(crate) fn sticker_gif_catalog(
        &self,
    ) -> StateFlow<Arc<crangram_client::StickerGifCatalogState>> {
        self.inner.sticker_gif_catalog.as_state_flow()
    }

    pub(crate) fn emoji_suggestions(
        &self,
    ) -> StateFlow<Arc<crangram_client::EmojiSuggestionsState>> {
        self.inner.emoji_suggestions.as_state_flow()
    }

    pub(crate) fn data_usage(&self) -> StateFlow<Arc<crangram_client::DataUsageSettingsState>> {
        self.inner.data_usage.as_state_flow()
    }

    pub(crate) fn proxy_diagnostics(
        &self,
    ) -> StateFlow<Arc<crangram_client::ProxyDiagnosticsState>> {
        self.inner.proxy_diagnostics.as_state_flow()
    }

    pub(crate) fn data_portability(&self) -> StateFlow<Arc<crangram_client::DataPortabilityState>> {
        self.inner.data_portability.as_state_flow()
    }

    pub(crate) fn watch_companion(&self) -> StateFlow<Arc<crangram_client::WatchCompanionState>> {
        self.inner.watch_companion.as_state_flow()
    }

    pub(crate) fn device_locations(&self) -> StateFlow<crangram_client::client::DeviceLocations> {
        self.inner.device_locations.as_state_flow()
    }

    pub(crate) fn messages(&self) -> StateFlow<MessagesSlice> {
        self.inner.messages.as_state_flow()
    }

    pub(crate) fn reactions(&self) -> StateFlow<ReactionsSlice> {
        self.inner.reactions.as_state_flow()
    }

    pub(crate) fn call_audio(&self) -> StateFlow<bool> {
        self.inner.call_audio.as_state_flow()
    }

    pub(crate) fn call(&self) -> StateFlow<Option<VoipCallView>> {
        self.inner.call.as_state_flow()
    }

    pub(crate) fn call_history(&self) -> StateFlow<crangram_client::CallHistoryState> {
        self.inner.call_history.as_state_flow()
    }

    pub(crate) fn group_call(&self) -> StateFlow<crangram_client::GroupCallState> {
        self.inner.group_call.as_state_flow()
    }

    pub(crate) fn recording(&self) -> StateFlow<RecordingSlice> {
        self.inner.recording.as_state_flow()
    }

    pub(crate) fn banner(&self) -> StateFlow<Option<String>> {
        self.inner.banner.as_state_flow()
    }

    pub(crate) fn calendar(&self) -> StateFlow<Option<Arc<crangram_client::CalendarPage>>> {
        self.inner.calendar.as_state_flow()
    }

    pub(crate) async fn storage_usage(
        &self,
        limit: Option<FileCacheLimit>,
    ) -> Option<Arc<StorageUsage>> {
        let scan = self
            .inner
            .client
            .borrow()
            .as_ref()
            .map(TelegramClient::storage_scan);
        #[cfg(feature = "preview")]
        if scan.is_none() && limit.is_none() {
            return self.observer.storage.as_ref().map(StateFlow::value);
        }
        let scan = scan?;
        let report = coroflow::with_context(&coroflow::Dispatchers::io(), async move {
            match limit {
                Some(limit) => scan.apply_file_limit(limit).ok().map(Arc::new),
                None => Some(Arc::new(scan.measure())),
            }
        })
        .await
        .ok()??;
        if limit.is_some() {
            self.dispatch(ClientCommand::RefreshCachedFiles);
        }
        Some(report)
    }

    pub(crate) fn downloads(&self) -> StateFlow<Arc<[FileProgress]>> {
        self.inner.downloads.as_state_flow()
    }

    pub(crate) fn rtmp_value(
        &self,
        target: crangram_client::RtmpTarget,
        field: crangram_client::RtmpField,
    ) -> Option<String> {
        if self
            .origin
            .is_some_and(|visit| visit != self.inner.visit.value())
        {
            return None;
        }
        self.inner
            .client
            .try_borrow()
            .ok()?
            .as_ref()?
            .rtmp_value(target, field)
            .map(str::to_owned)
    }

    pub(crate) fn can_export(&self, export: &MediaExport) -> bool {
        self.inner
            .client
            .borrow()
            .as_ref()
            .is_some_and(|client| client.can_export(export))
    }

    pub(crate) fn exports(&self) -> SharedFlow<MediaExport> {
        self.inner.exports.as_shared_flow()
    }

    pub(crate) fn deep_link_preview(&self) -> StateFlow<crangram_client::DeepLinkPreviewState> {
        self.inner.deep_link_preview.as_state_flow()
    }

    pub(crate) fn transcribe_translate(
        &self,
    ) -> StateFlow<crangram_client::TranscribeTranslateState> {
        self.inner.transcribe_translate.as_state_flow()
    }

    pub(crate) fn ephemeral_viewer(&self) -> StateFlow<Option<EphemeralMediaViewer>> {
        self.inner.ephemeral_viewer.as_state_flow()
    }

    pub(crate) fn effects_dice_emoji(&self) -> StateFlow<Arc<EffectsDiceEmojiState>> {
        self.inner.effects_dice_emoji.as_state_flow()
    }

    pub(crate) fn accounts(&self) -> StateFlow<crangram_client::AccountsState> {
        self.inner.accounts.as_state_flow()
    }
}
