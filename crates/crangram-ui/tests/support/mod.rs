use std::rc::Rc;

use coroflow::TestScheduler;
use crangram_client::{
    AppSnapshot, AuthStage, ChatId, ChatMessage, ClientCommand, ConnectionStatus, DeliveryState,
    DialogSummary,
};
use crangram_ui::{CrangramPreview, PreviewCommands, PreviewOverlays};
use cranpose::prelude::{CompositionLocalProvider, EdgeInsets, local_safe_area_insets};
use cranpose_coroflow::{ProvideTestScheduler, ProvideViewModelStore, ViewModelStore};
use cranpose_testing::{RobotTestRule, TestRenderer, create_headless_robot_test};

pub(crate) const CHAT: ChatId = ChatId::User(1);
pub(crate) const SENT: &str = "Earlier message";
pub(crate) const DRAFT: &str = "Unsent draft";

/// Opens the settings from the menu beside the chat list.
pub(crate) fn open_settings(robot: &mut Robot) {
    for tag in ["open-menu-btn", "open-settings-btn"] {
        assert!(robot.find_by_tag(tag).click(), "no {tag} on screen");
        robot.wait_for_motion();
    }
}

pub(crate) fn conversation() -> AppSnapshot {
    AppSnapshot {
        discussion: None,
        outbox: None,
        scheduled_send: crangram_client::ScheduledSend::Idle,
        can_send_when_online: false,
        has_discussion: false,
        connection: ConnectionStatus::Connected,
        auth: AuthStage::Authorized,
        profile: None,
        folders: vec![],
        folder_rules: vec![],
        folder_editor: crangram_client::FolderEditorState::default(),
        shared_folders: Default::default(),
        active_folder_id: 0,
        default_folder_id: None,
        forum_topic_layout: crangram_client::ForumTopicLayout::VerticalList,
        active_private_no_forwards: None,
        active_contact_policy: crangram_client::ContactPolicy::Free,
        private_text: Default::default(),
        forward_payment: None,
        interactive_emoji: None,
        dialogs: vec![DialogSummary {
            id: CHAT,
            title: "Chat".into(),
            username: None,
            preview: String::new(),
            preview_thumb_bytes: None,
            time_label: String::new(),
            last_date: 1,
            unread_count: 0,
            unread_mark: false,
            unread_mentions_count: 0,
            unread_reactions_count: 0,
            pinned: false,
            muted: false,
            online: false,
            activity_label: None,
            is_secret: false,
            secret_status: None,
            pending_secret_request: false,
            draft: Some(DRAFT.into()),
            avatar_color: 0,
            avatar_bytes: None,
            folder_id: 0,
            supports_calls: false,
            access_hash: 0,
            is_channel: false,
            can_post: true,
            verified: false,
            status_subtitle: String::new(),
        }],
        folder_pages: vec![],
        dialog_batch: None,
        active_chat: Some(CHAT),
        active_draft_reply: None,
        active_draft_external: None,
        interrupted_edits: Default::default(),
        active_draft_preview: Default::default(),
        composer_card: None,
        stale_paid_previews: vec![],
        active_messages: vec![ChatMessage {
            protected: false,
            comments: None,
            id: 1,
            sender_id: None,
            sender_name: "You".into(),
            outgoing: true,
            text: SENT.into(),
            entities: vec![],
            date: 1,
            time_label: "12:00".into(),
            edited: false,
            pinned: false,
            forwarded_from: None,
            forwarded_from_chat: None,
            reply_to_id: None,
            reply_preview: None,
            delivery: DeliveryState::Sent,
            reactions: vec![],
            attachment: None,
            ttl_seconds: 0,
            ttl_remaining_secs: None,
            is_service: false,
            views: None,
            post_author: None,
            grouped_id: None,
            fact_check: None,
        }],
        active_secret_info: None,
        active_call: None,
        call_history: Default::default(),
        group_call: Default::default(),
        contacts: vec![],
        recent_searches: std::sync::Arc::default(),
        dialog_search: crangram_client::GlobalSearch::default(),
        contact_search: crangram_client::DirectorySearch::default(),
        search_results: vec![],
        recording_voice: false,
        recording_secs: 0,
        recording_level: 0.0,
        voice_recorder: crangram_client::VoiceRecorderSnapshot::default(),
        status_banner: None,
        saved_api_id: None,
        auth_busy: false,
        auth_error: None,
        active_dc_id: 2,
        active_layer: 237,
        history_loading: false,
        history_error: None,
        has_more_history: false,
        first_unread_id: None,
        read_inbox_max_id: 0,
        voice_playback_speed: 1.0,
        pinned_messages: vec![],
        pinned_list: crangram_client::PinnedListState {
            can_pin: true,
            ..crangram_client::PinnedListState::default()
        },
        in_chat_search: None,
        saved_browser: None,
        member_directory: None,
        active_chat_participants: vec![],
        jump_target_message_id: None,
        jump_media_time: None,
        chat_info: None,
        channel_boost: None,
        report_flow: None,
        sponsored: None,
        sponsored_history: None,
        sponsored_video: None,
        inactivity: Default::default(),
        account_lifecycle: Default::default(),
        chat_settings: crangram_client::ChatSettingsState::default(),
        chat_invites: None,
        admin_log: Default::default(),
        chat_stats: Default::default(),
        community_discovery: Default::default(),
        channel_feed: Default::default(),
        bot_management: Default::default(),
        ai_assist: Default::default(),
        stories: Default::default(),
        group_moderation: crangram_client::GroupModerationState::default(),
        member_actions: Default::default(),
        active_sessions: vec![],
        sessions_loading: false,
        websites: Default::default(),
        blocked: Default::default(),
        self_extended_profile: Default::default(),
        default_history_ttl: Default::default(),
        privacy_settings: crangram_client::PrivacySettingsState::default(),
        notify_settings: crangram_client::NotifySettingsState::default(),
        two_step: Default::default(),
        profile_media: Default::default(),
        ephemeral_viewer: None,
        effects_dice_emoji: Default::default(),
        archive_settings: crangram_client::ArchiveSettingsState::default(),
        archived_mentions: vec![],
        dialog_snooze_deadlines: vec![],
        expression_picker: Default::default(),
        sticker_gif_catalog: Default::default(),
        message_read_by: None,
        poll_voters: None,
        unread_alerts: crangram_client::UnreadAlertsState::default(),
        send_as: None,
        instant_view: Default::default(),
        forum_topics: vec![],
        share_forum: None,
        forum_paging: crangram_client::ForumPaging::Complete,
        forum_manage: Default::default(),
        active_forum_topic_id: None,
        contact_search_results: vec![],
        pending_export: None,
        calendar: None,
        downloads: Default::default(),
        dark_theme_override: None,
        active_chat_reactions: Default::default(),
        star_reactions: Default::default(),
        reaction_catalog: Default::default(),
        message_reactions: None,
        has_more_dialogs: false,
        dialogs_loading: false,
        deep_link_preview: Default::default(),
        contacts_sync: crangram_client::ContactsSyncState::default(),
        top_peers: crangram_client::TopPeersState::default(),
        transcribe_translate: Default::default(),
        bot_chat: crangram_client::BotChatState::default(),
        bot_inline_keyboards: vec![],
        bot_extensions: crangram_client::BotExtensionsState::default(),
        emoji_suggestions: crangram_client::EmojiSuggestionsState::default(),
        data_usage: crangram_client::DataUsageSettingsState::default(),
        proxy_diagnostics: crangram_client::ProxyDiagnosticsState::default(),
        data_portability: crangram_client::DataPortabilityState::default(),
        appearance_prefs: crangram_client::AppearancePrefsState::default(),
        localization: crangram_client::LocalizationState::default(),
        mini_apps: crangram_client::MiniAppsState::default(),
        passkeys: crangram_client::PasskeysState::default(),
        passport: crangram_client::PassportState::default(),
        rich_documents: crangram_client::RichDocumentsState::default(),
        album_composer: crangram_client::AlbumComposerState::default(),
        channel_direct_messages: crangram_client::ChannelDirectMessagesState::default(),
        group_ephemeral: crangram_client::GroupEphemeralState::default(),
        chat_peek: None,
        venue_search: crangram_client::VenueSearchState::default(),
        accounts: crangram_client::AccountsState::default(),
        watch_companion: crangram_client::WatchCompanionState::default(),
    }
}

pub(crate) type Robot = RobotTestRule<TestRenderer>;

pub(crate) fn render(snapshot: AppSnapshot, record: impl Fn(ClientCommand) + 'static) -> Robot {
    render_with_scheduler(snapshot, record, None)
}

pub(crate) fn render_with_scheduler(
    snapshot: AppSnapshot,
    record: impl Fn(ClientCommand) + 'static,
    scheduler: Option<Rc<TestScheduler>>,
) -> Robot {
    render_commands(snapshot, PreviewCommands::new(record), scheduler)
}

pub(crate) fn render_commands(
    snapshot: AppSnapshot,
    commands: PreviewCommands,
    scheduler: Option<Rc<TestScheduler>>,
) -> Robot {
    render_with_insets(snapshot, commands, scheduler, EdgeInsets::default())
}

pub(crate) fn render_with_insets(
    snapshot: AppSnapshot,
    commands: PreviewCommands,
    scheduler: Option<Rc<TestScheduler>>,
    insets: EdgeInsets,
) -> Robot {
    let store = ViewModelStore::default();
    store.put((), commands);
    let mut robot = create_headless_robot_test(480, 800, move || {
        let content = || {
            CompositionLocalProvider([local_safe_area_insets().provides(insets)], || {
                ProvideViewModelStore(store.clone(), || {
                    CrangramPreview(snapshot.clone(), PreviewOverlays::default());
                });
            });
        };
        match &scheduler {
            Some(time) => ProvideTestScheduler(time, content),
            None => content(),
        }
    });
    robot.wait_for_motion();
    robot
}
