//! Cooperative pure-Rust Telegram client built strictly on Cranpose unified services.

#![deny(unsafe_code)]
#![deny(missing_docs)]

mod account_lifecycle;
pub use account_lifecycle::{
    AccountLifecycleState, DELETE_CONFIRMATION_PHRASE, PhoneChangeStage,
    is_delete_confirmation_valid, validate_change_phone_number,
};
mod accounts;
pub use accounts::{
    AccountKey, AccountSummary, AccountsRegistry, AccountsState, MAX_FREE_ACCOUNTS,
    load_accounts_registry, save_accounts_registry,
};
mod ai_assist;
pub use ai_assist::{
    AI_DATA_DISCLOSURE_NOTICE, AiAssistState, AiComposeMode, AiComposeTone, AiEditRequest,
    AiEditState, AiFeatureAvailability, SummaryState, SummaryTarget, SummaryViewMode,
};
mod album_composer;
pub use album_composer::{
    AlbumCaptionPosition, AlbumComposerItem, AlbumComposerState, AlbumMediaKind,
    AlbumMoveDirection, AlbumPayment, AlbumSendSilence, AlbumSpoilerMode, AlbumUploadSpec,
    MAX_ALBUM_ITEMS,
};
mod idle_lock;
pub use idle_lock::IdleLock;
mod app_lock;
pub use app_lock::{AppLock, ContentAccess, LockAction, LockFailure, LockState};
mod appearance_prefs;
pub use appearance_prefs::{
    AppearanceAccent, AppearancePrefsState, AppearancePrefsUpdate, ChatWallpaperAction,
    ChatWallpaperOverride, ChatWallpaperScope, TEXT_SCALE_DEFAULT_PERCENT, TEXT_SCALE_MAX_PERCENT,
    TEXT_SCALE_MIN_PERCENT, TEXT_SCALE_PRESETS, TelegramWallpaperEntry,
};
mod localization;
pub use localization::{
    ClockFormat, DEFAULT_LANG_PACK, LangPackEntry, LangPackLanguageEntry, LocalizationState,
    PluralCategory, PluralizedString, TextDirection, builtin_languages, cldr_plural_category,
    detect_text_direction, format_localized_date_divider, format_localized_time, is_rtl_language,
    isolate_bidi_span, sanitize_display_text,
};
mod mini_apps;
pub use mini_apps::{
    ActiveMiniAppSession, AgeCheck, AttachMenuBotEntry, AttachMenuPeerScope,
    AttachMenuToggleAction, MiniAppCloseGuard, MiniAppDeviceFeature, MiniAppDevicePermissions,
    MiniAppLaunchRequest, MiniAppLaunchSource, MiniAppPermissionDecision, MiniAppPermissionPrompt,
    MiniAppsState, WriteAccessConsent, mini_app_display_host, validate_mini_app_url,
};
mod passkeys;
pub use passkeys::{
    PasskeyChallengeView, PasskeyEntry, PasskeyLoginAssertion, PasskeyRegistrationCredential,
    PasskeysState, parse_passkey_challenge,
};
mod passport;
pub use passport::{
    PassportAuthFormView, PassportAuthRequest, PassportFieldValues, PassportRequiredItem,
    PassportState, PassportValueKind, PassportVaultEntry, build_credentials_json,
    parse_passport_deep_link,
};
pub mod webm_sticker;
pub use webm_sticker::{
    DecodedWebmSticker, WebmStickerError, WebmStickerFrame, decode_webm_sticker, is_webm_payload,
};
pub mod camera_capture;
pub use camera_capture::{
    CameraCaptureError, CapturedRgbaFrame, DualCameraPipCorner, EncodedCameraVideo,
    MAX_CAPTURED_VIDEO_FRAMES, ROUND_VIDEO_EDGE_PX, composite_dual_camera_png,
    composite_dual_camera_rgba, encode_round_video_mp4, encode_story_video_mp4,
};
mod watch_companion;
pub use watch_companion::{
    DEFAULT_WATCH_QUICK_REPLIES, MAX_WATCH_CHATS, MAX_WATCH_QUICK_REPLIES,
    MAX_WATCH_QUICK_REPLY_BYTES, WATCH_PATH_MARK_READ, WATCH_PATH_REPLY, WATCH_PATH_REQUEST_SYNC,
    WATCH_PATH_SYNC, WatchChatSummary, WatchCommand, WatchCompanionState, WatchLinkAvailability,
    WatchPeerSummary, WatchPushRequest, WatchSyncMode, WatchSyncPayload, decode_watch_command,
    decode_watch_sync, default_quick_replies, encode_watch_mark_read, encode_watch_reply,
    encode_watch_sync, sanitize_quick_replies,
};
pub mod archive_snooze;
pub mod audio_bridge;
mod audio_queue;
mod track_metadata;
pub use audio_queue::{
    AudioQueueState, AudioQueueTrack, AudioRepeatMode, AudioStepTrigger, MAX_AUDIO_QUEUE_TRACKS,
    clear_audio_queue_storage, load_audio_queue, persist_account_queue, restore_account_queue,
    save_audio_queue,
};
mod bot_extensions;
pub use bot_extensions::{
    ActiveGameSession, BotExtensionsState, GameHighScoreRow, GameScoreUpdate,
    MAX_REQUESTED_PEERS_LIMIT, RequestedPeerCandidate, RequestedPeerFilter, RequestedPeerRequest,
    UrlAuthDecision, UrlAuthPrompt, UrlAuthTarget, filter_requested_peer_candidates,
    format_game_score_share,
};
mod bot_interactions;
pub use bot_interactions::{
    BotCallbackFeedback, BotChatState, BotCommandItem, BotMenuAction, InlineBotResultItem,
    InlineButtonAction, InlineKeyboardButton, InlineQueryState, InlineSwitchPmPrompt,
    MAX_BOT_START_PARAM_BYTES, MessageInlineKeyboard, ReplyKeyboardButton, ReplyKeyboardButtonKind,
    ReplyKeyboardState, parse_inline_bot_trigger, validate_start_param,
};
mod bot_management;
pub use bot_management::{
    AssignGuardBotRequest, BotManagementState, BotSettingToggle, BotTokenAction,
    CreateDelegatedBotRequest, GuardJoinPolicy, GuestBotCandidate, GuestBotReplyAttribution,
    MASKED_BOT_TOKEN, ManagedBotItem, UpdateBotPermissionsRequest, UpdateBotProfileRequest,
    validate_bot_username,
};
mod in_app_browser;
pub use in_app_browser::{
    BrowserDownloadEntry, BrowserDownloadStatus, BrowserLinkPrompt, BrowserTabSource,
    InAppBrowserState, InAppBrowserTab, browser_display_host, suggested_download_name,
    validate_browser_url,
};
mod business_reply;
pub use business_reply::{
    AwaySchedule, BusinessAudience, BusinessReply, BusinessReplyChange, ReplyTiming,
};
mod quick_replies;
pub use quick_replies::{
    QuickReplies, QuickReplyAction, QuickReplyStatus, ReplyPart, ReplyReview, ReplyShortcut,
    ShortcutChange, ShortcutId,
};
mod bot_chat;
pub use bot_chat::{BotChatAccess, BotChatAction, BotChatStatus};
mod business_bots;
pub use business_bots::{
    BusinessBot, BusinessBotCandidate, BusinessBotGrant, BusinessBotPermission, BusinessBots,
    BusinessBotsStatus,
};
mod business_links;
pub use business_links::{BusinessLink, BusinessLinkChange, BusinessLinkStatus, BusinessLinks};
mod business_schedule;
pub use business_schedule::{BusinessSchedule, BusinessTimezones};
mod business_address;
pub use business_address::BusinessAddress;
mod business_profile;
pub use business_profile::{
    BusinessHours, BusinessPoint, BusinessProfile, BusinessZone, OpeningInterval,
};
mod calendar;
pub use calendar::{CalendarPage, CalendarSource, CalendarStatus, CalendarWindow};
mod call_history;
pub use call_history::{
    CallAudioRoute, CallDebugConsent, CallDirectionKind, CallHistoryEntry, CallHistoryFilter,
    CallHistoryPage, CallHistoryState, CallNetworkHandoffState, MAX_CALL_FEEDBACK_COMMENT_CHARS,
    PendingCallFeedback,
};
mod group_calls;
pub use crangram_voip::conference::VerificationProgress as ConferenceVerification;
pub use group_calls::{
    ActiveGroupCall, BroadcastIntent, BroadcastPart, BroadcastPlayback, BroadcastQuality,
    BroadcastRetry, BroadcastSource, BroadcastTile, BroadcastVideo, ConferenceCamera,
    ConferenceCameraAction, ConferenceChat, ConferenceMessage, ConferenceSource, ConferenceVideo,
    GroupAudioState, GroupCallCommentItem, GroupCallCommentModeration, GroupCallInviteScope,
    GroupCallJoinMode, GroupCallKind, GroupCallMediaMode, GroupCallParticipantAction,
    GroupCallParticipantView, GroupCallRecordAction, GroupCallRef, GroupCallRtmpConfig,
    GroupCallScreenShareAction, GroupCallScreenShareAction as ScreenShareAction,
    GroupCallSettingsAction, GroupCallState, GroupCallStreamChannelView, GroupScreenShare,
    GroupScreenShare as ScreenShareState, JoinMutedPolicy, LiveCommentPolicy, LiveCommentRemoval,
    LiveCommentScope, LiveCommentSource, RoomMessagesPolicy, RtmpField, RtmpKeyVisibility,
    RtmpTarget, RtmpUrlAction, ScheduledReminderAction, VideoOrientation,
};
mod cdn;
mod channel_direct_messages;
mod channel_feed;
pub mod chat_settings;
mod contact_policy;
pub use contact_policy::{ContactPolicy, PrivateTextQuote, PrivateTextState};
mod checkout;
pub use checkout::{
    Checkout, CheckoutStatus, ContactField, GatewayAction, GatewayPage, InvoiceOffer,
    InvoiceReview, OrderDetails, OrderQuote, PriceLine, ProviderPayment, SavedCheckout, SavedStep,
    ShippingChoice, StarPayment, VerificationLink,
};
mod invoice;
pub use invoice::InvoiceDelivery;
mod invoice_photo;
pub use invoice_photo::{InvoicePhoto, InvoicePhotoState};
mod paid_album;
pub use paid_album::{
    PaidAlbum, PaidAlbumItem, PaidFile, PaidItem, PaidPhoto, PaidPhotoState, PaidVideo,
};
mod paid_media;
pub use paid_media::PaidPreviewItem;
mod payment_receipt;
pub use channel_direct_messages::{
    ChannelDirectMessage, ChannelDirectMessageKind, ChannelDirectMessagesState,
    ChannelDirectThreadSummary, ChannelInboxPermission, ChannelMessageQuote, SuggestedPostDecision,
    SuggestedPostStatus, SuggestedPostView,
};
pub use channel_feed::{
    ChannelFeedAvailability, ChannelFeedDensity, ChannelFeedState, ChannelFeedTab,
    FeedChannelVisibility, FeedInterestCategory, FeedPostEntry, FeedPostFeedback,
    HiddenFeedChannel,
};
pub use payment_receipt::{PaymentReceipt, ReceiptDetails, ReceiptSeller, ReceiptStatus};
mod channel_revenue;
pub use channel_revenue::{ChannelBalances, ChannelRevenue, RevenueAmount, RevenueUnit};
mod prepaid_giveaway;
pub use prepaid_giveaway::{
    GiveawayAccess, GiveawayAction, GiveawayCategory, GiveawayChannel, GiveawayOffer,
    GiveawayOptions, GiveawayPrize, GiveawayPurchase, GiveawayReview, GiveawayStep, GiveawayTerms,
    PrepaidGiveaway,
};
mod channel_boost;
pub use channel_boost::{BoostAction, BoostSlot, BoostStep, ChannelBoost};
mod chat_stats;
pub use chat_stats::{
    BroadcastStatsSummary, ChatStatsPayload, ChatStatsState, MegagroupStatsSummary,
    MessageStatsSummary, PUBLIC_FORWARDS_PAGE_LIMIT, PostInteractionRow, PublicForwardEntry,
    StatsDateRange, StatsGraphCard, StatsGraphSeries, StatsGraphSlot, StatsGraphState,
    StatsMetricValue, StatsPercentMetric, TopGroupAdmin, TopGroupInviter, TopGroupPoster,
    parse_stats_graph_json,
};
pub mod checklists;
pub mod client;
pub use client::DraftPreviewPreference;
mod community_discovery;
pub use community_discovery::{
    CommunityCollapseState, CommunityDetailView, CommunityDiscoveryState, CommunityDiscoveryTab,
    CommunityLinkedPeer, CommunitySummary, LinkedCommunityRef, RecommendedChannelSummary,
};
pub mod contacts_manage;
mod data_usage;
pub use data_usage::{
    AutoDownloadRuleSet, AutoplayMedia, CacheRetention, CacheScope, DataUsageCounters,
    DataUsageSettingsState, DataUsageTotals, DownloadRuleSync, FILE_LIMIT_PRESETS, MediaAutoplay,
    MediaUsageKind, NetworkKind, PHOTO_LIMIT_PRESETS, TransferDirection, VIDEO_LIMIT_PRESETS,
    format_byte_size,
};
mod data_portability;
pub use data_portability::{
    AccountExportFormat, AccountExportOptions, DataPortabilityState, ExportJobPhase,
    HISTORY_IMPORT_HEAD_LINES, HistoryImportDraft, HistoryImportPhase, HistoryImportPreview,
    MAX_HISTORY_IMPORT_BYTES, extract_import_head, html_escape, json_escape,
};
mod offline_export;
pub use offline_export::{
    MAX_OFFLINE_EXPORT_BYTES, OfflineExportArchive, OfflineExportChat, OfflineExportContact,
    OfflineExportDialog, OfflineExportError, OfflineExportMessage, OfflineExportProfile,
    OfflineExportSearchHit,
};
pub mod dc_link;
mod deep_link;
pub mod deep_link_preview;
pub mod dialog_batch;
pub mod discussion;
pub mod discussion_link;
mod ephemeral_media;
pub use ephemeral_media::{
    EPHEMERAL_TIMED_PRESETS, EphemeralMediaKind, EphemeralMediaLifecycle, EphemeralMediaMode,
    EphemeralMediaSend, EphemeralMediaSummary, EphemeralMediaViewer, EphemeralVideoShape,
    MAX_EPHEMERAL_TIMED_SECS, MIN_EPHEMERAL_TIMED_SECS, VIEW_ONCE_TTL_SECONDS,
};
mod effects_dice_emoji;
pub use effects_dice_emoji::{
    ActiveEffectBurst, AnimatedReactionBurst, CustomEmojiMatch, CustomEmojiPackSummary,
    DiceOutcome, EFFECT_BURST_DURATION_MS, EffectPreview, EffectsDiceEmojiState,
    INTERACTIVE_DICE_EMOTICONS, MessageEffectItem, decode_dice_outcome, is_supported_dice_emoticon,
};
mod emoji_suggestions;
pub use emoji_suggestions::{
    BUILTIN_EMOJI_KEYWORDS, EmojiCategoryGroup, EmojiKeywordEntry, EmojiSuggestionCategoryKind,
    EmojiSuggestionsState, MAX_EMOJI_QUERY_BYTES, MAX_EMOJI_SUGGESTIONS, apply_emoji_keyword_diff,
    match_emoji_keywords,
};
pub mod error;
pub mod extended_profile;
mod gift_shop;
mod star_reaction;
pub use star_reaction::{
    StarAction, StarChannel, StarContribution, StarOptions, StarReactionState, StarReview,
    StarSender, StarStep,
};
mod profile_gifts;
pub use gift_shop::{
    AuctionBid, AuctionRound, AuctionWin, AuctionWins, BidReview, GiftAccess, GiftAction,
    GiftAuction, GiftDesign, GiftDraft, GiftPrice, GiftQuote, GiftShop, GiftStep, ResaleDraft,
    ResaleGift, ResalePage, ResaleReview, StandingBid, TransferGift,
};
pub use profile_gifts::{GiftCollection, ProfileGift, ProfileGiftKey, ProfileGifts};
mod stars_history;
pub use stars_history::{
    StarSubscription, StarTransaction, StarTransferStatus, StarsHistory, StarsList, StarsPage,
    StarsSubscriptions, SubscriptionAction, SubscriptionIntent, SubscriptionPhase,
    SubscriptionReview, SubscriptionStatus,
};
mod account_limits;
mod countries;
pub use countries::{COUNTRIES, Country};
mod stars_balance;
pub use account_limits::{AccountLimits, LimitPair};
pub use stars_balance::{StarAmount, StarsBalance};
mod fact_check;
pub use fact_check::MessageFactCheck;
mod folders;
pub use folders::{
    FolderAppearance, FolderEditorState, FolderLimits, FolderReceipt, FolderRule, FolderTagColor,
    FolderTagVisibility, MAX_FOLDER_TITLE_CHARS,
};
pub mod forum;
mod forum_list;
pub use forum_list::{ForumList, ForumPaging, ForumRequest};
pub mod forum_manage;
pub use forum_manage::{
    CreateTopicDraft, EditTopicDraft, ForumManageState, GeneralTopicVisibility,
    MAX_TOPIC_TITLE_CHARS, PinnedTopicMove, TOPIC_ICON_COLORS, TopicClosedState, TopicPinAction,
    is_general_topic, move_pinned_topic_order, validate_topic_title,
};
mod saved;
pub use saved::{
    SavedAction, SavedBrowser, SavedFilter, SavedHistory, SavedOffset, SavedReaction, SavedSource,
    SavedTag,
};
pub mod forwarding;
pub use forwarding::{
    ForwardBatch, ForwardDestination, ForwardOptions, ForwardPayment, can_hide_author,
    expand_album_ids, message_has_media_caption,
};
mod global_search;
pub use global_search::{
    GlobalCursor, GlobalFilters, GlobalHit, GlobalSearch, PublicPostPrompt, SearchFolder,
    SearchPeers,
};
mod history_cleanup;
pub use history_cleanup::{
    AUTO_DELETE_PRESETS, DefaultHistoryTtlState, HistoryCleanupCapabilities, HistoryDeleteAudience,
    HistoryDeleteRequest, HistoryDeleteScope, MessageDeletionRights, format_auto_delete_ttl,
};
mod group_ephemeral;
pub mod group_moderation;
pub use group_ephemeral::{
    EphemeralButton, EphemeralButtonAction, EphemeralCallbackFeedback, EphemeralMessageRole,
    EphemeralPostDraft, EphemeralPostItem, GroupEphemeralState, MAX_EPHEMERAL_BUTTONS,
};
mod history_day;
pub use history_day::{HistoryDay, SearchDates};
mod history_page;
pub use history_page::HistoryExtent;
mod inactivity;
pub use inactivity::{AccountInactivity, InactivityDays};
mod composer_card;
pub mod instant_view;
pub mod invite_links;
pub use composer_card::{CardContent, ComposerCard, PageSummary, PreviewTarget};

mod link_preview;
pub mod location_contact;
pub use link_preview::{LinkPreview, PreviewLayout, PreviewSize, preview_links};
pub mod media;
mod media_editor;
mod media_editor_effects;
mod video_editor;
pub use media_editor::{
    CaptionPlacement, CropPreset, CropRect, DrawPoint, DrawStroke, DrawStrokeColor,
    EditedGifRequest, EditedMediaRequest, LivePhotoMode, MAX_CROP_PERMILLE, MAX_EDITOR_DIMENSION,
    MAX_EDITOR_PIXELS, MIN_CROP_PERMILLE, MediaDeliveryFormat, MediaEditError, MediaEditSpec,
    MediaQuality, MediaRotation, MediaSpoilerMode, ProcessedMedia, RgbaImage, apply_media_edits,
    decode_png, encode_png, process_media_bytes,
};
pub use media_editor_effects::{
    CropHandle, MAX_BLUR_RADIUS, MediaOverlay, PhotoAdjustments, StickerBadgeKind,
    adjust_crop_rect, apply_photo_adjustments, rasterize_overlay,
};
pub use video_editor::{
    ProcessedVideo, VideoCoverSelection, VideoProbe, VideoTrimRange, probe_video_mp4,
    profile_video_frames, recompress_rgba_video,
};
mod voice_recorder;
pub use voice_recorder::{
    MAX_ROUND_VIDEO_SECS, MIN_VOICE_TRIM_SPAN, RECORDING_WAVEFORM_BARS, RoundVideoUpload,
    VoiceRecorderSnapshot, VoiceRecordingPhase, clamp_voice_trim_range, compute_pcm_waveform,
    trimmed_pcm_bounds,
};
mod media_time;
pub use media_time::{MediaTime, SpoilerVisibility};
mod youtube_preview;
pub use youtube_preview::{PreviewVideo, YouTubePreview};
mod video_quality;
pub use video_quality::{VideoAlternatives, VideoQuality};
mod media_stream;
pub mod member_actions;
pub use media_stream::MediaStream;
mod mentions;
pub use mentions::{
    MentionCandidate, format_mention_markdown, format_mentions_as_markdown, parse_user_mention_url,
};
mod message_filter;
pub use message_filter::{ChatQuery, SearchFilters, SearchKind};
mod reply_excerpt;
pub use reply_excerpt::{QuoteSource, ReplyExcerpt};

mod message_quote;
pub use message_quote::{DraftReply, MessageQuote, SelectedQuote};
pub mod admin_log;
pub use admin_log::{
    AdminLogActor, AdminLogCategory, AdminLogEntry, AdminLogFilter, AdminLogState,
};
pub mod model;
mod notification_controls;
mod notification_link;
pub use notification_link::NotificationLink;
pub mod notify_settings;
mod pinned;
pub use pinned::PinnedListState;
pub mod polls;
pub mod privacy;
pub mod profile_media;
mod proxy_diagnostics;
pub use proxy_diagnostics::{
    ConnectionDiagnostics, MAX_SAVED_PROXIES, MIN_MTPROTO_SECRET_LEN, ProxyDiagnosticsState,
    ProxyDraft, ProxyEnableAction, ProxyEndpoint, ProxyNetworkProfile, StaleAccessState,
    decode_proxies, encode_proxies, validate_proxy_draft,
};
pub mod qr;
mod reporting;
mod video_schedule;
pub use video_schedule::{VideoOffer, VideoSchedule, VideoWindow};
mod sponsored;
pub use reporting::{PeerReportReason, ReportFlow, ReportOption, ReportStep, ReportTarget};
pub use sponsored::{
    SponsoredAction, SponsoredCard, SponsoredHistory, SponsoredKey, SponsoredPeer, SponsoredTarget,
};
mod reactions;
pub use reactions::{
    AllowedReactions, CUSTOM_EMOJI_FALLBACK, DEFAULT_QUICK_REACTIONS, MessageReactionsListView,
    ReactionCatalogView, ReactionKind, ReactionOption, ReactionPeerView,
};
mod rich_documents;
pub use rich_documents::{
    EditableButtonKind, EditableButtonStyle, EditableMessageButton, MAX_EDITABLE_BUTTONS,
    RichDocumentComposer, RichDocumentDraft, RichDocumentReader, RichDocumentSummary,
    RichDocumentsState, decode_editable_buttons, encode_editable_buttons, format_formatted_date,
    parse_formatted_date_url,
};
mod rich_message;
pub mod rich_text;
pub mod scheduled;
mod search;
pub mod send_as;
pub mod shared_folders;
pub mod sticker_cutout;
pub use shared_folders::{
    ExportedFolderInvite, FolderInvitePreview, FolderUpdatePeers, LeaveFolderSuggestions,
    MAX_SHARED_FOLDER_INVITE_TITLE_CHARS, SharedFolderPeerSummary, SharedFoldersState,
    extract_chatlist_slug, slug_from_invite_url, validate_invite_title,
};
pub mod stickers_gifs;
pub use stickers_gifs::{
    CreateStickerPackDraft, DiscoveredStickerSet, GifSaveAction, GifSearchResultItem,
    MAX_STICKER_PACK_SHORT_NAME_CHARS, MAX_STICKER_PACK_TITLE_CHARS, MAX_STICKER_UPLOAD_BYTES,
    StickerFavoriteAction, StickerGifCatalogState, StickerSetMove, ValidatedStickerPackDraft,
    move_sticker_set_order, validate_sticker_pack_draft,
};
pub mod storage;
mod stories;
pub use stories::{
    ActiveStoryViewer, ChannelStoryQuota, DEFAULT_STORY_PERIOD_SECS, LiveStoryEndAction,
    LiveStoryPhase, LiveStorySession, LiveStoryTarget, MAX_STORY_MEDIA_BYTES, PeerStoriesTrayItem,
    STORY_COLLECTION_PAGE_LIMIT, STORY_EXPIRATION_PRESETS, STORY_VIEWS_PAGE_LIMIT,
    StartLiveStoryRequest, StoriesState, StoryAudience, StoryBroadcast, StoryCaptionPosition,
    StoryCollectionKind, StoryDraft, StoryEditDraft, StoryEntry, StoryLinkOverlay, StoryMediaKind,
    StoryMusicOverlay, StoryMuteAction, StoryOverlays, StoryPinAction, StoryPublishUpload,
    StoryReactionOverlay, StoryRepostSource, StoryStepDirection, StoryViewerRow, StoryViewersPage,
    StoryViewersState, validate_story_draft,
};
mod stream_queue;
mod topic_history;
pub use topic_history::TopicHistory;
mod unread_alerts;
pub use unread_alerts::{UnreadAlertKind, UnreadAlertsState};
mod top_peers;
pub use top_peers::{TopPeerCategoryKind, TopPeerEntry, TopPeersState};
pub mod transcribe_translate;
pub use transcribe_translate::{
    ChatAutoTranslateMode, ExcludedLanguageAction, PeerTranslationAction, TRANSLATION_LANGUAGES,
    TranscribeTranslateState, TranscriptionQuota, TranscriptionRating, TranscriptionStatus,
    TranslationPreferences, TranslationStatus, attachment_supports_transcription,
    detect_language_hint, language_display_name, normalize_language_code,
};
pub mod two_step;
pub mod updates;
mod website_access;

pub use archive_snooze::{
    ArchiveBehaviorPatch, ArchiveSettingsState, ArchivedMentionSummary, DialogSnoozeDeadline,
    MuteInterval, SnoozeDuration, format_snooze_label, format_snooze_label_now,
};
pub use chat_settings::{
    ChatSettingsState, EditableChatKind, MAX_CHAT_ABOUT_LEN, MAX_CHAT_TITLE_LEN,
    UsernameCheckState, validate_public_username,
};
pub use checklists::{
    ChecklistDraft, ChecklistEditDraft, ChecklistItemView, ChecklistValidationError,
    MAX_CHECKLIST_ITEM_CHARS, MAX_CHECKLIST_ITEMS, MAX_CHECKLIST_TITLE_CHARS,
    checklist_assignment_notice, format_checklist_task_with_assignee,
    parse_checklist_task_assignee, validate_append_items,
};
pub use client::TelegramClient;
pub use contacts_manage::{
    AddressBookAction, AddressBookContact, ContactsSyncState, SavedPhoneContact, normalize_phone,
    parse_contacts_file, parse_csv_contacts, parse_vcard_contacts,
};
pub use deep_link::{
    BotStartScope, GiftCode, ProxyKind, SettingsLink, SettingsSection, StickerPackKind,
};
pub use deep_link_preview::{DeepLinkPreview, DeepLinkPreviewState, FolderInvitePeer};
pub use dialog_batch::{
    DEFAULT_ARCHIVED_PIN_LIMIT, DEFAULT_MAIN_PIN_LIMIT, DialogBatchAction, DialogBatchFailure,
    DialogBatchSummary, MAX_ARCHIVE_BATCH_CHUNK,
};
pub use discussion::{
    Discussion, DiscussionAction, DiscussionStatus, DiscussionTarget, PageSpan, PostComments,
    Posting,
};
pub use error::ClientError;
pub use extended_profile::{
    CollectibleStatus, CommonChatSummary, CommonChatsPage, ContactPhotoAction, EmojiStatusList,
    EmojiStatusSummary, ExtendedProfileView, PeerColorSummary, PeerColorTarget,
    PersonalChannelSummary, ProfileBirthday, ProfileMusicAction, ProfileMusicTrack,
    SelfExtendedProfileState, StatusChoices,
};
pub use group_moderation::{
    AdminMemberEntry, AdminPermissions, GroupModerationState, MAX_CUSTOM_TITLE_LEN,
    MemberRestrictions, ModerationParticipantKind, OwnershipTransferDeparture,
    RestrictedMemberEntry, SLOW_MODE_PRESETS, validate_custom_title, validate_slow_mode_seconds,
};
pub use instant_view::{
    InstantViewBlock, InstantViewButton, InstantViewCaption, InstantViewLink,
    InstantViewLinkTarget, InstantViewListItem, InstantViewNavEntry, InstantViewPage,
    InstantViewRelatedArticle, InstantViewState, InstantViewTableCell, InstantViewText,
};
pub use invite_links::{
    ChatInviteLinkView, ChatInvitesState, CreateInviteLinkSpec, EditInviteLinkSpec,
    JoinRequestDecision, JoinRequestReview, PendingJoinRequestView,
};
pub use location_contact::{
    ContactShareDraft, LIVE_LOCATION_UNTIL_STOPPED, LiveLocationAction, LocationShareDraft,
    LocationShareMode, MAX_LIVE_LOCATION_SECS, MAX_PROXIMITY_RADIUS_METERS, MIN_LIVE_LOCATION_SECS,
    MIN_PROXIMITY_RADIUS_METERS, ProximityValidationMode, VenueSearchResult, VenueSearchState,
    VenueShareDraft, can_extend_live_location, format_proximity_radius, is_live_location_active,
    live_location_deadline, validate_coordinates, validate_proximity_radius,
};
pub use member_actions::{
    GroupMemberEntry, GroupMemberRole, InvitePrivacyRestriction, MemberActionsState,
    MemberSearchFilter,
};
pub use model::*;
pub use notify_settings::{
    NotificationQuickAction, NotifyCategory, NotifyExceptionEntry, NotifyMutePreset,
    NotifySettingsPatch, NotifySettingsSlot, NotifySettingsState, NotifySound, NotifyTarget,
    PeerNotifyConfig, ReactionAlertAudience, ReactionsNotifyConfig, RingtoneSaveAction,
    SavedRingtone,
};
pub use polls::{
    MAX_POLL_OPTION_CHARS, MAX_POLL_OPTIONS, MAX_POLL_QUESTION_CHARS, MAX_POLL_SOLUTION_CHARS,
    MIN_POLL_OPTIONS, PollDraft, PollMediaDraft, PollMediaSlot, PollMediaUploadSpec,
    PollValidationError, PollVoterEntry, PollVotersState,
};
pub use privacy::{
    PrivacyAudience, PrivacyPeerEntry, PrivacyRuleUpdate, PrivacyRuleView, PrivacySettingKind,
    PrivacySettingsState,
};
pub use profile_media::{
    MAX_PROFILE_MEDIA_BYTES, MAX_USERNAME_LEN, MIN_USERNAME_LEN, ProfileMediaKind,
    ProfileMediaState, ProfilePhotoEntry, ProfilePhotoVisibility, ProfileUsernameCheckState,
    PublicProfilePhoto, PublicUsername, normalize_username_for_check,
    normalize_username_for_update,
};
pub use qr::{QrMatrix, parse_login_qr_token};
pub use rich_text::{
    RichText, encode_entities, format_entities_as_markdown, parse_clipboard_html, parse_markdown,
    rebase_spans,
};
pub use scheduled::*;
pub use send_as::{SendAsOption, SendAsState};
pub use sticker_cutout::{
    MAX_STICKER_DIMENSION, MAX_STICKER_OUTLINE_PX, StickerCutoutOptions, StickerCutoutResult,
    cutout_sticker_png, cutout_sticker_rgba,
};
pub use two_step::{
    MAX_TWO_STEP_HINT_CHARS, MIN_TWO_STEP_PASSWORD_CHARS, SensitiveText, TwoStepPasswordDraft,
    TwoStepState, validate_new_password, validate_recovery_email,
};
pub use updates::base64url_encode;
pub use website_access::{Website, WebsiteAccess, WebsiteId, WebsiteRevocation, WebsiteStatus};
