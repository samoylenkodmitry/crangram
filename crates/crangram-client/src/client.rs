//! Cooperative pure-Rust Telegram client wired exclusively to Cranpose unified services.

mod account_lifecycle;
mod accounts;
mod admin_log;
mod antispam;
mod appearance_prefs;
mod archive_snooze;
mod auth;
mod blocked;
mod bot_extensions;
mod bot_interactions;
mod business_zone;
mod channel_boost;
mod channel_revenue;
mod chat_info;
mod chat_settings;
mod chat_stats;
mod chat_tools;
mod checklists;
mod checkout;
mod community_discovery;
mod contact_policy;
mod contacts_manage;
mod data_portability;
pub use data_portability::{ArchiveOutcome, ArchiveSave};
mod data_usage;
mod deep_link_preview;
mod devices;
mod dialog_batch;
mod dialog_mark;
mod discussion;
mod discussion_peer;
mod downloads;
mod effect_playback;
mod effect_previews;
mod effects_dice_emoji;
mod emoji_status;
mod emoji_suggestions;
mod ephemeral_media;
mod gift;
mod invoice_photos;
mod member_directory;
mod payment_receipt;
mod photo_transfers;
mod saved;
pub mod storage_usage;
mod watch_companion;
pub use discussion_peer::DiscussionPeer;
mod draft_reply;
mod draft_target;
pub use draft_target::{DraftChoice, DraftConflict, DraftPreviewPreference, DraftTarget};
mod account_limits;
mod age_check;
mod ai_assist;
mod album_composer;
mod bot_chat;
mod bot_management;
mod broadcast;
mod business_address;
mod business_bots;
mod business_hours;
mod business_links;
mod business_reply;
mod calendar;
mod call_history;
mod channel_direct_messages;
mod channel_feed;
mod composer_card;
mod conference;
mod expressions;
mod extended_profile;
mod fact_check;
mod file_reference;
mod folders;
mod forum_manage;
mod forward_payment;
mod forwarding;
mod gift_shop;
mod giveaway;
mod global_search;
mod group_call_stream;
mod group_calls;
mod signals;
mod slow_mode;
pub use signals::ClientWake;
mod room_audio;
mod screen_stream;
pub use room_audio::GroupAudioWake;
mod device_locations;
mod group_ephemeral;
mod group_moderation;
mod history_cleanup;
mod inactivity;
mod instant_view;
mod interrupted_edits;
mod invite_links;
mod invite_payment;
mod jump_date;
mod localization;
pub use device_locations::{DeviceLocationState, DeviceLocations, DeviceShare};
mod location_contact;
mod media_editor;
mod media_export;
mod member_actions;
mod mentions;
mod message_lookup;
mod messaging;
mod mini_apps;
mod mutes;
mod notifications;
mod notify_settings;
mod outgoing;
mod paid_album;
mod paid_recovery;
mod passkeys;
mod passport;
mod peer_refresh;
mod pinned;
mod polls;
mod posted_alerts;
mod privacy;
mod private_text;
mod profile_gifts;
mod profile_media;
mod proxy_diagnostics;
mod push;
mod quick_replies;
mod quote_jump;
mod quoted_reply;
mod reaction_alerts;
mod reactions;
mod reporting;
mod revocation;
mod rich_documents;
mod ringtone_files;
mod ringtones;
mod schedule_offsets;
mod scheduled;
mod scheduled_edits;
mod sponsored;
mod star_reaction;
mod stars_balance;
mod stars_history;
mod subscription_change;
pub(crate) use sync::media_object_id;
mod scheduled_text;
mod search_history;
mod secret;
mod send_as;
mod share_forum;
mod shared_folders;
mod social;
mod stickers_gifs;
mod stories;
mod story_extras;
mod sync;
mod text_request;
mod top_peers;
mod topic_actions;
mod transcribe_translate;
mod transfers;
mod two_step;
mod unread_alerts;
mod voice_recorder;
mod voip;
mod websites;

use core::net::SocketAddr;
use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use auth::PendingAuthRetry;
use crangram_mtproto::{ConnectionConfig, Environment, RpcErrorInfo};
use crangram_secret::SecretChat;
use crangram_tl::{
    API_LAYER, TlDeserialize, TlFunction,
    api::{enums, functions, types},
};
use crangram_voip::{
    protocol::{CallEndReason, CallEndpoint, CallMedia, CallState, EndpointKind, VoipCallSession},
    tgcalls::TgCallsSession,
};
use cranpose_services::{
    BackgroundWorkLease, InboxObserver, MediaCache, UdpSocketHandle, fill_random,
    observe_push_payloads, unix_time_ms,
};
use downloads::FileDownload;
pub(crate) use media_export::ExportOrigin;
use sync::{ArchiveState, DialogPageMode, MuteState, PinState};
use transfers::MediaDcLink;
use voip::{CallUiState, CallVideoPipeline};

use crate::{
    audio_bridge::CallAudioBridge,
    dc_link::{DcAuthState, DcEvent, DcLink, DcLinkConfig, LinkPurpose},
    media::{DownloadTarget, MediaQueue, UploadAck, VoicePlayer},
    model::{
        ActiveSessionSummary, AppSnapshot, AuthStage, ChannelMembershipAction, ChatId,
        ChatInfoView, ChatMessage, ClientCommand, ConnectionStatus, ContactSummary, DeliveryState,
        DialogSummary, DirtySlices, ExpressionPickerState, FolderPage, FolderTab,
        InChatSearchState, MediaExport, MessageAttachment, MessageReadByState, PinnedListState,
        RemoteVideoStream, SharedBytes, SharedMediaTab, TextSpan, UnreadAlertKind,
        UnreadAlertsState, VoipCallView,
    },
    pinned::{PinnedBucket, PinnedScope},
    storage::{
        SessionRecord, list_media_keys, load_default_reaction_for_session,
        load_draft_preview_prefs_for_session, load_drafts_for_session, load_secrets_for_session,
        load_send_as_defaults_for_session, load_session, load_theme_override,
        load_topic_drafts_for_session, load_translation_prefs_for_session, save_theme_override,
    },
    unread_alerts::{UnreadAlertBucket, UnreadAlertScope},
    updates::{
        ChatRecord, DialogFilterRule, SyncState, UserRecord, extract_account_profile,
        format_rpc_error,
    },
};

const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Immediate composer feedback. Server confirmation arrives through the normal updates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DispatchFeedback {
    /// The command follows its usual completion path.
    Handled,
    /// The client rejected a local request. Preserve the draft and reply context.
    KeepDraft,
}

impl DispatchFeedback {
    fn rejected(c: &mut TelegramClient, reason: String) -> Self {
        c.status_banner = Some(reason);
        c.mark_dirty_slices(DirtySlices::BANNER);
        Self::KeepDraft
    }
}

fn request_id(link: &mut DcLink, rpc: &impl TlFunction) -> Result<i64, String> {
    if !link.is_ready() {
        return Err("Connect to Telegram and retry.".into());
    }
    link.send_rpc(rpc).map_err(|err| err.to_string())
}

fn tracked_rpc(
    link: &mut DcLink,
    pending_rpcs: &mut HashMap<i64, PendingRpc>,
    rpc: &impl TlFunction,
    pending: PendingRpc,
) -> Result<i64, String> {
    let id = request_id(link, rpc)?;
    pending_rpcs.insert(id, pending);
    Ok(id)
}

pub(crate) enum PendingRpc {
    ChannelBoost(channel_boost::Request),
    PrepaidGiveaway(channel_boost::giveaway::Request),
    Discussion(discussion::Request),
    DiscussionSearch(discussion::search::Request),
    ScheduledHistory,
    ScheduledChange(ChatId, crate::ScheduledId, Option<scheduled::DeliveryCheck>),
    ScheduleAttachment(scheduled::Submission),
    ScheduleText {
        request: scheduled::Submission,
        revision: Option<u64>,
    },
    ForwardMessage(forwarding::Delivery),
    SendCode {
        phone: String,
    },
    SignIn {
        phone: String,
        phone_code_hash: String,
        code: String,
    },
    SignUp,
    Verification(auth::VerificationRpc),
    CancelAuthCode,
    GetPasswordForLogin,
    CheckPassword,
    ExportLoginToken,
    ImportLoginToken,
    ExportAuthorization {
        dc_id: i16,
    },
    GetConfig,
    InvoicePhoto(u64),
    VideoQualities {
        stream: crate::media_stream::PendingStream,
        original: i64,
    },
    LogOut,
    Inactivity(inactivity::Request),
    GetState,
    GetDifference,
    GetChannelDifference {
        channel_id: i64,
    },
    GetDialogs {
        mode: DialogPageMode,
    },
    GetPeerDialogs,
    NotificationPeer(crate::NotificationLink),
    InboxReply(crate::NotificationLink),
    NotificationThread(crate::NotificationLink),
    NotificationRead(crate::NotificationLink),
    AlertTopic(ChatId, i32),
    DialogMark(dialog_mark::Request),
    SaveDraft(draft_target::Write),
    GetDialogFilters,
    ToggleDialogFilterTags(crate::FolderTagVisibility),
    UpdateDialogFilter {
        id: i32,
        saved: Option<Box<crate::FolderRule>>,
    },
    UpdateDialogFiltersOrder {
        order: Vec<i32>,
    },
    GetFolderInvites {
        filter_id: i32,
        seq: u64,
    },
    ExportFolderInvite {
        filter_id: i32,
    },
    EditFolderInvite {
        filter_id: i32,
    },
    DeleteFolderInvite {
        filter_id: i32,
        slug: String,
    },
    CheckFolderInvite {
        slug: String,
        seq: u64,
    },
    JoinFolderInvite,
    GetFolderUpdates {
        filter_id: i32,
        seq: u64,
    },
    JoinFolderUpdates {
        filter_id: i32,
    },
    HideFolderUpdates {
        filter_id: i32,
    },
    GetLeaveFolderSuggestions {
        filter_id: i32,
        seq: u64,
    },
    LeaveSharedFolder {
        filter_id: i32,
    },
    GetContacts,
    GetPrivacy {
        kind: crate::PrivacySettingKind,
    },
    SetPrivacy {
        kind: crate::PrivacySettingKind,
    },
    Saved(saved::Request),
    ReadSavedTags {
        id: i32,
        emoji: String,
    },
    WriteSavedTags(i32),
    SaveContact(Box<contacts_manage::SaveContactPending>),
    DeleteContact {
        user_id: i64,
    },
    ImportContacts {
        origin: contacts_manage::ImportOrigin,
    },
    SavedContacts(contacts_manage::saved::Request),
    ContactRemoval(contacts_manage::removal::Request),
    GetExportedChatInvites {
        chat: ChatId,
        kind: invite_links::InviteListKind,
        mode: invite_links::InvitePageMode,
    },
    GetChatInviteImporters {
        chat: ChatId,
        mode: invite_links::InvitePageMode,
    },
    ExportChatInvite {
        chat: ChatId,
    },
    EditExportedChatInvite(invite_links::EditInvitePending),
    DeleteExportedChatInvite {
        chat: ChatId,
        link: String,
    },
    HideChatJoinRequest(Box<invite_links::DecideJoinRequestPending>),
    HideAllChatJoinRequests(Box<invite_links::DecideAllRequestsPending>),
    GetTopPeers(top_peers::TopPeersPagePending),
    ResetTopPeerRating {
        removed: Box<crate::TopPeerEntry>,
    },
    ToggleTopPeers(Box<top_peers::ToggleTopPeersPending>),
    SearchContacts,
    SearchMembers {
        chat: ChatId,
    },
    LoadMentionCandidates {
        chat: ChatId,
    },
    UpdateProfile {
        first_name: String,
        last_name: String,
    },
    RefreshPaidPreviews,
    GetHistory {
        chat: ChatId,
        offset_id: i32,
    },
    PeekHistory {
        chat: ChatId,
    },
    LoadPinnedMessages {
        chat: ChatId,
        topic_id: Option<i32>,
        offset_id: i32,
    },
    UpdatePinnedMessage(pinned::PinRollback),
    UnpinAllMessages {
        chat: ChatId,
        topic_id: Option<i32>,
        step: u16,
    },
    SearchChatMessages {
        chat: ChatId,
        query: crate::ChatQuery,
    },
    Calendar {
        window: crate::CalendarWindow,
        through: crate::HistoryDay,
    },
    JumpToDate(jump_date::Lookup),
    JumpToMessage {
        chat: ChatId,
        target_id: i64,
        quote: Option<quote_jump::Origin>,
    },
    LoadUnreadAlerts {
        chat: ChatId,
        topic_id: Option<i32>,
        kind: UnreadAlertKind,
        offset_id: i32,
    },
    ReadMessageContents {
        chat: ChatId,
        topic_id: Option<i32>,
        message_id: i32,
    },
    ReadAllUnreadAlerts {
        chat: ChatId,
        topic_id: Option<i32>,
        kind: UnreadAlertKind,
        step: u16,
    },
    PreviewLink,
    GetWebPage {
        seq: u64,
        requested_url: String,
    },
    PaidPrivateText(private_text::Submission),
    GetFullUser {
        chat: ChatId,
        hint: Option<contact_policy::ContactHint>,
    },
    GetFullChat {
        chat: ChatId,
    },
    GetFullChannelInfo {
        chat: ChatId,
    },
    GiftShop(gift_shop::Request),
    StarReaction(star_reaction::Request),
    ProfileGifts(u64),
    GiftCollections(u64),
    GetCommonChats {
        chat: ChatId,
        seq: u64,
        page: crate::CommonChatsPage,
    },
    GetSavedMusic {
        chat: ChatId,
        seq: u64,
    },
    SaveProfileMusic {
        doc_id: i64,
        action: crate::ProfileMusicAction,
    },
    UploadContactProfilePhoto {
        user_id: i64,
        action: crate::ContactPhotoAction,
    },
    AcceptSuggestedProfilePhoto {
        chat: ChatId,
        message_id: i64,
    },
    BusinessZone(u64),
    StatusChoices(u64),
    GetSelfExtendedProfile {
        seq: u64,
    },
    UpdateBusinessReply(crate::BusinessReplyChange),
    UpdateBusinessAddress(Option<crate::BusinessAddress>),
    BusinessTimezones,
    UpdateBusinessHours(Option<crate::BusinessSchedule>),
    UpdateBirthday {
        birthday: Option<crate::ProfileBirthday>,
    },
    UpdatePersonalChannel {
        summary: Box<Option<crate::PersonalChannelSummary>>,
    },
    UpdateAccountColor {
        target: crate::PeerColorTarget,
        next: Option<crate::PeerColorSummary>,
    },
    UpdateAccountEmojiStatus {
        next: Option<crate::EmojiStatusSummary>,
    },
    GetChannelParticipants {
        chat: ChatId,
    },
    LoadSharedMedia {
        before: Option<i32>,
        chat: ChatId,
        tab: SharedMediaTab,
    },
    AccountBlock(blocked::Request),
    UpdateChannelMembership {
        chat: ChatId,
        action: ChannelMembershipAction,
    },
    DeleteMessagesHistory {
        chat: ChatId,
        scope: crate::HistoryDeleteScope,
        audience: crate::HistoryDeleteAudience,
        max_id: i32,
        page: u8,
    },
    DeleteChannelHistory {
        chat: ChatId,
        audience: crate::HistoryDeleteAudience,
        max_id: i32,
    },
    FlushSecretHistory {
        chat_id: i32,
        snapshot_ids: Vec<i64>,
    },
    SetChatHistoryTtl {
        chat: ChatId,
        period: i32,
    },
    GetDefaultHistoryTtl,
    SetDefaultHistoryTtl {
        period: i32,
    },
    SponsoredList(ChatId),
    SponsoredVideo(ChatId),
    SponsoredReport(crate::SponsoredKey),
    ReportMessages {
        chat: ChatId,
        message_ids: Vec<i32>,
    },
    ReportPeer {
        chat: ChatId,
        kind: reporting::PeerReportKind,
    },
    CreateChat,
    ResolveUsername {
        destination: social::LinkDestination,
    },
    InvitePayment {
        seq: u64,
        account: i64,
    },
    ImportChatInvite {
        seq: u64,
    },
    CheckChatInvite {
        seq: u64,
        hash: String,
    },
    ResolveDeepLink {
        seq: u64,
        target: Box<deep_link_preview::DeepLinkResolveTarget>,
    },
    CheckStickerPack {
        seq: u64,
        short_name: String,
        kind: crate::StickerPackKind,
    },
    ResolveBusinessLink {
        seq: u64,
    },
    AuctionLink {
        seq: u64,
        slug: String,
    },
    CheckGiftCode {
        seq: u64,
    },
    ApplyGiftCode {
        seq: u64,
    },
    DeepLinkCheckFolderInvite {
        seq: u64,
        slug: String,
    },
    CheckStoryLink {
        seq: u64,
        username: String,
        peer_chat: ChatId,
        story_id: i32,
    },
    DeepLinkStartBot {
        seq: u64,
        peer_chat: ChatId,
    },
    InstallStickerPack {
        seq: u64,
        short_name: String,
    },
    DeepLinkJoinFolderInvite {
        seq: u64,
        slug: String,
    },
    Devices(devices::Request),
    QuickReplies(u64, quick_replies::Operation),
    BotChat(bot_chat::Request),
    BusinessBots(u64),
    BusinessLinks(u64, business_links::Operation),
    StarsBalance(u64),
    AccountLimits(u64),
    LiveCommentPolicy,
    ModerateLiveComment(crate::LiveCommentRemoval),
    StarsHistory(u64),
    StarsSubscriptions(u64),
    SubscriptionChange(i64),
    Websites(websites::Request),
    GetAllStickers,
    GetStickerSet {
        set_id: i64,
    },
    GetSavedGifs,
    GetFavedStickers,
    GetRecentStickers,
    FaveSticker {
        doc_id: i64,
        action: crate::StickerFavoriteAction,
    },
    ClearRecentStickers,
    GetFeaturedStickers,
    ReadFeaturedStickers,
    SearchStickerSets {
        seq: u64,
    },
    InstallStickerSet {
        set_id: i64,
    },
    UninstallStickerSet {
        set_id: i64,
    },
    ReorderStickerSets {
        order: Vec<i64>,
    },
    UploadStickerPackMedia {
        title: String,
        short_name: String,
        emoji: String,
    },
    CreateStickerSet {
        title: String,
    },
    SaveGif {
        doc_id: i64,
        action: crate::GifSaveAction,
    },
    ResolveGifBot {
        seq: u64,
    },
    SearchGifs {
        seq: u64,
        page: stickers_gifs::GifSearchPage,
    },
    SendInlineGif,
    GetWallPapers,
    SetChatWallPaper(appearance_prefs::PendingChatWallpaper),
    SetChatTheme {
        chat: ChatId,
        emoticon: Option<String>,
    },
    GetLangPackLanguages,
    GetLangPack {
        lang_code: String,
    },
    GetLangPackDifference {
        lang_code: String,
    },
    GetAttachMenuBots,
    ToggleAttachMenuBot {
        bot_id: i64,
        action: crate::AttachMenuToggleAction,
    },
    AgeCheck(age_check::Request),
    RequestMiniApp(mini_apps::PendingMiniAppLaunch),
    ProlongMiniApp,
    LoadPasskeys,
    InitPasskeyRegistration,
    RegisterPasskey,
    DeletePasskey {
        id: String,
    },
    InitPasskeyLogin,
    FinishPasskeyLogin {
        assertion: Box<crate::PasskeyLoginAssertion>,
    },
    GetAllSecureValues,
    SaveSecureValue {
        kind: crate::PassportValueKind,
        fields: Box<crate::PassportFieldValues>,
        value_secret: Option<[u8; 32]>,
    },
    DeleteSecureValue {
        kind: crate::PassportValueKind,
    },
    GetPassportAuthForm(Box<crate::PassportAuthRequest>),
    AcceptPassportAuthorization,
    GetRichMessage {
        chat: ChatId,
        message_id: i64,
    },
    SendRichDocument,
    EditRichDocument {
        chat: ChatId,
        message_id: i64,
    },
    UploadAlbumMedia {
        batch_id: u64,
        item_id: u64,
        spoiler: crate::AlbumSpoilerMode,
    },
    UploadPollMedia {
        batch_id: u64,
        slot: crate::PollMediaSlot,
    },
    UploadEditedVideoCover {
        upload_id: u64,
        thumb_file: Box<enums::InputFile>,
    },
    UploadEditedLivePhotoVideo {
        upload_id: u64,
    },
    CheckAlbumQuote(album_composer::quote::Request),
    SendAlbum {
        batch_id: u64,
    },
    ChannelMessagePrice {
        target: i64,
    },
    GetChannelDirectThreads {
        monoforum_chat: ChatId,
    },
    GetChannelDirectHistory {
        monoforum_chat: ChatId,
        peer: ChatId,
    },
    ReadChannelDirectHistory {
        monoforum_chat: ChatId,
        peer: ChatId,
        max_id: i32,
    },
    SetChannelInboxPermission {
        channel: ChatId,
        permission: crate::ChannelInboxPermission,
    },
    SendChannelDirectMessage {
        monoforum_chat: ChatId,
        peer: ChatId,
        kind: crate::ChannelDirectMessageKind,
    },
    ReviewSuggestedPost {
        msg_id: i32,
        decision: crate::SuggestedPostDecision,
    },
    GetWelcomeMessages {
        chat: ChatId,
    },
    SendEphemeralMessage {
        role: crate::EphemeralMessageRole,
    },
    EditEphemeralMessage {
        role: crate::EphemeralMessageRole,
    },
    DeleteWelcomeMessage {
        chat: ChatId,
        msg_id: i32,
    },
    DeleteAllWelcomeMessages {
        chat: ChatId,
    },
    DeleteEphemeralMessage {
        chat: ChatId,
        msg_id: i32,
    },
    EphemeralCallbackAnswer {
        msg_id: i32,
    },
    GetMessageReadBy {
        chat: ChatId,
        message_id: i64,
    },
    TopicAction(topic_actions::Request),
    GetForumTopics {
        chat: ChatId,
    },
    GetForumTopicMessages {
        chat: ChatId,
        topic_id: i32,
    },
    CreateForumTopic {
        chat: ChatId,
        title: String,
    },
    EditForumTopic {
        chat: ChatId,
        topic_id: i32,
        title: Option<String>,
        closed: Option<crate::TopicClosedState>,
        hidden: Option<crate::GeneralTopicVisibility>,
    },
    PinForumTopic {
        chat: ChatId,
        topic_id: i32,
        action: crate::TopicPinAction,
    },
    ReorderPinnedForumTopics {
        chat: ChatId,
        order: Vec<i32>,
    },
    DeleteForumTopic {
        chat: ChatId,
        topic_id: i32,
        batches: u8,
    },
    SearchGlobal,
    SearchDirectory,
    SearchPlacements,
    CheckPublicPostSearch,
    SendText {
        preview: Option<crate::PreviewLayout>,
        chat: ChatId,
        random_id: i64,
    },
    EditMessage {
        chat: ChatId,
        message_id: i64,
        text: String,
        entities: Vec<TextSpan>,
    },
    SupersededEdit,
    ReplaceMessageMedia,
    DeleteMessages {
        chat: ChatId,
        message_ids: Vec<i64>,
    },
    SendReaction {
        chat: ChatId,
        message_id: i64,
        reaction: crate::ReactionKind,
        intent: reactions::ReactionToggleIntent,
    },
    GetAvailableReactions,
    GetRecentReactions,
    GetCustomEmojiDocuments {
        ids: Vec<i64>,
    },
    SetDefaultReaction {
        reaction: crate::ReactionKind,
    },
    GetMessageReactionsList {
        chat: ChatId,
        message_id: i64,
        filter: Option<crate::ReactionKind>,
        mode: reactions::ReactionListPageMode,
    },
    GetFactCheck {
        chat: ChatId,
        requests: Vec<(i64, i64)>,
    },
    VotePoll,
    ClosePoll,
    AddPollAnswer,
    GetPollResults,
    GetPollVotes {
        request_id: u64,
        mode: polls::VoterLoadMode,
    },
    ToggleDialogPin(Box<dialog_batch::TogglePinPending>),
    ReorderPinnedDialogs {
        folder_id: i32,
        previous_order: Vec<ChatId>,
    },
    BatchArchiveChunk(Box<dialog_batch::BatchArchivePending>),
    BatchDialogItem {
        batch_id: u64,
        chat: ChatId,
        action: crate::DialogBatchAction,
    },
    BatchClearChunk(Box<dialog_batch::BatchClearPending>),
    DiscussionLink {
        chat: ChatId,
        step: chat_settings::links::Step,
    },
    GetChatSettings {
        chat: ChatId,
    },
    EditChatTitle {
        chat: ChatId,
        title: String,
    },
    EditChatAbout {
        chat: ChatId,
        about: String,
    },
    CheckChatUsername {
        chat: ChatId,
        username: String,
    },
    UpdateChatUsername {
        chat: ChatId,
        username: String,
    },
    TogglePreHistoryHidden {
        chat: ChatId,
        visibility: chat_settings::PreHistoryVisibility,
    },
    ToggleSignatures {
        chat: ChatId,
        options: chat_settings::SignatureOptions,
    },
    ToggleNoForwards {
        chat: ChatId,
        protection: chat_settings::ContentProtection,
    },
    MigrateChat {
        chat: ChatId,
    },
    ChecklistMutation {
        chat: ChatId,
        message_id: i64,
        action: &'static str,
    },
    GetSendAs {
        chat: ChatId,
    },
    SaveDefaultSendAs {
        chat: ChatId,
        send_as: ChatId,
        previous: Option<ChatId>,
    },
    GetNotifySettings(Box<notify_settings::NotifyLoadPending>),
    UpdateNotifyConfig(Box<notify_settings::NotifyUpdatePending>),
    GetNotifyExceptions {
        category: crate::NotifyCategory,
        seq: u64,
    },
    ResetPeerNotifyException(ChatId),
    ResetNotifySettings,
    GetReactionsNotifySettings,
    SetReactionsNotifySettings,
    GetSavedRingtones,
    RingtoneLimits,
    UploadRingtone,
    SaveRingtone {
        id: i64,
        action: crate::RingtoneSaveAction,
    },
    RequestPasswordRecovery {
        hint: String,
    },
    RecoverPassword,
    GetTwoStepSettings {
        seq: u64,
    },
    GetPasswordForTwoStepMutation(Box<two_step::PendingTwoStepMutation>),
    UpdateTwoStepSettings(Box<two_step::TwoStepApplySummary>),
    ConfirmTwoStepEmail,
    ResendTwoStepEmail,
    CancelTwoStepEmail,
    SendChangePhoneCode {
        phone_number: String,
        seq: u64,
    },
    ResendChangePhoneCode {
        phone_number: String,
        seq: u64,
    },
    CancelChangePhoneCode,
    ConfirmChangePhone {
        phone_number: String,
        seq: u64,
    },
    GetPasswordForAccountDelete {
        seq: u64,
        pending: Box<account_lifecycle::PendingAccountDelete>,
    },
    DeleteAccount {
        seq: u64,
    },
    AntiSpamConfig(antispam::Request),
    GetAdminLogFull {
        chat: ChatId,
        generation: u64,
    },
    GetAdminLog(Box<admin_log::AdminLogQueryPending>),
    ChannelRevenue {
        chat: ChatId,
        seq: u64,
    },
    GetBroadcastStats {
        chat: ChatId,
        seq: u64,
    },
    GetMegagroupStats {
        chat: ChatId,
        seq: u64,
    },
    LoadStatsAsyncGraph {
        slot: crate::StatsGraphSlot,
        seq: u64,
    },
    GetMessageStats {
        chat: ChatId,
        message_id: i32,
        seq: u64,
    },
    GetMessagePublicForwards {
        chat: ChatId,
        message_id: i32,
        seq: u64,
        mode: chat_stats::ForwardsPageMode,
    },
    GetChannelRecommendations {
        seq: u64,
    },
    GetFeedSettings {
        seq: u64,
    },
    GetFeedMessages {
        seq: u64,
    },
    GetFeedForYou {
        seq: u64,
    },
    GetFeedInterestCategories {
        seq: u64,
    },
    GetFeedHiddenChannels {
        seq: u64,
    },
    SetFeedSettings {
        seq: u64,
    },
    FeedPostFeedback {
        seq: u64,
    },
    GetJoinedCommunities {
        seq: u64,
    },
    GetCommunityFull {
        community_id: i64,
        seq: u64,
    },
    ToggleDiscoveryMembership {
        channel_id: i64,
        action: ChannelMembershipAction,
        seq: u64,
    },
    ToggleCommunityCollapsed {
        community_id: i64,
        state: crate::CommunityCollapseState,
        seq: u64,
    },
    GetAllStories {
        mode: stories::TrayFetchMode,
        seq: u64,
    },
    ReadStories,
    IncrementStoryViews,
    StoryReactionCounts {
        peer: ChatId,
        id: i32,
        changed: stories::reactions::CountResponse,
    },
    SendStoryReaction(Box<stories::PendingStoryReaction>),
    ReplyToStory {
        seq: u64,
    },
    TogglePeerStoriesHidden {
        peer: ChatId,
        action: crate::StoryMuteAction,
        seq: u64,
    },
    ReportStory {
        seq: u64,
    },
    SendStory {
        seq: u64,
    },
    StartLiveStory {
        seq: u64,
    },
    CanSendStory {
        channel: ChatId,
        seq: u64,
    },
    GetBoostsStatus {
        channel: ChatId,
        seq: u64,
    },
    EditStory(Box<stories::PendingStoryEdit>),
    DeleteStory {
        peer: ChatId,
        story_id: i32,
        seq: u64,
    },
    ToggleStoryHighlight {
        peer: ChatId,
        story_id: i32,
        action: crate::StoryPinAction,
        seq: u64,
    },
    GetStoriesCollection {
        kind: crate::StoryCollectionKind,
        seq: u64,
    },
    GetStoryViewsList {
        story_id: i32,
        page: crate::StoryViewersPage,
        seq: u64,
    },
    ToggleAntiSpam {
        chat: ChatId,
        setting: antispam::AntiSpamSetting,
    },
    ReportAntiSpamFalsePositive {
        chat: ChatId,
        msg_id: i32,
    },
    GetModerationFull {
        chat: ChatId,
    },
    GetAdminedBots,
    CreateDelegatedBot,
    SetBotInfo {
        bot_id: i64,
        name: String,
        about: String,
        description: String,
    },
    SetBotSettings {
        bot_id: i64,
        bot_to_bot: Option<crate::BotSettingToggle>,
    },
    ExportBotToken {
        bot_id: i64,
        action: crate::BotTokenAction,
    },
    AssignGuardBot {
        chat: ChatId,
        policy: crate::GuardJoinPolicy,
        guard_bot_id: Option<i64>,
    },
    ComposeMessageWithAi {
        seq: u64,
    },
    SummarizeText {
        seq: u64,
    },
    GetModerationParticipants {
        chat: ChatId,
        kind: crate::ModerationParticipantKind,
        mode: group_moderation::ParticipantPageMode,
    },
    EditDefaultBannedRights {
        chat: ChatId,
        restrictions: crate::MemberRestrictions,
    },
    ToggleSlowMode {
        chat: ChatId,
        seconds: i32,
    },
    EditAdminRole(Box<group_moderation::EditAdminPending>),
    EditBasicGroupAdmin(Box<group_moderation::EditAdminPending>),
    EditMemberBanned(group_moderation::EditBannedPending),
    EditMemberRank {
        chat: ChatId,
        user_id: i64,
        rank: String,
    },
    TransferOwnershipPassword(Box<group_moderation::TransferOwnershipPending>),
    TransferOwnershipCommit {
        chat: ChatId,
        user_id: i64,
        departure: crate::OwnershipTransferDeparture,
    },
    CheckAccountUsername {
        seq: u64,
        username: String,
    },
    UpdateAccountUsername {
        username: String,
    },
    ToggleAccountUsername {
        username: String,
        state: profile_media::UsernameActiveState,
    },
    ReorderAccountUsernames {
        order: Vec<String>,
    },
    GetPublicProfilePhoto {
        seq: u64,
    },
    GetProfilePhotos {
        seq: u64,
        mode: profile_media::ProfilePhotosLoadMode,
    },
    UploadProfilePhoto {
        visibility: crate::ProfilePhotoVisibility,
    },
    UpdateProfilePhoto {
        visibility: crate::ProfilePhotoVisibility,
    },
    DeleteProfilePhotos {
        requested: Vec<i64>,
    },
    GetArchiveSettings,
    SetArchiveSettings,
    SnoozeDialog {
        chat: ChatId,
        duration: crate::SnoozeDuration,
        until: i32,
        notification: Option<crate::NotificationLink>,
    },
    SearchGroupMembers(Box<member_actions::MemberQueryPending>),
    InviteMembers {
        chat: ChatId,
        user_ids: Vec<i64>,
    },
    RemoveGroupMember {
        chat: ChatId,
        user_id: i64,
    },
    SendMedia {
        chat: ChatId,
        random_id: i64,
    },
    SendLiveLocation {
        chat: ChatId,
        random_id: i64,
        period: i32,
    },
    EditLiveLocation(Box<location_contact::EditLiveLocationPending>),
    ResolveVenueBot {
        seq: u64,
    },
    SearchVenues {
        seq: u64,
    },
    DownloadPart {
        job_id: u64,
    },
    ResumeDownload,
    QueueTrack(downloads::restore::Track),
    ConfirmLocation {
        chat: ChatId,
        id: i64,
    },
    RenewFileReference {
        job_id: u64,
        message_id: i64,
        paid_item: Option<crate::PaidItem>,
    },
    GetCdnFileHashes {
        job_id: u64,
    },
    ReuploadCdnFile {
        job_id: u64,
    },
    UploadPart {
        job_id: u64,
    },
    RestoreUploadPart {
        chat: ChatId,
        random_id: i64,
    },
    GetDhConfig,
    RequestEncryption {
        private_a: Box<[u8; 256]>,
        user_id: i64,
        access_hash: i64,
        g_a: Vec<u8>,
    },
    AcceptEncryption {
        chat_id: i32,
    },
    DiscardEncryption {
        chat_id: i32,
    },
    SendEncrypted {
        chat_id: i32,
        random_id: i64,
    },
    SendEncryptedService,
    SendEncryptedCommit {
        chat_id: i32,
        exchange_id: i64,
        key_fingerprint: i64,
    },
    SendEncryptedFile {
        chat_id: i32,
        random_id: i64,
    },
    GetCallConfig,
    RequestCall,
    ReceivedCall,
    AcceptCall,
    ConfirmCall,
    DiscardCall,
    SendSignalingData,
    LoadCallHistory {
        seq: u64,
        filter: crate::CallHistoryFilter,
        page: crate::CallHistoryPage,
    },
    SetCallRating {
        call_id: i64,
        access_hash: i64,
        debug_json: Option<String>,
    },
    SaveCallDebug {
        call_id: i64,
    },
    CreateGroupCall {
        chat: ChatId,
        kind: crate::GroupCallKind,
    },
    Conference(conference::Request),
    CreateConferenceCall {
        seq: u64,
    },
    GetGroupCall {
        seq: u64,
        chat: Option<ChatId>,
    },
    JoinGroupCall {
        seq: u64,
    },
    LeaveGroupCall {
        call_id: i64,
    },
    DiscardGroupCall {
        chat: Option<ChatId>,
        call_id: i64,
    },
    GetGroupCallParticipants {
        call_id: i64,
    },
    RoomSpeakers(u64),
    RoomMicrophone(room_audio::Request),
    ConferenceCamera(room_audio::camera::Request),
    ConferenceVideo(room_audio::viewer::Request),
    EditGroupCallParticipant {
        call_id: i64,
        peer: ChatId,
        action: crate::GroupCallParticipantAction,
    },
    ToggleGroupCallRecord(group_calls::recording::Request),
    ConfirmGroupCallRecord(group_calls::recording::Request),
    RoomPresentation(room_audio::screen_share::Request),
    ExportGroupCallInvite {
        call_id: i64,
    },
    ToggleGroupCallSettings {
        call_id: i64,
        action: crate::GroupCallSettingsAction,
    },
    StartScheduledGroupCall {
        call_id: i64,
    },
    ToggleGroupCallStartSubscription {
        call_id: i64,
        action: crate::ScheduledReminderAction,
    },
    Broadcast {
        id: u64,
    },
    LiveStory(story_extras::live::Request),
    RoomComment {
        call: crate::GroupCallRef,
        change: group_call_stream::CommentChange,
    },
    GetGroupCallRtmpUrl {
        target: crate::RtmpTarget,
        action: crate::RtmpUrlAction,
    },
    Push(push::Change),
    TranscribeAudio {
        seq: u64,
        chat: ChatId,
        message_id: i64,
    },
    RateTranscribedAudio,
    TranslateMessage {
        seq: u64,
        chat: ChatId,
        message_id: i64,
        target_lang: String,
    },
    TranslateChatBatch {
        seq: u64,
        chat: ChatId,
        message_ids: Vec<i64>,
        target_lang: String,
    },
    TogglePeerTranslations {
        chat: ChatId,
        action: crate::PeerTranslationAction,
    },
    StartBot {
        seq: u64,
    },
    PaymentReceipt(u64),
    Giveaway(giveaway::Request),
    Checkout(u64),
    SavedPayment(checkout::provider::Request),
    StarPayment {
        chat: ChatId,
        source: i64,
        session: u64,
    },
    BotCallbackAnswer {
        seq: u64,
        chat: ChatId,
        message_id: i64,
    },
    ResolveInlineBot {
        seq: u64,
        username: String,
    },
    QueryInlineBot {
        seq: u64,
        page: bot_interactions::InlineBotPage,
    },
    SendInlineBotResult,
    ReadEphemeralMediaContents {
        chat: ChatId,
        message_id: i64,
    },
    GetAvailableEffects,
    SendDice {
        chat: ChatId,
        random_id: i64,
    },
    GetEmojiStickers,
    GetFeaturedEmojiStickers,
    SearchEmojiStickerSets {
        seq: u64,
    },
    SearchCustomEmoji {
        seq: u64,
    },
    ResolveSearchedCustomEmojis {
        seq: u64,
    },
    InstallCustomEmojiPack {
        pack: Option<crate::CustomEmojiPackSummary>,
    },
    UninstallCustomEmojiPack {
        set_id: i64,
    },
    RequestUrlAuth {
        seq: u64,
        target: crate::UrlAuthTarget,
    },
    AcceptUrlAuth {
        seq: u64,
        fallback_url: String,
    },
    SendBotRequestedPeer {
        seq: u64,
        count: usize,
    },
    GetGameHighScores {
        seq: u64,
    },
    LaunchGameCallback {
        seq: u64,
    },
    SetGameScore {
        seq: u64,
        score: i32,
    },
    ShareGameScore,
    GetEmojiKeywordsLanguages {
        seq: u64,
    },
    GetEmojiKeywords {
        seq: u64,
    },
    GetEmojiGroups {
        seq: u64,
        kind: crate::EmojiSuggestionCategoryKind,
    },
    GetStickersByEmoticon {
        seq: u64,
        emoticon: String,
    },
    GetAutoDownloadSettings {
        seq: u64,
    },
    SaveAutoDownloadSettings {
        seq: u64,
        network: crate::NetworkKind,
    },
    GetNearestDcDiag {
        seq: u64,
    },
    CheckHistoryImport {
        seq: u64,
    },
    CheckHistoryImportPeer {
        seq: u64,
    },
    InitHistoryImport {
        seq: u64,
        target_chat: ChatId,
    },
    StartHistoryImport {
        seq: u64,
        target_chat: ChatId,
        import_id: i64,
    },
}

pub(crate) struct ActiveCall {
    pub(crate) session: VoipCallSession,
    pub(crate) tgcalls: Option<TgCallsSession>,
    pub(crate) tgcalls_connected_at_ms: Option<u64>,
    pub(crate) video: CallVideoPipeline,
    pub(crate) local_video_active: bool,
    pub(crate) camera_started: bool,
    pub(crate) last_camera_seq: u64,
    screen: Option<screen_stream::ScreenStream>,
    pub(crate) last_video_tx_ms: u64,
    video_events: Option<voip::VideoEvents>,
    pub(crate) pending_signaling: Vec<Vec<u8>>,
    pub(crate) peer_name: String,
    pub(crate) media: CallMedia,
    pub(crate) call_id: Option<i64>,
    pub(crate) access_hash: Option<i64>,
    pub(crate) endpoints: Vec<CallEndpoint>,
    pub(crate) webrtc_servers: Vec<crangram_voip::tgcalls::WebRtcIceServer>,
    pub(crate) udp: Option<UdpSocketHandle>,
    pub(crate) bg_lease: Option<BackgroundWorkLease>,
    pub(crate) audio_route: crate::CallAudioRoute,
    pub(crate) handoff_state: crate::CallNetworkHandoffState,
    pub(crate) handoff_count: u32,
    pub(crate) end_reason: Option<CallEndReason>,
    pub(crate) last_ui_state: Option<CallUiState>,
    pub(crate) call_ui_id: u64,
    pub(crate) call_ui_reported: bool,
    pub(crate) call_ui_connected_reported: bool,
    pub(crate) held: bool,
    pub(crate) requested_mute: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MediaObjectId {
    Photo(i64),
    Document(i64),
    WebPagePhoto(i64),
    PaidPreview,
    PaidAlbum,
}

/// Pure-Rust cooperative Telegram client exposing an immutable [`AppSnapshot`] for Cranpose UI.
pub struct TelegramClient {
    app_lock: crate::AppLock,
    discussion: Option<discussion::Session>,
    outbox: Option<scheduled::Session>,
    scheduled_send: crate::ScheduledSend,
    pub(crate) session: SessionRecord,
    pub(crate) link: DcLink,
    pub(crate) media_links: HashMap<i16, MediaDcLink>,
    pub(crate) cdn_dc_endpoints: HashMap<i16, Vec<SocketAddr>>,
    pub(crate) config_rpc_in_flight: bool,
    invoice_photos: invoice_photos::Downloads,
    pub(crate) config_loaded: bool,
    pub(crate) config_failed: bool,
    pub(crate) media: MediaQueue,
    pub(crate) audio: CallAudioBridge,
    pub(crate) voice_player: VoicePlayer,
    pub(crate) recording_pcm: Vec<f32>,
    pub(crate) recording_voice: bool,
    pub(crate) recording_started_ms: u64,
    pub(crate) voice_recorder: voice_recorder::VoiceRecorderStore,
    pub(crate) sync: SyncState,
    pub(crate) auth_stage: AuthStage,
    phone_challenge: Option<auth::PhoneChallenge>,
    next_challenge_revision: u64,
    pub(crate) auth_busy: bool,
    pub(crate) auth_error: Option<String>,
    pub(crate) connection: ConnectionStatus,
    pub(crate) pending_password: Option<String>,
    pub(crate) pending_import_login_token: Option<Vec<u8>>,
    pub(crate) pending_auth_retry: Option<PendingAuthRetry>,
    pub(crate) users: HashMap<i64, UserRecord>,
    pub(crate) chats: HashMap<i64, ChatRecord>,
    pub(crate) dialogs: HashMap<i64, DialogSummary>,
    pub(crate) dialog_read_inbox_max_id: HashMap<i64, i32>,
    pub(crate) has_more_dialogs: bool,
    pub(crate) dialogs_loading: bool,
    pub(crate) dialogs_offset_date: i32,
    pub(crate) dialogs_offset_id: i32,
    pub(crate) dialogs_offset_peer: enums::InputPeer,
    pub(crate) has_more_archived_dialogs: bool,
    pub(crate) archived_dialogs_loading: bool,
    pub(crate) archived_dialogs_loaded: bool,
    pub(crate) archived_offset_date: i32,
    pub(crate) archived_offset_id: i32,
    pub(crate) archived_offset_peer: enums::InputPeer,
    pub(crate) messages: HashMap<i64, Vec<ChatMessage>>,
    pub(crate) individually_protected_messages: HashSet<(i64, i64)>,
    pub(crate) pinned_messages: HashMap<PinnedScope, PinnedBucket>,
    pub(crate) pinned_loaded: HashSet<PinnedScope>,
    pub(crate) in_chat_search: Option<InChatSearchState>,
    pub(crate) saved_browser: Option<crate::SavedBrowser>,
    pub(crate) member_directory: Option<crate::MemberDirectory>,
    pub(crate) chat_participants: HashMap<i64, Vec<i64>>,
    pub(crate) mention_queries_loaded: HashSet<(i64, String)>,
    pub(crate) jump_target_message_id: Option<i64>,
    pub(crate) linked_playback: Option<social::LinkedPlayback>,
    calendar: Option<Arc<crate::CalendarPage>>,
    pub(crate) chat_info: Option<ChatInfoView>,
    channel_boost: Option<crate::ChannelBoost>,
    pub(crate) report_flow: Option<crate::ReportFlow>,
    pub(crate) report_history: Vec<crate::ReportStep>,
    sponsored: sponsored::Offers,
    placements: global_search::promotions::Placements,
    pub(crate) peer_history_ttl: HashMap<i64, i32>,
    pub(crate) default_history_ttl: crate::DefaultHistoryTtlState,
    inactivity: crate::AccountInactivity,
    pub(crate) account_lifecycle: account_lifecycle::AccountLifecycleStore,
    pub(crate) chat_settings: crate::ChatSettingsState,
    pub(crate) chat_invites: Option<crate::ChatInvitesState>,
    pub(crate) invite_requester_cache: HashMap<i64, enums::InputUser>,
    pub(crate) admin_log: crate::AdminLogState,
    admin_log_reported: HashSet<(i64, i32)>,
    pub(crate) admin_log_user_cache: HashMap<i64, i64>,
    pub(crate) admin_log_load_gen: u64,
    pub(crate) chat_stats: chat_stats::ChatStatsStore,
    pub(crate) community_discovery: community_discovery::CommunityDiscoveryStore,
    pub(crate) channel_feed: channel_feed::ChannelFeedStore,
    pub(crate) bot_management: crate::BotManagementState,
    pub(crate) ai_assist: crate::AiAssistState,
    pub(crate) stories: stories::StoriesStore,
    pub(crate) group_moderation: crate::GroupModerationState,
    moderation_antispam_generation: u64,
    pub(crate) moderation_user_cache: HashMap<i64, i64>,
    pub(crate) member_actions: crate::MemberActionsState,
    pub(crate) member_actions_user_cache: HashMap<i64, i64>,
    pub(crate) member_actions_search_seq: u64,
    pub(crate) member_actions_creator_id: Option<i64>,
    pub(crate) active_sessions: Vec<ActiveSessionSummary>,
    pub(crate) sessions_loading: bool,
    websites: Arc<crate::WebsiteAccess>,
    pub(crate) blocked: Arc<crate::model::BlockedPeers>,
    pub(crate) privacy_settings: crate::PrivacySettingsState,
    pub(crate) privacy_peer_cache: HashMap<i64, enums::InputUser>,
    pub(crate) notify_settings: crate::NotifySettingsState,
    pub(crate) raw_notify_settings: HashMap<crate::NotifyTarget, types::PeerNotifySettings>,
    pub(crate) notify_peer_seq: u64,
    pub(crate) notify_exceptions_seq: u64,
    pub(crate) ringtones_hash: i64,
    ringtone_files: ringtone_files::Files,
    pub(crate) archive_settings: crate::ArchiveSettingsState,
    pub(crate) raw_global_privacy: Option<types::GlobalPrivacySettings>,
    pub(crate) dialog_unread_mentions: HashMap<i64, u32>,
    pub(crate) expression_picker: ExpressionPickerState,
    pub(crate) sticker_gif_catalog: crate::StickerGifCatalogState,
    pub(crate) sticker_search_seq: u64,
    pub(crate) gif_search_seq: u64,
    pub(crate) gif_bot_user: Option<types::InputUser>,
    pub(crate) pending_gif_search: Option<(u64, ChatId, String, String)>,
    pub(crate) message_read_by: Option<MessageReadByState>,
    pub(crate) unread_alerts: HashMap<UnreadAlertScope, UnreadAlertBucket>,
    pub(crate) chat_reactions: HashMap<i64, crate::AllowedReactions>,
    pub(crate) available_reactions: Vec<crate::ReactionOption>,
    pub(crate) available_reactions_hash: i32,
    pub(crate) recent_reactions: Vec<crate::ReactionKind>,
    pub(crate) recent_reactions_hash: i64,
    pub(crate) custom_emoji_alts: HashMap<i64, String>,
    pub(crate) inflight_custom_emojis: HashSet<i64>,
    pub(crate) default_reaction: crate::ReactionKind,
    pub(crate) reaction_catalog_loading: bool,
    pub(crate) reaction_catalog_saving_default: bool,
    pub(crate) reaction_catalog_error: Option<String>,
    pub(crate) message_reactions: Option<crate::MessageReactionsListView>,
    share_forum: Option<ChatId>,
    pub(crate) forum_topics: HashMap<i64, crate::ForumList>,
    pub(crate) forum_manage: crate::ForumManageState,
    pub(crate) active_topic: Option<crate::TopicHistory>,
    pub(crate) history_pages: HashMap<i64, crate::history_page::HistoryPage>,
    pub(crate) history_loading: Option<(ChatId, Option<i32>)>,
    pub(crate) history_error: Option<(i32, String)>,
    pub(crate) first_unread_id: Option<i64>,
    pub(crate) channel_pts: HashMap<i64, i32>,
    hidden_through: HashMap<i64, i32>,
    interrupted_edits: crate::storage::outbox::edits::Edits,
    schedule_offsets: schedule_offsets::ScheduleOffsets,
    scheduled_edits: crate::storage::outbox::edits::Edits,
    pending_random_ids: HashMap<i64, outgoing::PendingOutgoing>,
    pub(crate) pending_webpages: HashMap<i64, Vec<(ChatId, i64)>>,
    pending_photos: HashMap<(i64, i64), DownloadTarget>,
    pub(crate) pending_doc_downloads: HashMap<(i64, i64), DownloadTarget>,
    paid_photo: Option<crate::PaidPhoto>,
    paid_recovery: paid_recovery::PaidRecovery,
    pub(crate) message_media_ids: HashMap<(i64, i64), MediaObjectId>,
    pub(crate) cached_media_keys: HashSet<String>,
    pub(crate) queued_avatars: HashSet<String>,
    pub(crate) avatar_cache: HashMap<i64, SharedBytes>,
    pub(crate) drafts: crate::storage::DraftCache<i64>,
    pub(crate) topic_drafts: crate::storage::DraftCache<(i64, i32)>,
    pub(crate) draft_preview_prefs: crate::storage::DraftPreviewPrefs,
    draft_versions: HashMap<DraftTarget, draft_target::Version>,
    pub(crate) contacts: Vec<ContactSummary>,
    pub(crate) contact_search_results: Vec<ContactSummary>,
    pub(crate) contacts_sync: crate::ContactsSyncState,
    contact_import: Option<contacts_manage::Batch>,
    pub(crate) folders: Vec<FolderTab>,
    pub(crate) shared_folders: crate::SharedFoldersState,
    pub(crate) shared_folder_seq: u64,
    pub(crate) shared_folder_preview_seq: u64,
    pub(crate) shared_folder_updates_seq: u64,
    pub(crate) shared_folder_leave_seq: u64,
    pub(crate) dialog_filters: Vec<DialogFilterRule>,
    pub(crate) folder_peer_cache: HashMap<i64, enums::InputPeer>,
    pub(crate) folder_editor: crate::FolderEditorState,
    folder_plans: account_limits::FolderPlans,
    pub(crate) top_peers: crate::TopPeersState,
    pub(crate) top_peer_store: top_peers::TopPeerStore,
    pub(crate) active_folder_id: i32,
    pub(crate) default_folder_id: Option<i32>,
    pub(crate) folder_manually_selected: bool,
    pub(crate) forum_topic_layout: crate::ForumTopicLayout,
    pub(crate) private_no_forwards_by_chat: HashMap<i64, crate::PrivateNoForwardsState>,
    pub(crate) interactive_emoji: Option<crate::InteractiveEmojiPlayback>,
    pub(crate) active_chat: Option<ChatId>,
    pub(crate) peek_chat: Option<ChatId>,
    pub(crate) peek_loading: bool,
    pub(crate) peek_error: Option<String>,
    pub(crate) search_results: Vec<DialogSummary>,
    device_locations: DeviceLocations,
    recent_searches: search_history::RecentSearches,
    pub(crate) dialog_search: crate::GlobalSearch,
    pub(crate) contact_search: crate::DirectorySearch,
    pub(crate) secret_chats: Vec<SecretChat>,
    pub(crate) secret_messages: HashMap<i32, Vec<ChatMessage>>,
    pub(crate) secret_expiry_ms: HashMap<(i32, i64), u64>,
    pub(crate) dh_config: Option<(i32, Vec<u8>, u32)>,
    pub(crate) pending_secret_requests: Vec<(i64, i64)>,
    pub(crate) pending_secret_accepts: HashMap<i32, types::EncryptedChatRequested>,
    pub(crate) accepted_secret_queue: Vec<types::EncryptedChatRequested>,
    pub(crate) pending_call_request: Option<(i64, i64, String, CallMedia)>,
    pub(crate) pending_incoming_call: Option<types::PhoneCallRequested>,
    pub(crate) call_config_json: Option<String>,
    pub(crate) active_call: Option<ActiveCall>,
    pub(crate) call_history: crate::CallHistoryState,
    pub(crate) call_history_seq: u64,
    pub(crate) chat_group_calls: HashMap<i64, crate::GroupCallRef>,
    pub(crate) group_call: crate::GroupCallState,
    pub(crate) group_call_seq: u64,
    rtmp: group_call_stream::rtmp::State,
    broadcast: broadcast::Discovery,
    conference: Option<conference::Visit>,
    room_audio: Option<room_audio::Session>,
    group_connection: Option<group_calls::connection::Connection>,
    pub(crate) call_ended_at_ms: Option<u64>,
    pub(crate) next_call_ui_id: u64,
    pub(crate) pending_rpcs: HashMap<i64, PendingRpc>,
    pub(crate) typing_labels: HashMap<i64, (String, u64)>,
    pub(crate) pending_export: Option<MediaExport>,
    pub(crate) media_cache: Option<MediaCache>,
    pub(crate) file_downloads: Vec<FileDownload>,
    // Other accounts share the same disk cache but keep separate download queues.
    foreign_downloads: Vec<downloads::DocumentId>,
    push: push::Registration,
    incoming_push_flag: Arc<AtomicBool>,
    _push_observer: InboxObserver,
    pub(crate) status_banner: Option<String>,
    pub(crate) dark_theme_override: Option<bool>,
    pub(crate) appearance_prefs: crate::AppearancePrefsState,
    pub(crate) localization: crate::LocalizationState,
    pub(crate) mini_apps: crate::MiniAppsState,
    covered_messages: HashMap<(ChatId, i64), crate::ChatMessage>,
    restricted_peers: HashMap<ChatId, Vec<types::RestrictionReason>>,
    pub(crate) passkeys: crate::PasskeysState,
    pub(crate) passport: crate::PassportState,
    pub(crate) passport_master_secret: Option<[u8; 32]>,
    pub(crate) passport_value_secrets: HashMap<crate::PassportValueKind, [u8; 32]>,
    pub(crate) passport_raw_values: Vec<types::SecureValue>,
    pub(crate) rich_docs: rich_documents::RichDocumentsStore,
    pub(crate) album_store: album_composer::AlbumComposerStore,
    pub(crate) poll_uploads: polls::PollUploadStore,
    pub(crate) edited_video_covers: media_editor::EditedVideoCoverStore,
    private_text: crate::PrivateTextState,
    pub(crate) channel_dm: crate::ChannelDirectMessagesState,
    channel_dm_requests: channel_direct_messages::InboxRequests,
    pub(crate) group_ephemeral: group_ephemeral::GroupEphemeralStore,
    pub(crate) venue_search: crate::VenueSearchState,
    pub(crate) venue_search_seq: u64,
    pub(crate) venue_search_username: Option<String>,
    pub(crate) venue_bot_user: Option<types::InputUser>,
    pub(crate) pending_venue_search: Option<location_contact::PendingVenueSearch>,
    pub(crate) accounts: crate::AccountsState,
    wake: coroflow::Sender<()>,
    events: coroflow::Receiver<()>,
    mutes: mutes::Mutes,
    slow_mode: slow_mode::SlowMode,
    pending_notification: Option<crate::NotificationLink>,
    posted_alerts: posted_alerts::PostedAlerts,
    poll_voters: Option<crate::PollVotersState>,
    poll_voters_request_seq: u64,
    deep_link_seq: u64,
    checked_invite_form: Option<i64>,
    checked_gift: Option<crate::GiftCode>,
    pub(crate) deep_link_preview: crate::DeepLinkPreviewState,
    gift_state: gift_shop::State,
    star_reaction: star_reaction::State,
    profile_gifts_seq: u64,
    gift_collections_seq: u64,
    common_chats_seq: u64,
    saved_music_seq: u64,
    business_zone_seq: u64,
    status_choices_seq: u64,
    self_extended_seq: u64,
    quick_replies_seq: u64,
    bot_chat_seq: u64,
    business_bots_seq: u64,
    business_links_seq: u64,
    stars_balance_seq: u64,
    limits_seq: u64,
    stars_history_seq: u64,
    stars_subscriptions_seq: u64,
    pub(crate) self_extended_profile: crate::SelfExtendedProfileState,
    pub(crate) active_contact_photo_users: HashSet<i64>,
    forward_batches: HashMap<u64, forwarding::ForwardBatchProgress>,
    forward_batch_seq: u64,
    forward_consent: forward_payment::Consent,
    pub(crate) pinned_order: HashMap<i32, Vec<ChatId>>,
    pub(crate) main_pin_limit: Option<usize>,
    pub(crate) archived_pin_limit: Option<usize>,
    pub(crate) dialog_batch: Option<dialog_batch::ActiveDialogBatch>,
    pub(crate) dialog_batch_seq: u64,
    send_as_peers: HashMap<i64, send_as::SendAsChatState>,
    send_as_defaults: HashMap<i64, ChatId>,
    pub(crate) transcribe_translate: transcribe_translate::TranscribeTranslateStore,
    preview_slot: composer_card::PreviewSlot,
    instant_view: instant_view::InstantViewStore,
    pub(crate) two_step: crate::TwoStepState,
    pub(crate) two_step_seq: u64,
    pub(crate) profile_media: crate::ProfileMediaState,
    pub(crate) username_check_seq: u64,
    pub(crate) profile_photos_seq: u64,
    pub(crate) bot_store: bot_interactions::BotRuntimeStore,
    pub(crate) active_ephemeral: Option<ephemeral_media::ActiveEphemeralSession>,
    pub(crate) ephemeral_downloads: HashMap<(i64, i64), DownloadTarget>,
    consumed_ephemeral: crate::storage::ConsumedMedia,
    pub(crate) effects_dice_emoji: effects_dice_emoji::EffectsDiceEmojiStore,
    pub(crate) bot_ext: bot_extensions::BotExtensionsRuntime,
    pub(crate) emoji_suggestions: emoji_suggestions::EmojiSuggestionsRuntime,
    pub(crate) data_usage: data_usage::DataUsageRuntime,
    pub(crate) proxy_diag: proxy_diagnostics::ProxyDiagnosticsRuntime,
    pub(crate) data_portability: data_portability::DataPortabilityRuntime,
    pub(crate) watch_companion: watch_companion::WatchCompanionRuntime,
    dirty_rebuild: DirtySlices,
    dirty_publish: DirtySlices,
    cached_snapshot: AppSnapshot,
}

impl Default for TelegramClient {
    fn default() -> Self {
        Self::new()
    }
}

impl TelegramClient {
    /// Returns the persisted link-preview preference for `target`'s draft (`M04`).
    #[must_use]
    pub fn draft_preview_preference(&self, target: DraftTarget) -> DraftPreviewPreference {
        target.preview_preference(self)
    }

    /// Captures conversation ownership without opening files or reading media.
    #[must_use]
    pub fn storage_scan(&self) -> storage_usage::StorageScan {
        storage_usage::StorageScan::new(self)
    }

    /// Checks the account and attachment again when a platform picker accepts a save.
    #[must_use]
    pub fn can_export(&self, export: &MediaExport) -> bool {
        media_export::allowed(self, export)
    }

    /// Checks the current origin, permissions and original bytes at the point of export.
    #[must_use]
    pub fn can_export_photo(&self, photo: &crate::model::GalleryPhoto) -> bool {
        let chat = photo.chat;
        if !self.app_lock.admits_content()
            || photo.original.is_empty()
            || crate::updates::chat_protected(chat, &self.chats)
        {
            return false;
        }
        let current = match (&self.discussion, photo.discussion) {
            (Some(session), Some(target)) if session.view.target == target => {
                discussion::find_message(self, chat, photo.message_id)
            }
            (None, None)
                if self.active_chat == Some(chat)
                    && self
                        .active_topic
                        .as_ref()
                        .is_none_or(|topic| topic.contains(photo.message_id)) =>
            {
                downloads::cloud_message(self, chat, photo.message_id)
            }
            _ => None,
        };
        let Some(message) = current else {
            return false;
        };
        message.can_save_attachment()
            && message
                .attachment
                .as_ref()
                .and_then(MessageAttachment::original_photo)
                == Some(&photo.original)
    }

    /// Shares the system lock gate between the root UI and the client's alerts.
    pub fn app_lock(&self) -> crate::AppLock {
        self.app_lock.clone()
    }

    fn viewing(&self, chat: ChatId) -> bool {
        self.active_chat == Some(chat) && self.app_lock.visible()
    }

    fn viewing_message(&self, chat: ChatId, topic: Option<i32>, id: i64) -> bool {
        if let Some(session) = &self.discussion {
            // The linked group can contain several threads. Only the open history window
            // receives the live rows that are visible in place of the source channel.
            let view = &session.view;
            return self.app_lock.visible()
                && view.group_chat == Some(chat)
                && view
                    .messages
                    .binary_search_by_key(&id, |row| row.id)
                    .is_ok();
        }
        self.viewing(chat) && (self.topic_id().is_none() || self.topic_id() == topic)
    }

    pub(crate) fn topic_id(&self) -> Option<i32> {
        self.active_topic.as_ref().map(|topic| topic.topic_id)
    }

    /// Creates a client, restoring any saved session, drafts, preferences, and Secret Chats from `blob_store()`.
    #[must_use]
    pub fn new() -> Self {
        let mut session = load_session().ok().flatten().unwrap_or_default();
        session.apply_bundled_api_credentials();
        let accounts = accounts::restore_on_startup(&mut session);
        let secret_chats = load_secrets_for_session(&session).unwrap_or_else(|err| {
            log::warn!("failed to load secret chats: {err}");
            Vec::new()
        });
        let drafts = load_drafts_for_session(&session).unwrap_or_else(|err| {
            log::warn!("failed to load drafts: {err}");
            crate::storage::DraftCache::default()
        });
        let topic_drafts = load_topic_drafts_for_session(&session).unwrap_or_else(|err| {
            log::warn!("failed to load forum drafts: {err}");
            crate::storage::DraftCache::default()
        });
        let draft_preview_prefs =
            load_draft_preview_prefs_for_session(&session).unwrap_or_else(|err| {
                log::warn!("failed to load draft preview prefs: {err}");
                HashMap::new()
            });
        let dark_theme_override = load_theme_override().unwrap_or_else(|err| {
            log::warn!("failed to load theme override: {err}");
            None
        });
        let appearance_prefs = crate::appearance_prefs::load_appearance_prefs()
            .unwrap_or_else(|err| {
                log::warn!("failed to load appearance prefs: {err}");
                None
            })
            .unwrap_or_default();
        let localization = crate::localization::load_localization_prefs()
            .unwrap_or_else(|err| {
                log::warn!("failed to load localization prefs: {err}");
                None
            })
            .unwrap_or_default();
        let send_as_defaults = load_send_as_defaults_for_session(&session).unwrap_or_else(|err| {
            log::warn!("failed to load send_as defaults: {err}");
            HashMap::new()
        });
        let mut transcribe_translate = transcribe_translate::TranscribeTranslateStore::default();
        if let Ok(Some(prefs)) = load_translation_prefs_for_session(&session) {
            transcribe_translate.load_preferences(prefs);
        }
        let default_reaction = load_default_reaction_for_session(&session)
            .unwrap_or_else(|err| {
                log::warn!("failed to load default reaction: {err}");
                None
            })
            .unwrap_or_default();
        let default_folder_id = crate::storage::load_default_launch_folder_for_session(&session)
            .unwrap_or_else(|err| {
                log::warn!("failed to load default launch folder: {err}");
                None
            });
        let forum_topic_layout = crate::storage::load_forum_topic_layout().unwrap_or_else(|err| {
            log::warn!("failed to load forum topic layout: {err}");
            crate::ForumTopicLayout::VerticalList
        });
        let contacts_sync_enabled =
            contacts_manage::load_persisted_sync_opt_in_for_session(&session);
        let data_usage = data_usage::DataUsageRuntime::for_session(&session);
        let sync_state = SyncState {
            pts: session.pts,
            qts: session.qts,
            seq: session.seq,
            date: session.date,
        };
        let saved_auth = session.auth_key.map(|auth_key| DcAuthState {
            auth_key,
            server_salt: session.server_salt,
            time_offset_secs: session.time_offset_secs,
        });
        let config = DcLinkConfig {
            env: session.env,
            dc_id: session.home_dc,
            purpose: LinkPurpose::Main,
            connection: build_connection_config(session.api_id),
        };
        let (wake, events) = coroflow::channel(coroflow::Capacity::Conflated);
        let mut media = MediaQueue::new();
        media.set_wake(wake.clone());
        let mut audio = CallAudioBridge::new();
        audio.set_playback_demand(wake.clone());
        let mut link = DcLink::new(config, saved_auth);
        link.set_wake(wake.clone());
        let auth_stage = if !session.has_api_credentials() {
            AuthStage::NeedsApiCredentials { env: session.env }
        } else if session.user_id.is_some() && session.auth_key.is_some() {
            link.connect_now(unix_time_ms());
            AuthStage::Authorized
        } else {
            link.connect_now(unix_time_ms());
            AuthStage::EnterPhone { env: session.env }
        };

        crate::notification_controls::register();
        let push = push::Registration::new(wake.clone());
        let incoming_push_flag = Arc::new(AtomicBool::new(false));
        let flag_clone = Arc::clone(&incoming_push_flag);
        let push_wake = wake.clone();
        let push_observer = observe_push_payloads(move |_payload| {
            flag_clone.store(true, Ordering::Release);
            let _ = push_wake.try_send(());
        });
        let connection = if link.is_connecting() {
            ConnectionStatus::Connecting
        } else {
            ConnectionStatus::Disconnected
        };
        let folders = vec![FolderTab {
            id: 0,
            title: "All Chats".to_owned(),
            unread_count: 0,
        }];
        let mut client = Self {
            device_locations: DeviceLocations::restore(&session),
            consumed_ephemeral: crate::storage::ConsumedMedia::restore(&session),
            recent_searches: search_history::RecentSearches::restore(&session),
            session,
            link,
            media_links: HashMap::new(),
            cdn_dc_endpoints: HashMap::new(),
            config_rpc_in_flight: false,
            invoice_photos: invoice_photos::Downloads::default(),
            config_loaded: false,
            config_failed: false,
            media,
            audio,
            voice_player: VoicePlayer::new(),
            recording_pcm: Vec::new(),
            recording_voice: false,
            recording_started_ms: 0,
            voice_recorder: voice_recorder::VoiceRecorderStore::default(),
            sync: sync_state,
            auth_stage,
            phone_challenge: None,
            next_challenge_revision: 0,
            auth_busy: false,
            auth_error: None,
            connection,
            pending_password: None,
            pending_import_login_token: None,
            pending_auth_retry: None,
            users: HashMap::new(),
            chats: HashMap::new(),
            dialogs: HashMap::new(),
            dialog_read_inbox_max_id: HashMap::new(),
            has_more_dialogs: false,
            dialogs_loading: false,
            dialogs_offset_date: 0,
            dialogs_offset_id: 0,
            dialogs_offset_peer: enums::InputPeer::Empty(types::InputPeerEmpty),
            has_more_archived_dialogs: false,
            archived_dialogs_loading: false,
            archived_dialogs_loaded: false,
            archived_offset_date: 0,
            archived_offset_id: 0,
            archived_offset_peer: enums::InputPeer::Empty(types::InputPeerEmpty),
            messages: HashMap::new(),
            individually_protected_messages: HashSet::new(),
            pinned_messages: HashMap::new(),
            pinned_loaded: HashSet::new(),
            in_chat_search: None,
            saved_browser: None,
            member_directory: None,
            chat_participants: HashMap::new(),
            mention_queries_loaded: HashSet::new(),
            jump_target_message_id: None,
            linked_playback: None,
            calendar: None,
            chat_info: None,
            channel_boost: None,
            report_flow: None,
            report_history: Vec::new(),
            sponsored: sponsored::Offers::default(),
            placements: Default::default(),
            peer_history_ttl: HashMap::new(),
            default_history_ttl: crate::DefaultHistoryTtlState::default(),
            inactivity: Default::default(),
            account_lifecycle: account_lifecycle::AccountLifecycleStore::default(),
            chat_settings: crate::ChatSettingsState::default(),
            chat_invites: None,
            invite_requester_cache: HashMap::new(),
            admin_log: crate::AdminLogState::default(),
            admin_log_reported: HashSet::new(),
            admin_log_user_cache: HashMap::new(),
            admin_log_load_gen: 0,
            chat_stats: chat_stats::ChatStatsStore::default(),
            community_discovery: community_discovery::CommunityDiscoveryStore::default(),
            channel_feed: channel_feed::ChannelFeedStore::default(),
            bot_management: crate::BotManagementState::default(),
            ai_assist: crate::AiAssistState::default(),
            stories: stories::StoriesStore::default(),
            group_moderation: crate::GroupModerationState::default(),
            moderation_antispam_generation: 0,
            moderation_user_cache: HashMap::new(),
            member_actions: crate::MemberActionsState::default(),
            member_actions_user_cache: HashMap::new(),
            member_actions_search_seq: 0,
            member_actions_creator_id: None,
            active_sessions: Vec::new(),
            sessions_loading: false,
            websites: Arc::default(),
            blocked: Default::default(),
            privacy_settings: crate::PrivacySettingsState::default(),
            privacy_peer_cache: HashMap::new(),
            notify_settings: crate::NotifySettingsState::default(),
            raw_notify_settings: HashMap::new(),
            notify_peer_seq: 0,
            notify_exceptions_seq: 0,
            ringtones_hash: 0,
            ringtone_files: ringtone_files::Files::default(),
            profile_media: crate::ProfileMediaState::default(),
            archive_settings: crate::ArchiveSettingsState::default(),
            raw_global_privacy: None,
            dialog_unread_mentions: HashMap::new(),
            expression_picker: ExpressionPickerState::default(),
            sticker_gif_catalog: crate::StickerGifCatalogState::default(),
            sticker_search_seq: 0,
            gif_search_seq: 0,
            gif_bot_user: None,
            pending_gif_search: None,
            message_read_by: None,
            unread_alerts: HashMap::new(),
            chat_reactions: HashMap::new(),
            available_reactions: Vec::new(),
            available_reactions_hash: 0,
            recent_reactions: Vec::new(),
            recent_reactions_hash: 0,
            custom_emoji_alts: HashMap::new(),
            inflight_custom_emojis: HashSet::new(),
            default_reaction,
            reaction_catalog_loading: false,
            reaction_catalog_saving_default: false,
            reaction_catalog_error: None,
            message_reactions: None,
            share_forum: None,
            forum_topics: HashMap::new(),
            forum_manage: crate::ForumManageState::default(),
            active_topic: None,
            history_pages: HashMap::new(),
            discussion: None,
            outbox: None,
            scheduled_send: crate::ScheduledSend::Idle,
            history_loading: None,
            history_error: None,
            first_unread_id: None,
            channel_pts: HashMap::new(),
            hidden_through: HashMap::new(),
            interrupted_edits: Default::default(),
            schedule_offsets: Default::default(),
            scheduled_edits: Default::default(),
            pending_random_ids: HashMap::new(),
            pending_webpages: HashMap::new(),
            pending_photos: HashMap::new(),
            pending_doc_downloads: HashMap::new(),
            paid_photo: None,
            paid_recovery: paid_recovery::PaidRecovery::default(),
            message_media_ids: HashMap::new(),
            cached_media_keys: list_media_keys(),
            queued_avatars: HashSet::new(),
            avatar_cache: HashMap::new(),
            drafts,
            topic_drafts,
            draft_preview_prefs,
            draft_versions: HashMap::new(),
            contacts: Vec::new(),
            contact_search_results: Vec::new(),
            contact_import: None,
            contacts_sync: crate::ContactsSyncState {
                sync_enabled: contacts_sync_enabled,
                ..crate::ContactsSyncState::default()
            },
            folders,
            shared_folders: crate::SharedFoldersState::default(),
            shared_folder_seq: 0,
            shared_folder_preview_seq: 0,
            shared_folder_updates_seq: 0,
            shared_folder_leave_seq: 0,
            dialog_filters: Vec::new(),
            folder_peer_cache: HashMap::new(),
            folder_editor: crate::FolderEditorState::default(),
            folder_plans: account_limits::FolderPlans::default(),
            top_peers: crate::TopPeersState::default(),
            top_peer_store: top_peers::TopPeerStore::default(),
            active_folder_id: default_folder_id.unwrap_or(0),
            default_folder_id,
            folder_manually_selected: false,
            forum_topic_layout,
            private_no_forwards_by_chat: HashMap::new(),
            interactive_emoji: None,
            active_chat: None,
            peek_chat: None,
            peek_loading: false,
            peek_error: None,
            search_results: Vec::new(),
            dialog_search: crate::GlobalSearch::default(),
            contact_search: crate::DirectorySearch::default(),
            secret_chats,
            secret_messages: HashMap::new(),
            secret_expiry_ms: HashMap::new(),
            dh_config: None,
            pending_secret_requests: Vec::new(),
            pending_secret_accepts: HashMap::new(),
            accepted_secret_queue: Vec::new(),
            pending_call_request: None,
            pending_incoming_call: None,
            call_config_json: None,
            active_call: None,
            call_history: crate::CallHistoryState::default(),
            call_history_seq: 0,
            chat_group_calls: HashMap::new(),
            group_call: crate::GroupCallState::default(),
            group_call_seq: 0,
            rtmp: group_call_stream::rtmp::State::default(),
            broadcast: broadcast::Discovery::default(),
            conference: None,
            room_audio: None,
            group_connection: None,
            call_ended_at_ms: None,
            next_call_ui_id: 1,
            pending_rpcs: HashMap::new(),
            typing_labels: HashMap::new(),
            pending_export: None,
            app_lock: crate::AppLock::restore(),
            media_cache: None,
            foreign_downloads: Vec::new(),
            file_downloads: Vec::new(),
            push,
            incoming_push_flag,
            _push_observer: push_observer,
            status_banner: None,
            dark_theme_override,
            appearance_prefs,
            localization,
            mini_apps: crate::MiniAppsState::default(),
            covered_messages: HashMap::new(),
            restricted_peers: HashMap::new(),
            passkeys: crate::PasskeysState::default(),
            passport: crate::PassportState::default(),
            passport_master_secret: None,
            passport_value_secrets: HashMap::new(),
            passport_raw_values: Vec::new(),
            rich_docs: rich_documents::RichDocumentsStore::default(),
            album_store: album_composer::AlbumComposerStore::default(),
            poll_uploads: polls::PollUploadStore::default(),
            edited_video_covers: media_editor::EditedVideoCoverStore::default(),
            private_text: crate::PrivateTextState::default(),
            channel_dm: crate::ChannelDirectMessagesState::default(),
            channel_dm_requests: channel_direct_messages::InboxRequests::default(),
            group_ephemeral: group_ephemeral::GroupEphemeralStore::default(),
            venue_search: crate::VenueSearchState::default(),
            venue_search_seq: 0,
            venue_search_username: None,
            venue_bot_user: None,
            pending_venue_search: None,
            accounts,
            wake,
            events,
            mutes: mutes::Mutes::default(),
            slow_mode: slow_mode::SlowMode::default(),
            pending_notification: None,
            posted_alerts: posted_alerts::PostedAlerts::default(),
            poll_voters: None,
            poll_voters_request_seq: 0,
            deep_link_seq: 0,
            checked_invite_form: None,
            checked_gift: None,
            deep_link_preview: crate::DeepLinkPreviewState::default(),
            gift_state: Default::default(),
            star_reaction: Default::default(),
            profile_gifts_seq: 0,
            gift_collections_seq: 0,
            common_chats_seq: 0,
            saved_music_seq: 0,
            business_zone_seq: 0,
            status_choices_seq: 0,
            self_extended_seq: 0,
            quick_replies_seq: 0,
            bot_chat_seq: 0,
            business_bots_seq: 0,
            business_links_seq: 0,
            stars_balance_seq: 0,
            limits_seq: 0,
            stars_history_seq: 0,
            stars_subscriptions_seq: 0,
            self_extended_profile: crate::SelfExtendedProfileState::default(),
            active_contact_photo_users: HashSet::new(),
            forward_batches: HashMap::new(),
            forward_batch_seq: 0,
            forward_consent: forward_payment::Consent::default(),
            pinned_order: HashMap::new(),
            main_pin_limit: None,
            archived_pin_limit: None,
            dialog_batch: None,
            dialog_batch_seq: 0,
            send_as_peers: HashMap::new(),
            send_as_defaults,
            transcribe_translate,
            preview_slot: composer_card::PreviewSlot::default(),
            instant_view: instant_view::InstantViewStore::default(),
            two_step: crate::TwoStepState::default(),
            two_step_seq: 0,
            username_check_seq: 0,
            profile_photos_seq: 0,
            bot_store: bot_interactions::BotRuntimeStore::default(),
            active_ephemeral: None,
            ephemeral_downloads: HashMap::new(),
            effects_dice_emoji: effects_dice_emoji::EffectsDiceEmojiStore::default(),
            bot_ext: bot_extensions::BotExtensionsRuntime::default(),
            emoji_suggestions: emoji_suggestions::EmojiSuggestionsRuntime::default(),
            data_usage,
            proxy_diag: proxy_diagnostics::ProxyDiagnosticsRuntime::default(),
            data_portability: data_portability::DataPortabilityRuntime::default(),
            watch_companion: watch_companion::WatchCompanionRuntime::default(),
            dirty_rebuild: DirtySlices::ALL,
            dirty_publish: DirtySlices::ALL,
            cached_snapshot: empty_snapshot(),
        };
        downloads::restore::load(&mut client);
        outgoing::restore(&mut client);
        secret::restore_secret_messages(&mut client);
        secret::seed_secret_dialogs(&mut client);
        data_usage::prune_expired_on_startup(&mut client);
        client.rebuild_dirty_slices(DirtySlices::ALL);
        client.dirty_rebuild = DirtySlices::NONE;
        client
    }

    /// Dispatches a user command from `crangram-ui` without blocking.
    pub fn dispatch(&mut self, cmd: ClientCommand) {
        let _ = self.dispatch_with_feedback(cmd);
    }

    /// Dispatches a command and tells the composer when to keep the input for retry.
    #[must_use]
    pub fn dispatch_with_feedback(&mut self, cmd: ClientCommand) -> DispatchFeedback {
        // A command can create, cancel or shorten the current wait.
        let _ = self.wake.try_send(());
        // End capture even when a changed destination or permission rejects the send.
        if matches!(
            &cmd,
            ClientCommand::StopAndSendVoiceRecording { .. }
                | ClientCommand::StopAndSendEphemeralVoiceRecording { .. }
                | ClientCommand::SendVoiceRecording { .. }
                | ClientCommand::Discussion(
                    _,
                    crate::DiscussionAction::SendVoice { .. }
                        | crate::DiscussionAction::SendVoiceWithOptions(_)
                )
        ) {
            voice_recorder::handle_pause(self);
        }
        if let ClientCommand::SendSharedText { target, .. }
        | ClientCommand::SendSharedAttachment { target, .. } = &cmd
            && !share_forum::accepts(self, *target)
        {
            return DispatchFeedback::rejected(
                self,
                "The share destination changed. Choose a chat and topic again.".into(),
            );
        }
        if contact_policy::reject_extra_send(self, &cmd) {
            return DispatchFeedback::KeepDraft;
        }
        match cmd {
            ClientCommand::SetApiCredentials {
                api_id,
                api_hash,
                env,
            } => auth::handle_set_api_credentials(self, api_id, api_hash, env),
            ClientCommand::SubmitPhone { phone } => auth::handle_submit_phone(self, phone),
            ClientCommand::RegisterAccount {
                first_name,
                last_name,
                notify_contacts,
                accepted_terms,
            } => auth::register(
                self,
                first_name,
                last_name,
                notify_contacts,
                accepted_terms.as_deref(),
            ),
            ClientCommand::ResendCode => auth::resend(self),
            ClientCommand::SubmitLoginEmail { email } => auth::submit_email(self, email),
            ClientCommand::ChangeLoginEmail => auth::change_email(self),
            ClientCommand::ResetLoginEmail { revision, reset } => {
                auth::reset_email(self, revision, reset)
            }
            ClientCommand::SubmitCode { code } => auth::handle_submit_code(self, code),
            ClientCommand::SubmitPassword { password } => {
                auth::handle_submit_password(self, password);
            }
            ClientCommand::StartQrLogin => auth::request_qr_token(self),
            ClientCommand::CancelSignIn | ClientCommand::CancelQrLogin => auth::back_to_phone(self),
            ClientCommand::LoadInactivity => inactivity::Request::Read.send(self),
            ClientCommand::SetInactivity { current, requested } => {
                inactivity::Request::Write { current, requested }.send(self);
            }
            ClientCommand::LogOut => auth::handle_log_out(self),
            ClientCommand::SwitchAccount(key) => accounts::handle_switch_account(self, key),
            ClientCommand::StartAddAccount => accounts::handle_start_add_account(self),
            ClientCommand::CancelAddAccount => accounts::handle_cancel_add_account(self),
            ClientCommand::SignOutAccount(key) => accounts::handle_sign_out_account(self, key),
            ClientCommand::SetDraftReply { target, reply } => {
                target.set_reply(self, reply.map(crate::DraftReply::Local));
            }
            ClientCommand::PreviewLink { target, url } => composer_card::select(self, target, url),
            ClientCommand::SetDraftPreviewPreference { target, preference } => {
                target.set_preview_preference(self, preference);
            }
            ClientCommand::SelectFolder(folder_id) => {
                self.active_folder_id = folder_id;
                self.folder_manually_selected = true;
                self.mark_dirty_slices(DirtySlices::DIALOGS);
            }
            ClientCommand::SetDefaultLaunchFolder(folder_id) => {
                let normalized = folder_id.filter(|&id| id >= 0);
                self.default_folder_id = normalized;
                if let Err(err) = crate::storage::save_default_launch_folder_for_session(
                    &self.session,
                    normalized,
                ) {
                    log::warn!("failed to save default launch folder: {err}");
                }
                self.status_banner = Some(match normalized {
                    Some(id) => {
                        let name = self
                            .folders
                            .iter()
                            .find(|tab| tab.id == id)
                            .map_or_else(|| format!("Folder #{id}"), |tab| tab.title.clone());
                        format!("Default folder at launch set to {name}")
                    }
                    None => "Launch folder follows Telegram’s order".to_owned(),
                });
                self.mark_dirty_slices(DirtySlices::DIALOGS.union(DirtySlices::BANNER));
            }
            ClientCommand::SetForumTopicLayout(layout) => {
                self.forum_topic_layout = layout;
                if let Err(err) = crate::storage::save_forum_topic_layout(layout) {
                    log::warn!("failed to save forum topic layout: {err}");
                }
                self.mark_dirty_slices(DirtySlices::MESSAGES);
            }
            ClientCommand::TogglePrivateNoForwards {
                chat,
                enabled,
                request_msg_id,
            } => {
                let protection = if enabled {
                    chat_settings::ContentProtection::Protected
                } else {
                    chat_settings::ContentProtection::Allowed
                };
                chat_settings::handle_toggle_private_no_forwards(
                    self,
                    chat,
                    protection,
                    request_msg_id,
                );
            }
            ClientCommand::AssignChecklistItem {
                chat,
                message_id,
                item_id,
                assignee_name,
            } => checklists::handle_assign_item(self, chat, message_id, item_id, assignee_name),
            ClientCommand::SendChecklistItemReply {
                chat,
                reply_to_msg_id,
                todo_item_id,
                text,
                delivery,
            } => checklists::handle_send_item_reply(
                self,
                chat,
                reply_to_msg_id,
                todo_item_id,
                text,
                delivery,
            ),
            ClientCommand::TriggerInteractiveEmoji {
                chat,
                message_id,
                emoticon,
            } => messaging::handle_trigger_interactive_emoji(self, chat, message_id, emoticon),
            ClientCommand::SetFolderTags(visibility) => folders::toggle_tags(self, visibility),
            ClientCommand::SaveFolder(rule) => folders::handle_save_folder(self, rule),
            ClientCommand::EditFolder { original, rule } => {
                folders::edit_folder(self, &original, rule)
            }
            ClientCommand::DeleteFolder(id) => folders::handle_delete_folder(self, id),
            ClientCommand::ReorderFolders(order) => folders::handle_reorder_folders(self, order),
            ClientCommand::Scheduled(chat, action) => scheduled::dispatch(self, chat, action),
            ClientCommand::OpenInboxReply { chat, message_id } => {
                notifications::inbox::open(self, chat, message_id)
            }
            ClientCommand::Discussion(target, action) => {
                return discussion::dispatch(self, target, action);
            }
            ClientCommand::OpenChat(chat) => {
                self.pending_notification = None;
                sync::handle_open_chat(self, chat);
                group_calls::refresh_active_chat_call(self);
            }
            ClientCommand::NotificationPermissionGranted => push::granted(self),
            ClientCommand::NotificationPermissionRevoked => push::revoked(self),
            ClientCommand::OpenNotification(link) => notifications::open(self, link),
            ClientCommand::TrimMemory(level) => data_usage::trim(self, level),
            ClientCommand::ProtectNotificationPreviews => {
                if self.app_lock.hides_alerts() {
                    self.posted_alerts.withdraw();
                    self.stories.withdraw_alerts();
                }
            }
            ClientCommand::Interrupted => {
                group_call_stream::rtmp::clear(self);
                room_audio::mute(self);
                voip::stop_screen(self);
                room_audio::screen_share::stop(self);
                room_audio::camera::stop(self);
                room_audio::viewer::stop(self);
                age_check::cover(self);
                if self.mini_apps.age_check != crate::AgeCheck::Closed {
                    age_check::cancel(self);
                }
                voice_recorder::handle_pause(self);
                ephemeral_media::handle_close(self);
                if self.bot_store.saved_form.is_some() {
                    checkout::dismiss(self);
                }
            }
            ClientCommand::RestoreForeground => sync::restore_foreground(self),
            ClientCommand::RefreshDialogs => sync::request_initial_sync(self),
            ClientCommand::LoadMoreDialogs => sync::handle_load_more_dialogs(self),
            ClientCommand::RetryHistory => {
                if let (Some(chat), Some((offset, _))) =
                    (self.active_chat, self.history_error.take())
                {
                    if self.active_topic.is_some() {
                        expressions::request_topic(self, chat);
                    } else {
                        sync::fetch_history(self, chat, offset);
                    }
                    self.mark_dirty_slices(DirtySlices::MESSAGES);
                }
            }
            ClientCommand::DismissHistoryError => {
                self.history_error = None;
                self.mark_dirty_slices(DirtySlices::MESSAGES);
            }
            ClientCommand::OpenPaidPhoto(request) => paid_album::open(self, request),
            ClientCommand::ClosePaidPhoto(request) => paid_album::close(self, &request),
            ClientCommand::PlayPaidVideo { item, stream } => paid_album::play(self, item, &stream),
            ClientCommand::RefreshPaidPreviews { chat, visible } => {
                paid_recovery::refresh(self, chat, visible);
            }
            ClientCommand::LoadOlderHistory => sync::handle_load_older_history(self),
            ClientCommand::Search(query) => {
                global_search::start(self, query, crate::GlobalFilters::default());
            }
            ClientCommand::SearchScoped { query, filters } => {
                global_search::start(self, query, filters);
            }
            ClientCommand::ConfirmPublicPostSearch(query) => global_search::confirm(self, &query),
            ClientCommand::LoadMoreGlobal(cursor) => global_search::more(self, cursor),
            ClientCommand::OpenSearchChat(chat) => search_history::open(self, chat),
            ClientCommand::ForgetRecentSearch(chat) => search_history::forget(self, chat),
            ClientCommand::ClearRecentSearches => search_history::clear(self),
            ClientCommand::OpenGlobalHit { chat, message_id } => {
                global_search::open(self, chat, message_id);
            }
            ClientCommand::SearchContacts(query) => sync::handle_search_contacts(self, query),
            ClientCommand::ComposeQuotedReply {
                selection,
                destination,
            } => {
                return DraftTarget::active(self, destination).compose_quote(self, selection);
            }
            ClientCommand::OpenDraftQuote { target, selection } => {
                draft_reply::open(self, target, &selection);
            }
            ClientCommand::SendDraftQuote {
                target,
                selection,
                response,
                delivery_mode,
                preview,
            } => {
                if !draft_reply::current(self, target, &selection) {
                    return DispatchFeedback::rejected(
                        self,
                        "The quoted draft changed. Check the original before sending.".into(),
                    );
                }
                return messaging::handle_send_text(
                    self,
                    target.chat,
                    response,
                    messaging::TextReply::DraftQuote(selection),
                    delivery_mode,
                    preview,
                );
            }
            ClientCommand::ReplyInChat {
                selection,
                destination,
                response,
            } => {
                if self.active_chat != Some(selection.source)
                    && !discussion::contains_quote(self, &selection)
                {
                    return DispatchFeedback::rejected(
                        self,
                        "Open the original message to reply.".into(),
                    );
                }
                return messaging::handle_send_text(
                    self,
                    destination,
                    response,
                    messaging::TextReply::External(selection),
                    crate::SendDeliveryMode::Normal,
                    crate::LinkPreview::Automatic,
                );
            }
            ClientCommand::SendText {
                chat,
                text,
                entities,
                reply_to_id,
                quote,
                preview,
                delivery_mode,
            } => {
                return messaging::handle_send_text(
                    self,
                    chat,
                    crate::RichText { text, entities },
                    messaging::TextReply::Local { reply_to_id, quote },
                    delivery_mode,
                    preview,
                );
            }
            ClientCommand::SendPopoutText {
                chat,
                topic_id,
                text,
            } => {
                let parsed = crate::parse_markdown(&text);
                return messaging::handle_send_text(
                    self,
                    chat,
                    parsed,
                    messaging::TextReply::Direct {
                        topic_id,
                        alert: None,
                    },
                    crate::SendDeliveryMode::Normal,
                    crate::LinkPreview::Automatic,
                );
            }
            ClientCommand::RecoverMessage {
                chat,
                random_id,
                action,
            } => {
                outgoing::recover(self, chat, random_id, action);
            }
            ClientCommand::ForwardMessage {
                source,
                message_id,
                destination,
            } => {
                forwarding::send(self, source, message_id, destination);
            }
            ClientCommand::ForwardMessages {
                source,
                message_ids,
                destination,
            } => {
                forwarding::send_many(self, source, message_ids, destination);
            }
            ClientCommand::ConfirmForwardPayment(id) => forward_payment::confirm(self, id),
            ClientCommand::CancelForwardPayment(id) => forward_payment::cancel(self, id),
            ClientCommand::ForwardBatch(batch) => {
                forwarding::send_batch(self, batch);
            }
            ClientCommand::DiscardEdit { chat, message_id } => {
                interrupted_edits::discard(self, chat, message_id);
            }
            ClientCommand::EditMessage {
                chat,
                message_id,
                text,
                preview,
            } => return messaging::handle_edit_message(self, chat, message_id, text, preview),
            ClientCommand::ReplaceMessageMedia(draft) => {
                transfers::enqueue_replace_message_media(self, *draft);
            }
            ClientCommand::DeleteMessage { chat, message_id } => {
                messaging::handle_delete_messages(
                    self,
                    chat,
                    vec![message_id],
                    crate::HistoryDeleteAudience::Everyone,
                );
            }
            ClientCommand::DeleteMessages { chat, message_ids } => {
                messaging::handle_delete_messages(
                    self,
                    chat,
                    message_ids,
                    crate::HistoryDeleteAudience::Everyone,
                );
            }
            ClientCommand::DeleteMessagesForMe { chat, message_ids } => {
                messaging::handle_delete_messages(
                    self,
                    chat,
                    message_ids,
                    crate::HistoryDeleteAudience::SelfOnly,
                );
            }
            ClientCommand::RefreshFactCheck { chat, message_id } => {
                fact_check::handle_refresh_fact_check(self, chat, message_id);
            }
            ClientCommand::ToggleReaction {
                chat,
                message_id,
                reaction,
            } => reactions::handle_toggle_reaction(self, chat, message_id, reaction),
            ClientCommand::StarReaction(action) => star_reaction::act(self, action),
            ClientCommand::LoadReactionCatalog if self.group_call.conference.is_some() => {
                reactions::load_account_catalog(self)
            }
            ClientCommand::LoadReactionCatalog => reactions::handle_load_catalog(self),
            ClientCommand::SetDefaultReaction(reaction) => {
                reactions::handle_set_default_reaction(self, reaction);
            }
            ClientCommand::LoadMessageReactions {
                chat,
                message_id,
                filter,
                offset,
            } => reactions::handle_load_message_reactions(self, chat, message_id, filter, offset),
            ClientCommand::ClearMessageReactions => reactions::handle_clear_message_reactions(self),
            ClientCommand::SendAttachment {
                options,
                target,
                file_name,
                mime_type,
                bytes,
                caption,
            } => {
                return transfers::handle_send_attachment(
                    self,
                    target,
                    transfers::UploadChoice::Local(options),
                    file_name,
                    mime_type,
                    bytes,
                    caption,
                );
            }
            ClientCommand::SendQuotedAttachment {
                target,
                selection,
                kind,
                delivery,
                file_name,
                mime_type,
                bytes,
            } => {
                transfers::handle_send_attachment(
                    self,
                    target,
                    transfers::UploadChoice::Quoted {
                        selection,
                        kind,
                        delivery,
                    },
                    file_name,
                    mime_type,
                    bytes,
                    String::new(),
                );
            }
            ClientCommand::SendEditedGif { target, request } => {
                return expressions::send_edited_gif(self, target, request);
            }
            ClientCommand::SendEditedMedia { target, request } => {
                return media_editor::handle_send_edited_media(self, target, *request);
            }
            ClientCommand::StartVoiceRecording => voice_recorder::handle_start(self),
            ClientCommand::StopAndSendVoiceRecording { chat } => {
                let target = DraftTarget::active(self, chat);
                voice_recorder::send(self, target, None, crate::SendDeliveryMode::Normal);
            }
            ClientCommand::SendVoiceRecording {
                target,
                reply,
                delivery,
            } => {
                voice_recorder::send(self, target, reply, delivery);
                if self.voice_recorder.phase.is_active() {
                    return DispatchFeedback::KeepDraft;
                }
            }
            ClientCommand::CancelVoiceRecording => voice_recorder::handle_cancel(self),
            ClientCommand::LockVoiceRecording => voice_recorder::handle_lock(self),
            ClientCommand::PauseVoiceRecording => voice_recorder::handle_pause(self),
            ClientCommand::ResumeVoiceRecording => voice_recorder::handle_resume(self),
            ClientCommand::ResetVoiceRecordingTrim => voice_recorder::reset_trim(self),
            ClientCommand::ToggleVoiceRecordingPreview => {
                voice_recorder::handle_toggle_preview(self);
            }
            ClientCommand::SeekVoiceRecordingPreview { fraction } => {
                voice_recorder::handle_seek_preview(self, fraction);
            }
            ClientCommand::SetVoiceRecordingTrim { start, end } => {
                voice_recorder::handle_set_trim(self, start, end);
            }
            ClientCommand::SendRoundVideo { target, video } => {
                voice_recorder::handle_send_round_video(self, target, *video, None);
            }
            ClientCommand::SendQuotedRoundVideo {
                target,
                selection,
                video,
            } => {
                voice_recorder::handle_send_round_video(self, target, *video, Some(selection));
            }
            ClientCommand::VoiceAudioFocus(focus) => messaging::handle_voice_focus(self, focus),
            ClientCommand::ToggleVoicePlayback { chat, message_id } => {
                messaging::handle_voice_playback(self, chat, message_id, None);
            }
            ClientCommand::PlayVoiceAt {
                chat,
                message_id,
                position,
            } => {
                messaging::handle_voice_playback(self, chat, message_id, Some(position));
            }
            ClientCommand::SeekVoicePlayback {
                chat,
                message_id,
                fraction,
            } => messaging::handle_seek_voice_playback(self, chat, message_id, fraction),
            ClientCommand::SetVoicePlaybackSpeed(speed) => {
                messaging::handle_set_voice_playback_speed(self, speed);
            }
            ClientCommand::UpdateMessagePin {
                chat,
                message_id,
                action,
            } => pinned::update_pin(self, chat, message_id, action),
            ClientCommand::RefreshPinnedMessages { chat } => pinned::refresh(self, chat),
            ClientCommand::LoadOlderPinnedMessages { chat } => pinned::load_older(self, chat),
            ClientCommand::UnpinAllMessages { chat } => pinned::unpin_all(self, chat),
            ClientCommand::DismissPinnedBanner { chat } => pinned::dismiss_banner(self, chat),
            ClientCommand::RestorePinnedBanner { chat } => pinned::restore_banner(self, chat),
            ClientCommand::Saved(action) => saved::perform(self, action),
            ClientCommand::SearchMembers { chat, query } => {
                member_directory::search(self, chat, &query, member_directory::Page::First);
            }
            ClientCommand::LoadMentionCandidates { chat, query } => {
                mentions::handle_load_mention_candidates(self, chat, query);
            }
            ClientCommand::MoreMembers { chat, query } => {
                member_directory::search(self, chat, &query, member_directory::Page::Next);
            }
            ClientCommand::CloseMemberSearch(chat) => {
                if self.active_chat == Some(chat) {
                    member_directory::close(self);
                }
            }
            ClientCommand::LoadOlderSearchMatches { chat, query } => {
                chat_tools::load_older_search_matches(self, chat, &query);
            }
            ClientCommand::SearchChatMessages { chat, query } => {
                chat_tools::handle_search_chat_messages(self, chat, query);
            }
            ClientCommand::CancelHistoryJump(chat) => {
                if self.active_chat == Some(chat) {
                    chat_tools::cancel_jump(self);
                }
            }
            ClientCommand::LoadCalendar(window) => calendar::open(self, window),
            ClientCommand::MoreCalendar(window) => calendar::more(self, window),
            ClientCommand::CloseCalendar(source) => calendar::close(self, source),
            ClientCommand::JumpToDate { chat, day } => jump_date::start(self, chat, day),
            ClientCommand::OpenAudioSource { chat, message_id } => {
                social::open_audio_source(self, chat, message_id);
            }
            ClientCommand::OpenQuotedMessage { chat, message_id } => {
                quote_jump::open(self, chat, message_id);
            }
            ClientCommand::JumpToMessage { chat, message_id } => {
                chat_tools::handle_jump_to_message(self, chat, message_id);
            }
            ClientCommand::JumpNextUnreadAlert { chat, kind } => {
                unread_alerts::jump_next(self, chat, kind);
            }
            ClientCommand::ReadAllUnreadAlerts { chat, kind } => {
                unread_alerts::read_all(self, chat, kind);
            }
            ClientCommand::AcknowledgeJump { chat, message_id } => {
                if self.active_chat == Some(chat) && self.jump_target_message_id == Some(message_id)
                {
                    self.jump_target_message_id = None;
                    self.linked_playback = None;
                    self.mark_dirty_slices(DirtySlices::MESSAGES);
                }
            }
            ClientCommand::ChannelBoost(action) => channel_boost::dispatch(self, action),
            ClientCommand::OpenChatInfo(chat) => chat_info::handle_open_chat_info(self, chat),
            ClientCommand::CloseChatInfo => chat_info::handle_close_chat_info(self),
            ClientCommand::SharedMediaThrough { chat, tab, through } => {
                chat_info::through(self, chat, tab, through);
            }
            ClientCommand::LoadOlderSharedMedia { chat, tab } => {
                chat_info::load_older(self, chat, tab);
            }
            ClientCommand::LoadSharedMedia { chat, tab } => {
                chat_info::handle_load_shared_media(self, chat, tab);
            }
            ClientCommand::UpdateUserBlock { chat, action } => {
                blocked::change(self, chat, action);
            }
            ClientCommand::UpdateChannelMembership { chat, action } => {
                chat_info::handle_update_channel_membership(self, chat, action);
            }
            ClientCommand::ClearChatHistory(chat) => {
                history_cleanup::handle_clear_chat_history(self, chat);
            }
            ClientCommand::DeleteChatHistory(request) => {
                history_cleanup::handle_delete_history(self, request);
            }
            ClientCommand::SetChatHistoryTtl { chat, period } => {
                history_cleanup::handle_set_chat_history_ttl(self, chat, period);
            }
            ClientCommand::LoadDefaultHistoryTtl => {
                history_cleanup::handle_load_default_history_ttl(self);
            }
            ClientCommand::SetDefaultHistoryTtl(period) => {
                history_cleanup::handle_set_default_history_ttl(self, period);
            }
            ClientCommand::StartMessageReport { chat, message_ids } => {
                reporting::start_message_report(self, chat, message_ids);
            }
            ClientCommand::Sponsored(key, action) => sponsored::dispatch(self, key, action),
            ClientCommand::SponsoredPlayback(source) => sponsored::video::playback(self, source),
            ClientCommand::StartPeerReport(chat) => reporting::start_peer_report(self, chat),
            ClientCommand::ChooseReportOption { option } => reporting::choose_option(self, option),
            ClientCommand::SubmitMessageReportComment { option, message } => {
                reporting::submit_message_comment(self, option, message);
            }
            ClientCommand::SubmitPeerReport {
                chat,
                reason,
                message,
            } => reporting::submit_peer_report(self, chat, reason, message),
            ClientCommand::ReportPeerSpam(chat) => reporting::report_peer_spam(self, chat),
            ClientCommand::ReportBack => reporting::go_back(self),
            ClientCommand::CloseReport => reporting::close(self),
            ClientCommand::CreateGroup {
                title,
                member_user_ids,
            } => social::handle_create_group(self, title, member_user_ids),
            ClientCommand::CreateChannel { title, about, kind } => {
                social::handle_create_channel(self, title, about, kind);
            }
            ClientCommand::OpenTelegramLink(link) => {
                self.pending_notification = None;
                social::handle_open_telegram_link(self, link);
            }
            ClientCommand::LoadWebsites => websites::load(self),
            ClientCommand::RevokeWebsite(target) => websites::revoke(self, target),
            ClientCommand::LoadBlocked => blocked::load(self, None),
            ClientCommand::LoadMoreBlocked => {
                if let Some(offset) = self.blocked.next {
                    blocked::load(self, Some(offset));
                }
            }
            ClientCommand::LoadActiveSessions => devices::load(self),
            ClientCommand::ChangeDevice { hash, setting } => devices::change(self, hash, setting),
            ClientCommand::TerminateSession(hash) => devices::revoke(self, hash),
            ClientCommand::TerminateOtherSessions => devices::revoke_others(self),
            ClientCommand::AcceptLoginToken(uri) => devices::accept_login_token(self, uri),
            ClientCommand::LoadStickerSets => expressions::handle_load_sticker_sets(self),
            ClientCommand::SelectStickerSet {
                set_id,
                access_hash,
            } => expressions::handle_select_sticker_set(self, set_id, access_hash),
            ClientCommand::LoadSavedGifs => expressions::handle_load_saved_gifs(self),
            ClientCommand::SendExistingDocument {
                chat,
                doc_id,
                access_hash,
                file_reference,
                reply_to_id,
            } => expressions::handle_send_existing_document(
                self,
                chat,
                doc_id,
                access_hash,
                file_reference,
                reply_to_id,
            ),
            ClientCommand::LoadMessageReadBy { chat, message_id } => {
                expressions::handle_load_message_read_by(self, chat, message_id);
            }
            ClientCommand::ClearMessageReadBy => {
                self.message_read_by = None;
                self.mark_dirty_slices(DirtySlices::MESSAGES);
            }
            ClientCommand::TopicAction {
                chat,
                topic_id,
                action,
            } => topic_actions::perform(self, chat, topic_id, action),
            ClientCommand::SelectForumTopic { chat, topic_id } => {
                self.pending_notification = None;
                expressions::handle_select_forum_topic(self, chat, topic_id);
            }
            ClientCommand::RefreshForumTopics(chat) => {
                expressions::fetch_forum_topics(self, chat);
            }
            ClientCommand::PlayQueueTrack {
                stream,
                duration_secs,
            } => downloads::restore::play(self, stream, duration_secs),
            ClientCommand::StreamMedia(stream) => messaging::handle_stream_media(self, &stream),
            ClientCommand::PreviewCachedVideo(stream) => {
                if let Some(media) = downloads::cached_preview(self, &stream) {
                    stream.play_parts(media);
                } else {
                    stream.fail("Video preview unavailable.");
                }
            }
            ClientCommand::LoadMoreForumTopics(chat) => {
                if self.active_chat == Some(chat) || self.share_forum == Some(chat) {
                    let page = if self.forum_topics.contains_key(&chat.stable_key()) {
                        crate::ForumRequest::Continue
                    } else {
                        crate::ForumRequest::Refresh
                    };
                    expressions::request_forum_page(self, chat, page);
                }
            }
            ClientCommand::CreateForumTopic(draft) => {
                forum_manage::handle_create_topic(self, draft);
            }
            ClientCommand::EditForumTopic(draft) => {
                forum_manage::handle_edit_topic(self, draft);
            }
            ClientCommand::PinForumTopic {
                chat,
                topic_id,
                action,
            } => {
                forum_manage::handle_pin_topic(self, chat, topic_id, action);
            }
            ClientCommand::MovePinnedForumTopic {
                chat,
                topic_id,
                direction,
            } => {
                forum_manage::handle_move_pinned_topic(self, chat, topic_id, direction);
            }
            ClientCommand::DeleteForumTopic { chat, topic_id } => {
                forum_manage::handle_delete_topic(self, chat, topic_id);
            }
            ClientCommand::DownloadPhoto {
                chat,
                message_id,
                photo_id,
            } => {
                photo_transfers::request(self, chat, message_id, photo_id);
            }
            ClientCommand::DownloadDocument { chat, message_id } => {
                messaging::handle_download_document(self, chat, message_id);
            }
            ClientCommand::ManageDownloads { files, action } => {
                downloads::manage_batch(self, &files, action);
            }
            ClientCommand::ManageDownload {
                chat,
                message_id,
                document_id,
                action,
            } => {
                downloads::manage(self, chat, message_id, document_id, action, None);
            }
            ClientCommand::PauseDownload { chat, message_id } => {
                downloads::pause(self, chat, message_id);
            }
            ClientCommand::RequestExportMedia { chat, message_id } => {
                messaging::handle_request_export_media(self, chat, message_id);
            }
            ClientCommand::RequestGalleryPhoto(photo, destination) => {
                if self.can_export_photo(&photo)
                    && let Some(request) = media_export::SaveRequest::new(
                        self,
                        photo.original.photo_file_name(photo.message_id),
                    )
                {
                    media_export::queue(
                        self,
                        request,
                        crate::model::ExportContent::Gallery(photo, destination),
                        None,
                    );
                    self.mark_dirty();
                }
            }
            ClientCommand::ClearPendingExport => {
                self.pending_export = None;
                self.mark_dirty();
            }
            ClientCommand::SendTyping(chat) => messaging::handle_send_typing(self, chat),
            ClientCommand::MarkDialogUnread(chat) => dialog_mark::mark(self, chat),
            ClientCommand::MarkDialogRead(chat) => {
                dialog_mark::clear(self, chat);
                if self
                    .dialog_unread_mentions
                    .remove(&chat.stable_key())
                    .is_some()
                {
                    self.mark_dirty_slices(DirtySlices::DIALOGS);
                }
                if self
                    .dialogs
                    .get(&chat.stable_key())
                    .is_some_and(|d| d.unread_count > 0)
                {
                    messaging::handle_mark_read(self, chat, None);
                }
            }
            ClientCommand::PeekChat(Some(chat)) => sync::fetch_peek_history(self, chat),
            ClientCommand::PeekChat(None) => sync::clear_peek(self),
            ClientCommand::MarkRead { chat, max_id } => {
                messaging::handle_mark_read(self, chat, Some(max_id));
            }
            ClientCommand::RetryDraft { target, text } => target.retry(self, &text),
            ClientCommand::ResolveDraft {
                draft,
                current,
                choice,
            } => DraftTarget::resolve(self, &draft, &current, choice),
            ClientCommand::SaveDraft { chat, text } => {
                DraftTarget {
                    chat,
                    topic_id: None,
                }
                .save(self, text);
            }
            ClientCommand::SaveTopicDraft {
                chat,
                topic_id,
                text,
            } => {
                DraftTarget {
                    chat,
                    topic_id: Some(topic_id),
                }
                .save(self, text);
            }
            ClientCommand::SetFolderPin {
                folder_id,
                chat,
                pinned,
            } => {
                folders::set_pin(
                    self,
                    folder_id,
                    chat,
                    if pinned {
                        PinState::Pinned
                    } else {
                        PinState::Unpinned
                    },
                );
            }
            ClientCommand::PinDialog { chat, pinned } => {
                let state = if pinned {
                    PinState::Pinned
                } else {
                    PinState::Unpinned
                };
                dialog_batch::handle_pin_dialog(self, chat, state);
            }
            ClientCommand::MuteDialog { chat, muted } => {
                let state = if muted {
                    MuteState::Muted
                } else {
                    MuteState::Unmuted
                };
                sync::handle_mute_dialog(self, chat, state);
            }
            ClientCommand::ArchiveDialog { chat, archived } => {
                let state = if archived {
                    ArchiveState::Archived
                } else {
                    ArchiveState::Active
                };
                sync::handle_archive_dialog(self, chat, state);
            }
            ClientCommand::StartSecretChat {
                user_id,
                access_hash,
            } => secret::handle_start_secret_chat(self, user_id, access_hash),
            ClientCommand::AcceptSecretChat { chat_id } => {
                secret::handle_accept_secret_chat(self, chat_id);
            }
            ClientCommand::SetSecretTtl {
                chat_id,
                ttl_seconds,
            } => secret::handle_set_secret_ttl(self, chat_id, ttl_seconds),
            ClientCommand::RekeySecretChat { chat_id } => {
                secret::handle_rekey_secret_chat(self, chat_id);
            }
            ClientCommand::DiscardSecretChat { chat_id } => {
                secret::handle_discard_secret_chat(self, chat_id);
            }
            ClientCommand::ReportScreenshot { chat } => {
                if let ChatId::Secret(secret_id) = chat {
                    secret::handle_report_screenshot(self, secret_id);
                }
            }
            ClientCommand::StartCall {
                user_id,
                access_hash,
                peer_name,
                media,
            } => voip::handle_start_call(self, user_id, access_hash, peer_name, media),
            ClientCommand::AcceptCall => voip::handle_accept_call(self),
            ClientCommand::HangupCall => voip::handle_hangup_call(self),
            ClientCommand::ToggleCallMute => voip::handle_toggle_call_mute(self),
            ClientCommand::SetCallMuted { visit, state } => {
                voip::handle_call_mute(self, visit, state)
            }
            ClientCommand::ToggleCallSpeaker => voip::handle_toggle_call_speaker(self),
            ClientCommand::CallOutputChanged => voip::output_changed(self),
            ClientCommand::SetCallAudioRoute(route) => {
                voip::handle_set_call_audio_route(self, route);
            }
            ClientCommand::TriggerCallNetworkHandoff => {
                voip::handle_trigger_network_handoff(self);
            }
            ClientCommand::ToggleCallVideo => voip::handle_toggle_call_video(self),
            ClientCommand::SetCallScreenShare { visit, action } => {
                voip::change_screen(self, visit, action)
            }
            ClientCommand::HandleCallUiEvent(event) => voip::handle_call_ui_event(self, event),
            ClientCommand::LoadCallHistory { filter, page } => {
                call_history::handle_load_call_history(self, filter, page);
            }
            ClientCommand::SubmitCallFeedback {
                rating,
                comment,
                include_debug,
            } => {
                call_history::handle_submit_feedback(self, rating, comment, include_debug);
            }
            ClientCommand::DismissCallFeedback => {
                call_history::handle_dismiss_feedback(self);
            }
            ClientCommand::JoinStoryBroadcast(story) => {
                if self.group_call.watching_story == Some(story) {
                    group_calls::connection::join(
                        self,
                        crate::GroupCallJoinMode::ListenerViewer,
                        None,
                    );
                }
            }
            ClientCommand::OpenGroupCallSheet(_)
            | ClientCommand::CreateGroupCall { .. }
            | ClientCommand::CreateConferenceCall
            | ClientCommand::OpenConferenceCallLink(_)
            | ClientCommand::LoadGroupCall { .. }
            | ClientCommand::JoinGroupCall { .. }
            | ClientCommand::DiscardGroupCall
            | ClientCommand::EditGroupCallParticipant { .. }
            | ClientCommand::ExportGroupCallInvite(_)
            | ClientCommand::UpdateGroupCallSettings(_)
            | ClientCommand::StartScheduledGroupCall
            | ClientCommand::ToggleScheduledGroupCallReminder(_)
                if self.group_call.watching_story.is_some() => {}
            ClientCommand::OpenGroupCallSheet(chat) => group_calls::handle_open_sheet(self, chat),
            ClientCommand::CloseGroupCallSheet => group_calls::handle_close_sheet(self),
            ClientCommand::CreateGroupCall {
                chat,
                title,
                schedule_date,
                kind,
            } => group_calls::handle_create_room(self, chat, title, schedule_date, kind),
            ClientCommand::JoinConferenceChat => conference::join(self, conference::Mode::Text),
            ClientCommand::JoinConferenceAudio => conference::join(self, conference::Mode::Audio),
            ClientCommand::SetRoomMicrophone { visit, enabled } => {
                room_audio::microphone(self, room_audio::Request { visit, enabled })
            }
            ClientCommand::WatchConferenceVideo { visit, source } => {
                room_audio::viewer::change(self, visit, source)
            }
            ClientCommand::UnwatchConferenceVideo { visit, source } => {
                room_audio::viewer::unwatch(self, visit, source)
            }
            ClientCommand::SetConferenceCamera { visit, action } => {
                room_audio::camera::change(self, visit, action)
            }
            ClientCommand::RefreshConference(visit) => conference::refresh(self, visit),
            ClientCommand::SendConferenceText { visit, text } => {
                conference::send(self, visit, text)
            }
            ClientCommand::SendConferenceReaction { visit, reaction } => {
                conference::react(self, visit, reaction)
            }
            ClientCommand::CreateConferenceCall => group_calls::handle_create_conference(self),
            ClientCommand::OpenConferenceCallLink(link) => {
                group_calls::handle_open_conference_link(self, link);
            }
            ClientCommand::LoadGroupCall { chat, call_ref } => {
                group_calls::handle_load_room(self, chat, call_ref);
            }
            ClientCommand::JoinGroupCall { mode, invite_hash } => {
                group_calls::connection::join(self, mode, invite_hash);
            }
            ClientCommand::LeaveGroupCall => group_calls::handle_leave_room(self),
            ClientCommand::DiscardGroupCall => group_calls::handle_discard_room(self),
            ClientCommand::LoadMoreGroupCallParticipants => {
                group_calls::handle_load_more_participants(self);
            }
            ClientCommand::EditGroupCallParticipant { peer, action } => {
                group_calls::handle_edit_participant(self, peer, action);
            }
            ClientCommand::ToggleGroupCallRecord {
                call,
                expected_start,
                action,
            } => {
                group_calls::recording::change(self, call, expected_start, action);
            }
            ClientCommand::ToggleGroupCallScreenShare { visit, action } => {
                room_audio::screen_share::change(self, visit, action);
            }
            ClientCommand::ScreenCaptureEnded { reason } => {
                if !voip::capture_ended(self, reason.as_deref()) {
                    room_audio::screen_share::ended(self, reason);
                }
            }
            ClientCommand::ExportGroupCallInvite(scope) => {
                group_calls::handle_export_invite(self, scope);
            }
            ClientCommand::UpdateGroupCallSettings(action) => {
                group_calls::handle_update_settings(self, action);
            }
            ClientCommand::StartScheduledGroupCall => group_calls::handle_start_scheduled(self),
            ClientCommand::ToggleScheduledGroupCallReminder(action) => {
                group_calls::handle_toggle_scheduled_reminder(self, action);
            }
            ClientCommand::LoadGroupCallStreamChannels => {
                broadcast::refresh(self);
            }
            ClientCommand::WatchBroadcast(call) => broadcast::play(self, call),
            ClientCommand::SetBroadcastIntent { generation, intent } => {
                broadcast::set_intent(self, generation, intent)
            }
            ClientCommand::ToggleBroadcastPublisher { generation, peer } => {
                broadcast::toggle_publisher(self, generation, peer)
            }
            ClientCommand::SelectBroadcastQuality {
                generation,
                quality,
            } => {
                broadcast::select_quality(self, generation, quality);
            }
            ClientCommand::SelectBroadcastSource { generation, source } => {
                broadcast::select_source(self, generation, source);
            }
            ClientCommand::BroadcastPartEnded(id) => broadcast::advance(self, id),
            ClientCommand::RetryBroadcastPart(id) => broadcast::retry(self, id),
            ClientCommand::StopBroadcast(generation) => broadcast::stop(self, generation),
            ClientCommand::SeekGroupCallReplay(ts) => {
                group_calls::handle_seek_replay(self, ts);
            }
            ClientCommand::SendGroupCallComment { call, text } => {
                group_call_stream::handle_send_comment(self, call, text);
            }
            ClientCommand::DeleteGroupCallComments {
                call,
                message_ids,
                moderation,
            } => {
                group_call_stream::handle_delete_comments(self, call, message_ids, moderation);
            }
            ClientCommand::ModerateLiveComment(review) => {
                group_call_stream::moderation::submit(self, review)
            }
            ClientCommand::LoadGroupCallRtmpUrl { target, action } => {
                group_call_stream::rtmp::load(self, target, action)
            }
            ClientCommand::SetGroupCallRtmpKeyVisibility { target, visibility } => {
                group_call_stream::rtmp::visibility(self, target, visibility)
            }
            ClientCommand::UpdateProfile {
                first_name,
                last_name,
                about,
            } => sync::handle_update_profile(self, first_name, last_name, about),
            ClientCommand::ClearChatCache { account, chat } => {
                if self.session.account_key() == Some(account) {
                    self.status_banner = Some(match storage_usage::clear_chat(self, chat) {
                        Ok(true) => "Cached media removed for this chat".into(),
                        Ok(false) => "No completed media to remove".into(),
                        Err(err) => {
                            log::warn!("failed to clear chat media: {err}");
                            "Could not clear all cached media in this chat".into()
                        }
                    });
                    self.mark_dirty_slices(DirtySlices::BANNER);
                }
            }
            ClientCommand::RefreshCachedFiles => downloads::refresh_cached(self),
            ClientCommand::ClearCachedItems(items) => {
                self.status_banner = Some(match storage_usage::clear_items(self, &items) {
                    Ok(0) => "No selected copies are still available to remove".into(),
                    Ok(removed) if removed < items.len() => format!(
                        "Removed {removed} of {} selected copies. The others changed or are in use.",
                        items.len()
                    ),
                    Ok(1) => "Removed one cached copy".into(),
                    Ok(removed) => format!("Removed {removed} cached copies"),
                    Err(error) => {
                        log::warn!("Could not clear selected media: {error}");
                        "Could not remove all selected copies".into()
                    }
                });
                self.mark_dirty_slices(DirtySlices::BANNER);
            }
            ClientCommand::ClearCache => {
                self.status_banner = Some(match downloads::clear(self) {
                    Ok(()) => "Media cache cleared".to_owned(),
                    Err(err) => {
                        log::warn!("failed to clear media cache: {err}");
                        "Could not clear all cached media".to_owned()
                    }
                });
                self.mark_dirty();
            }
            ClientCommand::SetThemeOverride(override_dark) => {
                self.dark_theme_override = override_dark;
                if let Err(err) = save_theme_override(override_dark) {
                    log::warn!("failed to persist theme override: {err}");
                }
                self.mark_dirty();
            }
            ClientCommand::IncomingFileError(message) => {
                self.status_banner = Some(message.into());
                self.mark_dirty_slices(DirtySlices::BANNER);
            }
            ClientCommand::DismissBanner => {
                self.status_banner = None;
                self.mark_dirty();
            }
            ClientCommand::VotePoll {
                chat,
                message_id,
                options,
            } => messaging::handle_vote_poll(self, chat, message_id, options),
            ClientCommand::CreatePoll(draft) => return polls::handle_create_poll(self, *draft),
            ClientCommand::ClosePoll { chat, message_id } => {
                polls::handle_close_poll(self, chat, message_id);
            }
            ClientCommand::AddPollAnswer {
                chat,
                message_id,
                text,
            } => {
                polls::handle_add_poll_answer(self, chat, message_id, text);
            }
            ClientCommand::RefreshPollResults { chat, message_id } => {
                polls::handle_refresh_poll_results(self, chat, message_id);
            }
            ClientCommand::OpenPollVoters {
                chat,
                message_id,
                option,
            } => polls::handle_open_poll_voters(self, chat, message_id, option),
            ClientCommand::LoadMorePollVoters => polls::handle_load_more_poll_voters(self),
            ClientCommand::ClosePollVoters => polls::handle_close_poll_voters(self),
            ClientCommand::SendContact(draft) => location_contact::handle_send_contact(self, draft),
            ClientCommand::SendLocation(draft) => {
                location_contact::handle_send_location(self, draft);
            }
            ClientCommand::SendVenue(draft) => {
                location_contact::handle_send_venue(self, draft);
            }
            ClientCommand::SearchNearbyVenues {
                chat,
                lat,
                lon,
                query,
            } => {
                location_contact::handle_search_nearby_venues(self, chat, lat, lon, query);
            }
            ClientCommand::ClearVenueSearch => {
                location_contact::handle_clear_venue_search(self);
            }
            ClientCommand::UploadDeviceLocation {
                account,
                chat,
                message_id,
                captured_ms,
            } => device_locations::upload(self, account, chat, message_id, captured_ms),
            ClientCommand::UpdateLiveLocation {
                account,
                chat,
                message_id,
                action,
            } => {
                if self.session.account_key() == Some(account) {
                    location_contact::handle_update_live_location(self, chat, message_id, action);
                }
            }
            ClientCommand::DecideSubscription { offer, decision } => {
                invite_payment::decide(self, offer, decision);
            }
            ClientCommand::ConfirmPrivateInviteJoin { hash } => {
                deep_link_preview::handle_confirm_private_invite(self, hash);
            }
            ClientCommand::ConfirmBotStart { target_chat } => {
                deep_link_preview::handle_confirm_bot_start(self, target_chat);
            }
            ClientCommand::ConfirmInstallStickerPack { short_name } => {
                deep_link_preview::handle_confirm_install_sticker_pack(self, short_name);
            }
            ClientCommand::ConfirmJoinFolderInvite { slug } => {
                deep_link_preview::handle_confirm_join_folder_invite(self, slug);
            }
            ClientCommand::OpenBusinessDraft { preview_id } => {
                deep_link_preview::open_business_draft(self, preview_id);
            }
            ClientCommand::ApplyShareIntent { chat } => {
                deep_link_preview::handle_apply_share_intent(self, chat);
            }
            ClientCommand::DecideGift { offer, decision } => gift::decide(self, offer, decision),
            ClientCommand::CloseDeepLinkPreview => deep_link_preview::handle_close(self),
            ClientCommand::Gift(action) => gift_shop::act(self, action),
            ClientCommand::LoadProfileGifts {
                chat,
                collection,
                page,
            } => profile_gifts::load(self, chat, collection, page),
            ClientCommand::RetryGiftCollections(chat) => {
                profile_gifts::retry_collections(self, chat);
            }
            ClientCommand::LoadCommonChats { chat, page } => {
                extended_profile::handle_load_common_chats(self, chat, page);
            }
            ClientCommand::LoadSavedMusic { chat } => {
                extended_profile::handle_load_saved_music(self, chat);
            }
            ClientCommand::UpdateSavedMusic {
                doc_id,
                access_hash,
                file_reference,
                action,
            } => {
                extended_profile::handle_update_saved_music(
                    self,
                    doc_id,
                    access_hash,
                    file_reference,
                    action,
                );
            }
            ClientCommand::SetContactProfilePhoto {
                user_id,
                action,
                file_name,
                bytes,
            } => {
                extended_profile::handle_set_contact_photo(self, user_id, action, file_name, bytes);
            }
            ClientCommand::AcceptSuggestedProfilePhoto {
                chat,
                message_id,
                photo_id,
                access_hash,
                file_reference,
            } => {
                extended_profile::handle_accept_suggested_profile_photo(
                    self,
                    chat,
                    message_id,
                    photo_id,
                    access_hash,
                    file_reference,
                );
            }
            ClientCommand::LoadStarsSubscriptions(page) => stars_history::subscriptions(self, page),
            ClientCommand::ManageSubscription(intent) => {
                subscription_change::dispatch(self, intent);
            }
            ClientCommand::LoadStarsHistory(page) => stars_history::load(self, page),
            ClientCommand::LoadAccountLimits => account_limits::load(self),
            ClientCommand::ChangeBusinessLink { original, change } => {
                business_links::change(self, original, change);
            }
            ClientCommand::QuickReply(action) => quick_replies::dispatch(self, action),
            ClientCommand::ChangeBotChat {
                chat,
                revision,
                action,
            } => {
                bot_chat::change(self, chat, revision, action);
            }
            ClientCommand::FindBusinessBot { username, revision } => {
                business_bots::find(self, &username, revision);
            }
            ClientCommand::ConnectBusinessBot(grant) => {
                business_bots::connect(self, grant);
            }
            ClientCommand::UpdateBusinessBot(grant) => business_bots::update(self, grant),
            ClientCommand::LoadBusinessBots => business_bots::load(self),
            ClientCommand::DisconnectBusinessBot { bot, revision } => {
                business_bots::revoke(self, bot, revision);
            }
            ClientCommand::LoadBusinessLinks => business_links::load(self),
            ClientCommand::CreateBusinessLink { title, message } => {
                business_links::create(self, title, &message);
            }
            ClientCommand::LoadStarsBalance => stars_balance::load(self),
            ClientCommand::LoadBusinessZone(chat) => business_zone::load(self, chat),
            ClientCommand::LoadEmojiStatuses(list) => emoji_status::load(self, list),
            ClientCommand::SetCollectibleStatus {
                id,
                revision,
                until,
            } => {
                extended_profile::set_collectible(self, id, revision, until);
            }
            ClientCommand::LoadSelfExtendedProfile => {
                extended_profile::handle_load_self_extended(self);
            }
            ClientCommand::LoadBusinessTimezones => business_hours::load(self),
            ClientCommand::UpdateBusinessHours { previous, hours } => {
                business_hours::update(self, previous, hours);
            }
            ClientCommand::UpdateBusinessAddress { previous, address } => {
                business_address::update(self, previous, address);
            }
            ClientCommand::UpdateBusinessReply(change) => business_reply::update(self, change),
            ClientCommand::UpdateBirthday(birthday) => {
                extended_profile::handle_update_birthday(self, birthday);
            }
            ClientCommand::UpdatePersonalChannel(channel_id) => {
                extended_profile::handle_update_personal_channel(self, channel_id);
            }
            ClientCommand::UpdateAccountColor {
                target,
                color_id,
                background_emoji_id,
            } => {
                extended_profile::handle_update_color(self, target, color_id, background_emoji_id);
            }
            ClientCommand::UpdateAccountEmojiStatus { document_id, until } => {
                extended_profile::handle_update_emoji_status(self, document_id, until);
            }
            ClientCommand::ReorderPinnedDialogs { folder_id, order } => {
                dialog_batch::handle_reorder_pinned_dialogs(self, folder_id, order);
            }
            ClientCommand::BatchDialogs { action, chats } => {
                dialog_batch::handle_batch_dialogs(self, action, chats);
            }
            ClientCommand::DismissDialogBatchSummary => {
                dialog_batch::handle_dismiss_summary(self);
            }
            ClientCommand::CreateContactByPhone {
                phone,
                first_name,
                last_name,
            } => {
                contacts_manage::handle_create_contact_by_phone(self, phone, first_name, last_name);
            }
            ClientCommand::SaveContact {
                user_id,
                access_hash,
                first_name,
                last_name,
                phone,
                share_phone,
            } => contacts_manage::handle_save_contact(
                self,
                user_id,
                access_hash,
                first_name,
                last_name,
                phone,
                if share_phone {
                    contacts_manage::PhonePrivacyShare::SharePhone
                } else {
                    contacts_manage::PhonePrivacyShare::KeepPrivate
                },
            ),
            ClientCommand::DeleteContact { user_id } => {
                contacts_manage::handle_delete_contact(self, user_id);
            }
            ClientCommand::AddressBook { account, action } => {
                contacts_manage::dispatch(self, account, action);
            }
            ClientCommand::LoadPrivacySettings => privacy::handle_load_all(self),
            ClientCommand::LoadPrivacySetting(kind) => privacy::handle_load_one(self, kind),
            ClientCommand::SetPrivacySetting(update) => privacy::handle_set_privacy(self, update),
            ClientCommand::ManageDiscussion { chat, action } => {
                chat_settings::links::dispatch(self, chat, action);
            }
            ClientCommand::OpenChatSettings(chat) => {
                chat_settings::handle_open_settings(self, chat);
            }
            ClientCommand::CloseChatSettings => chat_settings::handle_close_settings(self),
            ClientCommand::UpdateChatIdentity { chat, title, about } => {
                chat_settings::handle_update_identity(self, chat, title, about);
            }
            ClientCommand::CheckChatUsername { chat, username } => {
                chat_settings::handle_check_username(self, chat, username);
            }
            ClientCommand::UpdateChatUsername { chat, username } => {
                chat_settings::handle_update_username(self, chat, username);
            }
            ClientCommand::SetPreHistoryHidden { chat, hidden } => {
                let visibility = if hidden {
                    chat_settings::PreHistoryVisibility::Hidden
                } else {
                    chat_settings::PreHistoryVisibility::Visible
                };
                chat_settings::handle_set_pre_history_hidden(self, chat, visibility);
            }
            ClientCommand::SetChannelSignatures {
                chat,
                signatures_enabled,
                profiles_enabled,
            } => {
                chat_settings::handle_set_signatures(
                    self,
                    chat,
                    chat_settings::SignatureOptions {
                        signatures_enabled,
                        profiles_enabled,
                    },
                );
            }
            ClientCommand::SetContentProtection { chat, protected } => {
                let protection = if protected {
                    chat_settings::ContentProtection::Protected
                } else {
                    chat_settings::ContentProtection::Allowed
                };
                chat_settings::handle_set_content_protection(self, chat, protection);
            }
            ClientCommand::MigrateGroupToSupergroup { chat } => {
                chat_settings::handle_migrate_chat(self, chat);
            }
            ClientCommand::CreateChecklist(draft) => {
                checklists::handle_create_checklist(self, draft);
            }
            ClientCommand::ToggleChecklistItem {
                chat,
                message_id,
                item_id,
                completed,
            } => {
                let action = if completed {
                    checklists::ChecklistToggleAction::Complete
                } else {
                    checklists::ChecklistToggleAction::Incomplete
                };
                checklists::handle_toggle_item(self, chat, message_id, item_id, action);
            }
            ClientCommand::AppendChecklistItems {
                chat,
                message_id,
                items,
            } => {
                checklists::handle_append_items(self, chat, message_id, items);
            }
            ClientCommand::EditChecklist(draft) => {
                checklists::handle_edit_checklist(self, draft);
            }
            ClientCommand::LoadChatInvites(chat) => {
                invite_links::handle_load_chat_invites(self, chat);
            }
            ClientCommand::LoadMoreInviteLinks { chat, revoked } => {
                let kind = if revoked {
                    invite_links::InviteListKind::Revoked
                } else {
                    invite_links::InviteListKind::Active
                };
                invite_links::handle_load_more_invite_links(self, chat, kind);
            }
            ClientCommand::ReviewInviteRequests { chat, link } => {
                invite_links::handle_review_invite_requests(self, chat, link);
            }
            ClientCommand::SearchJoinRequests { chat, query } => {
                invite_links::handle_search_join_requests(self, chat, query);
            }
            ClientCommand::LoadMoreJoinRequests { chat } => {
                invite_links::handle_load_more_join_requests(self, chat);
            }
            ClientCommand::CloseChatInvites => invite_links::handle_close_chat_invites(self),
            ClientCommand::CreateInviteLink(spec) => {
                invite_links::handle_create_invite_link(self, spec);
            }
            ClientCommand::EditInviteLink(spec) => {
                invite_links::handle_edit_invite_link(self, spec);
            }
            ClientCommand::DeleteRevokedInviteLink { chat, link } => {
                invite_links::handle_delete_revoked_link(self, chat, link);
            }
            ClientCommand::DecideJoinRequest {
                chat,
                user_id,
                decision,
            } => invite_links::handle_decide_join_request(self, chat, user_id, decision),
            ClientCommand::DecideAllJoinRequests {
                review,
                chat,
                link,
                decision,
            } => invite_links::handle_decide_all_join_requests(self, chat, link, decision, review),
            ClientCommand::RefreshTopPeers => top_peers::fetch(self),
            ClientCommand::LoadTopPeerAvatar(chat) => top_peers::load_avatar(self, chat),
            ClientCommand::RemoveTopPeer { chat, category } => {
                top_peers::handle_remove_top_peer(self, chat, category);
            }
            ClientCommand::ClearAllTopPeers => top_peers::handle_clear_all_top_peers(self),
            ClientCommand::SetTopPeersEnabled(enabled) => {
                top_peers::handle_toggle_top_peers(
                    self,
                    if enabled {
                        top_peers::TopPeersToggle::Enabled
                    } else {
                        top_peers::TopPeersToggle::Disabled
                    },
                );
            }
            ClientCommand::SelectSendAs { chat, peer } => {
                send_as::handle_select_send_as(self, chat, peer);
            }
            ClientCommand::RefreshSendAs(chat) => send_as::handle_refresh_send_as(self, chat),
            ClientCommand::TranscribeAudio { chat, message_id } => {
                transcribe_translate::handle_transcribe_audio(self, chat, message_id);
            }
            ClientCommand::RateTranscription {
                chat,
                message_id,
                rating,
            } => {
                transcribe_translate::handle_rate_transcription(self, chat, message_id, rating);
            }
            ClientCommand::DismissTranscription { chat, message_id } => {
                transcribe_translate::handle_dismiss_transcription(self, chat, message_id);
            }
            ClientCommand::TranslateMessage {
                chat,
                message_id,
                to_lang,
            } => {
                transcribe_translate::handle_translate_message(self, chat, message_id, to_lang);
            }
            ClientCommand::DismissMessageTranslation { chat, message_id } => {
                transcribe_translate::handle_dismiss_translation(self, chat, message_id);
            }
            ClientCommand::SetTranslationTargetLanguage(lang) => {
                transcribe_translate::handle_set_target_language(self, lang);
            }
            ClientCommand::UpdateExcludedLanguage { lang, action } => {
                transcribe_translate::handle_update_excluded_language(self, lang, action);
            }
            ClientCommand::SetShowTranslateButton(show) => {
                let visibility = if show {
                    transcribe_translate::TranslateButtonVisibility::Visible
                } else {
                    transcribe_translate::TranslateButtonVisibility::Hidden
                };
                transcribe_translate::handle_set_show_translate_button(self, visibility);
            }
            ClientCommand::TogglePeerTranslations { chat, action } => {
                transcribe_translate::handle_toggle_peer_translations(self, chat, action);
            }
            ClientCommand::SetChatAutoTranslate { chat, mode } => {
                transcribe_translate::handle_set_chat_auto_translate(self, chat, mode);
            }
            ClientCommand::ReviewShareForum(chat) => share_forum::review(self, chat),
            ClientCommand::SendSharedAttachment {
                target,
                file_name,
                mime_type,
                bytes,
            } => {
                return transfers::handle_shared_attachment(
                    self, target, file_name, mime_type, bytes,
                );
            }
            ClientCommand::SendSharedText { target, text } => {
                return messaging::handle_send_text(
                    self,
                    target.chat,
                    crate::RichText {
                        text,
                        entities: Vec::new(),
                    },
                    messaging::TextReply::Direct {
                        topic_id: target.topic_id,
                        alert: None,
                    },
                    crate::SendDeliveryMode::Normal,
                    crate::LinkPreview::Automatic,
                );
            }
            ClientCommand::TranslateChatMessages {
                chat,
                message_ids,
                to_lang,
            } => {
                transcribe_translate::handle_translate_chat_messages(
                    self,
                    chat,
                    message_ids,
                    to_lang,
                );
            }
            ClientCommand::LoadFolderInvites(filter_id) => {
                shared_folders::handle_load_folder_invites(self, filter_id);
            }
            ClientCommand::ExportFolderInvite {
                filter_id,
                title,
                peers,
            } => {
                shared_folders::handle_export_folder_invite(self, filter_id, title, peers);
            }
            ClientCommand::EditFolderInvite {
                filter_id,
                slug,
                title,
                peers,
            } => {
                shared_folders::handle_edit_folder_invite(self, filter_id, slug, title, peers);
            }
            ClientCommand::DeleteFolderInvite { filter_id, slug } => {
                shared_folders::handle_delete_folder_invite(self, filter_id, slug);
            }
            ClientCommand::PreviewFolderInvite(raw) => {
                shared_folders::handle_preview_folder_invite(self, raw);
            }
            ClientCommand::JoinFolderInvite { slug, peers } => {
                shared_folders::handle_join_folder_invite(self, slug, peers);
            }
            ClientCommand::DismissFolderInvitePreview => {
                shared_folders::handle_dismiss_folder_invite_preview(self);
            }
            ClientCommand::CheckFolderUpdates(filter_id) => {
                shared_folders::handle_check_folder_updates(self, filter_id);
            }
            ClientCommand::JoinFolderUpdates { filter_id, peers } => {
                shared_folders::handle_join_folder_updates(self, filter_id, peers);
            }
            ClientCommand::HideFolderUpdates(filter_id) => {
                shared_folders::handle_hide_folder_updates(self, filter_id);
            }
            ClientCommand::LoadLeaveFolderSuggestions(filter_id) => {
                shared_folders::handle_load_leave_folder_suggestions(self, filter_id);
            }
            ClientCommand::LeaveSharedFolder { filter_id, peers } => {
                shared_folders::handle_leave_shared_folder(self, filter_id, peers);
            }
            ClientCommand::LoadAllNotifyCategories => {
                notify_settings::handle_load_all_categories(self);
            }
            ClientCommand::LoadNotifyCategory(category) => {
                notify_settings::handle_load_category(self, category);
            }
            ClientCommand::LoadPeerNotifySettings(chat) => {
                notify_settings::handle_load_peer(self, chat);
            }
            ClientCommand::ClosePeerNotifySettings => {
                notify_settings::handle_close_peer(self);
            }
            ClientCommand::UpdateNotifySettings { target, patch } => {
                notify_settings::handle_update(self, target, patch);
            }
            ClientCommand::LoadNotifyExceptions(category) => {
                notify_settings::handle_load_exceptions(self, category);
            }
            ClientCommand::ResetPeerNotifyException(chat) => {
                notify_settings::handle_reset_peer_exception(self, chat);
            }
            ClientCommand::ResetAllNotifySettings => {
                notify_settings::handle_reset_all(self);
            }
            ClientCommand::LoadReactionsNotifySettings => {
                notify_settings::handle_load_reactions(self);
            }
            ClientCommand::UpdateReactionsNotifySettings(config) => {
                notify_settings::handle_update_reactions(self, config);
            }
            ClientCommand::InstallRingtone(id) => ringtone_files::install(self, id),
            ClientCommand::RingtoneFinished { job, result } => {
                ringtone_files::finished(self, job, result)
            }
            ClientCommand::LoadSavedRingtones => {
                ringtones::limits(self);
                ringtones::handle_load_ringtones(self);
            }
            ClientCommand::UploadRingtone {
                file_name,
                mime_type,
                bytes,
            } => {
                ringtones::handle_upload_ringtone(self, file_name, mime_type, bytes);
            }
            ClientCommand::SaveRingtone {
                id,
                access_hash,
                file_reference,
                action,
            } => {
                ringtones::handle_save_ringtone(self, id, access_hash, file_reference, action);
            }
            ClientCommand::SwitchForNotificationAction { from, link, action } => {
                notifications::switch_for_action(self, from, link, action);
            }
            ClientCommand::HandleNotificationAction { link, action } => {
                notifications::handle_action(self, link, action);
            }
            ClientCommand::OpenInstantView {
                url,
                page_id,
                anchor,
            } => instant_view::handle_open(self, url, page_id, anchor),
            ClientCommand::RetryInstantView { url } => instant_view::handle_retry(self, &url),
            ClientCommand::InstantViewBack => instant_view::handle_back(self),
            ClientCommand::InstantViewJumpAnchor { anchor } => {
                instant_view::handle_jump_anchor(self, anchor);
            }
            ClientCommand::CloseInstantView => instant_view::handle_close(self),
            ClientCommand::RequestPasswordRecovery => {
                two_step::handle_request_login_recovery(self);
            }
            ClientCommand::SubmitPasswordRecoveryCode { code } => {
                two_step::handle_submit_recovery_code(self, code);
            }
            ClientCommand::CancelPasswordRecovery => {
                two_step::handle_cancel_login_recovery(self);
            }
            ClientCommand::LoadTwoStepSettings => {
                two_step::handle_load_settings(self);
            }
            ClientCommand::SaveTwoStepPassword(draft) => {
                two_step::handle_save_password(self, draft);
            }
            ClientCommand::DisableTwoStepPassword { current_password } => {
                two_step::handle_disable_password(self, current_password);
            }
            ClientCommand::UpdateTwoStepRecoveryEmail {
                current_password,
                email,
            } => {
                two_step::handle_update_recovery_email(self, current_password, email);
            }
            ClientCommand::ConfirmTwoStepEmail { code } => {
                two_step::handle_confirm_email(self, code);
            }
            ClientCommand::ResendTwoStepEmail => {
                two_step::handle_resend_email(self);
            }
            ClientCommand::CancelTwoStepEmail => {
                two_step::handle_cancel_email(self);
            }
            ClientCommand::SendChangePhoneCode { phone_number } => {
                account_lifecycle::handle_send_change_phone_code(self, phone_number);
            }
            ClientCommand::ResendChangePhoneCode => {
                account_lifecycle::handle_resend_change_phone_code(self);
            }
            ClientCommand::CancelChangePhoneCode => {
                account_lifecycle::handle_cancel_change_phone_code(self);
            }
            ClientCommand::ConfirmChangePhone { code } => {
                account_lifecycle::handle_confirm_change_phone(self, code);
            }
            ClientCommand::DeleteAccount {
                confirmation_phrase,
                reason,
                password,
            } => {
                account_lifecycle::handle_delete_account(
                    self,
                    confirmation_phrase,
                    reason,
                    password,
                );
            }
            ClientCommand::OpenAdminLog {
                chat,
                query,
                filter,
                admin_ids,
            } => admin_log::handle_open_or_filter(self, chat, query, filter, admin_ids),
            ClientCommand::LoadMoreAdminLog { chat } => admin_log::handle_load_more(self, chat),
            ClientCommand::CloseAdminLog => admin_log::handle_close(self),
            ClientCommand::LoadChannelRevenue(chat, unit) => {
                channel_revenue::load(self, chat, unit);
            }
            ClientCommand::OpenChatStats { chat } => {
                chat_stats::handle_open_chat_stats(self, chat);
            }
            ClientCommand::CloseChatStats => chat_stats::handle_close_chat_stats(self),
            ClientCommand::LoadStatsAsyncGraph { slot, token } => {
                chat_stats::handle_load_async_graph(self, slot, token);
            }
            ClientCommand::OpenMessageStats { chat, message_id } => {
                chat_stats::handle_open_message_stats(self, chat, message_id);
            }
            ClientCommand::LoadMorePublicForwards { chat, message_id } => {
                chat_stats::handle_load_more_public_forwards(self, chat, message_id);
            }
            ClientCommand::CloseMessageStats => chat_stats::handle_close_message_stats(self),
            ClientCommand::OpenSimilarChannels { channel } => {
                community_discovery::handle_open_similar_channels(self, channel);
            }
            ClientCommand::OpenJoinedCommunities => {
                community_discovery::handle_open_joined_communities(self);
            }
            ClientCommand::OpenCommunity { community_id } => {
                community_discovery::handle_open_community(self, community_id);
            }
            ClientCommand::ToggleCommunityMembership { channel_id, action } => {
                community_discovery::handle_toggle_membership(self, channel_id, action);
            }
            ClientCommand::SetCommunityCollapsed {
                community_id,
                state,
            } => {
                community_discovery::handle_set_collapsed(self, community_id, state);
            }
            ClientCommand::CloseCommunityDetail => {
                community_discovery::handle_close_community_detail(self);
            }
            ClientCommand::CloseCommunityDiscovery => {
                community_discovery::handle_close(self);
            }
            ClientCommand::OpenChannelFeed(tab) => {
                channel_feed::handle_open(self, tab);
            }
            ClientCommand::CloseChannelFeed => {
                channel_feed::handle_close(self);
            }
            ClientCommand::SelectChannelFeedTab(tab) => {
                channel_feed::handle_select_tab(self, tab);
            }
            ClientCommand::SetChannelFeedDensity(density) => {
                channel_feed::handle_set_density(self, density);
            }
            ClientCommand::SetFeedPostFeedback {
                chat,
                msg_id,
                feedback,
            } => {
                channel_feed::handle_post_feedback(self, chat, msg_id, feedback);
            }
            ClientCommand::ToggleFeedInterestCategory(category_id) => {
                channel_feed::handle_toggle_interest_category(self, category_id);
            }
            ClientCommand::SetFeedChannelVisibility { chat, visibility } => {
                channel_feed::handle_set_channel_visibility(self, chat, visibility);
            }
            ClientCommand::LoadStoriesTray { hidden, next_page } => {
                let mode = if hidden {
                    stories::TrayFetchMode::Hidden
                } else if next_page {
                    stories::TrayFetchMode::NextPage
                } else {
                    stories::TrayFetchMode::Refresh
                };
                stories::handle_load_tray(self, mode);
            }
            ClientCommand::OpenStoryViewer { peer, story_id } => {
                stories::handle_open_viewer(self, peer, story_id);
            }
            ClientCommand::StepStoryViewer { direction } => {
                stories::handle_step_viewer(self, direction);
            }
            ClientCommand::CloseStoryViewer => stories::handle_close_viewer(self),
            ClientCommand::OpenStoryBroadcast(story) => group_calls::listener::open(self, story),
            ClientCommand::ReactToStory {
                peer,
                story_id,
                emoji,
            } => stories::handle_react_to_story(self, peer, story_id, emoji),
            ClientCommand::ReplyToStory {
                peer,
                story_id,
                text,
            } => stories::handle_reply_to_story(self, peer, story_id, text),
            ClientCommand::SetPeerStoriesMuted { peer, action } => {
                stories::handle_set_peer_muted(self, peer, action);
            }
            ClientCommand::ReportStory {
                peer,
                story_id,
                message,
            } => stories::handle_report_story(self, peer, story_id, message),
            ClientCommand::OpenStoryComposer => stories::handle_open_composer(self),
            ClientCommand::OpenChannelStoryComposer { channel } => {
                stories::handle_open_channel_composer(self, channel);
            }
            ClientCommand::CloseStoryComposer => stories::handle_close_composer(self),
            ClientCommand::OpenRepostStory { peer, story_id } => {
                story_extras::handle_open_repost_story(self, peer, story_id);
            }
            ClientCommand::OpenRepostChannelPost { chat, msg_id } => {
                story_extras::handle_open_repost_channel_post(self, chat, msg_id);
            }
            ClientCommand::OpenLiveStory => story_extras::handle_open_live_story(self),
            ClientCommand::CloseLiveStory => story_extras::handle_close_live_story(self),
            ClientCommand::StartLiveStory(req) => {
                story_extras::handle_start_live_story(self, req);
            }
            ClientCommand::LoadLiveStoryAuthors(target) => {
                story_extras::live::authors::load(self, target)
            }
            ClientCommand::SetLiveStoryAuthor { target, author } => {
                story_extras::live::authors::select(self, target, author)
            }
            ClientCommand::SendLiveStoryComment {
                target,
                author,
                text,
            } => {
                story_extras::live::comment(self, target, author, text);
            }
            ClientCommand::EndLiveStory { target, action } => {
                story_extras::live::end(self, target, action);
            }
            ClientCommand::PublishStory(draft) => stories::handle_publish_story(self, *draft),
            ClientCommand::PublishChannelStory { channel, draft } => {
                stories::handle_publish_channel_story(self, channel, *draft);
            }
            ClientCommand::EditStory(draft) => stories::handle_edit_story(self, *draft),
            ClientCommand::DeleteStory { peer, story_id } => {
                stories::handle_delete_story(self, peer, story_id);
            }
            ClientCommand::ToggleStoryHighlight {
                peer,
                story_id,
                action,
            } => stories::handle_toggle_highlight(self, peer, story_id, action),
            ClientCommand::OpenStoryCollection { kind } => {
                stories::handle_open_collection(self, kind);
            }
            ClientCommand::CloseStoryCollection => stories::handle_close_collection(self),
            ClientCommand::LoadStoryViewers {
                peer,
                story_id,
                page,
            } => stories::handle_load_viewers(self, peer, story_id, page),
            ClientCommand::SetChannelAntiSpam { chat, enabled } => {
                admin_log::handle_set_antispam(self, chat, enabled.into());
            }
            ClientCommand::ReportAntiSpamFalsePositive { chat, msg_id } => {
                admin_log::handle_report_false_positive(self, chat, msg_id);
            }
            ClientCommand::OpenGroupModeration(chat) => {
                group_moderation::handle_open_moderation(self, chat);
            }
            ClientCommand::CloseGroupModeration => group_moderation::handle_close_moderation(self),
            ClientCommand::LoadMoreModerationParticipants { chat, kind } => {
                group_moderation::handle_load_more_participants(self, chat, kind);
            }
            ClientCommand::UpdateDefaultPermissions { chat, restrictions } => {
                group_moderation::handle_update_default_permissions(self, chat, restrictions);
            }
            ClientCommand::SetSlowMode { chat, seconds } => {
                group_moderation::handle_set_slow_mode(self, chat, seconds);
            }
            ClientCommand::EditAdminRole {
                chat,
                user_id,
                rights,
                rank,
            } => {
                group_moderation::handle_edit_admin_role(self, chat, user_id, rights, rank);
            }
            ClientCommand::EditMemberRestriction {
                chat,
                user_id,
                restrictions,
            } => {
                group_moderation::handle_edit_member_restriction(self, chat, user_id, restrictions);
            }
            ClientCommand::EditMemberRank {
                chat,
                user_id,
                rank,
            } => {
                group_moderation::handle_edit_member_rank(self, chat, user_id, rank);
            }
            ClientCommand::TransferGroupOwnership {
                chat,
                user_id,
                password,
                departure,
            } => {
                group_moderation::handle_transfer_ownership(
                    self, chat, user_id, password, departure,
                );
            }
            ClientCommand::CheckAccountUsername(username) => {
                profile_media::handle_check_username(self, username);
            }
            ClientCommand::UpdateAccountUsername(username) => {
                profile_media::handle_update_username(self, username);
            }
            ClientCommand::TogglePublicUsername { username, active } => {
                let state = if active {
                    profile_media::UsernameActiveState::Active
                } else {
                    profile_media::UsernameActiveState::Inactive
                };
                profile_media::handle_toggle_username(self, username, state);
            }
            ClientCommand::ReorderPublicUsernames(order) => {
                profile_media::handle_reorder_usernames(self, order);
            }
            ClientCommand::LoadProfilePhotos { load_more } => {
                let mode = if load_more {
                    profile_media::ProfilePhotosLoadMode::More
                } else {
                    profile_media::ProfilePhotosLoadMode::Initial
                };
                profile_media::handle_load_photos(self, mode);
            }
            ClientCommand::UploadProfileMedia {
                file_name,
                mime_type,
                bytes,
                visibility,
                video_start_ts,
            } => {
                profile_media::handle_upload_media(
                    self,
                    file_name,
                    mime_type,
                    bytes,
                    visibility,
                    video_start_ts,
                );
            }
            ClientCommand::SetActiveProfilePhoto {
                photo_id,
                visibility,
            } => {
                profile_media::handle_set_active_photo(self, photo_id, visibility);
            }
            ClientCommand::DeleteProfilePhotos(photo_ids) => {
                profile_media::handle_delete_photos(self, photo_ids);
            }
            ClientCommand::LoadArchiveSettings => {
                archive_snooze::handle_load_archive_settings(self);
            }
            ClientCommand::UpdateArchiveSettings(patch) => {
                archive_snooze::handle_update_archive_settings(self, patch);
            }
            ClientCommand::SnoozeDialog { chat, duration } => {
                archive_snooze::handle_snooze_dialog(self, chat, duration, None);
            }
            ClientCommand::SearchGroupMembers {
                chat,
                filter,
                query,
            } => {
                member_actions::handle_open_or_search(self, chat, filter, query);
            }
            ClientCommand::LoadMoreGroupMembers { chat } => {
                member_actions::handle_load_more(self, chat);
            }
            ClientCommand::CloseGroupMembers => member_actions::handle_close(self),
            ClientCommand::InviteGroupMembers { chat, user_ids } => {
                member_actions::handle_invite_members(self, chat, user_ids);
            }
            ClientCommand::RemoveGroupMember {
                chat,
                user_id,
                revoke_history,
            } => {
                let mode = if revoke_history {
                    member_actions::RemoveHistoryMode::RevokeHistory
                } else {
                    member_actions::RemoveHistoryMode::KeepHistory
                };
                member_actions::handle_remove_member(self, chat, user_id, mode);
            }
            ClientCommand::StartBot {
                bot_user_id,
                bot_access_hash,
                chat,
                start_param,
            } => bot_interactions::handle_start_bot(
                self,
                bot_user_id,
                bot_access_hash,
                chat,
                start_param,
            ),
            ClientCommand::InvokeInlineCallback {
                chat,
                message_id,
                data,
                is_game,
            } => bot_interactions::handle_invoke_inline_callback(
                self,
                chat,
                message_id,
                data,
                if is_game {
                    bot_interactions::CallbackButtonKind::Game
                } else {
                    bot_interactions::CallbackButtonKind::Data
                },
            ),
            ClientCommand::OpenPaymentReceipt { chat, source } => {
                payment_receipt::open(self, chat, source);
            }
            ClientCommand::CheckGiveaway { chat, source } => {
                giveaway::check(self, chat, source, giveaway::Action::Status)
            }
            ClientCommand::ReviewGiveawayGift { chat, source } => {
                giveaway::check(self, chat, source, giveaway::Action::ReviewGift)
            }
            ClientCommand::ClosePaymentReceipt => payment_receipt::close(self),
            ClientCommand::RefreshContactPolicy(chat) => contact_policy::refresh(self, chat),
            ClientCommand::ConfirmPrivateText { quote, text } => {
                return private_text::submit(self, quote, text);
            }
            ClientCommand::ReviewInvoice { chat, source } => checkout::open(self, chat, source),
            ClientCommand::PaymentGateway { session, action } => {
                checkout::provider::gateway::action(self, session, action)
            }
            ClientCommand::ReviewSavedPayment(session) => checkout::provider::review(self, session),
            ClientCommand::SelectSavedPayment { session, method } => {
                checkout::provider::select(self, session, method)
            }
            ClientCommand::ConfirmSavedPayment { session, password } => {
                checkout::provider::confirm(self, session, password)
            }
            ClientCommand::ReviewStarPayment(session) => {
                checkout::stars::review(self, session);
            }
            ClientCommand::ConfirmStarPayment(session) => {
                checkout::stars::confirm(self, session);
            }
            ClientCommand::AcknowledgeGiveawayPayment { session, order } => {
                checkout::acknowledge_giveaway(self, session, order)
            }
            ClientCommand::CloseCheckout(session) => checkout::close(self, session),
            ClientCommand::CheckOrder { session, details } => {
                checkout::validate(self, session, details);
            }
            ClientCommand::ChooseShipping { session, id } => checkout::select(self, session, id),
            ClientCommand::EditOrder(session) => checkout::edit(self, session),
            ClientCommand::DismissBotCallbackFeedback => {
                bot_interactions::handle_dismiss_callback_feedback(self);
            }
            ClientCommand::DismissReplyKeyboard { chat } => {
                bot_interactions::handle_dismiss_reply_keyboard(self, chat);
            }
            ClientCommand::QueryInlineBot {
                chat,
                bot_username,
                query,
                offset,
            } => bot_interactions::handle_query_inline_bot(self, chat, bot_username, query, offset),
            ClientCommand::SendInlineBotResult {
                chat,
                query_id,
                result_id,
                reply_to_id,
            } => bot_interactions::handle_send_inline_result(
                self,
                chat,
                query_id,
                result_id,
                reply_to_id,
            ),
            ClientCommand::ClearInlineBotQuery => {
                bot_interactions::handle_clear_inline_query(self);
            }
            ClientCommand::RequestBotUrlAuth(target) => {
                bot_extensions::handle_request_url_auth(self, target);
            }
            ClientCommand::AcceptBotUrlAuth(decision) => {
                bot_extensions::handle_accept_url_auth(self, decision);
            }
            ClientCommand::CancelBotUrlAuth => {
                bot_extensions::handle_cancel_url_auth(self);
            }
            ClientCommand::OpenBotRequestedPeerPicker(request) => {
                bot_extensions::handle_open_requested_peer_picker(self, request);
            }
            ClientCommand::SubmitBotRequestedPeers(selected) => {
                bot_extensions::handle_submit_requested_peers(self, selected);
            }
            ClientCommand::CloseBotRequestedPeerPicker => {
                bot_extensions::handle_close_requested_peer_picker(self);
            }
            ClientCommand::OpenBotGame { chat, message_id } => {
                bot_extensions::handle_open_game(self, chat, message_id);
            }
            ClientCommand::RefreshBotGameScores => {
                bot_extensions::handle_refresh_game_scores(self);
            }
            ClientCommand::SubmitBotGameScore(update) => {
                bot_extensions::handle_submit_game_score(self, update);
            }
            ClientCommand::ShareBotGameScore { target_chat } => {
                bot_extensions::handle_share_game_score(self, target_chat);
            }
            ClientCommand::CloseBotGame => {
                bot_extensions::handle_close_game(self);
            }
            ClientCommand::LoadEmojiSuggestionsCatalog { lang_codes } => {
                emoji_suggestions::handle_load_catalog(self, lang_codes);
            }
            ClientCommand::SelectEmojiSuggestionLanguage { lang_code } => {
                emoji_suggestions::handle_select_language(self, lang_code);
            }
            ClientCommand::SearchEmojiAndStickers { query } => {
                emoji_suggestions::handle_search_keyword(self, query);
            }
            ClientCommand::SelectEmojiCategory { kind, title } => {
                emoji_suggestions::handle_select_category(self, kind, title);
            }
            ClientCommand::ClearEmojiSuggestionsFilter => {
                emoji_suggestions::handle_clear_filter(self);
            }
            ClientCommand::LoadAutoDownloadSettings => {
                data_usage::handle_load_settings(self);
            }
            ClientCommand::SetMediaAutoplay(change) => {
                data_usage::set_autoplay(self, change);
            }
            ClientCommand::SetActiveNetwork(network) => {
                data_usage::handle_set_active_network(self, network);
            }
            ClientCommand::SaveAutoDownloadRules { network, rules } => {
                data_usage::handle_save_rules(self, network, rules);
            }
            ClientCommand::ResetDataUsage => {
                data_usage::handle_reset_usage(self);
            }
            ClientCommand::SetCacheRetention(retention) => {
                data_usage::handle_set_cache_retention(self, retention);
            }
            ClientCommand::SetCacheException { scope, retention } => {
                data_usage::handle_exception(self, scope, retention);
            }
            ClientCommand::PruneExpiredCache => {
                data_usage::handle_prune_expired_cache(self);
            }
            ClientCommand::AddProxy(draft) => {
                proxy_diagnostics::handle_add_proxy(self, draft);
            }
            ClientCommand::RemoveProxy(id) => {
                proxy_diagnostics::handle_remove_proxy(self, id);
            }
            ClientCommand::SelectProxy(id) => {
                proxy_diagnostics::handle_select_proxy(self, id);
            }
            ClientCommand::SetUseProxy(action) => {
                proxy_diagnostics::handle_set_use_proxy(self, action);
            }
            ClientCommand::SetProxyNetworkProfile(profile) => {
                proxy_diagnostics::handle_set_network_profile(self, profile);
            }
            ClientCommand::ProbeProxy(id) => {
                proxy_diagnostics::handle_probe_proxy(self, id);
            }
            ClientCommand::RunConnectionDiagnostics => {
                proxy_diagnostics::handle_run_diagnostics(self);
            }
            ClientCommand::RecoverStaleAccess => {
                proxy_diagnostics::handle_recover_stale_access(self);
            }
            ClientCommand::StartAccountDataExport(options) => {
                data_portability::handle_start_export(self, options);
            }
            ClientCommand::CancelAccountDataExport => {
                data_portability::handle_cancel_export(self);
            }
            ClientCommand::FinishArchiveSave(save, result) => {
                data_portability::finish_save(self, save, result);
            }
            ClientCommand::CheckHistoryImport(draft) => {
                data_portability::handle_check_history_import(self, draft);
            }
            ClientCommand::ConfirmHistoryImport => {
                data_portability::handle_confirm_history_import(self);
            }
            ClientCommand::CancelHistoryImport => {
                data_portability::handle_cancel_history_import(self);
            }
            ClientCommand::UpdateWatchCompanionPeers {
                availability,
                peers,
            } => {
                watch_companion::handle_update_peers(self, availability, peers);
            }
            ClientCommand::SetWatchSyncMode(mode) => {
                watch_companion::handle_set_sync_mode(self, mode);
            }
            ClientCommand::SetWatchQuickReplies(replies) => {
                watch_companion::handle_set_quick_replies(self, replies);
            }
            ClientCommand::SyncWatchCompanion => {
                watch_companion::handle_request_sync(self, None);
            }
            ClientCommand::CompleteWatchSync {
                seq,
                delivered_peers,
                error,
            } => {
                watch_companion::handle_sync_completed(self, seq, delivered_peers, error);
            }
            ClientCommand::HandleWatchIncoming { peer, path, data } => {
                watch_companion::handle_incoming(self, peer, path, data);
            }
            ClientCommand::LoadFavedAndRecentStickers => {
                stickers_gifs::handle_load_faved_and_recent_stickers(self);
            }
            ClientCommand::FaveSticker {
                doc_id,
                access_hash,
                file_reference,
                action,
            } => {
                stickers_gifs::handle_fave_sticker(
                    self,
                    doc_id,
                    access_hash,
                    file_reference,
                    action,
                );
            }
            ClientCommand::ClearRecentStickers => {
                stickers_gifs::handle_clear_recent_stickers(self);
            }
            ClientCommand::LoadFeaturedStickers => {
                stickers_gifs::handle_load_featured_stickers(self);
            }
            ClientCommand::SearchStickerSets(query) => {
                stickers_gifs::handle_search_sticker_sets(self, query);
            }
            ClientCommand::InstallStickerSet {
                set_id,
                access_hash,
                short_name,
            } => {
                stickers_gifs::handle_install_sticker_set(self, set_id, access_hash, short_name);
            }
            ClientCommand::UninstallStickerSet {
                set_id,
                access_hash,
            } => {
                stickers_gifs::handle_uninstall_sticker_set(self, set_id, access_hash);
            }
            ClientCommand::MoveStickerSet { set_id, direction } => {
                stickers_gifs::handle_move_sticker_set(self, set_id, direction);
            }
            ClientCommand::CreateStickerPack(draft) => {
                if !self.app_lock.admits_content() {
                    return DispatchFeedback::KeepDraft;
                }
                stickers_gifs::handle_create_sticker_pack(self, draft);
            }
            ClientCommand::SaveGif {
                doc_id,
                access_hash,
                file_reference,
                action,
            } => {
                stickers_gifs::handle_save_gif(self, doc_id, access_hash, file_reference, action);
            }
            ClientCommand::SearchGifs {
                chat,
                query,
                offset,
            } => {
                stickers_gifs::handle_search_gifs(self, chat, query, offset);
            }
            ClientCommand::SendInlineGif {
                chat,
                query_id,
                result_id,
                reply_to_id,
            } => {
                stickers_gifs::handle_send_inline_gif(self, chat, query_id, result_id, reply_to_id);
            }
            ClientCommand::SendEphemeralMedia(send) => {
                ephemeral_media::handle_send_media(self, send);
            }
            ClientCommand::StopAndSendEphemeralVoiceRecording { chat, mode } => {
                ephemeral_media::handle_stop_and_send_voice(self, chat, mode);
            }
            ClientCommand::OpenEphemeralMedia { chat, message_id } => {
                ephemeral_media::handle_open(self, chat, message_id);
            }
            ClientCommand::CloseEphemeralMedia => {
                ephemeral_media::handle_close(self);
            }
            ClientCommand::FinishEphemeralPlayback { chat, message_id } => {
                ephemeral_media::handle_finish_playback(self, chat, message_id);
            }
            ClientCommand::UpdateEphemeralPlaybackProgress {
                chat,
                message_id,
                progress,
            } => {
                ephemeral_media::handle_update_playback_progress(self, chat, message_id, progress);
            }
            ClientCommand::LoadMessageEffects => {
                effects_dice_emoji::handle_load_effects(self);
            }
            ClientCommand::LoadInvoicePhoto { chat, source } => {
                invoice_photos::request(self, chat, source);
            }
            ClientCommand::LoadEffectPreview(id) => effect_previews::request(self, id),
            ClientCommand::LoadEffectAnimation(id) => effect_playback::request(self, id),
            ClientCommand::FinishMessageEffect(id) => effect_playback::finish(self, id),
            ClientCommand::SelectMessageEffect(effect_id) => {
                effects_dice_emoji::handle_select_effect(self, effect_id);
            }
            ClientCommand::ReplayMessageEffect {
                chat,
                message_id,
                effect_id,
            } => {
                effects_dice_emoji::handle_replay_effect(
                    self,
                    chat,
                    message_id,
                    effect_id,
                    unix_time_ms(),
                );
            }
            ClientCommand::SendDice {
                chat,
                emoticon,
                reply_to_id,
            } => {
                effects_dice_emoji::handle_send_dice(self, chat, emoticon, reply_to_id);
            }
            ClientCommand::LoadInlineEmoji { chat, documents } => {
                if !chat.is_secret() {
                    reactions::request_missing_custom_emojis(self, documents);
                }
            }
            ClientCommand::LoadCustomEmojiPacks => {
                effects_dice_emoji::handle_load_custom_emoji_packs(self);
            }
            ClientCommand::SearchCustomEmojiPacks { query } => {
                effects_dice_emoji::handle_search_custom_emoji_packs(self, query);
            }
            ClientCommand::SearchCustomEmojiByEmoticon { emoticon } => {
                effects_dice_emoji::handle_search_custom_emoji_by_emoticon(self, emoticon);
            }
            ClientCommand::InstallCustomEmojiPack {
                set_id,
                access_hash,
                short_name,
            } => {
                effects_dice_emoji::handle_install_custom_emoji_pack(
                    self,
                    set_id,
                    access_hash,
                    short_name,
                );
            }
            ClientCommand::UninstallCustomEmojiPack {
                set_id,
                access_hash,
            } => {
                effects_dice_emoji::handle_uninstall_custom_emoji_pack(self, set_id, access_hash);
            }
            ClientCommand::UpdateAppearancePrefs(update) => {
                appearance_prefs::update_prefs(self, update);
            }
            ClientCommand::LoadWallpapersCatalog => {
                appearance_prefs::load_wallpapers_catalog(self);
            }
            ClientCommand::SetChatWallpaper { chat, action } => {
                appearance_prefs::set_chat_wallpaper(self, chat, action);
            }
            ClientCommand::SetChatThemeEmoticon { chat, emoticon } => {
                appearance_prefs::set_chat_theme(self, chat, emoticon);
            }
            ClientCommand::LoadLanguages => {
                localization::load_languages(self);
            }
            ClientCommand::SelectLanguage { lang_code } => {
                localization::select_language(self, lang_code);
            }
            ClientCommand::RefreshLangPack => {
                localization::refresh_lang_pack(self);
            }
            ClientCommand::SetClockFormat(format) => {
                localization::set_clock_format(self, format);
            }
            ClientCommand::LoadAttachMenuBots => {
                mini_apps::load_attach_menu_bots(self);
            }
            ClientCommand::ToggleAttachMenuBot { bot_id, action } => {
                mini_apps::toggle_attach_menu_bot(self, bot_id, action);
            }
            ClientCommand::CheckAgePolicy => age_check::start(self),
            ClientCommand::RevealRestricted { chat, message_id } => {
                age_check::content(self, chat, message_id)
            }
            ClientCommand::AcceptAgeCheck => age_check::accept(self),
            ClientCommand::CancelAgeCheck => age_check::cancel(self),
            ClientCommand::AgeCheckEvent(bot) => age_check::event(self, bot),
            ClientCommand::PromptMiniAppLaunch(request) => {
                mini_apps::prompt_launch(self, request);
            }
            ClientCommand::ConfirmMiniAppLaunch(consent) => {
                mini_apps::confirm_launch(self, consent);
            }
            ClientCommand::CancelMiniAppPrompt => {
                mini_apps::cancel_prompt(self);
            }
            ClientCommand::RequestCloseMiniApp => {
                mini_apps::request_close(self);
            }
            ClientCommand::ConfirmCloseMiniApp => {
                mini_apps::confirm_close(self);
            }
            ClientCommand::CancelCloseMiniApp => {
                mini_apps::cancel_close(self);
            }
            ClientCommand::SetMiniAppCloseGuard(guard) => {
                mini_apps::set_close_guard(self, guard);
            }
            ClientCommand::ProlongMiniAppSession => {
                mini_apps::prolong_session(self);
            }
            ClientCommand::MinimizeMiniApp => {
                mini_apps::minimize_active(self);
            }
            ClientCommand::RestoreMiniApp { index } => {
                mini_apps::restore_minimized(self, index);
            }
            ClientCommand::DismissMinimizedMiniApp { index } => {
                mini_apps::dismiss_minimized(self, index);
            }
            ClientCommand::LoadPasskeys => {
                passkeys::load_passkeys(self);
            }
            ClientCommand::InitPasskeyRegistration => {
                passkeys::init_registration(self);
            }
            ClientCommand::RegisterPasskey(credential) => {
                passkeys::register_passkey(self, credential);
            }
            ClientCommand::CancelPasskeyRegistration => {
                passkeys::cancel_registration(self);
            }
            ClientCommand::DeletePasskey { id } => {
                passkeys::delete_passkey(self, id);
            }
            ClientCommand::InitPasskeyLogin => {
                passkeys::init_login(self);
            }
            ClientCommand::FinishPasskeyLogin(assertion) => {
                passkeys::finish_login(self, assertion);
            }
            ClientCommand::CancelPasskeyLogin => {
                passkeys::cancel_login(self);
            }
            ClientCommand::OpenPassport => {
                passport::handle_open(self);
            }
            ClientCommand::ClosePassport => {
                passport::handle_close(self);
            }
            ClientCommand::UnlockPassport { password } => {
                passport::handle_unlock(self, password);
            }
            ClientCommand::SavePassportValue { kind, fields } => {
                passport::handle_save_value(self, kind, *fields);
            }
            ClientCommand::DeletePassportValue { kind } => {
                passport::handle_delete_value(self, kind);
            }
            ClientCommand::OpenPassportAuthRequest(request) => {
                passport::handle_open_auth_request(self, *request);
            }
            ClientCommand::AcceptPassportAuthorization => {
                passport::handle_accept_authorization(self);
            }
            ClientCommand::DismissPassportAuthForm => {
                passport::handle_dismiss_auth_form(self);
            }
            ClientCommand::OpenRichDocument { chat, message_id } => {
                rich_documents::open_reader(self, chat, message_id);
            }
            ClientCommand::CloseRichDocument => {
                rich_documents::close_reader(self);
            }
            ClientCommand::OpenRichComposer {
                chat,
                edit_message_id,
            } => {
                rich_documents::open_composer(self, chat, edit_message_id);
            }
            ClientCommand::CloseRichComposer => {
                rich_documents::close_composer(self);
            }
            ClientCommand::SendRichDocument(draft) => {
                rich_documents::send_rich_document(self, draft);
            }
            ClientCommand::EditRichDocument {
                chat,
                message_id,
                draft,
            } => {
                rich_documents::edit_rich_document(self, chat, message_id, draft);
            }
            ClientCommand::OpenAlbumComposer { chat } => {
                album_composer::open_composer(self, DraftTarget::active(self, chat), None);
            }
            ClientCommand::ComposeAlbum { target, reply } => {
                album_composer::open_composer(self, target, reply);
            }
            ClientCommand::ClearAlbumReply { chat, reply } => {
                album_composer::clear_reply(self, chat, &reply);
            }
            ClientCommand::CloseAlbumComposer => {
                album_composer::close_composer(self, album_composer::Close::Discard);
            }
            ClientCommand::KeepAlbumForLater => {
                album_composer::close_composer(self, album_composer::Close::Keep);
            }
            ClientCommand::AddAlbumItem {
                chat,
                file_name,
                mime_type,
                bytes,
                caption,
                spoiler,
            } => {
                album_composer::add_item(
                    self,
                    chat,
                    file_name,
                    mime_type,
                    bytes,
                    caption,
                    album_composer::Presentation::Media(spoiler),
                );
            }
            ClientCommand::AddAlbumFile {
                chat,
                file_name,
                mime_type,
                bytes,
                caption,
            } => {
                album_composer::add_item(
                    self,
                    chat,
                    file_name,
                    mime_type,
                    bytes,
                    caption,
                    album_composer::Presentation::File,
                );
            }
            ClientCommand::MoveAlbumItem { item_id, direction } => {
                album_composer::move_item(self, item_id, direction);
            }
            ClientCommand::RemoveAlbumItem { item_id } => {
                album_composer::remove_item(self, item_id);
            }
            ClientCommand::UpdateAlbumItemCaption { item_id, caption } => {
                album_composer::update_item_caption(self, item_id, caption);
            }
            ClientCommand::SetAlbumItemSpoiler { item_id, spoiler } => {
                album_composer::set_item_spoiler(self, item_id, spoiler);
            }
            ClientCommand::SetAlbumCaptionPosition(position) => {
                album_composer::set_caption_position(self, position);
            }
            ClientCommand::SetAlbumSendSilence(silence) => {
                album_composer::set_silence(self, silence);
            }
            ClientCommand::SetAlbumSchedule { chat, date } => {
                album_composer::set_schedule(self, chat, date);
            }
            ClientCommand::SetAlbumEffect { chat, effect_id } => {
                album_composer::set_effect(self, chat, effect_id);
            }
            ClientCommand::ConfirmAlbumPayment(id) => album_composer::confirm(self, id),
            ClientCommand::CancelAlbumPayment(id) => album_composer::cancel(self, id),
            ClientCommand::SendAlbum => {
                album_composer::send_album(self);
            }
            ClientCommand::OpenChannelDirectInbox { channel } => {
                channel_direct_messages::open_inbox(self, channel);
            }
            ClientCommand::CloseChannelDirectInbox => {
                channel_direct_messages::close_inbox(self);
            }
            ClientCommand::SetChannelInboxPermission {
                channel,
                permission,
            } => {
                channel_direct_messages::set_inbox_permission(self, channel, permission);
            }
            ClientCommand::OpenChannelDirectThread { peer } => {
                channel_direct_messages::open_thread(self, peer);
            }
            ClientCommand::SendChannelDirectMessage { peer, text, kind } => {
                channel_direct_messages::send_direct_message(self, peer, text, kind, None);
            }
            ClientCommand::RefreshChannelMessagePrice => channel_direct_messages::check_price(self),
            ClientCommand::ConfirmChannelMessage { quote, text } => {
                channel_direct_messages::send_direct_message(
                    self,
                    quote.sender,
                    text,
                    crate::ChannelDirectMessageKind::DirectMessage,
                    Some(quote),
                );
            }
            ClientCommand::ReviewSuggestedPost { msg_id, decision } => {
                channel_direct_messages::review_suggested_post(self, msg_id, decision);
            }
            ClientCommand::OpenGroupEphemeralPanel { chat } => {
                group_ephemeral::open_panel(self, chat);
            }
            ClientCommand::CloseGroupEphemeralPanel => {
                group_ephemeral::close_panel(self);
            }
            ClientCommand::SendEphemeralPost(draft) => {
                group_ephemeral::send_post(self, draft);
            }
            ClientCommand::EditEphemeralPost { msg_id, draft } => {
                group_ephemeral::edit_post(self, msg_id, draft);
            }
            ClientCommand::DeleteWelcomeMessage { chat, msg_id } => {
                group_ephemeral::delete_welcome_message(self, chat, msg_id);
            }
            ClientCommand::DeleteAllWelcomeMessages { chat } => {
                group_ephemeral::delete_all_welcome_messages(self, chat);
            }
            ClientCommand::DeleteTemporaryEphemeralPost {
                chat,
                msg_id,
                receiver_user_id,
            } => {
                group_ephemeral::delete_temporary_post(self, chat, msg_id, receiver_user_id);
            }
            ClientCommand::InvokeEphemeralCallback { chat, msg_id, data } => {
                group_ephemeral::invoke_callback(self, chat, msg_id, data);
            }
            ClientCommand::SetMiniAppDevicePermission {
                bot_id,
                feature,
                decision,
            } => {
                mini_apps::set_device_permission(self, bot_id, feature, decision);
            }
            ClientCommand::OpenBotManagement => {
                bot_management::handle_open_bot_management(self);
            }
            ClientCommand::CloseBotManagement => {
                bot_management::handle_close_bot_management(self);
            }
            ClientCommand::LoadManagedBots => {
                bot_management::handle_load_managed_bots(self);
            }
            ClientCommand::CreateDelegatedBot(req) => {
                bot_management::handle_create_delegated_bot(self, req);
            }
            ClientCommand::UpdateBotProfile(req) => {
                bot_management::handle_update_bot_profile(self, req);
            }
            ClientCommand::UpdateBotPermissions(req) => {
                bot_management::handle_update_bot_permissions(self, req);
            }
            ClientCommand::ManageBotToken { bot_id, action } => {
                bot_management::handle_manage_bot_token(self, bot_id, action);
            }
            ClientCommand::HideBotToken { bot_id } => {
                bot_management::handle_hide_bot_token(self, bot_id);
            }
            ClientCommand::AssignGuardBot(req) => {
                bot_management::handle_assign_guard_bot(self, req);
            }
            ClientCommand::OpenAiTextEditor { text } => {
                ai_assist::handle_open_ai_editor(self, text);
            }
            ClientCommand::CloseAiTextEditor => {
                ai_assist::handle_close_ai_editor(self);
            }
            ClientCommand::RunAiTextEdit(req) => {
                ai_assist::handle_run_ai_edit(self, req);
            }
            ClientCommand::CancelAiTextEdit => {
                ai_assist::handle_cancel_ai_edit(self);
            }
            ClientCommand::OpenTextSummary {
                target,
                original_text,
            } => {
                ai_assist::handle_open_summary(self, target, original_text);
            }
            ClientCommand::CloseTextSummary => {
                ai_assist::handle_close_summary(self);
            }
            ClientCommand::RunTextSummary { to_lang, tone } => {
                ai_assist::handle_run_summary(self, to_lang, tone);
            }
            ClientCommand::SetSummaryViewMode(mode) => {
                ai_assist::handle_set_summary_view(self, mode);
            }
        }
        DispatchFeedback::Handled
    }

    /// Advances ready work without blocking. Use [`Self::next_wake`] between steps.
    pub fn tick(&mut self) {
        let now_ms = unix_time_ms();

        if self.push.take_change() {
            push::token_changed(self);
        }
        if self.incoming_push_flag.swap(false, Ordering::AcqRel)
            && matches!(self.auth_stage, AuthStage::Authorized)
            && self.link.is_ready()
        {
            self.send_rpc_tracked(&functions::updates::GetState, PendingRpc::GetState);
        }

        let events = self.link.tick(now_ms);
        for event in events {
            self.handle_dc_event(event, now_ms);
        }
        transfers::tick_media_links(self, now_ms);
        proxy_diagnostics::tick_probe(self, now_ms);
        data_portability::tick_export(self);

        if self.link.is_ready() {
            transfers::pump_media_transfers(self);
        }

        transfers::drain_completed_downloads(self, now_ms);
        downloads::tick(self);
        transfers::drain_ready_uploads(self);
        data_usage::deferred_saves::tick(self, now_ms);
        ephemeral_media::tick_expiry(self, now_ms);
        if let Err(error) = self.consumed_ephemeral.flush() {
            log::warn!("Could not save one-time media receipts: {error}");
            self.status_banner = Some("Could not save one-time media expiry on this device".into());
            self.mark_dirty_slices(DirtySlices::BANNER);
        }
        effects_dice_emoji::tick_bursts(self, now_ms);

        if self.voice_player.pump(&mut self.audio) {
            if self.voice_player.is_preview() {
                self.mark_dirty_slices(DirtySlices::RECORDING);
            } else {
                let dirty = if self.discussion.is_some() {
                    DirtySlices::MESSAGES.union(DirtySlices::DISCUSSION)
                } else {
                    DirtySlices::MESSAGES
                };
                self.mark_dirty_slices(dirty);
            }
        }
        group_call_stream::rtmp::discard_stale(self);
        voice_recorder::tick(self);

        voip::tick_active_call(self, now_ms);

        if self.next_expiry(now_ms).is_some_and(|at| at <= now_ms)
            || !self.secret_expiry_ms.is_empty()
        {
            secret::tick_secret_ttl(self, now_ms);
            messaging::prune_typing(self, now_ms);
            mutes::tick_expired(self, (now_ms / 1000) as i32);
            slow_mode::expire(self, now_ms);
            stories::tray::expire(self, now_ms);
            group_call_stream::policy::expire(self, now_ms);
            if self.group_ephemeral.prune_expired((now_ms / 1000) as i64) {
                self.mark_dirty_slices(DirtySlices::MESSAGES);
            }
        }

        if self
            .pending_export
            .as_ref()
            .is_some_and(|export| !self.can_export(export))
        {
            if let Some(save) = self
                .pending_export
                .take()
                .and_then(|export| export.archive_save())
            {
                data_portability::finish_save(self, save, ArchiveOutcome::Blocked);
            }
            self.mark_dirty_slices(DirtySlices::EXPORT);
        }
        composer_card::discard_inactive(self);
        self.refresh_snapshot();
    }

    fn refresh_snapshot(&mut self) {
        if !self.dirty_rebuild.is_empty() {
            let mask = self.dirty_rebuild;
            self.dirty_rebuild = DirtySlices::NONE;
            self.rebuild_dirty_slices(mask);
        }
    }

    /// Returns a cloned immutable snapshot of the current UI state.
    #[must_use]
    pub fn snapshot(&self) -> AppSnapshot {
        self.cached_snapshot.clone()
    }

    /// Returns a conflicting remote copy for the active composer after pending writes settle.
    #[must_use]
    pub fn draft_conflict(&self) -> Option<Arc<DraftConflict>> {
        self.retryable_draft()?.conflict(self).cloned()
    }

    /// Returns the active draft that still needs a server write and has none in flight.
    #[must_use]
    pub fn retryable_draft(&self) -> Option<DraftTarget> {
        self.active_chat
            .map(|chat| DraftTarget::active(self, chat))
            .filter(|target| target.needs_sync(self))
    }

    /// Borrows the current cached snapshot without cloning untouched slices.
    #[must_use]
    pub const fn snapshot_ref(&self) -> &AppSnapshot {
        &self.cached_snapshot
    }

    /// Returns `true` and clears the dirty mask if the snapshot changed since the last call.
    pub const fn take_dirty(&mut self) -> bool {
        !self.take_dirty_slices().is_empty()
    }

    /// Returns which snapshot domains changed since the last call and clears the mask.
    pub const fn take_dirty_slices(&mut self) -> DirtySlices {
        let mask = self.dirty_publish;
        self.dirty_publish = DirtySlices::NONE;
        mask
    }

    fn handle_dc_event(&mut self, event: DcEvent, now_ms: u64) {
        match event {
            DcEvent::Ready {
                dc_id,
                auth_key,
                server_salt,
                time_offset_secs,
            } => {
                self.session.home_dc = dc_id;
                self.session.auth_key = Some(auth_key);
                self.session.server_salt = server_salt;
                self.session.time_offset_secs = time_offset_secs;
                accounts::persist_active_session(self);
                self.media.reset_downloads_for_dc(dc_id.bare_id());
                self.media.reset_cdn_home_requests();
                self.media.reset_uploads();
                self.config_rpc_in_flight = false;
                self.config_loaded = false;
                self.config_failed = false;
                transfers::request_config_if_needed(self);
                proxy_diagnostics::note_ready(self);
                if matches!(self.auth_stage, AuthStage::Authorized) {
                    self.pending_auth_retry = None;
                    self.connection = ConnectionStatus::Syncing;
                    sync::request_initial_sync(self);
                } else {
                    self.connection = ConnectionStatus::Connected;
                    auth::on_ready_auth(self);
                }
                self.mark_dirty();
            }
            DcEvent::RpcResult { req_msg_id, body } => {
                if let Some(pending) = self.pending_rpcs.remove(&req_msg_id) {
                    self.handle_rpc_result(req_msg_id, pending, &body, now_ms);
                }
            }
            DcEvent::RpcError { req_msg_id, error } => {
                if let Some(pending) = self.pending_rpcs.remove(&req_msg_id) {
                    self.handle_rpc_error(req_msg_id, pending, error);
                }
            }
            DcEvent::Update(bytes) => sync::handle_updates_bytes(self, &bytes, now_ms),
            DcEvent::AuthKeyInvalid { .. } => {
                proxy_diagnostics::note_stale_access(self, "AUTH_KEY_INVALID".to_owned());
                auth::clear_local_auth_state(self);
                self.status_banner = Some("Session expired; please sign in again".to_owned());
                self.mark_dirty();
            }
            DcEvent::Disconnected { reason, .. } => {
                proxy_diagnostics::note_disconnect(self, &reason);
                self.connection = ConnectionStatus::Error(reason);
                inactivity::disconnected(self);
                auth::disconnected(self);
                devices::disconnected(self);
                websites::failed(self);
                discussion::disconnected(self);
                scheduled::disconnected(self);
                outgoing::disconnected(self);
                forwarding::clear_batches(self);
                chat_tools::disconnect_searches(self);
                history_cleanup::on_disconnect(self);
                expressions::disconnect_forums(self);
                folders::on_disconnect(self);
                dialog_mark::disconnected(self);
                dialog_batch::on_disconnect(self);
                blocked::disconnected(self);
                reporting::disconnect(self);
                polls::on_disconnect(self);
                shared_folders::on_disconnect(self);
                fact_check::on_disconnect(self);
                forum_manage::on_disconnect(self);
                deep_link_preview::on_disconnect(self);
                extended_profile::on_disconnect(self);
                device_locations::suspend(self);
                contacts_manage::on_disconnect(self);
                privacy::on_disconnect(self);
                chat_settings::on_disconnect(self);
                invite_links::on_disconnect(self);
                top_peers::on_disconnect(self);
                send_as::on_disconnect(self);
                transcribe_translate::on_disconnect(self);
                notify_settings::on_disconnect(self);
                call_history::on_disconnect(self);
                group_calls::on_disconnect(self);
                composer_card::disconnected(self);
                instant_view::on_disconnect(self);
                two_step::on_disconnect(self);
                admin_log::on_disconnect(self);
                group_moderation::on_disconnect(self);
                profile_media::on_disconnect(self);
                archive_snooze::on_disconnect(self);
                member_actions::on_disconnect(self);
                reactions::on_disconnect(self);
                star_reaction::disconnect(self);
                paid_album::cancel(self);
                paid_recovery::disconnect(self);
                contact_policy::disconnect(self);
                bot_interactions::on_disconnect(self);
                bot_extensions::on_disconnect(self);
                emoji_suggestions::on_disconnect(self);
                data_usage::on_disconnect(self);
                proxy_diagnostics::on_disconnect(self);
                data_portability::on_disconnect(self);
                stickers_gifs::on_disconnect(self);
                chat_stats::on_disconnect(self);
                community_discovery::on_disconnect(self);
                account_lifecycle::on_disconnect(self);
                stories::on_disconnect(self);
                appearance_prefs::clear_on_disconnect(self);
                localization::clear_on_disconnect(self);
                mini_apps::clear_on_disconnect(self);
                bot_management::clear_on_disconnect(self);
                ai_assist::clear_on_disconnect(self);
                downloads::restore::disconnected(self);
                passkeys::on_disconnect(self);
                rich_documents::on_disconnect(self);
                album_composer::on_disconnect(self);
                channel_boost::on_disconnect(self);
                channel_direct_messages::on_disconnect(self);
                group_ephemeral::on_disconnect(self);
                location_contact::on_disconnect(self);
                invoice_photos::cancel_all(self);
                conference::disconnected(self);
                self.pending_rpcs.clear();
                self.push.disconnected();
                self.history_loading = None;
                self.peek_loading = false;
                self.dialogs_loading = false;
                for entry in self.media_links.values_mut() {
                    if entry.auth == transfers::MediaDcAuth::Exporting {
                        entry.auth = transfers::MediaDcAuth::NeedsExport;
                    }
                }
                self.config_rpc_in_flight = false;
                self.media
                    .reset_downloads_for_dc(self.session.home_dc.bare_id());
                self.media.reset_cdn_home_requests();
                self.media.reset_uploads();
                self.mark_dirty();
            }
        }
    }

    fn handle_rpc_result(
        &mut self,
        req_msg_id: i64,
        pending: PendingRpc,
        body: &[u8],
        now_ms: u64,
    ) {
        match pending {
            PendingRpc::ForwardMessage(delivery) => {
                forwarding::on_result(self, delivery, body, now_ms);
            }
            PendingRpc::ScheduledHistory => scheduled::on_history(self, req_msg_id, body),
            PendingRpc::ScheduledChange(..) => scheduled::on_change(self, req_msg_id, body, now_ms),
            PendingRpc::ScheduleAttachment(request) => {
                scheduled::on_attachment_result(self, request, body, now_ms);
            }
            PendingRpc::ScheduleText { request, revision } => {
                scheduled_text::on_result(self, request, revision, body, now_ms);
            }
            PendingRpc::DiscussionSearch(request) => {
                discussion::search::receive(self, request, body);
            }
            PendingRpc::Discussion(request) => discussion::on_result(self, request, body, now_ms),
            PendingRpc::Verification(request) => auth::on_verification(self, request, body),
            PendingRpc::CancelAuthCode => {}
            PendingRpc::SendCode { phone } => auth::on_send_code(self, phone, body),
            PendingRpc::SignIn { .. } | PendingRpc::CheckPassword | PendingRpc::SignUp => {
                auth::on_sign_in(self, body);
            }
            PendingRpc::GetPasswordForLogin => auth::on_get_password(self, body),
            PendingRpc::ExportLoginToken | PendingRpc::ImportLoginToken => {
                auth::on_login_token(self, body);
            }
            PendingRpc::ExportAuthorization { dc_id } => {
                transfers::on_exported_authorization(self, dc_id, body);
            }
            PendingRpc::InvoicePhoto(id) => invoice_photos::receive(self, id, body),
            PendingRpc::GetConfig => transfers::on_config(self, body),
            PendingRpc::VideoQualities { stream, original } => {
                if let Some(reader) = stream.reader() {
                    messaging::on_video_qualities(self, &reader, original, body);
                }
            }
            PendingRpc::Inactivity(request) => request.receive(self, body),
            PendingRpc::LogOut => {
                if self.accounts.active_account.is_none() {
                    auth::clear_local_auth_state(self);
                }
            }
            PendingRpc::GetState => sync::on_updates_state(self, body),
            PendingRpc::GetDifference => sync::on_updates_difference(self, body, now_ms),
            PendingRpc::GetChannelDifference { channel_id } => {
                sync::on_channel_difference(self, channel_id, body, now_ms);
            }
            PendingRpc::GetDialogs { mode } => sync::on_dialogs(self, body, mode),
            PendingRpc::DialogMark(request) => request.on_result(self, body),
            PendingRpc::SaveDraft(write) => write.on_result(self, body),
            PendingRpc::InboxReply(link) => notifications::inbox::receive(self, link, Some(body)),
            PendingRpc::NotificationPeer(link) => notifications::peer(self, link, Some(body)),
            PendingRpc::AlertTopic(chat, id) => {
                notifications::topic::receive(self, chat, id, Some(body))
            }
            PendingRpc::NotificationRead(link) => {
                notifications::read::receive(self, link, Some(body))
            }
            PendingRpc::NotificationThread(link) => {
                notifications::thread::receive(self, link, Some(body))
            }
            PendingRpc::GetPeerDialogs => sync::on_peer_dialogs(self, body),
            PendingRpc::GetDialogFilters => sync::on_dialog_filters(self, body),
            PendingRpc::ToggleDialogFilterTags(visibility) => {
                folders::on_tags_toggled(self, visibility, body);
            }
            PendingRpc::UpdateDialogFilter { id, saved } => {
                folders::on_folder_updated(self, id, saved, body);
            }
            PendingRpc::UpdateDialogFiltersOrder { order } => {
                folders::on_folders_reordered(self, order, body);
            }
            PendingRpc::GetFolderInvites { filter_id, seq } => {
                shared_folders::on_folder_invites(self, filter_id, seq, body);
            }
            PendingRpc::ExportFolderInvite { filter_id } => {
                shared_folders::on_folder_invite_exported(self, filter_id, body);
            }
            PendingRpc::EditFolderInvite { filter_id } => {
                shared_folders::on_folder_invite_edited(self, filter_id, body);
            }
            PendingRpc::DeleteFolderInvite { filter_id, slug } => {
                shared_folders::on_folder_invite_deleted(self, filter_id, &slug, body);
            }
            PendingRpc::CheckFolderInvite { slug, seq } => {
                shared_folders::on_folder_invite_preview(self, slug, seq, body);
            }
            PendingRpc::JoinFolderInvite => {
                shared_folders::on_folder_invite_joined(self, body, now_ms);
            }
            PendingRpc::GetFolderUpdates { filter_id, seq } => {
                shared_folders::on_folder_updates(self, filter_id, seq, body);
            }
            PendingRpc::JoinFolderUpdates { filter_id } => {
                shared_folders::on_folder_updates_joined(self, filter_id, body, now_ms);
            }
            PendingRpc::HideFolderUpdates { filter_id } => {
                shared_folders::on_folder_updates_hidden(self, filter_id, body);
            }
            PendingRpc::GetLeaveFolderSuggestions { filter_id, seq } => {
                shared_folders::on_leave_folder_suggestions(self, filter_id, seq, body);
            }
            PendingRpc::LeaveSharedFolder { filter_id } => {
                shared_folders::on_shared_folder_left(self, filter_id, body, now_ms);
            }
            PendingRpc::GetContacts => sync::on_contacts(self, body),
            PendingRpc::GetPrivacy { kind } => privacy::on_get_privacy_result(self, kind, body),
            PendingRpc::SetPrivacy { kind } => privacy::on_set_privacy_result(self, kind, body),
            PendingRpc::Saved(job) => saved::receive(self, job, body),
            PendingRpc::ReadSavedTags { id, emoji } => saved::update_tag(self, id, emoji, body),
            PendingRpc::WriteSavedTags(_) => sync::handle_updates_bytes(self, body, now_ms),
            PendingRpc::SaveContact(pending) => {
                contacts_manage::on_save_contact_result(self, *pending, body, now_ms);
            }
            PendingRpc::DeleteContact { user_id } => {
                contacts_manage::on_delete_contact_result(self, user_id, body, now_ms);
            }
            PendingRpc::ImportContacts { origin } => {
                contacts_manage::on_import_contacts_result(self, origin, body);
            }
            PendingRpc::SavedContacts(request) => {
                contacts_manage::saved::receive(self, request, body);
            }
            PendingRpc::ContactRemoval(request) => {
                contacts_manage::removal::receive(self, request, body, now_ms);
            }
            PendingRpc::GetExportedChatInvites { chat, kind, mode } => {
                invite_links::on_exported_invites_result(self, chat, kind, mode, body);
            }
            PendingRpc::GetChatInviteImporters { chat, mode } => {
                invite_links::on_invite_importers_result(self, chat, mode, req_msg_id, body);
            }
            PendingRpc::ExportChatInvite { chat } => {
                invite_links::on_export_invite_result(self, chat, body);
            }
            PendingRpc::EditExportedChatInvite(pending) => {
                invite_links::on_edit_invite_result(self, pending, body);
            }
            PendingRpc::DeleteExportedChatInvite { chat, link } => {
                invite_links::on_delete_invite_result(self, chat, &link, body);
            }
            PendingRpc::HideChatJoinRequest(pending) => {
                invite_links::on_decide_join_request_result(self, *pending, body, now_ms);
            }
            PendingRpc::HideAllChatJoinRequests(pending) => {
                invite_links::on_decide_all_requests_result(self, *pending, body, now_ms);
            }
            PendingRpc::GetTopPeers(pending) => {
                top_peers::on_top_peers_result(self, pending, body);
            }
            PendingRpc::ResetTopPeerRating { removed } => {
                top_peers::on_reset_rating_result(self, *removed, body);
            }
            PendingRpc::ToggleTopPeers(pending) => {
                top_peers::on_toggle_top_peers_result(self, *pending, body);
            }
            PendingRpc::SearchMembers { chat } => member_directory::receive(self, chat, body),
            PendingRpc::LoadMentionCandidates { chat } => {
                mentions::on_participants_loaded(self, chat, body);
            }
            PendingRpc::SearchContacts => sync::on_contact_search(self, body),
            PendingRpc::UpdateProfile {
                first_name,
                last_name,
            } => sync::on_profile_updated(self, first_name, last_name, body),
            PendingRpc::RefreshPaidPreviews => sync::handle_updates_bytes(self, body, now_ms),
            PendingRpc::GetHistory { chat, .. } => sync::on_history(self, chat, body),
            PendingRpc::PeekHistory { chat } => sync::on_peek_history(self, chat, body),
            PendingRpc::LoadPinnedMessages {
                chat,
                topic_id,
                offset_id,
            } => {
                pinned::on_page(self, chat, topic_id, offset_id, body);
            }
            PendingRpc::UpdatePinnedMessage(rollback) => {
                pinned::on_update_pin_result(self, &rollback, body, now_ms);
            }
            PendingRpc::UnpinAllMessages {
                chat,
                topic_id,
                step,
            } => {
                pinned::on_unpin_all_result(self, chat, topic_id, step, body);
            }
            PendingRpc::SearchChatMessages { chat, query } => {
                chat_tools::on_chat_search_results(self, chat, &query, body);
            }
            PendingRpc::Calendar { window, through } => {
                calendar::receive(self, window, through, body);
            }
            PendingRpc::JumpToDate(lookup) => lookup.on_result(self, body),
            PendingRpc::JumpToMessage {
                chat,
                target_id,
                quote,
            } => {
                chat_tools::on_jump_history(self, chat, target_id, quote, body);
            }
            PendingRpc::LoadUnreadAlerts {
                chat,
                topic_id,
                kind,
                offset_id,
            } => unread_alerts::on_load_page_result(self, chat, topic_id, kind, offset_id, body),
            PendingRpc::ReadMessageContents { chat, topic_id, .. } => {
                unread_alerts::on_read_contents_result(self, chat, topic_id, body);
            }
            PendingRpc::ReadAllUnreadAlerts {
                chat,
                topic_id,
                kind,
                step,
            } => unread_alerts::on_read_all_result(self, chat, topic_id, kind, step, body),
            PendingRpc::PrepaidGiveaway(req) => {
                channel_boost::giveaway::received(self, req, body, now_ms);
            }
            PendingRpc::ChannelBoost(req) => channel_boost::received(self, req, body),
            PendingRpc::PaidPrivateText(submission) => {
                private_text::received(self, submission, body, now_ms);
            }
            PendingRpc::GetFullUser { chat, hint } => {
                if hint == contact_policy::hint(self, chat) {
                    chat_info::on_full_user(self, chat, body);
                } else {
                    // A newer user update has invalidated the price or contact status.
                    contact_policy::request(self, chat);
                }
            }
            PendingRpc::GetFullChat { chat } => chat_info::on_full_chat(self, chat, body),
            PendingRpc::GetFullChannelInfo { chat } => chat_info::on_full_channel(self, chat, body),
            PendingRpc::GetChannelParticipants { chat } => {
                chat_info::on_channel_participants(self, chat, body);
            }
            PendingRpc::LoadSharedMedia { chat, tab, before } => {
                chat_info::on_shared_media(self, chat, tab, before, body);
            }
            PendingRpc::ReportMessages { chat, message_ids } => {
                reporting::on_message_report_result(self, chat, &message_ids, body);
            }
            PendingRpc::ReportPeer { chat, kind } => {
                reporting::on_peer_report_result(self, chat, kind, body);
            }
            PendingRpc::AccountBlock(request) => request.on_result(self, body),
            PendingRpc::DeleteMessagesHistory {
                chat,
                scope,
                audience,
                max_id,
                page,
            } => history_cleanup::on_messages_history_deleted(
                self, chat, scope, audience, max_id, page, body,
            ),
            PendingRpc::DeleteChannelHistory {
                chat,
                audience,
                max_id,
            } => {
                history_cleanup::on_channel_history_deleted(
                    self, chat, audience, max_id, body, now_ms,
                );
            }
            PendingRpc::FlushSecretHistory {
                chat_id,
                snapshot_ids,
            } => {
                history_cleanup::on_secret_history_flushed(self, chat_id, &snapshot_ids, body);
            }
            PendingRpc::SetChatHistoryTtl { chat, period } => {
                history_cleanup::on_chat_ttl_updated(self, chat, period, body, now_ms);
            }
            PendingRpc::GetDefaultHistoryTtl => {
                history_cleanup::on_default_history_ttl(self, body);
            }
            PendingRpc::SetDefaultHistoryTtl { period } => {
                history_cleanup::on_default_history_ttl_saved(self, period, body);
            }
            PendingRpc::CreateChat => social::on_chat_created(self, body, now_ms),
            PendingRpc::ResolveUsername { destination } => {
                social::on_resolved_username(self, destination, body);
            }
            PendingRpc::InvitePayment { seq, account } => {
                invite_payment::receive(self, seq, account, body, now_ms);
            }
            PendingRpc::ImportChatInvite { seq } => {
                social::on_invite_imported(self, seq, body, now_ms);
            }
            PendingRpc::Websites(request) => websites::receive(self, request, body),
            PendingRpc::AccountLimits(seq) => account_limits::finish(self, seq, Some(body)),
            PendingRpc::LiveCommentPolicy => group_call_stream::policy::received(self, body),
            PendingRpc::SponsoredList(chat) => sponsored::receive(self, chat, body),
            PendingRpc::SponsoredVideo(chat) => sponsored::video::receive(self, chat, body),
            PendingRpc::SponsoredReport(key) => sponsored::report_result(self, &key, body),
            PendingRpc::QuickReplies(seq, action) => {
                quick_replies::receive(self, seq, action, body, now_ms);
            }
            PendingRpc::BotChat(request) => bot_chat::receive(self, request, body),
            PendingRpc::BusinessBots(seq) => business_bots::receive(self, seq, body, now_ms),
            PendingRpc::BusinessLinks(seq, action) => {
                business_links::receive(self, seq, action, body);
            }
            PendingRpc::StarsBalance(seq) => stars_balance::receive(self, seq, body),
            PendingRpc::StarsSubscriptions(seq) => {
                stars_history::receive_subscriptions(self, seq, body);
            }
            PendingRpc::StarReaction(req) => star_reaction::receive(self, req, body, now_ms),
            PendingRpc::GiftShop(req) => gift_shop::receive(self, req, body, now_ms),
            PendingRpc::ProfileGifts(seq) => profile_gifts::receive(self, seq, body),
            PendingRpc::GiftCollections(seq) => profile_gifts::collections(self, seq, body),
            PendingRpc::SubscriptionChange(key) => {
                subscription_change::finish(self, key, Some(body));
            }
            PendingRpc::StarsHistory(seq) => stars_history::receive(self, seq, body),
            PendingRpc::Devices(request) => devices::receive(self, request, body),
            PendingRpc::GetAllStickers => expressions::on_all_stickers(self, body),
            PendingRpc::GetStickerSet { set_id } => {
                expressions::on_sticker_set(self, set_id, body);
            }
            PendingRpc::GetSavedGifs => expressions::on_saved_gifs(self, body),
            PendingRpc::GetFavedStickers => stickers_gifs::on_faved_stickers(self, body),
            PendingRpc::GetRecentStickers => stickers_gifs::on_recent_stickers(self, body),
            PendingRpc::FaveSticker { doc_id, action } => {
                stickers_gifs::on_fave_sticker(self, doc_id, action, body);
            }
            PendingRpc::ClearRecentStickers => {
                stickers_gifs::on_recent_stickers_cleared(self, body);
            }
            PendingRpc::GetFeaturedStickers => stickers_gifs::on_featured_stickers(self, body),
            PendingRpc::ReadFeaturedStickers => {}
            PendingRpc::SearchStickerSets { seq } => {
                stickers_gifs::on_search_sticker_sets(self, seq, body);
            }
            PendingRpc::InstallStickerSet { set_id } => {
                stickers_gifs::on_sticker_set_installed(self, set_id, body);
            }
            PendingRpc::UninstallStickerSet { set_id } => {
                stickers_gifs::on_sticker_set_uninstalled(self, set_id, body);
            }
            PendingRpc::ReorderStickerSets { order } => {
                stickers_gifs::on_sticker_sets_reordered(self, &order, body);
            }
            PendingRpc::UploadStickerPackMedia {
                title,
                short_name,
                emoji,
            } => {
                stickers_gifs::on_sticker_media_uploaded(self, title, short_name, emoji, body);
            }
            PendingRpc::CreateStickerSet { title } => {
                stickers_gifs::on_sticker_pack_created(self, title, body);
            }
            PendingRpc::SaveGif { doc_id, action } => {
                stickers_gifs::on_gif_saved(self, doc_id, action, body);
            }
            PendingRpc::ResolveGifBot { seq } => {
                stickers_gifs::on_gif_bot_resolved(self, seq, body);
            }
            PendingRpc::SearchGifs { seq, page } => {
                stickers_gifs::on_gif_search_results(self, seq, page, body);
            }
            PendingRpc::SendInlineGif => {
                stickers_gifs::on_inline_gif_sent(self, body, now_ms);
            }
            PendingRpc::GetWallPapers => appearance_prefs::on_wallpapers_loaded(self, body),
            PendingRpc::SetChatWallPaper(pending) => {
                appearance_prefs::on_chat_wallpaper_updated(self, pending, body, now_ms);
            }
            PendingRpc::SetChatTheme { chat, emoticon } => {
                appearance_prefs::on_chat_theme_updated(self, chat, emoticon, body, now_ms);
            }
            PendingRpc::GetLangPackLanguages => localization::on_languages_loaded(self, body),
            PendingRpc::GetLangPack { lang_code }
            | PendingRpc::GetLangPackDifference { lang_code } => {
                localization::on_lang_pack_loaded(self, &lang_code, body);
            }
            PendingRpc::GetAttachMenuBots => mini_apps::on_attach_menu_loaded(self, body),
            PendingRpc::ToggleAttachMenuBot { bot_id, action } => {
                mini_apps::on_attach_menu_toggled(self, bot_id, action);
            }
            PendingRpc::AgeCheck(request) => age_check::finish(self, request, Some(body)),
            PendingRpc::RequestMiniApp(pending) => {
                mini_apps::on_mini_app_launched(self, pending, body);
            }
            PendingRpc::ProlongMiniApp => mini_apps::on_prolonged(self),
            PendingRpc::LoadPasskeys => passkeys::on_passkeys_loaded(self, body),
            PendingRpc::InitPasskeyRegistration => passkeys::on_registration_options(self, body),
            PendingRpc::RegisterPasskey => passkeys::on_passkey_registered(self, body),
            PendingRpc::DeletePasskey { id } => passkeys::on_passkey_deleted(self, id, body),
            PendingRpc::InitPasskeyLogin => passkeys::on_login_options(self, body),
            PendingRpc::FinishPasskeyLogin { .. } => passkeys::on_login_finished(self, body),
            PendingRpc::GetAllSecureValues => passport::on_all_secure_values(self, body),
            PendingRpc::SaveSecureValue {
                kind,
                fields,
                value_secret,
            } => passport::on_secure_value_saved(self, kind, *fields, value_secret, body),
            PendingRpc::DeleteSecureValue { kind } => {
                passport::on_secure_value_deleted(self, kind, body);
            }
            PendingRpc::GetPassportAuthForm(request) => {
                passport::on_authorization_form(self, *request, body);
            }
            PendingRpc::AcceptPassportAuthorization => {
                passport::on_authorization_accepted(self, body);
            }
            PendingRpc::GetRichMessage { chat, message_id } => {
                rich_documents::on_rich_message_loaded(self, chat, message_id, body);
            }
            PendingRpc::SendRichDocument => {
                rich_documents::on_send_result(self, body, now_ms);
            }
            PendingRpc::EditRichDocument { chat, message_id } => {
                rich_documents::on_edit_result(self, chat, message_id, body, now_ms);
            }
            PendingRpc::UploadAlbumMedia {
                batch_id,
                item_id,
                spoiler,
            } => {
                album_composer::on_upload_media_result(self, batch_id, item_id, spoiler, body);
            }
            PendingRpc::UploadPollMedia { batch_id, slot } => {
                polls::on_upload_media_result(self, batch_id, slot, body);
            }
            PendingRpc::UploadEditedVideoCover {
                upload_id,
                thumb_file,
            } => {
                media_editor::on_cover_media_uploaded(self, upload_id, *thumb_file, body);
            }
            PendingRpc::UploadEditedLivePhotoVideo { upload_id } => {
                media_editor::on_live_photo_video_media_uploaded(self, upload_id, body);
            }
            PendingRpc::CheckAlbumQuote(request) => {
                album_composer::quote::received(self, request, body);
            }
            PendingRpc::SendAlbum { batch_id } => {
                album_composer::on_send_album_result(self, batch_id, body, now_ms);
            }
            PendingRpc::ChannelMessagePrice { target } => {
                channel_direct_messages::on_price(self, req_msg_id, target, body);
            }
            PendingRpc::GetChannelDirectThreads { monoforum_chat } => {
                channel_direct_messages::on_threads_loaded(self, monoforum_chat, body);
            }
            PendingRpc::GetChannelDirectHistory {
                monoforum_chat,
                peer,
            } => {
                channel_direct_messages::on_history_loaded(
                    self,
                    req_msg_id,
                    monoforum_chat,
                    peer,
                    body,
                );
            }
            PendingRpc::ReadChannelDirectHistory {
                monoforum_chat,
                peer,
                max_id,
            } => {
                channel_direct_messages::on_history_read(self, monoforum_chat, peer, max_id);
            }
            PendingRpc::SetChannelInboxPermission {
                channel,
                permission,
            } => {
                channel_direct_messages::on_permission_updated(
                    self, channel, permission, body, now_ms,
                );
            }
            PendingRpc::SendChannelDirectMessage {
                monoforum_chat,
                peer,
                kind,
            } => {
                channel_direct_messages::on_message_sent(
                    self,
                    req_msg_id,
                    monoforum_chat,
                    peer,
                    kind,
                    body,
                    now_ms,
                );
            }
            PendingRpc::ReviewSuggestedPost { msg_id, decision } => {
                channel_direct_messages::on_suggested_post_reviewed(
                    self, req_msg_id, msg_id, decision, body, now_ms,
                );
            }
            PendingRpc::GetWelcomeMessages { chat } => {
                group_ephemeral::on_welcome_loaded(self, chat, body);
            }
            PendingRpc::SendEphemeralMessage { role } => {
                group_ephemeral::on_send_or_edit_result(
                    self,
                    role,
                    group_ephemeral::EphemeralWriteKind::Created,
                    body,
                    now_ms,
                );
            }
            PendingRpc::EditEphemeralMessage { role } => {
                group_ephemeral::on_send_or_edit_result(
                    self,
                    role,
                    group_ephemeral::EphemeralWriteKind::Updated,
                    body,
                    now_ms,
                );
            }
            PendingRpc::DeleteWelcomeMessage { chat, msg_id }
            | PendingRpc::DeleteEphemeralMessage { chat, msg_id } => {
                group_ephemeral::on_delete_single_result(self, chat, msg_id, body);
            }
            PendingRpc::DeleteAllWelcomeMessages { chat } => {
                group_ephemeral::on_delete_all_welcome_result(self, chat, body);
            }
            PendingRpc::EphemeralCallbackAnswer { msg_id } => {
                group_ephemeral::on_callback_answer(self, msg_id, body);
            }
            PendingRpc::GetMessageReadBy { chat, message_id } => {
                expressions::on_message_read_by(self, chat, message_id, body);
            }
            PendingRpc::TopicAction(request) => request.on_result(self, body),
            PendingRpc::GetForumTopics { chat } => {
                expressions::on_forum_topics(self, chat, body);
            }
            PendingRpc::GetForumTopicMessages { chat, topic_id } => {
                expressions::on_forum_topic_messages(self, chat, topic_id, body);
            }
            PendingRpc::CreateForumTopic { chat, title } => {
                forum_manage::on_topic_created(self, chat, title, body, now_ms);
            }
            PendingRpc::EditForumTopic {
                chat,
                topic_id,
                title,
                closed,
                hidden,
            } => {
                forum_manage::on_topic_edited(
                    self,
                    forum_manage::TopicEditAck {
                        chat,
                        topic_id,
                        title,
                        closed,
                        hidden,
                    },
                    body,
                    now_ms,
                );
            }
            PendingRpc::PinForumTopic {
                chat,
                topic_id,
                action,
            } => {
                forum_manage::on_topic_pinned(self, chat, topic_id, action, body, now_ms);
            }
            PendingRpc::ReorderPinnedForumTopics { chat, order } => {
                forum_manage::on_pinned_topics_reordered(self, chat, order, body, now_ms);
            }
            PendingRpc::DeleteForumTopic {
                chat,
                topic_id,
                batches,
            } => {
                forum_manage::on_topic_deleted(self, chat, topic_id, batches, body);
            }
            PendingRpc::UpdateChannelMembership { chat, action } => {
                chat_info::on_channel_membership_updated(self, chat, action, body, now_ms);
            }
            PendingRpc::SearchGlobal => global_search::receive(self, body),
            PendingRpc::SearchDirectory => global_search::directory_result(self, body),
            PendingRpc::SearchPlacements => global_search::promotions::receive(self, body),
            PendingRpc::CheckPublicPostSearch => global_search::allowance(self, body),
            PendingRpc::SendText {
                chat,
                random_id,
                preview,
            } => {
                messaging::on_sent_message(self, chat, random_id, body, now_ms, preview);
            }
            PendingRpc::SendMedia { chat, random_id }
            | PendingRpc::SendLiveLocation {
                chat, random_id, ..
            } => {
                let live = matches!(pending, PendingRpc::SendLiveLocation { .. });
                if let PendingRpc::SendLiveLocation { period, .. } = pending {
                    device_locations::confirmed(self, chat, random_id, period, body);
                }
                messaging::on_sent_message(self, chat, random_id, body, now_ms, None);
                if live {
                    device_locations::resume(self);
                }
                if !self.pending_random_ids.contains_key(&random_id) {
                    discussion::on_media_sent(self, chat);
                }
            }
            PendingRpc::EditLiveLocation(pending) => {
                location_contact::on_edit_live_location_result(self, *pending, body, now_ms);
            }
            PendingRpc::ResolveVenueBot { seq } => {
                location_contact::on_venue_bot_resolved(self, seq, body);
            }
            PendingRpc::SearchVenues { seq } => {
                location_contact::on_search_venues_result(self, seq, body);
            }
            PendingRpc::EditMessage {
                chat,
                message_id,
                text,
                entities,
            } => {
                interrupted_edits::finish(self, chat, message_id);
                messaging::on_edited_message(self, chat, message_id, text, entities);
                sync::handle_updates_bytes(self, body, now_ms);
            }
            PendingRpc::SupersededEdit => {
                sync::handle_updates_bytes(self, body, now_ms);
            }
            PendingRpc::ReplaceMessageMedia => {
                self.status_banner = None;
                sync::handle_updates_bytes(self, body, now_ms);
                self.mark_dirty_slices(DirtySlices::BANNER.union(DirtySlices::MESSAGES));
            }
            PendingRpc::DeleteMessages { chat, message_ids } => {
                messaging::on_deleted_messages(self, chat, &message_ids, body);
            }
            PendingRpc::SendReaction {
                chat,
                message_id,
                reaction,
                intent,
            } => reactions::on_send_reaction_result(
                self, chat, message_id, reaction, intent, body, now_ms,
            ),
            PendingRpc::GetAvailableReactions => reactions::on_available_reactions(self, body),
            PendingRpc::GetRecentReactions => reactions::on_recent_reactions(self, body),
            PendingRpc::GetCustomEmojiDocuments { ids } => {
                reactions::on_custom_emoji_documents(self, &ids, body);
            }
            PendingRpc::SetDefaultReaction { reaction } => {
                reactions::on_default_reaction_saved(self, reaction, body);
            }
            PendingRpc::GetMessageReactionsList {
                chat,
                message_id,
                filter,
                mode,
            } => reactions::on_message_reactions_list(self, chat, message_id, filter, mode, body),
            PendingRpc::GetFactCheck { chat, requests } => {
                fact_check::on_fact_check_result(self, chat, &requests, body);
            }
            PendingRpc::VotePoll => sync::handle_updates_bytes(self, body, now_ms),
            PendingRpc::ClosePoll | PendingRpc::AddPollAnswer | PendingRpc::GetPollResults => {
                polls::on_poll_updates(self, body, now_ms);
            }
            PendingRpc::GetPollVotes { request_id, mode } => {
                polls::on_poll_votes(self, request_id, mode, body);
            }
            PendingRpc::ToggleDialogPin(pending) => {
                dialog_batch::on_toggle_pin_result(self, *pending, body);
            }
            PendingRpc::ReorderPinnedDialogs {
                folder_id,
                previous_order,
            } => {
                dialog_batch::on_reorder_pinned_result(self, folder_id, previous_order, body);
            }
            PendingRpc::BatchArchiveChunk(pending) => {
                dialog_batch::on_batch_archive_result(
                    self,
                    pending.batch_id,
                    pending.folder_id,
                    &pending.chats,
                    body,
                    now_ms,
                );
            }
            PendingRpc::BatchDialogItem {
                batch_id,
                chat,
                action,
            } => {
                dialog_batch::on_batch_item_result(self, batch_id, chat, action, body);
            }
            PendingRpc::BatchClearChunk(pending) => {
                dialog_batch::on_batch_clear_result(self, *pending, body, now_ms);
            }
            PendingRpc::DiscussionLink { chat, step } => {
                chat_settings::links::receive(self, chat, step, body, now_ms);
            }
            PendingRpc::GetChatSettings { chat } => {
                chat_settings::on_full_settings_result(self, chat, body);
            }
            PendingRpc::EditChatTitle { chat, title } => {
                chat_settings::on_edit_title_result(self, chat, title, body, now_ms);
            }
            PendingRpc::EditChatAbout { chat, about } => {
                chat_settings::on_edit_about_result(self, chat, about, body);
            }
            PendingRpc::CheckChatUsername { chat, username } => {
                chat_settings::on_check_username_result(self, chat, username, body);
            }
            PendingRpc::UpdateChatUsername { chat, username } => {
                chat_settings::on_update_username_result(self, chat, username, body);
            }
            PendingRpc::TogglePreHistoryHidden { chat, visibility } => {
                chat_settings::on_toggle_pre_history_result(self, chat, visibility, body, now_ms);
            }
            PendingRpc::ToggleSignatures { chat, options } => {
                chat_settings::on_toggle_signatures_result(self, chat, options, body, now_ms);
            }
            PendingRpc::ToggleNoForwards { chat, protection } => {
                chat_settings::on_toggle_no_forwards_result(self, chat, protection, body, now_ms);
            }
            PendingRpc::MigrateChat { chat } => {
                chat_settings::on_migrate_chat_result(self, chat, body, now_ms);
            }
            PendingRpc::ChecklistMutation { action, .. } => {
                checklists::on_mutation_result(self, action, body, now_ms);
            }
            PendingRpc::GetSendAs { chat } => send_as::on_send_as_peers(self, chat, body),
            PendingRpc::SaveDefaultSendAs {
                chat,
                send_as: identity,
                previous,
            } => send_as::on_save_default_result(self, chat, identity, previous, body),
            PendingRpc::GetNotifySettings(pending) => {
                notify_settings::on_load_result(self, *pending, body);
            }
            PendingRpc::UpdateNotifyConfig(pending) => {
                notify_settings::on_update_result(self, *pending, body);
            }
            PendingRpc::GetNotifyExceptions { category, seq } => {
                notify_settings::on_exceptions_result(self, category, seq, body);
            }
            PendingRpc::ResetPeerNotifyException(chat) => {
                notify_settings::on_reset_peer_exception_result(self, chat, body);
            }
            PendingRpc::ResetNotifySettings => {
                notify_settings::on_reset_all_result(self, body);
            }
            PendingRpc::GetReactionsNotifySettings => {
                notify_settings::on_reactions_load_result(self, body);
            }
            PendingRpc::SetReactionsNotifySettings => {
                notify_settings::on_reactions_update_result(self, body);
            }
            PendingRpc::RingtoneLimits => ringtones::on_limits(self, body),
            PendingRpc::GetSavedRingtones => {
                ringtones::on_load_ringtones_result(self, body);
            }
            PendingRpc::UploadRingtone => {
                ringtones::on_upload_ringtone_result(self, body);
            }
            PendingRpc::SaveRingtone { id, action } => {
                ringtones::on_save_ringtone_result(self, id, action, body);
            }
            PendingRpc::RequestPasswordRecovery { hint } => {
                two_step::on_request_login_recovery_result(self, hint, body);
            }
            PendingRpc::RecoverPassword => {
                two_step::on_recover_password_result(self, body);
            }
            PendingRpc::GetTwoStepSettings { seq } => {
                two_step::on_load_settings_result(self, seq, body);
            }
            PendingRpc::GetPasswordForTwoStepMutation(mutation) => {
                two_step::on_mutation_challenge_result(self, *mutation, body);
            }
            PendingRpc::UpdateTwoStepSettings(summary) => {
                two_step::on_update_settings_result(self, *summary, body);
            }
            PendingRpc::ConfirmTwoStepEmail => {
                two_step::on_confirm_email_result(self, body);
            }
            PendingRpc::ResendTwoStepEmail => {
                two_step::on_resend_email_result(self, body);
            }
            PendingRpc::CancelTwoStepEmail => {
                two_step::on_cancel_email_result(self, body);
            }
            PendingRpc::SendChangePhoneCode { phone_number, seq }
            | PendingRpc::ResendChangePhoneCode { phone_number, seq } => {
                account_lifecycle::on_change_phone_code_sent(self, phone_number, seq, body);
            }
            PendingRpc::CancelChangePhoneCode => {}
            PendingRpc::ConfirmChangePhone { phone_number, seq } => {
                account_lifecycle::on_change_phone_confirmed(self, phone_number, seq, body);
            }
            PendingRpc::GetPasswordForAccountDelete { seq, pending } => {
                account_lifecycle::on_delete_password_params(self, seq, *pending, body);
            }
            PendingRpc::DeleteAccount { seq } => {
                account_lifecycle::on_delete_account_result(self, seq, body);
            }
            PendingRpc::AntiSpamConfig(request) => antispam::finish(self, request, body),
            PendingRpc::GetAdminLogFull { chat, generation } => {
                admin_log::on_full_result(self, chat, generation, body);
            }
            PendingRpc::GetAdminLog(pending) => {
                admin_log::on_admin_log_result(self, *pending, body);
            }
            PendingRpc::ChannelRevenue { chat, seq } => {
                channel_revenue::finish(self, chat, seq, Some(body));
            }
            PendingRpc::GetBroadcastStats { chat, seq } => {
                chat_stats::on_broadcast_stats(self, chat, seq, body);
            }
            PendingRpc::GetMegagroupStats { chat, seq } => {
                chat_stats::on_megagroup_stats(self, chat, seq, body);
            }
            PendingRpc::LoadStatsAsyncGraph { slot, seq } => {
                chat_stats::on_async_graph(self, slot, seq, body);
            }
            PendingRpc::GetMessageStats {
                chat,
                message_id,
                seq,
            } => {
                chat_stats::on_message_stats(self, chat, message_id, seq, body);
            }
            PendingRpc::GetMessagePublicForwards {
                chat,
                message_id,
                seq,
                mode,
            } => {
                chat_stats::on_public_forwards(self, chat, message_id, seq, mode, body);
            }
            PendingRpc::GetChannelRecommendations { seq } => {
                community_discovery::on_channel_recommendations(self, seq, body);
            }
            PendingRpc::GetFeedSettings { seq } | PendingRpc::SetFeedSettings { seq } => {
                channel_feed::on_settings_result(self, seq, body);
            }
            PendingRpc::GetFeedMessages { seq } => {
                channel_feed::on_feed_messages_result(self, seq, body);
            }
            PendingRpc::GetFeedForYou { seq } => {
                channel_feed::on_for_you_result(self, seq, body);
            }
            PendingRpc::GetFeedInterestCategories { seq } => {
                channel_feed::on_interest_categories_result(self, seq, body);
            }
            PendingRpc::GetFeedHiddenChannels { seq } => {
                channel_feed::on_hidden_channels_result(self, seq, body);
            }
            PendingRpc::FeedPostFeedback { .. } => {}
            PendingRpc::GetAdminedBots => {
                bot_management::on_admined_bots_result(self, body);
            }
            PendingRpc::CreateDelegatedBot => {
                bot_management::on_create_bot_result(self, body);
            }
            PendingRpc::SetBotInfo {
                bot_id,
                name,
                about,
                description,
            } => {
                bot_management::on_set_bot_info_result(self, bot_id, name, about, description);
            }
            PendingRpc::SetBotSettings { bot_id, bot_to_bot } => {
                bot_management::on_set_bot_settings_result(self, bot_id, bot_to_bot, body);
            }
            PendingRpc::ExportBotToken { bot_id, action } => {
                bot_management::on_export_bot_token_result(self, bot_id, action, body);
            }
            PendingRpc::AssignGuardBot {
                chat,
                policy,
                guard_bot_id,
            } => {
                bot_management::on_assign_guard_bot_result(
                    self,
                    chat,
                    policy,
                    guard_bot_id,
                    body,
                    now_ms,
                );
            }
            PendingRpc::ComposeMessageWithAi { seq } => {
                ai_assist::on_compose_ai_result(self, seq, body);
            }
            PendingRpc::SummarizeText { seq } => {
                ai_assist::on_summarize_result(self, seq, body);
            }
            PendingRpc::GetJoinedCommunities { seq } => {
                community_discovery::on_joined_communities(self, seq, body);
            }
            PendingRpc::GetCommunityFull { community_id, seq } => {
                community_discovery::on_community_full(self, community_id, seq, body);
            }
            PendingRpc::ToggleDiscoveryMembership {
                channel_id,
                action,
                seq,
            } => {
                community_discovery::on_membership_updated(
                    self, channel_id, action, seq, body, now_ms,
                );
            }
            PendingRpc::ToggleCommunityCollapsed {
                community_id,
                state,
                seq,
            } => {
                community_discovery::on_collapse_updated(
                    self,
                    community_id,
                    state,
                    seq,
                    body,
                    now_ms,
                );
            }
            PendingRpc::GetAllStories { mode, seq } => {
                stories::on_all_stories(self, mode, seq, body);
            }
            PendingRpc::ReadStories | PendingRpc::IncrementStoryViews => {}
            PendingRpc::StoryReactionCounts { peer, id, changed } => {
                stories::reactions::counts(self, peer, id, changed, body);
            }
            PendingRpc::SendStoryReaction(pending) => {
                stories::on_story_reaction_sent(self, *pending, body, now_ms);
            }
            PendingRpc::ReplyToStory { seq } => {
                stories::on_story_reply_sent(self, seq, body, now_ms);
            }
            PendingRpc::TogglePeerStoriesHidden { peer, action, seq } => {
                stories::on_peer_muted(self, peer, action, seq, body);
            }
            PendingRpc::ReportStory { seq } => stories::on_story_reported(self, seq),
            PendingRpc::SendStory { seq } => stories::on_story_published(self, seq, body, now_ms),
            PendingRpc::StartLiveStory { seq } => {
                story_extras::live::started(self, seq, body, now_ms);
            }
            PendingRpc::CanSendStory { channel, seq } => {
                stories::on_can_send_story(self, channel, seq, body);
            }
            PendingRpc::GetBoostsStatus { channel, seq } => {
                stories::on_boosts_status(self, channel, seq, body);
            }
            PendingRpc::EditStory(pending) => {
                stories::on_story_edited(self, *pending, body, now_ms);
            }
            PendingRpc::DeleteStory {
                peer,
                story_id,
                seq,
            } => stories::on_story_deleted(self, peer, story_id, seq),
            PendingRpc::ToggleStoryHighlight {
                peer,
                story_id,
                action,
                seq,
            } => stories::on_story_highlight_toggled(self, peer, story_id, action, seq),
            PendingRpc::GetStoriesCollection { kind, seq } => {
                stories::on_stories_collection(self, kind, seq, body);
            }
            PendingRpc::GetStoryViewsList {
                story_id,
                page,
                seq,
            } => stories::on_story_views_list(self, story_id, page, seq, body),
            PendingRpc::ToggleAntiSpam { chat, setting } => {
                admin_log::on_toggle_antispam_result(self, chat, setting, body, now_ms);
            }
            PendingRpc::ReportAntiSpamFalsePositive { chat, msg_id } => {
                admin_log::on_report_false_positive_result(self, chat, msg_id, body);
            }
            PendingRpc::GetModerationFull { chat } => {
                group_moderation::on_moderation_full_result(self, chat, body);
            }
            PendingRpc::GetModerationParticipants { chat, kind, mode } => {
                group_moderation::on_moderation_participants_result(self, chat, kind, mode, body);
            }
            PendingRpc::EditDefaultBannedRights { chat, restrictions } => {
                group_moderation::on_default_permissions_result(
                    self,
                    chat,
                    restrictions,
                    body,
                    now_ms,
                );
            }
            PendingRpc::ToggleSlowMode { chat, seconds } => {
                group_moderation::on_toggle_slow_mode_result(self, chat, seconds, body, now_ms);
            }
            PendingRpc::EditAdminRole(pending) => {
                group_moderation::on_edit_admin_result(self, *pending, body, now_ms);
            }
            PendingRpc::EditBasicGroupAdmin(pending) => {
                group_moderation::on_edit_basic_admin_result(self, *pending, body);
            }
            PendingRpc::EditMemberBanned(pending) => {
                group_moderation::on_edit_member_banned_result(self, pending, body, now_ms);
            }
            PendingRpc::EditMemberRank {
                chat,
                user_id,
                rank,
            } => {
                group_moderation::on_edit_member_rank_result(
                    self, chat, user_id, rank, body, now_ms,
                );
            }
            PendingRpc::TransferOwnershipPassword(pending) => {
                group_moderation::on_transfer_password_result(self, *pending, body);
            }
            PendingRpc::TransferOwnershipCommit {
                chat,
                user_id,
                departure,
            } => {
                group_moderation::on_transfer_ownership_result(
                    self, chat, user_id, departure, body, now_ms,
                );
            }
            PendingRpc::CheckAccountUsername { seq, username } => {
                profile_media::on_check_username_result(self, seq, username, body);
            }
            PendingRpc::UpdateAccountUsername { username } => {
                profile_media::on_update_username_result(self, username, body);
            }
            PendingRpc::ToggleAccountUsername { username, state } => {
                profile_media::on_toggle_username_result(self, username, state, body);
            }
            PendingRpc::ReorderAccountUsernames { order } => {
                profile_media::on_reorder_usernames_result(self, order, body);
            }
            PendingRpc::GetPublicProfilePhoto { seq } => {
                profile_media::on_public_photo(self, seq, Some(body));
            }
            PendingRpc::GetProfilePhotos { seq, mode } => {
                profile_media::on_load_photos_result(self, seq, mode, body);
            }
            PendingRpc::UploadProfilePhoto { visibility }
            | PendingRpc::UpdateProfilePhoto { visibility } => {
                profile_media::on_photo_updated_result(self, visibility, body);
            }
            PendingRpc::DeleteProfilePhotos { requested } => {
                profile_media::on_delete_photos_result(self, &requested, body);
            }
            PendingRpc::GetArchiveSettings => {
                archive_snooze::on_archive_settings_result(self, body);
            }
            PendingRpc::SetArchiveSettings => {
                archive_snooze::on_update_archive_settings_result(self, body);
            }
            PendingRpc::SnoozeDialog {
                chat,
                duration,
                until,
                notification,
            } => {
                archive_snooze::on_snooze_dialog_result(
                    self,
                    chat,
                    duration,
                    until,
                    notification,
                    body,
                );
            }
            PendingRpc::SearchGroupMembers(pending) => {
                member_actions::on_search_result(self, *pending, body);
            }
            PendingRpc::InviteMembers { chat, user_ids } => {
                member_actions::on_invite_members_result(self, chat, user_ids, body, now_ms);
            }
            PendingRpc::RemoveGroupMember { chat, user_id } => {
                member_actions::on_remove_member_result(self, chat, user_id, body, now_ms);
            }
            PendingRpc::DownloadPart { job_id } => match enums::upload::File::from_bytes(body) {
                Ok(file) => self.media.on_download_result(job_id, file),
                Err(err) => {
                    log::warn!("failed to decode upload.File response: {err}");
                    self.media.fail_download(job_id);
                }
            },
            PendingRpc::ConfirmLocation { chat, id } => {
                device_locations::receive(self, chat, id, body)
            }
            PendingRpc::QueueTrack(track) => downloads::restore::track(self, track, body),
            PendingRpc::ResumeDownload => downloads::restore::received(self, req_msg_id, body),
            PendingRpc::RenewFileReference {
                job_id,
                message_id,
                paid_item,
            } => {
                file_reference::on_message(self, job_id, message_id, paid_item, body);
            }
            PendingRpc::GetCdnFileHashes { job_id } => {
                match Vec::<types::FileHash>::from_bytes(body) {
                    Ok(hashes) => self.media.on_cdn_hashes_result(job_id, hashes),
                    Err(err) => {
                        log::warn!("failed to decode upload.getCdnFileHashes response: {err}");
                        self.media.fail_download(job_id);
                    }
                }
            }
            PendingRpc::ReuploadCdnFile { job_id } => {
                match Vec::<types::FileHash>::from_bytes(body) {
                    Ok(hashes) => self.media.on_cdn_reupload_result(job_id, hashes),
                    Err(err) => {
                        log::warn!("failed to decode upload.reuploadCdnFile response: {err}");
                        self.media.fail_download(job_id);
                    }
                }
            }
            PendingRpc::RestoreUploadPart { chat, random_id } => {
                outgoing::part_saved(self, chat, random_id, UploadAck::decode(body));
            }
            PendingRpc::UploadPart { job_id } => {
                let ack = UploadAck::decode(body);
                if let Some(payload) = self.media.on_upload_result(job_id, ack) {
                    transfers::on_upload_payload_error(self, payload);
                } else {
                    outgoing::checkpoint(self, job_id);
                }
            }
            PendingRpc::GetDhConfig => secret::on_dh_config(self, body),
            PendingRpc::RequestEncryption {
                private_a,
                user_id,
                access_hash,
                g_a,
            } => secret::on_encryption_requested(self, private_a, user_id, access_hash, g_a, body),
            PendingRpc::AcceptEncryption { chat_id } => {
                secret::on_encryption_accepted(self, chat_id, body);
            }
            PendingRpc::DiscardEncryption { chat_id } => {
                self.secret_chats.retain(|s| s.id().0 != chat_id);
                secret::save_chats_logged(&self.secret_chats);
                secret::seed_secret_dialogs(self);
                self.mark_dirty();
            }
            PendingRpc::SendEncrypted { chat_id, random_id }
            | PendingRpc::SendEncryptedFile { chat_id, random_id } => {
                if let Some(list) = self.secret_messages.get_mut(&chat_id)
                    && let Some(msg) = list.iter_mut().find(|m| m.id == random_id)
                {
                    msg.delivery = DeliveryState::Sent;
                    secret::persist_secret_messages(self, chat_id);
                    self.mark_dirty();
                }
            }
            PendingRpc::SendEncryptedService => {}
            PendingRpc::SendEncryptedCommit {
                chat_id,
                exchange_id,
                key_fingerprint,
            } => secret::on_rekey_commit_result(self, chat_id, exchange_id, key_fingerprint),
            PendingRpc::GetCallConfig => voip::on_call_config(self, body),
            PendingRpc::RequestCall
            | PendingRpc::ReceivedCall
            | PendingRpc::AcceptCall
            | PendingRpc::ConfirmCall
            | PendingRpc::DiscardCall => voip::on_phone_call_rpc(self, body, now_ms),
            PendingRpc::SendSignalingData => {}
            PendingRpc::LoadCallHistory { seq, filter, page } => {
                call_history::on_load_call_history_result(self, seq, filter, page, body);
            }
            PendingRpc::SetCallRating {
                call_id,
                access_hash,
                debug_json,
            } => {
                call_history::on_set_call_rating_result(
                    self,
                    call_id,
                    access_hash,
                    debug_json,
                    body,
                    now_ms,
                );
            }
            PendingRpc::SaveCallDebug { call_id } => {
                call_history::on_save_call_debug_result(self, call_id, body);
            }
            PendingRpc::CreateGroupCall { chat, kind } => {
                group_calls::on_create_room_result(self, chat, kind, body, now_ms);
            }
            PendingRpc::Conference(request) => conference::response(self, request, body, now_ms),
            PendingRpc::CreateConferenceCall { seq } => {
                group_calls::on_create_conference_result(self, seq, body, now_ms);
            }
            PendingRpc::GetGroupCall { seq, chat } => {
                group_calls::on_load_room_result(self, seq, chat, body);
            }
            PendingRpc::JoinGroupCall { seq } => {
                group_calls::connection::joined(self, seq, body, now_ms);
            }
            PendingRpc::LeaveGroupCall { call_id } => {
                group_calls::on_leave_room_result(self, call_id, body, now_ms);
            }
            PendingRpc::DiscardGroupCall { chat, call_id } => {
                group_calls::on_discard_room_result(self, chat, call_id, body, now_ms);
            }
            PendingRpc::GetGroupCallParticipants { call_id } => {
                group_calls::on_load_more_participants_result(self, call_id, body);
            }
            PendingRpc::ConferenceCamera(request) => {
                room_audio::camera::response(self, request, Ok((body, now_ms)))
            }
            PendingRpc::ConferenceVideo(request) => {
                room_audio::viewer::response(self, request, Some(body))
            }
            PendingRpc::RoomSpeakers(visit) => {
                room_audio::sources::response(self, visit, Some(body))
            }
            PendingRpc::RoomMicrophone(request) => {
                room_audio::confirmed(self, request, body, now_ms)
            }
            PendingRpc::EditGroupCallParticipant {
                call_id,
                peer,
                action,
            } => {
                group_calls::on_edit_participant_result(self, call_id, peer, action, body, now_ms);
            }
            PendingRpc::ToggleGroupCallRecord(request) => {
                group_calls::recording::changed(self, request, body, now_ms);
            }
            PendingRpc::ConfirmGroupCallRecord(request) => {
                group_calls::recording::confirmed(self, request, body);
            }
            PendingRpc::RoomPresentation(request) => {
                room_audio::screen_share::response(self, request, body, now_ms);
            }
            PendingRpc::ExportGroupCallInvite { call_id } => {
                group_calls::on_export_invite_result(self, call_id, body);
            }
            PendingRpc::ToggleGroupCallSettings { call_id, action } => {
                group_calls::on_update_settings_result(self, call_id, action, body, now_ms);
            }
            PendingRpc::StartScheduledGroupCall { call_id } => {
                group_calls::on_start_scheduled_result(self, call_id, body, now_ms);
            }
            PendingRpc::ToggleGroupCallStartSubscription { call_id, action } => {
                group_calls::on_toggle_scheduled_reminder_result(
                    self, call_id, action, body, now_ms,
                );
            }
            PendingRpc::Broadcast { id } => {
                broadcast::receive(self, id, body);
            }
            PendingRpc::LiveStory(request) => {
                story_extras::live::received(self, request, body, now_ms);
            }
            PendingRpc::ModerateLiveComment(review) => {
                group_call_stream::moderation::received(self, review, body, now_ms)
            }
            PendingRpc::RoomComment { call, change } => {
                group_call_stream::on_comment_result(self, call, change, body, now_ms);
            }
            PendingRpc::GetGroupCallRtmpUrl { target, action } => {
                group_call_stream::rtmp::received(self, target, action, body);
            }
            PendingRpc::Push(change) => {
                push::result(self, change, Some(body));
            }
            PendingRpc::CheckChatInvite { seq, hash } => {
                deep_link_preview::on_check_chat_invite_result(self, seq, hash, body);
            }
            PendingRpc::ResolveDeepLink { seq, target } => {
                deep_link_preview::on_resolved_deep_link(self, seq, *target, body);
            }
            PendingRpc::CheckStickerPack {
                seq,
                short_name,
                kind,
            } => {
                deep_link_preview::on_check_sticker_pack_result(self, seq, short_name, kind, body);
            }
            PendingRpc::ResolveBusinessLink { seq } => {
                deep_link_preview::business_link(self, seq, body);
            }
            PendingRpc::AuctionLink { seq, slug } => {
                deep_link_preview::auction_link(self, seq, slug, body);
            }
            PendingRpc::CheckGiftCode { seq } => gift::checked(self, seq, body),
            PendingRpc::ApplyGiftCode { seq } => gift::applied(self, seq, body, now_ms),
            PendingRpc::DeepLinkCheckFolderInvite { seq, slug } => {
                deep_link_preview::on_check_folder_invite_result(self, seq, slug, body);
            }
            PendingRpc::CheckStoryLink {
                seq,
                username,
                peer_chat,
                story_id,
            } => {
                deep_link_preview::on_check_story_result(
                    self, seq, username, peer_chat, story_id, body,
                );
            }
            PendingRpc::DeepLinkStartBot { seq, peer_chat } => {
                deep_link_preview::on_bot_started(self, seq, peer_chat, body, now_ms);
            }
            PendingRpc::InstallStickerPack { seq, short_name } => {
                deep_link_preview::on_sticker_pack_installed(self, seq, &short_name, body);
            }
            PendingRpc::DeepLinkJoinFolderInvite { seq, slug } => {
                deep_link_preview::on_folder_invite_joined(self, seq, &slug, body, now_ms);
            }
            PendingRpc::GetCommonChats { chat, seq, page } => {
                extended_profile::on_common_chats_result(self, chat, seq, page, body);
            }
            PendingRpc::GetSavedMusic { chat, seq } => {
                extended_profile::on_saved_music_result(self, chat, seq, body);
            }
            PendingRpc::SaveProfileMusic { doc_id, action } => {
                extended_profile::on_save_music_result(self, doc_id, action, body);
            }
            PendingRpc::UploadContactProfilePhoto { user_id, action } => {
                extended_profile::on_contact_photo_result(self, user_id, action, body);
            }
            PendingRpc::AcceptSuggestedProfilePhoto { chat, message_id } => {
                extended_profile::on_accept_suggested_profile_photo_result(
                    self, chat, message_id, body,
                );
            }
            PendingRpc::BusinessZone(seq) => business_zone::finish(self, seq, Some(body)),
            PendingRpc::StatusChoices(seq) => emoji_status::finish(self, seq, Some(body)),
            PendingRpc::GetSelfExtendedProfile { seq } => {
                extended_profile::on_self_extended_result(self, seq, body);
            }
            PendingRpc::BusinessTimezones => business_hours::zones(self, Some(body)),
            PendingRpc::UpdateBusinessHours(hours) => business_hours::finish(self, hours, body),
            PendingRpc::UpdateBusinessAddress(address) => {
                business_address::finish(self, address, body);
            }
            PendingRpc::UpdateBusinessReply(change) => business_reply::finish(self, change, body),
            PendingRpc::UpdateBirthday { birthday } => {
                extended_profile::on_update_birthday_result(self, birthday, body);
            }
            PendingRpc::UpdatePersonalChannel { summary } => {
                extended_profile::on_update_personal_channel_result(self, *summary, body);
            }
            PendingRpc::UpdateAccountColor { target, next } => {
                extended_profile::on_update_color_result(self, target, next, body);
            }
            PendingRpc::UpdateAccountEmojiStatus { next } => {
                extended_profile::on_update_emoji_status_result(self, next, body);
            }
            PendingRpc::TranscribeAudio {
                seq,
                chat,
                message_id,
            } => {
                transcribe_translate::on_transcribe_audio_result(self, seq, chat, message_id, body);
            }
            PendingRpc::RateTranscribedAudio => {}
            PendingRpc::TranslateMessage {
                seq,
                chat,
                message_id,
                target_lang,
            } => {
                transcribe_translate::on_translate_message_result(
                    self,
                    seq,
                    chat,
                    message_id,
                    target_lang,
                    body,
                );
            }
            PendingRpc::TranslateChatBatch {
                seq,
                chat,
                message_ids,
                target_lang,
            } => {
                transcribe_translate::on_translate_chat_batch_result(
                    self,
                    seq,
                    chat,
                    message_ids,
                    target_lang,
                    body,
                );
            }
            PendingRpc::TogglePeerTranslations { chat, action } => {
                transcribe_translate::on_toggle_peer_translations_result(self, chat, action, body);
            }
            PendingRpc::PreviewLink => composer_card::finish(self, req_msg_id, Some(body)),
            PendingRpc::GetWebPage { seq, requested_url } => {
                instant_view::on_webpage_response(self, seq, &requested_url, Ok(body));
            }
            PendingRpc::StartBot { seq } => {
                bot_interactions::on_bot_started(self, seq, body, now_ms);
            }
            PendingRpc::Giveaway(request) => giveaway::finish(self, request, Some(body)),
            PendingRpc::PaymentReceipt(seq) => payment_receipt::receive(self, seq, body),
            PendingRpc::StarPayment {
                chat,
                source,
                session,
            } => {
                checkout::stars::receive(self, (chat, source), session, body, now_ms);
            }
            PendingRpc::SavedPayment(request) => {
                checkout::provider::receive(self, request, body, now_ms)
            }
            PendingRpc::Checkout(seq) => checkout::receive(self, seq, body),
            PendingRpc::BotCallbackAnswer {
                seq,
                chat,
                message_id,
            } => {
                bot_interactions::on_bot_callback_answer(self, seq, chat, message_id, body);
            }
            PendingRpc::ResolveInlineBot { seq, username } => {
                bot_interactions::on_inline_bot_resolved(self, seq, &username, body);
            }
            PendingRpc::QueryInlineBot { seq, page } => {
                bot_interactions::on_inline_bot_results(self, seq, page, body);
            }
            PendingRpc::SendInlineBotResult => {
                bot_interactions::on_inline_result_sent(self, body, now_ms);
            }
            PendingRpc::ReadEphemeralMediaContents { chat, message_id } => {
                ephemeral_media::on_read_contents_result(self, chat, message_id);
            }
            PendingRpc::GetAvailableEffects => {
                effects_dice_emoji::on_available_effects(self, body);
            }
            PendingRpc::SendDice { chat, random_id } => {
                effects_dice_emoji::on_send_dice_result(self, chat, random_id, body, now_ms);
            }
            PendingRpc::GetEmojiStickers => {
                effects_dice_emoji::on_emoji_stickers(self, body);
            }
            PendingRpc::GetFeaturedEmojiStickers => {
                effects_dice_emoji::on_featured_emoji_stickers(self, body);
            }
            PendingRpc::SearchEmojiStickerSets { seq } => {
                effects_dice_emoji::on_search_emoji_packs(self, seq, body);
            }
            PendingRpc::SearchCustomEmoji { seq } => {
                effects_dice_emoji::on_search_custom_emoji(self, seq, body);
            }
            PendingRpc::ResolveSearchedCustomEmojis { seq } => {
                effects_dice_emoji::on_resolved_searched_custom_emojis(self, seq, body);
            }
            PendingRpc::InstallCustomEmojiPack { pack } => {
                effects_dice_emoji::on_install_custom_emoji_pack(self, pack, body);
            }
            PendingRpc::UninstallCustomEmojiPack { set_id } => {
                if matches!(bool::from_bytes(body), Ok(true)) {
                    effects_dice_emoji::on_uninstall_custom_emoji_pack(self, set_id);
                }
            }
            PendingRpc::RequestUrlAuth { seq, target } => {
                bot_extensions::on_request_url_auth(self, seq, target, body);
            }
            PendingRpc::AcceptUrlAuth { seq, fallback_url } => {
                bot_extensions::on_accept_url_auth(self, seq, fallback_url, body);
            }
            PendingRpc::SendBotRequestedPeer { seq, count } => {
                bot_extensions::on_requested_peers_sent(self, seq, count, body, now_ms);
            }
            PendingRpc::GetGameHighScores { seq } => {
                bot_extensions::on_game_high_scores(self, seq, body);
            }
            PendingRpc::LaunchGameCallback { seq } => {
                bot_extensions::on_launch_game_callback(self, seq, body);
            }
            PendingRpc::SetGameScore { seq, score } => {
                bot_extensions::on_game_score_updated(self, seq, score, body, now_ms);
            }
            PendingRpc::ShareGameScore => {
                bot_extensions::on_game_score_shared(self, body, now_ms);
            }
            PendingRpc::GetEmojiKeywordsLanguages { seq } => {
                emoji_suggestions::on_keywords_languages(self, seq, body);
            }
            PendingRpc::GetEmojiKeywords { seq } => {
                emoji_suggestions::on_keywords_difference(self, seq, body);
            }
            PendingRpc::GetEmojiGroups { seq, kind } => {
                emoji_suggestions::on_emoji_groups(self, seq, kind, body);
            }
            PendingRpc::GetStickersByEmoticon { seq, emoticon } => {
                emoji_suggestions::on_stickers_by_emoticon(self, seq, &emoticon, body);
            }
            PendingRpc::GetAutoDownloadSettings { seq } => {
                data_usage::on_settings_loaded(self, seq, body);
            }
            PendingRpc::SaveAutoDownloadSettings { seq, network } => {
                data_usage::on_rules_saved(self, seq, network, body);
            }
            PendingRpc::GetNearestDcDiag { seq } => {
                proxy_diagnostics::on_nearest_dc_diag(self, seq, body, now_ms);
            }
            PendingRpc::CheckHistoryImport { seq } => {
                data_portability::on_history_import_checked(self, seq, body);
            }
            PendingRpc::CheckHistoryImportPeer { seq } => {
                data_portability::on_history_import_peer_checked(self, seq, body);
            }
            PendingRpc::InitHistoryImport { seq, target_chat } => {
                data_portability::on_history_import_initialized(self, seq, target_chat, body);
            }
            PendingRpc::StartHistoryImport {
                seq,
                target_chat,
                import_id,
            } => {
                data_portability::on_history_import_started(self, seq, target_chat, import_id);
            }
        }
    }

    fn handle_rpc_error(&mut self, req_msg_id: i64, pending: PendingRpc, error: RpcErrorInfo) {
        if error.is_auth_key_invalid() {
            proxy_diagnostics::note_stale_access(self, error.message.clone());
            auth::clear_local_auth_state(self);
            self.status_banner = Some(error.to_string());
            self.mark_dirty();
            return;
        }
        if let PendingRpc::SendText { chat, .. }
        | PendingRpc::SendMedia { chat, .. }
        | PendingRpc::SendDice { chat, .. }
        | PendingRpc::SendLiveLocation { chat, .. } = &pending
        {
            slow_mode::rejected(self, *chat, &error);
        }
        if let PendingRpc::EditMessage {
            chat, message_id, ..
        } = &pending
        {
            self.mark_dirty_slices(DirtySlices::MESSAGES);
            match error.message.as_str() {
                "MESSAGE_NOT_MODIFIED" => {
                    interrupted_edits::finish(self, *chat, *message_id);
                    return;
                }
                "MESSAGE_ID_INVALID" => interrupted_edits::finish(self, *chat, *message_id),
                _ => {}
            }
        }
        match pending {
            PendingRpc::SupersededEdit => return,
            PendingRpc::PreviewLink => {
                composer_card::finish(self, req_msg_id, None);
                return;
            }
            PendingRpc::Inactivity(request) => {
                request.fail(self, &error.message);
                return;
            }
            PendingRpc::ScheduledHistory | PendingRpc::ScheduledChange(..) => {
                scheduled::fail(self, req_msg_id, format_rpc_error(&error));
                return;
            }
            PendingRpc::ScheduleAttachment(request) => {
                outgoing::scheduled_upload::on_error(self, request, &error);
                return;
            }
            PendingRpc::ScheduleText { request, .. } => {
                scheduled_text::fail_for(self, request.target, format_rpc_error(&error));
                return;
            }
            PendingRpc::DiscussionSearch(_) => {
                discussion::search::fail(self, crate::model::SearchPhase::Failed);
                return;
            }
            PendingRpc::Discussion(request) => {
                if matches!(request, discussion::Request::Send(_))
                    && let Some(chat) = self.discussion.as_ref().and_then(|s| s.view.group_chat)
                {
                    slow_mode::rejected(self, chat, &error);
                }
                discussion::fail(self, format_rpc_error(&error));
                return;
            }
            PendingRpc::DownloadPart { job_id } => {
                if let Some(target_dc) = self.media.on_download_error(job_id, &error) {
                    transfers::ensure_media_link(self, target_dc);
                }
                return;
            }
            PendingRpc::QueueTrack(_) | PendingRpc::ConfirmLocation { .. } => return,
            PendingRpc::ResumeDownload => {
                downloads::restore::failed(self, req_msg_id);
                return;
            }
            PendingRpc::RenewFileReference { job_id, .. } => {
                log::warn!("the message of a stream did not come: {error}");
                self.media.fail_download(job_id);
                return;
            }
            PendingRpc::GetCdnFileHashes { job_id } | PendingRpc::ReuploadCdnFile { job_id } => {
                log::warn!("CDN home-DC RPC failed for download {job_id}: {error}");
                self.media.fail_download(job_id);
                return;
            }
            // A failed optional capability query leaves the primary file playing.
            PendingRpc::VideoQualities { .. } => return,
            PendingRpc::InvoicePhoto(id) => {
                invoice_photos::fail(self, id);
                return;
            }
            PendingRpc::GetConfig => {
                transfers::on_config_error(self, &error);
                return;
            }
            PendingRpc::UploadPart { job_id } => {
                if let Some(payload) = self.media.on_upload_error(job_id) {
                    transfers::on_upload_payload_error(self, payload);
                }
                self.status_banner = Some(format_rpc_error(&error));
                self.mark_dirty();
                return;
            }
            PendingRpc::ExportAuthorization { dc_id } => {
                transfers::on_export_auth_error(self, dc_id);
                return;
            }
            PendingRpc::GetDialogs { mode } => {
                if matches!(
                    mode,
                    DialogPageMode::ArchivedInitial | DialogPageMode::ArchivedAppend
                ) {
                    self.archived_dialogs_loading = false;
                } else {
                    self.dialogs_loading = false;
                }
                if mode == DialogPageMode::Initial {
                    device_locations::resume_stops(self);
                }
                notifications::resume(self);
                log::warn!("messages.getDialogs failed: {error}");
                self.status_banner = Some(format_rpc_error(&error));
                self.mark_dirty();
                return;
            }
            PendingRpc::SaveDraft(write) => {
                write.failed(self);
                return;
            }
            PendingRpc::DialogMark(request) => {
                request.fail(self);
                return;
            }
            PendingRpc::InboxReply(link) => {
                notifications::inbox::receive(self, link, None);
                return;
            }
            PendingRpc::AlertTopic(chat, id) => {
                notifications::topic::receive(self, chat, id, None);
                return;
            }
            PendingRpc::NotificationRead(link) => {
                notifications::read::receive(self, link, None);
                return;
            }
            PendingRpc::NotificationThread(link) => {
                notifications::thread::receive(self, link, None);
                return;
            }
            PendingRpc::NotificationPeer(link) => {
                notifications::peer(self, link, None);
                return;
            }
            PendingRpc::GetPeerDialogs | PendingRpc::GetChannelParticipants { .. } => {
                log::debug!("optional dialog/participant fetch failed: {error}");
                return;
            }
            PendingRpc::RefreshPaidPreviews => return,
            PendingRpc::GetHistory { chat, offset_id } => {
                self.fail_history(chat, None, offset_id, &error);
                return;
            }
            PendingRpc::PeekHistory { chat } => {
                sync::on_peek_history_error(self, chat, format_rpc_error(&error));
                return;
            }
            PendingRpc::LoadPinnedMessages { chat, topic_id, .. } => {
                pinned::on_load_error(self, chat, topic_id, &error);
                return;
            }
            PendingRpc::UpdatePinnedMessage(rollback) => {
                pinned::on_update_pin_error(self, rollback, &error);
                return;
            }
            PendingRpc::UnpinAllMessages {
                chat,
                topic_id,
                step,
            } => {
                pinned::on_unpin_all_error(self, chat, topic_id, step, &error);
                return;
            }
            PendingRpc::Saved(job) => saved::failed(self, job),
            PendingRpc::ReadSavedTags { .. } | PendingRpc::WriteSavedTags(_) => {
                self.status_banner = Some(
                    match error.message.as_str() {
                        "PREMIUM_ACCOUNT_REQUIRED" => {
                            "Telegram Premium is required to add saved tags."
                        }
                        "REACTIONS_TOO_MANY" => "Remove another tag before adding this one.",
                        _ => "Telegram could not change the saved tags.",
                    }
                    .to_owned(),
                );
                self.mark_dirty_slices(DirtySlices::BANNER);
                return;
            }
            PendingRpc::LoadMentionCandidates { .. } => {
                return;
            }
            PendingRpc::SearchMembers { chat } => {
                if matches!(
                    error.message.as_str(),
                    "CHAT_ADMIN_REQUIRED" | "CHANNEL_PRIVATE" | "USER_NOT_PARTICIPANT"
                ) {
                    member_directory::restricted(self, chat);
                } else {
                    member_directory::failed(self, chat);
                }
                return;
            }
            PendingRpc::SearchGlobal | PendingRpc::CheckPublicPostSearch => {
                global_search::failed(self, &error.message);
                return;
            }
            PendingRpc::SearchContacts | PendingRpc::SearchDirectory => {
                sync::directory_error(self, &pending);
                return;
            }
            PendingRpc::SearchChatMessages { chat, query } => {
                chat_tools::on_chat_search_error(self, chat, &query);
                return;
            }
            PendingRpc::Calendar { .. } => {
                calendar::failed(self);
                return;
            }
            PendingRpc::JumpToMessage {
                chat,
                target_id,
                quote: Some(origin),
            } => {
                origin.failed(self, chat, target_id);
                return;
            }
            PendingRpc::JumpToDate(_) | PendingRpc::JumpToMessage { .. } => {
                self.status_banner = Some(format_rpc_error(&error));
                self.mark_dirty();
                return;
            }
            PendingRpc::LoadUnreadAlerts {
                chat,
                topic_id,
                kind,
                ..
            } => {
                unread_alerts::on_load_page_error(self, chat, topic_id, kind, &error);
                return;
            }
            PendingRpc::ReadMessageContents {
                chat,
                topic_id,
                message_id,
            } => {
                unread_alerts::on_read_contents_error(self, chat, topic_id, message_id, &error);
                return;
            }
            PendingRpc::ReadAllUnreadAlerts {
                chat,
                topic_id,
                kind,
                ..
            } => {
                unread_alerts::on_read_all_error(self, chat, topic_id, kind, &error);
                return;
            }
            PendingRpc::PrepaidGiveaway(req) => {
                channel_boost::giveaway::failed(self, req, format_rpc_error(&error));
                return;
            }
            PendingRpc::ChannelBoost(req) => {
                channel_boost::failed(self, req, format_rpc_error(&error));
                return;
            }
            PendingRpc::PaidPrivateText(submission) => {
                private_text::failed(self, submission, &error);
                return;
            }
            PendingRpc::GetFullUser { chat, .. } => {
                contact_policy::failed(self, chat);
                chat_info::finish_info_loading(self, chat);
                return;
            }
            PendingRpc::GetFullChat { chat } | PendingRpc::GetFullChannelInfo { chat } => {
                chat_info::finish_info_loading(self, chat);
                return;
            }
            PendingRpc::GetCommonChats { .. }
            | PendingRpc::GetSavedMusic { .. }
            | PendingRpc::UploadContactProfilePhoto { .. }
            | PendingRpc::AcceptSuggestedProfilePhoto { .. }
            | PendingRpc::BusinessZone(_)
            | PendingRpc::StatusChoices(_)
            | PendingRpc::GetSelfExtendedProfile { .. }
            | PendingRpc::BusinessTimezones
            | PendingRpc::UpdateBusinessHours(_)
            | PendingRpc::UpdateBusinessAddress(_)
            | PendingRpc::UpdateBusinessReply(_)
            | PendingRpc::SaveProfileMusic { .. }
            | PendingRpc::UpdateBirthday { .. }
            | PendingRpc::UpdatePersonalChannel { .. }
            | PendingRpc::UpdateAccountColor { .. }
            | PendingRpc::UpdateAccountEmojiStatus { .. }
                if error.migrate_dc().is_some() =>
            {
                if let Some(target_dc) = error.migrate_dc() {
                    auth::handle_migration_error(self, &pending, target_dc);
                }
                return;
            }
            PendingRpc::StarReaction(req) => {
                star_reaction::fail(self, req, &error.message);
                return;
            }
            PendingRpc::GiftShop(req) => {
                gift_shop::fail(self, req, &error.message);
                return;
            }
            PendingRpc::ProfileGifts(seq) => {
                profile_gifts::failed(self, seq);
                return;
            }
            PendingRpc::GiftCollections(seq) => {
                profile_gifts::collections_failed(self, seq);
                return;
            }
            PendingRpc::GetCommonChats { chat, seq, .. } => {
                extended_profile::on_common_chats_failed(self, chat, seq, format_rpc_error(&error));
                return;
            }
            PendingRpc::GetSavedMusic { chat, seq } => {
                extended_profile::on_saved_music_error(self, chat, seq);
                return;
            }
            PendingRpc::UploadContactProfilePhoto { user_id, .. } => {
                extended_profile::on_contact_photo_error(self, user_id, &error);
                return;
            }
            PendingRpc::AcceptSuggestedProfilePhoto { .. } => {
                extended_profile::on_accept_suggested_profile_photo_error(self, &error);
                return;
            }
            PendingRpc::BusinessZone(seq) => {
                business_zone::finish(self, seq, None);
                return;
            }
            PendingRpc::StatusChoices(seq) => {
                emoji_status::finish(self, seq, None);
                return;
            }
            PendingRpc::GetSelfExtendedProfile { seq } => {
                extended_profile::on_self_extended_error(self, seq, &error);
                return;
            }
            PendingRpc::BusinessTimezones => {
                business_hours::zones(self, None);
                return;
            }
            PendingRpc::UpdateBusinessHours(_)
            | PendingRpc::UpdateBusinessAddress(_)
            | PendingRpc::UpdateBusinessReply(_)
            | PendingRpc::SaveProfileMusic { .. }
            | PendingRpc::UpdateBirthday { .. }
            | PendingRpc::UpdatePersonalChannel { .. }
            | PendingRpc::UpdateAccountColor { .. }
            | PendingRpc::UpdateAccountEmojiStatus { .. } => {
                extended_profile::on_self_mutation_error(self, &error);
                return;
            }
            PendingRpc::LoadSharedMedia { chat, tab, before } => {
                chat_info::finish_shared_loading(self, chat, tab, before);
                return;
            }
            PendingRpc::ReportMessages { chat, message_ids } => {
                reporting::on_message_report_error(self, chat, &message_ids, &error);
                return;
            }
            PendingRpc::ReportPeer { chat, .. } => {
                reporting::on_peer_report_error(self, chat, &error);
                return;
            }
            PendingRpc::AccountBlock(request) => {
                request.fail(self);
                return;
            }
            PendingRpc::UpdateChannelMembership { .. } => {
                self.status_banner = Some(
                    match error.message.as_str() {
                        "INVITE_REQUEST_SENT" => "Your request to join is awaiting approval.",
                        "CHANNEL_INVALID" | "CHANNEL_PRIVATE" => "This chat is unavailable.",
                        "USER_CREATOR" => "Transfer ownership before leaving this chat.",
                        _ => "Telegram could not change your membership. Try again.",
                    }
                    .into(),
                );
                self.mark_dirty();
                return;
            }
            PendingRpc::CreateChat | PendingRpc::ResolveUsername { .. } => {
                self.status_banner = Some(format_rpc_error(&error));
                self.mark_dirty();
                return;
            }
            PendingRpc::Websites(_) => {
                websites::failed(self);
                return;
            }
            PendingRpc::ImportChatInvite { seq }
            | PendingRpc::DeepLinkStartBot { seq, .. }
            | PendingRpc::InstallStickerPack { seq, .. }
            | PendingRpc::DeepLinkJoinFolderInvite { seq, .. }
                if error.migrate_dc().is_none() =>
            {
                if self.deep_link_preview.is_open() {
                    deep_link_preview::on_action_error(self, seq, &error);
                } else if seq == self.deep_link_seq {
                    self.status_banner = Some(format_rpc_error(&error));
                    self.mark_dirty();
                }
                return;
            }
            PendingRpc::InvitePayment { seq, .. } => {
                invite_payment::failed(self, seq, &error.message);
                return;
            }
            PendingRpc::CheckGiftCode { seq } if error.migrate_dc().is_none() => {
                gift::unavailable(self, seq);
                return;
            }
            PendingRpc::ApplyGiftCode { seq } if error.migrate_dc().is_none() => {
                gift::failed(self, seq, &error.message);
                return;
            }
            PendingRpc::CheckChatInvite { seq, .. }
            | PendingRpc::ResolveDeepLink { seq, .. }
            | PendingRpc::CheckStickerPack { seq, .. }
            | PendingRpc::AuctionLink { seq, .. }
            | PendingRpc::ResolveBusinessLink { seq }
            | PendingRpc::DeepLinkCheckFolderInvite { seq, .. }
            | PendingRpc::CheckStoryLink { seq, .. }
                if error.migrate_dc().is_none() =>
            {
                deep_link_preview::on_load_error(self, seq, &error);
                return;
            }
            PendingRpc::DeleteMessagesHistory { .. }
            | PendingRpc::DeleteChannelHistory { .. }
            | PendingRpc::FlushSecretHistory { .. } => {
                history_cleanup::on_delete_history_error(self, &error);
                return;
            }
            PendingRpc::SetChatHistoryTtl { .. } => {
                history_cleanup::on_chat_ttl_error(self, &error);
                return;
            }
            PendingRpc::GetDefaultHistoryTtl | PendingRpc::SetDefaultHistoryTtl { .. } => {
                history_cleanup::on_default_history_ttl_error(self, &error);
                return;
            }
            PendingRpc::SubscriptionChange(key) => {
                subscription_change::finish(self, key, None);
                return;
            }
            PendingRpc::StarsSubscriptions(seq) => {
                stars_history::subscriptions_failed(self, seq);
                return;
            }
            PendingRpc::StarsHistory(seq) => {
                stars_history::failed(self, seq);
                return;
            }
            PendingRpc::AccountLimits(seq) => account_limits::finish(self, seq, None),
            PendingRpc::LiveCommentPolicy => return,
            // Optional placements cannot turn a healthy chat into a failed channel.
            PendingRpc::SponsoredList(_)
            | PendingRpc::SponsoredVideo(_)
            | PendingRpc::SearchPlacements => return,
            PendingRpc::SponsoredReport(ref key) => {
                sponsored::failure(self, key, &error.message);
                return;
            }
            PendingRpc::QuickReplies(seq, _) => quick_replies::failed(self, seq, &error.message),
            PendingRpc::BotChat(request) => {
                bot_chat::failed(self, request.revision);
                return;
            }
            PendingRpc::BusinessBots(seq) => {
                business_bots::failed(self, seq);
                return;
            }
            PendingRpc::BusinessLinks(seq, _) => {
                business_links::failed(self, seq, &error.message);
                return;
            }
            PendingRpc::StarsBalance(seq) => {
                stars_balance::failed(self, seq);
                return;
            }
            PendingRpc::Devices(request) => {
                devices::on_rpc_error(self, request, &error);
                return;
            }
            PendingRpc::ClosePoll => {
                polls::on_poll_action_error(self, "Close poll", &error);
                return;
            }
            PendingRpc::AddPollAnswer => {
                polls::on_poll_action_error(self, "Add poll option", &error);
                return;
            }
            PendingRpc::GetPollResults => {
                polls::on_poll_action_error(self, "Refresh poll results", &error);
                return;
            }
            PendingRpc::GetPollVotes { request_id, .. } => {
                polls::on_poll_votes_rpc_error(self, request_id, &error);
                return;
            }
            PendingRpc::ForwardMessage(delivery) => {
                forwarding::on_error(self, delivery, &error);
                return;
            }
            PendingRpc::ToggleDialogPin(pending) => {
                dialog_batch::on_toggle_pin_error(self, *pending, &error);
                return;
            }
            PendingRpc::ReorderPinnedDialogs {
                folder_id,
                previous_order,
            } => {
                dialog_batch::on_reorder_pinned_error(self, folder_id, previous_order, &error);
                return;
            }
            PendingRpc::BatchArchiveChunk(pending) => {
                dialog_batch::on_batch_archive_error(self, *pending, &error);
                return;
            }
            PendingRpc::BatchDialogItem { batch_id, chat, .. } => {
                dialog_batch::on_batch_item_error(self, batch_id, chat, &error);
                return;
            }
            PendingRpc::BatchClearChunk(pending) => {
                dialog_batch::on_batch_item_error(self, pending.batch_id, pending.chat, &error);
                return;
            }
            PendingRpc::SaveContact(_) => {
                contacts_manage::on_save_contact_error(self, &error);
                return;
            }
            PendingRpc::DeleteContact { .. } => {
                contacts_manage::on_delete_contact_error(self, &error);
                return;
            }
            PendingRpc::ImportContacts { .. } => {
                contacts_manage::on_import_contacts_error(self, &error);
                return;
            }
            PendingRpc::SavedContacts(request) => {
                contacts_manage::saved::failed(self, request, &error);
                return;
            }
            PendingRpc::ContactRemoval(request) => {
                contacts_manage::removal::failed(self, request, &error);
                return;
            }
            PendingRpc::GetPrivacy { .. } => {
                privacy::on_get_privacy_error(self, &error);
                return;
            }
            PendingRpc::SetPrivacy { .. } => {
                privacy::on_set_privacy_error(self, &error);
                return;
            }
            PendingRpc::DiscussionLink { chat, step } => {
                chat_settings::links::on_error(self, chat, step, &error);
                return;
            }
            PendingRpc::GetChatSettings { chat } => {
                chat_settings::on_full_settings_error(self, chat, &error);
                return;
            }
            PendingRpc::CheckChatUsername { chat, username } => {
                chat_settings::on_check_username_error(self, chat, username, &error);
                return;
            }
            PendingRpc::EditChatTitle { chat, .. }
            | PendingRpc::EditChatAbout { chat, .. }
            | PendingRpc::UpdateChatUsername { chat, .. }
            | PendingRpc::TogglePreHistoryHidden { chat, .. }
            | PendingRpc::ToggleSignatures { chat, .. }
            | PendingRpc::ToggleNoForwards { chat, .. }
            | PendingRpc::MigrateChat { chat } => {
                chat_settings::on_mutation_error(self, chat, &error);
                return;
            }
            PendingRpc::ChecklistMutation { action, .. } => {
                checklists::on_mutation_error(self, action, &error);
                return;
            }
            PendingRpc::GetExportedChatInvites { chat, .. }
            | PendingRpc::GetChatInviteImporters { chat, .. }
            | PendingRpc::ExportChatInvite { chat }
            | PendingRpc::DeleteExportedChatInvite { chat, .. } => {
                invite_links::on_invite_rpc_error(self, chat, &error);
                return;
            }
            PendingRpc::EditExportedChatInvite(pending) => {
                invite_links::on_invite_rpc_error(self, pending.chat, &error);
                return;
            }
            PendingRpc::HideChatJoinRequest(pending) => {
                invite_links::on_invite_rpc_error(self, pending.chat, &error);
                return;
            }
            PendingRpc::HideAllChatJoinRequests(pending) => {
                invite_links::on_invite_rpc_error(self, pending.chat, &error);
                return;
            }
            PendingRpc::GetTopPeers(pending) => {
                top_peers::on_top_peers_error(self, &pending, &error);
                return;
            }
            PendingRpc::ResetTopPeerRating { removed } => {
                top_peers::on_reset_rating_error(self, *removed, &error);
                return;
            }
            PendingRpc::ToggleTopPeers(pending) => {
                top_peers::on_toggle_top_peers_error(self, *pending, &error);
                return;
            }
            PendingRpc::GetSendAs { chat } => {
                send_as::on_get_send_as_error(self, chat, &error);
                return;
            }
            PendingRpc::SaveDefaultSendAs { chat, previous, .. } => {
                send_as::on_save_default_error(self, chat, previous, &error);
                return;
            }
            PendingRpc::GetNotifySettings(pending) => {
                notify_settings::on_load_error(self, *pending, &error);
                return;
            }
            PendingRpc::UpdateNotifyConfig(pending) => {
                notify_settings::on_update_error(self, *pending, &error);
                return;
            }
            PendingRpc::GetNotifyExceptions { category, seq } => {
                notify_settings::on_exceptions_error(self, category, seq, &error);
                return;
            }
            PendingRpc::ResetPeerNotifyException(chat) => {
                notify_settings::on_reset_peer_exception_error(self, chat, &error);
                return;
            }
            PendingRpc::ResetNotifySettings => {
                notify_settings::on_reset_all_error(self, &error);
                return;
            }
            PendingRpc::Push(change) => {
                push::result(self, change, None);
                return;
            }
            PendingRpc::GetReactionsNotifySettings => {
                notify_settings::on_reactions_load_error(self, &error);
                return;
            }
            PendingRpc::SetReactionsNotifySettings => {
                notify_settings::on_reactions_update_error(self, &error);
                return;
            }
            PendingRpc::RingtoneLimits => return,
            PendingRpc::GetSavedRingtones => {
                ringtones::on_load_ringtones_error(self, &error);
                return;
            }
            PendingRpc::UploadRingtone => {
                ringtones::on_upload_ringtone_error(self, &error);
                return;
            }
            PendingRpc::SaveRingtone { .. } => {
                ringtones::on_save_ringtone_error(self, &error);
                return;
            }
            PendingRpc::LoadCallHistory { seq, filter, .. } => {
                call_history::on_load_call_history_error(self, seq, filter, &error);
                return;
            }
            PendingRpc::SetCallRating { call_id, .. } => {
                call_history::on_set_call_rating_error(self, call_id, &error);
                return;
            }
            PendingRpc::SaveCallDebug { call_id } => {
                call_history::on_save_call_debug_error(self, call_id, &error);
                return;
            }
            PendingRpc::Broadcast { id } => {
                broadcast::rpc_error(self, id, &error);
                return;
            }
            PendingRpc::Conference(request) => {
                conference::rejected(self, request, &error);
                return;
            }
            PendingRpc::CreateConferenceCall { seq } | PendingRpc::GetGroupCall { seq, .. } => {
                group_calls::on_sequenced_group_call_error(self, seq, &error);
                return;
            }
            PendingRpc::ConferenceCamera(request) => {
                room_audio::camera::rejected(self, request, &error);
                return;
            }
            PendingRpc::RoomPresentation(request) => {
                room_audio::screen_share::rejected(self, request, &error);
                return;
            }
            PendingRpc::ConferenceVideo(request) => {
                room_audio::viewer::response(self, request, None);
                return;
            }
            PendingRpc::RoomSpeakers(visit) => {
                room_audio::sources::response(self, visit, None);
                return;
            }
            PendingRpc::RoomMicrophone(request) => {
                room_audio::rejected(self, request.visit, &error);
                return;
            }
            PendingRpc::JoinGroupCall { seq } => {
                group_calls::connection::rejected(self, seq, &error);
                return;
            }
            PendingRpc::ToggleGroupCallRecord(request)
            | PendingRpc::ConfirmGroupCallRecord(request) => {
                group_calls::recording::failed(self, request, format_rpc_error(&error));
                return;
            }
            PendingRpc::ModerateLiveComment(review) => {
                group_call_stream::moderation::failed(
                    self,
                    review.source,
                    format_rpc_error(&error),
                );
                return;
            }
            PendingRpc::RoomComment { call, .. } => {
                if self
                    .group_call
                    .room
                    .as_ref()
                    .is_some_and(|room| room.call_ref == call)
                {
                    group_calls::on_group_call_error(self, &error);
                }
                return;
            }
            PendingRpc::CreateGroupCall { .. }
            | PendingRpc::LeaveGroupCall { .. }
            | PendingRpc::DiscardGroupCall { .. }
            | PendingRpc::GetGroupCallParticipants { .. }
            | PendingRpc::EditGroupCallParticipant { .. }
            | PendingRpc::ExportGroupCallInvite { .. }
            | PendingRpc::ToggleGroupCallSettings { .. }
            | PendingRpc::StartScheduledGroupCall { .. }
            | PendingRpc::ToggleGroupCallStartSubscription { .. } => {
                group_calls::on_group_call_error(self, &error);
                return;
            }
            PendingRpc::GetGroupCallRtmpUrl { target, .. } => {
                group_call_stream::rtmp::failed(self, target, format_rpc_error(&error));
                return;
            }
            PendingRpc::GetWebPage { seq, requested_url } => {
                instant_view::on_webpage_response(self, seq, &requested_url, Err(&error));
                return;
            }
            PendingRpc::RequestPasswordRecovery { .. } => {
                two_step::on_request_login_recovery_error(self, &error);
                return;
            }
            PendingRpc::RecoverPassword => {
                two_step::on_recover_password_error(self, &error);
                return;
            }
            PendingRpc::GetTwoStepSettings { seq } => {
                two_step::on_load_settings_error(self, seq, &error);
                return;
            }
            PendingRpc::GetPasswordForTwoStepMutation(mutation) => {
                two_step::on_mutation_challenge_error(self, *mutation, &error);
                return;
            }
            PendingRpc::UpdateTwoStepSettings(_) => {
                two_step::on_update_settings_error(self, &error);
                return;
            }
            PendingRpc::ConfirmTwoStepEmail
            | PendingRpc::ResendTwoStepEmail
            | PendingRpc::CancelTwoStepEmail => {
                two_step::on_email_action_error(self, &error);
                return;
            }
            PendingRpc::SendChangePhoneCode { seq, .. }
            | PendingRpc::ResendChangePhoneCode { seq, .. }
            | PendingRpc::ConfirmChangePhone { seq, .. } => {
                account_lifecycle::on_phone_change_error(self, seq, &error);
                return;
            }
            PendingRpc::CancelChangePhoneCode => return,
            PendingRpc::GetPasswordForAccountDelete { seq, .. }
            | PendingRpc::DeleteAccount { seq } => {
                account_lifecycle::on_delete_account_error(self, seq, &error);
                return;
            }
            PendingRpc::AntiSpamConfig(_) => return,
            PendingRpc::GetAdminLogFull { chat, generation } => {
                admin_log::on_load_error(self, chat, generation, &error);
                return;
            }
            PendingRpc::GetAdminLog(pending) => {
                admin_log::on_load_error(self, pending.chat, pending.generation, &error);
                return;
            }
            PendingRpc::ChannelRevenue { chat, seq } => {
                channel_revenue::finish(self, chat, seq, None);
                return;
            }
            PendingRpc::GetBroadcastStats { chat, seq }
            | PendingRpc::GetMegagroupStats { chat, seq } => {
                chat_stats::on_overview_error(self, chat, seq, &error);
                return;
            }
            PendingRpc::LoadStatsAsyncGraph { slot, seq } => {
                chat_stats::on_async_graph_error(self, slot, seq, &error);
                return;
            }
            PendingRpc::GetMessageStats {
                chat,
                message_id,
                seq,
            }
            | PendingRpc::GetMessagePublicForwards {
                chat,
                message_id,
                seq,
                ..
            } => {
                chat_stats::on_message_stats_error(self, chat, message_id, seq, &error);
                return;
            }
            PendingRpc::GetChannelRecommendations { seq } => {
                community_discovery::on_recommendations_error(self, seq, &error);
                return;
            }
            PendingRpc::GetFeedSettings { seq }
            | PendingRpc::GetFeedMessages { seq }
            | PendingRpc::GetFeedForYou { seq }
            | PendingRpc::GetFeedInterestCategories { seq }
            | PendingRpc::GetFeedHiddenChannels { seq }
            | PendingRpc::SetFeedSettings { seq }
            | PendingRpc::FeedPostFeedback { seq } => {
                channel_feed::on_feed_error(self, seq, &error);
                return;
            }
            PendingRpc::GetAdminedBots
            | PendingRpc::CreateDelegatedBot
            | PendingRpc::SetBotInfo { .. }
            | PendingRpc::SetBotSettings { .. }
            | PendingRpc::ExportBotToken { .. } => {
                bot_management::on_rpc_error(self, &format_rpc_error(&error));
                return;
            }
            PendingRpc::AssignGuardBot { chat, .. } => {
                bot_management::on_guard_bot_error(self, chat, &format_rpc_error(&error));
                return;
            }
            PendingRpc::ComposeMessageWithAi { seq } => {
                ai_assist::on_compose_ai_error(self, seq, &format_rpc_error(&error));
                return;
            }
            PendingRpc::SummarizeText { seq } => {
                ai_assist::on_summarize_error(self, seq, &format_rpc_error(&error));
                return;
            }
            PendingRpc::GetJoinedCommunities { seq } => {
                community_discovery::on_communities_error(self, seq, &error);
                return;
            }
            PendingRpc::GetCommunityFull { community_id, seq } => {
                community_discovery::on_community_detail_error(self, community_id, seq, &error);
                return;
            }
            PendingRpc::ToggleDiscoveryMembership { seq, .. }
            | PendingRpc::ToggleCommunityCollapsed { seq, .. } => {
                community_discovery::on_action_error(self, seq, &error);
                return;
            }
            PendingRpc::GetAllStories { seq, .. } => {
                stories::on_tray_error(self, seq, &error);
                return;
            }
            PendingRpc::ReadStories
            | PendingRpc::IncrementStoryViews
            | PendingRpc::StoryReactionCounts { .. } => return,
            PendingRpc::LiveStory(request) => {
                story_extras::live::failed(self, request, format_rpc_error(&error));
                return;
            }
            PendingRpc::StartLiveStory { seq } => {
                story_extras::live::start_failed(self, seq, format_rpc_error(&error));
                return;
            }
            PendingRpc::SendStory { seq } => {
                stories::on_publish_error(self, seq, &error);
                return;
            }
            PendingRpc::CanSendStory { channel, seq } => {
                stories::on_can_send_story_error(self, channel, seq, &error);
                return;
            }
            PendingRpc::GetBoostsStatus { channel, seq } => {
                stories::on_boosts_status_error(self, channel, seq);
                return;
            }
            PendingRpc::GetStoriesCollection { seq, .. } => {
                stories::on_collection_error(self, seq, &error);
                return;
            }
            PendingRpc::GetStoryViewsList { seq, .. } => {
                stories::on_viewers_error(self, seq, &error);
                return;
            }
            PendingRpc::SendStoryReaction(_) => {
                stories::reaction_error(self, &error);
                return;
            }
            PendingRpc::EditStory(pending) => {
                stories::on_action_error(self, pending.seq, &error);
                return;
            }
            PendingRpc::ReplyToStory { seq }
            | PendingRpc::TogglePeerStoriesHidden { seq, .. }
            | PendingRpc::ReportStory { seq }
            | PendingRpc::DeleteStory { seq, .. }
            | PendingRpc::ToggleStoryHighlight { seq, .. } => {
                stories::on_action_error(self, seq, &error);
                return;
            }
            PendingRpc::ToggleAntiSpam { chat, .. }
            | PendingRpc::ReportAntiSpamFalsePositive { chat, .. } => {
                admin_log::on_mutation_error(self, chat, &error);
                return;
            }
            PendingRpc::GetModerationFull { chat }
            | PendingRpc::GetModerationParticipants { chat, .. } => {
                group_moderation::on_moderation_load_error(self, chat, &error);
                return;
            }
            PendingRpc::EditDefaultBannedRights { chat, .. }
            | PendingRpc::ToggleSlowMode { chat, .. }
            | PendingRpc::EditMemberRank { chat, .. }
            | PendingRpc::TransferOwnershipCommit { chat, .. } => {
                group_moderation::on_mutation_error(self, chat, &error);
                return;
            }
            PendingRpc::TransferOwnershipPassword(pending) => {
                group_moderation::on_mutation_error(self, pending.chat, &error);
                return;
            }
            PendingRpc::EditAdminRole(pending) | PendingRpc::EditBasicGroupAdmin(pending) => {
                group_moderation::on_mutation_error(self, pending.chat, &error);
                return;
            }
            PendingRpc::EditMemberBanned(pending) => {
                group_moderation::on_mutation_error(self, pending.chat, &error);
                return;
            }
            PendingRpc::CheckAccountUsername { seq, username } => {
                profile_media::on_check_username_error(self, seq, username, &error);
                return;
            }
            PendingRpc::UpdateAccountUsername { .. } => {
                profile_media::on_update_username_error(self, &error);
                return;
            }
            PendingRpc::ToggleAccountUsername { .. } => {
                profile_media::on_toggle_username_error(self, &error);
                return;
            }
            PendingRpc::ReorderAccountUsernames { .. } => {
                profile_media::on_reorder_usernames_error(self, &error);
                return;
            }
            PendingRpc::GetPublicProfilePhoto { seq } => {
                profile_media::on_public_photo(self, seq, None);
                return;
            }
            PendingRpc::GetProfilePhotos { seq, .. } => {
                profile_media::on_load_photos_error(self, seq, &error);
                return;
            }
            PendingRpc::UploadProfilePhoto { .. } | PendingRpc::UpdateProfilePhoto { .. } => {
                profile_media::on_photo_updated_error(self, &error);
                return;
            }
            PendingRpc::DeleteProfilePhotos { .. } => {
                profile_media::on_delete_photos_error(self, &error);
                return;
            }
            PendingRpc::GetArchiveSettings => {
                archive_snooze::on_archive_settings_load_error(self, &error);
                return;
            }
            PendingRpc::SetArchiveSettings => {
                archive_snooze::on_update_archive_settings_error(self, &error);
                return;
            }
            PendingRpc::SnoozeDialog { .. } => {
                archive_snooze::on_snooze_dialog_error(self, &error);
                return;
            }
            PendingRpc::SearchGroupMembers(pending) => {
                member_actions::on_search_error(self, *pending, &error);
                return;
            }
            PendingRpc::InviteMembers { chat, user_ids } => {
                member_actions::on_invite_members_error(self, chat, user_ids, &error);
                return;
            }
            PendingRpc::RemoveGroupMember { chat, .. } => {
                member_actions::on_remove_member_error(self, chat, &error);
                return;
            }
            PendingRpc::GetAllStickers
            | PendingRpc::GetStickerSet { .. }
            | PendingRpc::GetSavedGifs => {
                expressions::finish_expression_loading(self);
                return;
            }
            PendingRpc::GetFavedStickers
            | PendingRpc::GetRecentStickers
            | PendingRpc::FaveSticker { .. }
            | PendingRpc::ClearRecentStickers
            | PendingRpc::GetFeaturedStickers
            | PendingRpc::ReadFeaturedStickers
            | PendingRpc::SearchStickerSets { .. }
            | PendingRpc::InstallStickerSet { .. }
            | PendingRpc::UninstallStickerSet { .. }
            | PendingRpc::ReorderStickerSets { .. }
            | PendingRpc::UploadStickerPackMedia { .. }
            | PendingRpc::CreateStickerSet { .. }
            | PendingRpc::SaveGif { .. }
            | PendingRpc::ResolveGifBot { .. }
            | PendingRpc::SearchGifs { .. }
            | PendingRpc::SendInlineGif => {
                if let Some(target_dc) = error.migrate_dc() {
                    auth::handle_migration_error(self, &pending, target_dc);
                } else {
                    stickers_gifs::on_rpc_error(self, &error);
                }
                return;
            }
            PendingRpc::GetWallPapers
            | PendingRpc::SetChatWallPaper(_)
            | PendingRpc::SetChatTheme { .. } => {
                if let Some(target_dc) = error.migrate_dc() {
                    auth::handle_migration_error(self, &pending, target_dc);
                } else {
                    appearance_prefs::on_rpc_error(self, &error.message);
                }
                return;
            }
            PendingRpc::GetLangPackLanguages
            | PendingRpc::GetLangPack { .. }
            | PendingRpc::GetLangPackDifference { .. } => {
                if let Some(target_dc) = error.migrate_dc() {
                    auth::handle_migration_error(self, &pending, target_dc);
                } else {
                    localization::on_rpc_error(self, &error.message);
                }
                return;
            }
            PendingRpc::AgeCheck(request) => {
                age_check::finish(self, request, None);
                return;
            }
            PendingRpc::GetAttachMenuBots
            | PendingRpc::ToggleAttachMenuBot { .. }
            | PendingRpc::RequestMiniApp(_)
            | PendingRpc::ProlongMiniApp => {
                if let Some(target_dc) = error.migrate_dc() {
                    auth::handle_migration_error(self, &pending, target_dc);
                } else {
                    mini_apps::on_rpc_error(self, &error.message);
                }
                return;
            }
            PendingRpc::LoadPasskeys
            | PendingRpc::InitPasskeyRegistration
            | PendingRpc::RegisterPasskey
            | PendingRpc::DeletePasskey { .. } => {
                if let Some(target_dc) = error.migrate_dc() {
                    auth::handle_migration_error(self, &pending, target_dc);
                } else {
                    passkeys::on_rpc_error(self, &pending, &error);
                }
                return;
            }
            PendingRpc::InitPasskeyLogin | PendingRpc::FinishPasskeyLogin { .. } => {
                if error.is_password_needed() {
                    passkeys::on_password_needed_for_login(self);
                    self.pending_auth_retry = None;
                    auth::request_password_info(self);
                    self.mark_dirty();
                } else if let Some(target_dc) = error.migrate_dc() {
                    auth::handle_migration_error(self, &pending, target_dc);
                } else {
                    passkeys::on_rpc_error(self, &pending, &error);
                }
                return;
            }
            PendingRpc::GetAllSecureValues
            | PendingRpc::SaveSecureValue { .. }
            | PendingRpc::DeleteSecureValue { .. }
            | PendingRpc::GetPassportAuthForm(_)
            | PendingRpc::AcceptPassportAuthorization => {
                if let Some(target_dc) = error.migrate_dc() {
                    auth::handle_migration_error(self, &pending, target_dc);
                } else {
                    passport::on_rpc_error(self, &error);
                }
                return;
            }
            PendingRpc::GetRichMessage { .. }
            | PendingRpc::SendRichDocument
            | PendingRpc::EditRichDocument { .. } => {
                if let Some(target_dc) = error.migrate_dc() {
                    auth::handle_migration_error(self, &pending, target_dc);
                } else {
                    rich_documents::on_rpc_error(self, &pending, &error);
                }
                return;
            }
            PendingRpc::CheckAlbumQuote(request) => {
                album_composer::quote::unavailable(self, request);
                return;
            }
            PendingRpc::UploadAlbumMedia { batch_id, .. } | PendingRpc::SendAlbum { batch_id } => {
                if let Some(target_dc) = error.migrate_dc() {
                    auth::handle_migration_error(self, &pending, target_dc);
                } else {
                    album_composer::on_rpc_error(self, batch_id, &error);
                }
                return;
            }
            PendingRpc::UploadEditedVideoCover { upload_id, .. }
            | PendingRpc::UploadEditedLivePhotoVideo { upload_id } => {
                if let Some(target_dc) = error.migrate_dc() {
                    auth::handle_migration_error(self, &pending, target_dc);
                } else {
                    media_editor::on_cover_upload_failed(self, upload_id, Some(&error));
                }
                return;
            }
            PendingRpc::UploadPollMedia { batch_id, slot } => {
                if let Some(target_dc) = error.migrate_dc()
                    && target_dc.bare_id() != self.session.home_dc.bare_id()
                {
                    // This request has already left pending_rpcs. Disconnect only
                    // restores the other outstanding media references.
                    auth::handle_migration_error(self, &pending, target_dc);
                    polls::queue_attachment(self, batch_id, slot);
                } else {
                    polls::on_upload_rpc_error(self, batch_id, &error);
                }
                return;
            }
            PendingRpc::ChannelMessagePrice { .. }
            | PendingRpc::GetChannelDirectThreads { .. }
            | PendingRpc::GetChannelDirectHistory { .. }
            | PendingRpc::ReadChannelDirectHistory { .. }
            | PendingRpc::SetChannelInboxPermission { .. }
            | PendingRpc::SendChannelDirectMessage { .. }
            | PendingRpc::ReviewSuggestedPost { .. } => {
                if let Some(target_dc) = error.migrate_dc() {
                    auth::handle_migration_error(self, &pending, target_dc);
                } else {
                    channel_direct_messages::on_rpc_error(self, req_msg_id, &pending, &error);
                }
                return;
            }
            PendingRpc::GetWelcomeMessages { .. }
            | PendingRpc::SendEphemeralMessage { .. }
            | PendingRpc::EditEphemeralMessage { .. }
            | PendingRpc::DeleteWelcomeMessage { .. }
            | PendingRpc::DeleteAllWelcomeMessages { .. }
            | PendingRpc::DeleteEphemeralMessage { .. }
            | PendingRpc::EphemeralCallbackAnswer { .. } => {
                if let Some(target_dc) = error.migrate_dc() {
                    auth::handle_migration_error(self, &pending, target_dc);
                } else {
                    group_ephemeral::on_rpc_error(self, &pending, &error);
                }
                return;
            }
            PendingRpc::GetMessageReadBy { chat, message_id } => {
                expressions::finish_message_read_by_loading(self, chat, message_id);
                return;
            }
            PendingRpc::TopicAction(_) => {
                topic_actions::failed(self);
                return;
            }
            PendingRpc::GetFolderInvites { .. }
            | PendingRpc::ExportFolderInvite { .. }
            | PendingRpc::EditFolderInvite { .. }
            | PendingRpc::DeleteFolderInvite { .. }
            | PendingRpc::CheckFolderInvite { .. }
            | PendingRpc::JoinFolderInvite
            | PendingRpc::GetFolderUpdates { .. }
            | PendingRpc::JoinFolderUpdates { .. }
            | PendingRpc::HideFolderUpdates { .. }
            | PendingRpc::GetLeaveFolderSuggestions { .. }
            | PendingRpc::LeaveSharedFolder { .. } => {
                if let Some(target_dc) = error.migrate_dc() {
                    auth::handle_migration_error(self, &pending, target_dc);
                } else {
                    shared_folders::on_rpc_error(self, &error);
                }
                return;
            }
            PendingRpc::GetForumTopics { chat } => {
                expressions::fail_forum_page(self, chat);
                return;
            }
            PendingRpc::GetForumTopicMessages { chat, topic_id } => {
                self.fail_history(chat, Some(topic_id), 0, &error);
                return;
            }
            PendingRpc::CreateForumTopic { .. }
            | PendingRpc::EditForumTopic { .. }
            | PendingRpc::PinForumTopic { .. }
            | PendingRpc::ReorderPinnedForumTopics { .. }
            | PendingRpc::DeleteForumTopic { .. } => {
                if let Some(target_dc) = error.migrate_dc() {
                    auth::handle_migration_error(self, &pending, target_dc);
                } else {
                    forum_manage::on_mutation_error(self, &error);
                }
                return;
            }
            PendingRpc::GetChannelDifference { channel_id } => {
                log::debug!(
                    "updates.getChannelDifference skipped for channel {channel_id}: {error}"
                );
                return;
            }
            PendingRpc::SendEncrypted { chat_id, random_id }
            | PendingRpc::SendEncryptedFile { chat_id, random_id } => {
                secret::on_secret_send_error(self, chat_id, random_id);
                self.status_banner = Some(format_rpc_error(&error));
                self.mark_dirty();
                return;
            }
            PendingRpc::SendEncryptedCommit {
                chat_id,
                exchange_id,
                ..
            } => {
                secret::on_rekey_commit_error(self, chat_id, exchange_id);
                self.status_banner = Some(format_rpc_error(&error));
                self.mark_dirty();
                return;
            }
            PendingRpc::GetFactCheck { chat, requests } => {
                fact_check::on_fact_check_error(self, chat, &requests, &error);
                return;
            }
            PendingRpc::ToggleDialogFilterTags(_)
            | PendingRpc::UpdateDialogFilter { .. }
            | PendingRpc::UpdateDialogFiltersOrder { .. } => {
                folders::on_folder_rpc_error(self, &error);
                return;
            }
            PendingRpc::SendReaction { .. } => {
                reactions::on_send_reaction_error(self, &error);
                return;
            }
            PendingRpc::GetAvailableReactions | PendingRpc::GetRecentReactions => {
                reactions::on_catalog_error(self, &error);
                return;
            }
            PendingRpc::GetCustomEmojiDocuments { ids } => {
                reactions::on_custom_emoji_documents_error(self, &ids);
                return;
            }
            PendingRpc::SetDefaultReaction { .. } => {
                reactions::on_default_reaction_error(self, &error);
                return;
            }
            PendingRpc::GetMessageReactionsList {
                chat, message_id, ..
            } => {
                reactions::on_message_reactions_error(self, chat, message_id, &error);
                return;
            }
            PendingRpc::RequestCall | PendingRpc::AcceptCall | PendingRpc::ConfirmCall => {
                voip::on_call_rpc_error(self, format_rpc_error(&error));
                return;
            }
            PendingRpc::EditLiveLocation(edit) => {
                location_contact::on_edit_live_location_error(self, &edit, &error);
                return;
            }
            PendingRpc::ResolveVenueBot { seq } => {
                location_contact::on_venue_bot_resolve_error(self, seq, &error);
                return;
            }
            PendingRpc::SearchVenues { seq } => {
                location_contact::on_search_venues_error(self, seq, &error);
                return;
            }
            PendingRpc::TranscribeAudio {
                seq,
                chat,
                message_id,
            } if error.migrate_dc().is_none() => {
                transcribe_translate::on_transcribe_audio_error(
                    self, seq, chat, message_id, &error,
                );
                return;
            }
            PendingRpc::RateTranscribedAudio if error.migrate_dc().is_none() => {
                log::debug!("messages.rateTranscribedAudio failed: {error}");
                return;
            }
            PendingRpc::TranslateMessage {
                seq,
                chat,
                message_id,
                target_lang,
            } if error.migrate_dc().is_none() => {
                transcribe_translate::on_translate_message_error(
                    self,
                    seq,
                    chat,
                    message_id,
                    target_lang,
                    &error,
                );
                return;
            }
            PendingRpc::TranslateChatBatch {
                seq,
                chat,
                message_ids,
                target_lang,
            } if error.migrate_dc().is_none() => {
                transcribe_translate::on_translate_chat_batch_error(
                    self,
                    seq,
                    chat,
                    message_ids,
                    target_lang,
                    &error,
                );
                return;
            }
            PendingRpc::TogglePeerTranslations { .. } if error.migrate_dc().is_none() => {
                self.status_banner = Some(format_rpc_error(&error));
                self.mark_dirty_slices(DirtySlices::BANNER);
                return;
            }
            PendingRpc::StarPayment {
                chat,
                source,
                session,
            } => {
                checkout::stars::failed(self, (chat, source), session, &error.message);
                return;
            }
            PendingRpc::SavedPayment(request) => {
                checkout::provider::failed(self, request, &error.message);
                return;
            }
            PendingRpc::Checkout(seq) => {
                checkout::failed(self, seq, &error.message);
                return;
            }
            PendingRpc::Giveaway(request) => {
                giveaway::finish(self, request, None);
                return;
            }
            PendingRpc::PaymentReceipt(seq) => {
                payment_receipt::failed(self, seq);
                return;
            }
            PendingRpc::StartBot { .. }
            | PendingRpc::BotCallbackAnswer { .. }
            | PendingRpc::ResolveInlineBot { .. }
            | PendingRpc::QueryInlineBot { .. }
            | PendingRpc::SendInlineBotResult
                if error.migrate_dc().is_none() =>
            {
                bot_interactions::on_rpc_error(self, &error);
                return;
            }
            PendingRpc::SendDice { chat, random_id } if error.migrate_dc().is_none() => {
                effects_dice_emoji::on_send_dice_error(self, chat, random_id, &error);
                return;
            }
            PendingRpc::GetAvailableEffects if error.migrate_dc().is_none() => {
                self.effects_dice_emoji.state.effects_loading = false;
                if !effect_playback::catalog_failed(self) {
                    effects_dice_emoji::on_rpc_error(self, &error);
                }
                return;
            }
            PendingRpc::SearchEmojiStickerSets { seq }
                if seq != self.effects_dice_emoji.pack_search_seq =>
            {
                return;
            }
            PendingRpc::SearchCustomEmoji { seq }
            | PendingRpc::ResolveSearchedCustomEmojis { seq }
                if seq != self.effects_dice_emoji.custom_emoji_search_seq =>
            {
                return;
            }
            PendingRpc::GetEmojiStickers
            | PendingRpc::GetFeaturedEmojiStickers
            | PendingRpc::SearchEmojiStickerSets { .. }
            | PendingRpc::SearchCustomEmoji { .. }
            | PendingRpc::ResolveSearchedCustomEmojis { .. }
            | PendingRpc::InstallCustomEmojiPack { .. }
            | PendingRpc::UninstallCustomEmojiPack { .. }
                if error.migrate_dc().is_none() =>
            {
                effects_dice_emoji::on_rpc_error(self, &error);
                return;
            }
            PendingRpc::RequestUrlAuth { .. }
            | PendingRpc::AcceptUrlAuth { .. }
            | PendingRpc::SendBotRequestedPeer { .. }
            | PendingRpc::GetGameHighScores { .. }
            | PendingRpc::LaunchGameCallback { .. }
            | PendingRpc::SetGameScore { .. }
            | PendingRpc::ShareGameScore
                if error.migrate_dc().is_none() =>
            {
                bot_extensions::on_rpc_error(self, &error);
                return;
            }
            PendingRpc::GetEmojiKeywordsLanguages { .. }
            | PendingRpc::GetEmojiKeywords { .. }
            | PendingRpc::GetEmojiGroups { .. }
            | PendingRpc::GetStickersByEmoticon { .. }
                if error.migrate_dc().is_none() =>
            {
                emoji_suggestions::on_rpc_error(self, &error);
                return;
            }
            PendingRpc::GetAutoDownloadSettings { seq } if error.migrate_dc().is_none() => {
                data_usage::on_load_error(self, seq, &error);
                return;
            }
            PendingRpc::SaveAutoDownloadSettings { seq, network }
                if error.migrate_dc().is_none() =>
            {
                data_usage::on_save_error(self, seq, network, &error);
                return;
            }
            PendingRpc::GetNearestDcDiag { .. } if error.migrate_dc().is_none() => {
                proxy_diagnostics::on_rpc_error(self, &error);
                return;
            }
            PendingRpc::CheckHistoryImport { .. }
            | PendingRpc::CheckHistoryImportPeer { .. }
            | PendingRpc::InitHistoryImport { .. }
            | PendingRpc::StartHistoryImport { .. }
                if error.migrate_dc().is_none() =>
            {
                data_portability::on_rpc_error(self, &error);
                return;
            }
            _ => {}
        }
        if error.is_password_needed() {
            self.pending_auth_retry = None;
            auth::request_password_info(self);
            self.mark_dirty();
            return;
        }
        if let Some(target_dc) = error.migrate_dc() {
            auth::handle_migration_error(self, &pending, target_dc);
            return;
        }
        match pending {
            PendingRpc::CancelAuthCode => {}
            PendingRpc::Verification(auth::VerificationRpc::ResetEmail) => {
                auth::on_reset_error(self, &error);
                return;
            }
            PendingRpc::SendCode { .. }
            | PendingRpc::SignIn { .. }
            | PendingRpc::Verification(_)
            | PendingRpc::SignUp
            | PendingRpc::GetPasswordForLogin
            | PendingRpc::CheckPassword
            | PendingRpc::ExportLoginToken
            | PendingRpc::ImportLoginToken => {
                auth::on_auth_error(self, &error);
                return;
            }
            PendingRpc::SendMedia { chat, random_id }
                if outgoing::repair_missing_part(self, chat, random_id, &error) =>
            {
                return;
            }
            PendingRpc::SendText {
                chat, random_id, ..
            }
            | PendingRpc::RestoreUploadPart { chat, random_id }
            | PendingRpc::SendLiveLocation {
                chat, random_id, ..
            }
            | PendingRpc::SendMedia { chat, random_id } => {
                outgoing::discard(self, random_id);
                if let Some(list) = self.messages.get_mut(&chat.stable_key())
                    && let Some(msg) = list.iter_mut().find(|m| m.id == random_id)
                {
                    msg.delivery = DeliveryState::Failed;
                }
            }
            PendingRpc::EditLiveLocation(edit) => {
                location_contact::on_edit_live_location_error(self, &edit, &error);
                return;
            }
            PendingRpc::ResolveVenueBot { seq } => {
                location_contact::on_venue_bot_resolve_error(self, seq, &error);
                return;
            }
            PendingRpc::SearchVenues { seq } => {
                location_contact::on_search_venues_error(self, seq, &error);
                return;
            }
            _ => {}
        }
        self.status_banner = Some(format_rpc_error(&error));
        self.mark_dirty();
    }

    fn fail_history(
        &mut self,
        chat: ChatId,
        topic: Option<i32>,
        offset: i32,
        error: &RpcErrorInfo,
    ) {
        if self.history_loading != Some((chat, topic)) {
            return;
        }
        self.history_loading = None;
        if self.active_chat == Some(chat) && self.topic_id() == topic {
            self.history_error = Some((offset, format_rpc_error(error)));
            self.mark_dirty_slices(DirtySlices::MESSAGES);
        }
    }

    fn is_premium(&self) -> bool {
        self.session
            .user_id
            .and_then(|uid| self.users.get(&uid))
            .is_some_and(|user| user.premium)
    }

    pub(crate) fn input_peer_for(&self, chat: ChatId) -> Option<enums::InputPeer> {
        match chat {
            ChatId::User(id) if self.session.user_id == Some(id) => {
                Some(enums::InputPeer::Self_(types::InputPeerSelf))
            }
            ChatId::User(id) => Some(enums::InputPeer::User(types::InputPeerUser {
                user_id: id,
                access_hash: self.access_hash_for(chat),
            })),
            ChatId::Group(id) => Some(enums::InputPeer::Chat(types::InputPeerChat { chat_id: id })),
            ChatId::Channel(id) => Some(enums::InputPeer::Channel(types::InputPeerChannel {
                channel_id: id,
                access_hash: self.channel_access_hash(id)?,
            })),
            ChatId::Secret(_) => None,
        }
    }

    // Minimal channel records only grant photo access. A full dialog may still
    // provide the peer for history, profile and management requests.
    fn channel_access_hash(&self, channel_id: i64) -> Option<i64> {
        let hash = self.access_hash_for(ChatId::Channel(channel_id));
        (hash != 0).then_some(hash)
    }

    fn input_channel_for(&self, channel_id: i64) -> Option<enums::InputChannel> {
        Some(enums::InputChannel::InputChannel(types::InputChannel {
            channel_id,
            access_hash: self.channel_access_hash(channel_id)?,
        }))
    }

    pub(crate) fn access_hash_for(&self, chat: ChatId) -> i64 {
        match chat {
            ChatId::User(id) => self.users.get(&id).map_or_else(
                || {
                    self.dialogs
                        .get(&chat.stable_key())
                        .map_or(0, |d| d.access_hash)
                },
                |u| u.access_hash,
            ),
            ChatId::Channel(id) => self
                .chats
                .get(&id)
                .filter(|record| record.is_channel && record.access_hash != 0)
                .map_or_else(
                    || {
                        self.dialogs
                            .get(&chat.stable_key())
                            .map_or(0, |d| d.access_hash)
                    },
                    |c| c.access_hash,
                ),
            ChatId::Group(_) | ChatId::Secret(_) => 0,
        }
    }

    pub(crate) fn input_user_for(&self, user_id: i64) -> Option<enums::InputUser> {
        if user_id <= 0 {
            return None;
        }
        if self.session.user_id == Some(user_id) {
            return Some(enums::InputUser::Self_(types::InputUserSelf));
        }
        let rec = self.users.get(&user_id)?;
        if rec.is_self {
            return Some(enums::InputUser::Self_(types::InputUserSelf));
        }
        (rec.access_hash != 0).then_some(enums::InputUser::InputUser(types::InputUser {
            user_id,
            access_hash: rec.access_hash,
        }))
    }

    pub(crate) fn send_rpc_tracked<F: TlFunction>(&mut self, func: &F, pending: PendingRpc) {
        if !self.link.is_ready() {
            return;
        }
        if let Err(reason) = tracked_rpc(&mut self.link, &mut self.pending_rpcs, func, pending) {
            self.status_banner = Some(reason);
            self.mark_dirty();
        }
    }

    pub(crate) fn persist_sync(&mut self) {
        self.session.pts = self.sync.pts;
        self.session.qts = self.sync.qts;
        self.session.seq = self.sync.seq;
        self.session.date = self.sync.date;
        accounts::persist_active_session(self);
    }

    pub(crate) const fn mark_dirty(&mut self) {
        self.mark_dirty_slices(DirtySlices::ALL);
    }

    // The photos and files of messages that the settings count.
    fn cached_media_files(&self) -> usize {
        let files = self
            .media_cache
            .as_ref()
            .map_or(0, |cache| cache.stats().entry_count);
        self.cached_media_keys.len() + files
    }

    pub(crate) const fn mark_dirty_slices(&mut self, slices: DirtySlices) {
        self.dirty_rebuild.insert(slices);
        self.dirty_publish.insert(slices);
    }

    fn rebuild_dirty_slices(&mut self, mask: DirtySlices) {
        if mask.intersects(DirtySlices::AUTH) {
            self.cached_snapshot.auth = self.auth_stage.clone();
            self.cached_snapshot.saved_api_id =
                (self.session.api_id > 0).then_some(self.session.api_id);
            self.cached_snapshot.auth_busy = self.auth_busy;
            self.cached_snapshot.auth_error = self.auth_error.clone();
            self.cached_snapshot.active_dc_id = self.session.home_dc.bare_id();
            self.cached_snapshot.active_layer = API_LAYER;
            self.cached_snapshot.dark_theme_override = self.dark_theme_override;
            self.cached_snapshot.passkeys.clone_from(&self.passkeys);
            self.cached_snapshot.accounts.clone_from(&self.accounts);
        }

        if mask.intersects(DirtySlices::CONNECTION) {
            self.cached_snapshot.connection = self.connection.clone();
        }

        if mask.intersects(DirtySlices::DIALOGS) {
            let client = &*self;
            let chats_of = |folder_id: i32| {
                let mut list: Vec<DialogSummary> = client
                    .dialogs
                    .values()
                    .filter(|dialog| sync::dialog_in_folder(client, dialog, folder_id))
                    .cloned()
                    .collect();
                // A chat can be pinned in several filters independently of its main dialog.
                if folder_id >= 2 {
                    for dialog in &mut list {
                        dialog.pinned =
                            dialog_batch::pin_rank(client, folder_id, dialog.id) != usize::MAX;
                    }
                }
                list.sort_by(|a, b| {
                    b.pinned
                        .cmp(&a.pinned)
                        .then_with(|| {
                            dialog_batch::pin_rank(client, folder_id, a.id)
                                .cmp(&dialog_batch::pin_rank(client, folder_id, b.id))
                        })
                        .then_with(|| b.last_date.cmp(&a.last_date))
                });
                list
            };
            let dialogs = chats_of(client.active_folder_id);
            let folder_pages = client
                .folders
                .iter()
                .filter(|tab| tab.id != client.active_folder_id)
                .map(|tab| FolderPage {
                    folder_id: tab.id,
                    dialogs: chats_of(tab.id).into(),
                })
                .collect();
            self.cached_snapshot.folder_pages = folder_pages;
            self.cached_snapshot.folders = self.folders.clone();
            self.cached_snapshot
                .shared_folders
                .clone_from(&self.shared_folders);
            self.cached_snapshot.active_folder_id = self.active_folder_id;
            self.cached_snapshot.default_folder_id = self.default_folder_id;
            self.cached_snapshot.folder_rules = folders::snapshot_folder_rules(self);
            self.cached_snapshot.folder_editor = self.folder_editor.clone();
            self.cached_snapshot.dialogs = dialogs;
            self.cached_snapshot.dialog_batch = self
                .dialog_batch
                .as_ref()
                .map(dialog_batch::ActiveDialogBatch::summary);
            self.cached_snapshot.contacts = self.contacts.clone();
            self.cached_snapshot
                .dialog_search
                .clone_from(&self.dialog_search);
            self.cached_snapshot
                .contact_search
                .clone_from(&self.contact_search);
            self.cached_snapshot.recent_searches = self.recent_searches.visible(self);
            self.cached_snapshot.search_results = self.search_results.clone();
            self.cached_snapshot.contact_search_results = self.contact_search_results.clone();
            self.cached_snapshot.has_more_dialogs = if self.active_folder_id == 1 {
                self.has_more_archived_dialogs
            } else {
                self.has_more_dialogs
            };
            self.cached_snapshot.dialogs_loading = if self.active_folder_id == 1 {
                self.archived_dialogs_loading
            } else {
                self.dialogs_loading
            };
            self.cached_snapshot
                .contacts_sync
                .clone_from(&self.contacts_sync);
            self.cached_snapshot.top_peers = top_peers::visible(self);
            let now_secs = cranpose_services::unix_time_secs() as i32;
            self.cached_snapshot.archived_mentions = archive_snooze::archived_mentions(self);
            self.cached_snapshot.dialog_snooze_deadlines =
                self.mutes.active_dialog_deadlines(now_secs);
            self.cached_snapshot.chat_peek = self.peek_chat.map(|chat| {
                let messages = match chat {
                    ChatId::Secret(id) => {
                        self.secret_messages.get(&id).cloned().unwrap_or_default()
                    }
                    _ => self
                        .messages
                        .get(&chat.stable_key())
                        .cloned()
                        .unwrap_or_default(),
                };
                crate::model::ChatPeekState {
                    chat,
                    messages,
                    loading: self.peek_loading,
                    error: self.peek_error.clone(),
                }
            });
        }

        if mask.intersects(DirtySlices::ACTIVE_CHAT) {
            self.cached_snapshot.active_chat = self.active_chat;
        }

        if mask.intersects(DirtySlices::MESSAGES) {
            let playing_state = self.voice_player.state();
            let mut active_messages = match self.active_chat {
                Some(ChatId::Secret(id)) => {
                    self.secret_messages.get(&id).cloned().unwrap_or_default()
                }
                Some(chat) => self
                    .messages
                    .get(&chat.stable_key())
                    .map_or_else(Vec::new, |rows| match &self.active_topic {
                        None => rows.clone(),
                        Some(topic) => rows
                            .iter()
                            .filter(|row| topic.contains(row.id))
                            .cloned()
                            .collect(),
                    }),
                None => Vec::new(),
            };
            if let Some(chat) = self.active_chat
                && !self.pending_random_ids.is_empty()
            {
                outgoing::refresh_quotes(self, chat, &mut active_messages);
            }
            if let (Some(open_chat), Some((play_chat, play_msg, progress))) =
                (self.active_chat, playing_state)
                && open_chat == play_chat
            {
                for msg in &mut active_messages {
                    if msg.id == play_msg
                        && let Some(MessageAttachment::VoiceNote {
                            ref mut playing,
                            progress: ref mut prog,
                            ..
                        }) = msg.attachment
                    {
                        *playing = self.voice_player.is_playing();
                        *prog = progress;
                    }
                }
            }
            let active_secret_info = match self.active_chat {
                Some(ChatId::Secret(id)) => secret::build_secret_info(self, id),
                _ => None,
            };
            let read_inbox_max_id = self.active_chat.map_or(0, |chat| {
                let key = chat.stable_key();
                let read = match self.topic_id() {
                    Some(id) => self
                        .forum_topics
                        .get(&key)
                        .and_then(|topics| topics.rows().iter().find(|topic| topic.id == id))
                        .map(|topic| topic.read_max_id),
                    None => self.dialog_read_inbox_max_id.get(&key).copied(),
                };
                read.map_or(0, i64::from)
            });
            self.cached_snapshot.has_discussion = matches!(
                self.active_chat,
                Some(ChatId::Channel(id)) if self.chats.get(&id).is_some_and(|r| r.is_broadcast && r.has_discussion)
            );
            self.cached_snapshot.interrupted_edits =
                interrupted_edits::visible(self, &active_messages);
            self.cached_snapshot.stale_paid_previews = self
                .paid_recovery
                .visible(self.active_chat, &active_messages);
            self.cached_snapshot.active_messages = active_messages;
            let draft = self
                .active_chat
                .and_then(|chat| DraftTarget::active(self, chat).reply(self));
            (
                self.cached_snapshot.active_draft_reply,
                self.cached_snapshot.active_draft_external,
            ) = match draft {
                Some(crate::DraftReply::Local(reply)) => (Some(reply.clone()), None),
                Some(crate::DraftReply::External(selection)) => (None, Some(selection.clone())),
                None => (None, None),
            };
            self.cached_snapshot.active_draft_preview = self
                .active_chat
                .map_or(DraftPreviewPreference::Automatic, |chat| {
                    DraftTarget::active(self, chat).preview_preference(self)
                });
            self.cached_snapshot.active_secret_info = active_secret_info;
            self.cached_snapshot.history_loading =
                self.history_loading.is_some_and(|(chat, topic)| {
                    Some(chat) == self.active_chat && topic == self.topic_id()
                });
            self.cached_snapshot.history_error = self
                .history_error
                .as_ref()
                .map(|(_, message)| message.clone());
            self.cached_snapshot.has_more_history = self.active_chat.is_some_and(|chat| {
                !chat.is_secret()
                    && self.active_topic.as_ref().map_or_else(
                        || {
                            self.history_pages
                                .get(&chat.stable_key())
                                .is_none_or(|page| page.offset().is_some())
                        },
                        crate::TopicHistory::has_more,
                    )
            });
            self.cached_snapshot.first_unread_id = self.first_unread_id;
            self.cached_snapshot.read_inbox_max_id = read_inbox_max_id;
            self.cached_snapshot.voice_playback_speed = self.voice_player.speed();
            let (pinned_messages, pinned_list) =
                pinned::snapshot(self, self.active_chat, self.topic_id());
            self.cached_snapshot.pinned_messages = pinned_messages;
            self.cached_snapshot.pinned_list = pinned_list;
            self.cached_snapshot.report_flow = self.report_flow.clone();
            self.cached_snapshot.sponsored = sponsored::active(self).cloned();
            self.cached_snapshot.sponsored_history = sponsored::history(self);
            self.cached_snapshot.sponsored_video = sponsored::video::active(self);
            self.cached_snapshot
                .saved_browser
                .clone_from(&self.saved_browser);
            self.cached_snapshot.in_chat_search = self.in_chat_search.clone();
            self.cached_snapshot
                .member_directory
                .clone_from(&self.member_directory);
            self.cached_snapshot.active_chat_participants = mentions::active_chat_candidates(self);
            self.cached_snapshot.jump_target_message_id = self.jump_target_message_id;
            // Expose the seek only after the matching history page has arrived.
            self.cached_snapshot.jump_media_time = self
                .linked_playback
                .as_ref()
                .filter(|seek| {
                    Some(seek.chat) == self.active_chat
                        && Some(seek.message) == self.jump_target_message_id
                })
                .map(|seek| seek.position);
            self.cached_snapshot.message_read_by = self.message_read_by.clone();
            self.cached_snapshot.poll_voters = self.poll_voters.clone();
            self.cached_snapshot.unread_alerts =
                unread_alerts::snapshot(self, self.active_chat, self.topic_id());
            self.cached_snapshot.send_as = send_as::snapshot_for_active(self);
            let (bot_chat, bot_inline_keyboards) = bot_interactions::snapshot_for_active(self);
            self.cached_snapshot.bot_chat = bot_chat;
            self.cached_snapshot.bot_inline_keyboards = bot_inline_keyboards;
            self.cached_snapshot.rich_documents = self.rich_docs.snapshot_for(self.active_chat);
            self.cached_snapshot
                .album_composer
                .clone_from(&self.album_store.state);
            let now_secs = cranpose_services::unix_time_secs() as i64;
            self.cached_snapshot.group_ephemeral =
                self.group_ephemeral
                    .snapshot_for(self.active_chat, self.session.user_id, now_secs);
            self.cached_snapshot.forum_topic_layout = self.forum_topic_layout;
            self.cached_snapshot.private_text = self.private_text;
            self.cached_snapshot.forward_payment = self.forward_consent.snapshot();
            self.cached_snapshot.active_contact_policy =
                self.active_chat.map_or(crate::ContactPolicy::Free, |chat| {
                    contact_policy::policy(self, chat)
                });
            self.cached_snapshot.active_private_no_forwards = self
                .active_chat
                .filter(|chat| matches!(chat, ChatId::User(_)))
                .and_then(|chat| {
                    self.private_no_forwards_by_chat
                        .get(&chat.stable_key())
                        .copied()
                });
            self.cached_snapshot.interactive_emoji = self
                .interactive_emoji
                .as_ref()
                .filter(|play| Some(play.chat) == self.active_chat)
                .cloned();
            self.cached_snapshot
                .venue_search
                .clone_from(&self.venue_search);
            let forum = self
                .active_chat
                .and_then(|chat| self.forum_topics.get(&chat.stable_key()));
            self.cached_snapshot.share_forum = share_forum::snapshot(self);
            self.cached_snapshot.forum_paging = forum.map_or_default(crate::ForumList::paging);
            self.cached_snapshot.forum_manage = forum_manage::snapshot_for_active(self);
            let mut topic_rows = forum.map_or_else(Vec::new, |topics| topics.rows().to_vec());
            if let Some(chat) = self.active_chat
                && forum.is_some()
            {
                let now = cranpose_services::unix_time_secs() as i32;
                for row in &mut topic_rows {
                    row.mute_override = self.mutes.has_override(chat, row.id);
                    row.snooze_until = self
                        .mutes
                        .topic_deadline(chat, row.id)
                        .filter(|until| *until > now && *until < i32::MAX);
                    row.muted = notify_settings::effective_muted(self, chat, Some(row.id), now);
                }
            }
            self.cached_snapshot.forum_topics = topic_rows;
            self.cached_snapshot.active_forum_topic_id = self.topic_id();
        }

        if mask.intersects(DirtySlices::CALL) {
            let now_ms = unix_time_ms();
            self.cached_snapshot.active_call = self.active_call.as_ref().map(|call| {
                let m = call.session.metrics(now_ms);
                let (
                    state,
                    duration_secs,
                    peer_muted,
                    peer_video_active,
                    peer_video_rotation_deg,
                    active_endpoint,
                ) = match &call.tgcalls {
                    Some(tg) => {
                        let connected = tg.is_connected();
                        let st = if connected && !matches!(m.state, CallState::Ended(_)) {
                            CallState::Active
                        } else {
                            m.state
                        };
                        let dur = call.tgcalls_connected_at_ms.map_or(m.duration_secs, |at| {
                            (now_ms.saturating_sub(at) / 1_000) as u32
                        });
                        let ep = if connected {
                            Some(if tg.is_relayed() {
                                EndpointKind::Reflector
                            } else {
                                EndpointKind::PeerToPeer
                            })
                        } else {
                            m.active_endpoint
                        };
                        (
                            st,
                            dur,
                            tg.is_peer_muted(),
                            tg.is_peer_video_active(),
                            tg.peer_video_rotation(),
                            ep,
                        )
                    }
                    None => (
                        m.state,
                        m.duration_secs,
                        call.session.is_peer_muted(),
                        false,
                        0,
                        m.active_endpoint,
                    ),
                };
                VoipCallView {
                    visit: call.call_ui_id,
                    held: call.held,
                    call_id: call.session.call_id(),
                    peer_name: call.peer_name.clone(),
                    peer_user_id: call.session.peer_id(),
                    state,
                    media: call.media,
                    duration_secs,
                    rtt_ms: m.rtt_ms,
                    loss_rate: m.loss_rate,
                    jitter_ms: m.jitter_ms,
                    bitrate_bps: m.bitrate_bps,
                    mic_level: self.audio.mic_level(),
                    muted: m.muted,
                    speaker: m.speaker,
                    peer_muted,
                    local_video_active: call.local_video_active,
                    local_screen_share: voip::screen_state(call),
                    peer_video_active,
                    peer_video_rotation_deg,
                    remote_video: call
                        .video
                        .remote_frames()
                        .map(|frames| RemoteVideoStream::new(frames.clone())),
                    emojis: m.emojis,
                    active_endpoint,
                    audio_route: call.audio_route,
                    handoff_state: call.handoff_state,
                    handoff_count: call.handoff_count,
                    end_reason: call.end_reason,
                }
            });
            self.cached_snapshot.call_history = self.call_history.clone();
            self.cached_snapshot.group_call = self.group_call.clone();
        }

        if mask.intersects(DirtySlices::PROFILE) {
            self.cached_snapshot.profile = self.session.user_id.map(|uid| {
                let push_status = push::status(self);
                let self_avatar = self
                    .avatar_cache
                    .get(&ChatId::User(uid).stable_key())
                    .cloned();
                extract_account_profile(
                    self.users.get(&uid),
                    uid,
                    self.session.home_dc,
                    self.session.env,
                    push_status,
                    self.cached_media_files(),
                    self.secret_chats.len(),
                    self_avatar,
                )
            });
            if let Some(profile) = self.cached_snapshot.profile.clone() {
                accounts::refresh_active_profile(self, &profile);
            }
            self.cached_snapshot.accounts.clone_from(&self.accounts);
        }

        if mask.intersects(DirtySlices::RECORDING) {
            let now_ms = unix_time_ms();
            let rec = voice_recorder::snapshot(self, now_ms);
            self.cached_snapshot.recording_voice = rec.is_active();
            self.cached_snapshot.recording_secs = rec.duration_secs;
            self.cached_snapshot.recording_level = rec.level;
            self.cached_snapshot.voice_recorder = rec;
        }

        if mask.intersects(DirtySlices::SCHEDULED) {
            self.cached_snapshot.outbox = self.outbox.as_ref().map(|s| Arc::clone(&s.view));
            self.cached_snapshot.scheduled_send = self.scheduled_send;
            self.cached_snapshot.can_send_when_online = self
                .active_chat
                .is_some_and(|chat| scheduled_text::can_send_when_online(self, chat));
        }
        if mask.intersects(DirtySlices::DISCUSSION) {
            self.cached_snapshot.discussion = discussion::snapshot_with_voice(self);
        }

        if mask.intersects(DirtySlices::CHAT_INFO) {
            self.cached_snapshot.chat_info = self.chat_info.clone();
            self.cached_snapshot
                .channel_boost
                .clone_from(&self.channel_boost);
            self.cached_snapshot
                .chat_settings
                .clone_from(&self.chat_settings);
            self.cached_snapshot.chat_invites = self.chat_invites.clone();
            self.cached_snapshot.admin_log = self.admin_log.clone();
            self.cached_snapshot
                .group_moderation
                .clone_from(&self.group_moderation);
            self.cached_snapshot
                .member_actions
                .clone_from(&self.member_actions);
            self.cached_snapshot
                .channel_direct_messages
                .clone_from(&self.channel_dm);
        }

        if mask.intersects(DirtySlices::ACCOUNT_SETTINGS.union(DirtySlices::DIALOGS)) {
            watch_companion::refresh_snapshot_preview(self);
            self.cached_snapshot.watch_companion = self.watch_companion.state.clone();
        }

        if mask.intersects(DirtySlices::ACCOUNT_SETTINGS) {
            self.cached_snapshot.data_portability = self.data_portability.state.clone();
            self.cached_snapshot.inactivity = self.inactivity;
            self.cached_snapshot.blocked = Arc::clone(&self.blocked);
            self.cached_snapshot.two_step = self.two_step.clone();
            self.cached_snapshot.profile_media = self.profile_media.clone();
            self.cached_snapshot.active_sessions = self.active_sessions.clone();
            self.cached_snapshot.sessions_loading = self.sessions_loading;
            self.cached_snapshot.websites = Arc::clone(&self.websites);
            self.cached_snapshot.self_extended_profile = self.self_extended_profile.clone();
            self.cached_snapshot.default_history_ttl = self.default_history_ttl.clone();
            self.cached_snapshot
                .privacy_settings
                .clone_from(&self.privacy_settings);
            self.cached_snapshot
                .notify_settings
                .clone_from(&self.notify_settings);
            self.cached_snapshot
                .archive_settings
                .clone_from(&self.archive_settings);
            self.cached_snapshot
                .appearance_prefs
                .clone_from(&self.appearance_prefs);
            self.cached_snapshot
                .localization
                .clone_from(&self.localization);
            self.cached_snapshot.mini_apps.clone_from(&self.mini_apps);
            self.cached_snapshot
                .bot_management
                .clone_from(&self.bot_management);
            self.cached_snapshot.passkeys.clone_from(&self.passkeys);
            self.cached_snapshot.passport.clone_from(&self.passport);
            self.cached_snapshot.accounts.clone_from(&self.accounts);
        }

        if mask.intersects(DirtySlices::EXPRESSION) {
            self.cached_snapshot.expression_picker = self.expression_picker.clone();
            self.cached_snapshot
                .sticker_gif_catalog
                .clone_from(&self.sticker_gif_catalog);
        }

        if mask.intersects(DirtySlices::BANNER) {
            self.cached_snapshot.status_banner = self.status_banner.clone();
        }

        if mask.intersects(DirtySlices::EXPORT) {
            self.cached_snapshot.pending_export = self.pending_export.clone();
        }

        if mask.intersects(DirtySlices::CALENDAR) {
            self.cached_snapshot.calendar = self.calendar.clone();
        }
        if mask.intersects(DirtySlices::DEEP_LINK) {
            self.cached_snapshot.deep_link_preview = self.deep_link_preview.clone();
        }
        if mask.intersects(DirtySlices::COMPOSER_CARD) {
            self.cached_snapshot
                .composer_card
                .clone_from(&self.preview_slot.card);
        }
        if mask.intersects(DirtySlices::INSTANT_VIEW) {
            self.cached_snapshot.instant_view = self.instant_view.snapshot();
        }
        if mask.intersects(DirtySlices::DOWNLOADS) {
            self.cached_snapshot.downloads = self
                .file_downloads
                .iter()
                .map(FileDownload::progress)
                .collect();
        }
        if mask.intersects(DirtySlices::TRANSCRIBE_TRANSLATE.union(DirtySlices::ACTIVE_CHAT)) {
            self.cached_snapshot.transcribe_translate =
                self.transcribe_translate.snapshot(self.active_chat);
            self.cached_snapshot.ai_assist.clone_from(&self.ai_assist);
        }

        if mask.intersects(
            DirtySlices::REACTIONS
                .union(DirtySlices::ACTIVE_CHAT)
                .union(DirtySlices::MESSAGES),
        ) {
            self.cached_snapshot.star_reactions = star_reaction::snapshot(self);
            self.cached_snapshot.active_chat_reactions =
                self.active_chat.map_or_else(Default::default, |chat| {
                    reactions::allowed_for_chat(self, chat)
                });
        }

        if mask.intersects(DirtySlices::REACTIONS) {
            self.cached_snapshot.reaction_catalog = reactions::snapshot_catalog(self);
            self.cached_snapshot.message_reactions = self.message_reactions.clone();
        }
        if mask.intersects(DirtySlices::EPHEMERAL_MEDIA) {
            self.cached_snapshot.ephemeral_viewer =
                self.active_ephemeral.as_ref().map(|s| s.viewer.clone());
        }
        if mask.intersects(DirtySlices::EFFECTS_DICE_EMOJI.union(DirtySlices::ACTIVE_CHAT)) {
            self.cached_snapshot.effects_dice_emoji = self.effects_dice_emoji.snapshot(self);
        }
        if mask.intersects(DirtySlices::CHAT_STATS) {
            self.cached_snapshot.chat_stats = self.chat_stats.state.clone();
        }
        if mask.intersects(DirtySlices::COMMUNITY_DISCOVERY) {
            self.cached_snapshot.community_discovery = self.community_discovery.state.clone();
            self.cached_snapshot.channel_feed = self.channel_feed.state.clone();
        }
        if mask.intersects(DirtySlices::ACCOUNT_LIFECYCLE) {
            self.cached_snapshot.account_lifecycle = self.account_lifecycle.state.clone();
        }
        if mask.intersects(DirtySlices::STORIES) {
            self.cached_snapshot.stories = self.stories.state.clone();
        }
        if mask.intersects(DirtySlices::BOT_EXTENSIONS) {
            self.cached_snapshot.bot_extensions = self.bot_ext.state.clone();
        }
        if mask.intersects(DirtySlices::EMOJI_SUGGESTIONS) {
            self.cached_snapshot.emoji_suggestions = self.emoji_suggestions.state.clone();
        }
        if mask.intersects(DirtySlices::DATA_USAGE) {
            self.cached_snapshot.data_usage = self.data_usage.state.clone();
        }
        if mask.intersects(DirtySlices::PROXY_DIAGNOSTICS) {
            self.cached_snapshot.proxy_diagnostics = self.proxy_diag.state.clone();
        }
    }
}

pub(crate) fn build_connection_config(api_id: i32) -> ConnectionConfig {
    ConnectionConfig {
        api_id,
        device_model: "Cranpose".to_owned(),
        system_version: "Cranpose".to_owned(),
        app_version: APP_VERSION.to_owned(),
        system_lang_code: "en".to_owned(),
        lang_pack: String::new(),
        lang_code: "en".to_owned(),
    }
}

fn empty_snapshot() -> AppSnapshot {
    AppSnapshot {
        connection: ConnectionStatus::Disconnected,
        auth: AuthStage::NeedsApiCredentials {
            env: Environment::Production,
        },
        profile: None,
        folders: Vec::new(),
        folder_rules: Vec::new(),
        folder_editor: crate::FolderEditorState::default(),
        shared_folders: crate::SharedFoldersState::default(),
        active_folder_id: 0,
        default_folder_id: None,
        forum_topic_layout: crate::ForumTopicLayout::VerticalList,
        active_private_no_forwards: None,
        active_contact_policy: crate::ContactPolicy::Free,
        private_text: crate::PrivateTextState::default(),
        forward_payment: None,
        interactive_emoji: None,
        dialogs: Vec::new(),
        folder_pages: Vec::new(),
        dialog_batch: None,
        discussion: None,
        outbox: None,
        scheduled_send: crate::ScheduledSend::Idle,
        can_send_when_online: false,
        has_discussion: false,
        active_chat: None,
        stale_paid_previews: Vec::new(),
        active_messages: Vec::new(),
        active_draft_preview: DraftPreviewPreference::Automatic,
        composer_card: None,
        active_draft_reply: None,
        active_draft_external: None,
        interrupted_edits: Default::default(),
        active_secret_info: None,
        active_call: None,
        call_history: crate::CallHistoryState::default(),
        group_call: crate::GroupCallState::default(),
        contacts: Vec::new(),
        search_results: Vec::new(),
        recent_searches: Arc::default(),
        dialog_search: crate::GlobalSearch::default(),
        contact_search: crate::DirectorySearch::default(),
        recording_voice: false,
        recording_secs: 0,
        recording_level: 0.0,
        voice_recorder: crate::VoiceRecorderSnapshot::default(),
        status_banner: None,
        saved_api_id: None,
        auth_busy: false,
        auth_error: None,
        active_dc_id: 2,
        active_layer: API_LAYER,
        history_loading: false,
        history_error: None,
        has_more_history: false,
        first_unread_id: None,
        read_inbox_max_id: 0,
        voice_playback_speed: 1.0,
        pinned_messages: Vec::new(),
        pinned_list: PinnedListState::default(),
        in_chat_search: None,
        saved_browser: None,
        member_directory: None,
        active_chat_participants: Vec::new(),
        jump_target_message_id: None,
        jump_media_time: None,
        chat_info: None,
        channel_boost: None,
        report_flow: None,
        sponsored: None,
        sponsored_history: None,
        sponsored_video: None,
        inactivity: Default::default(),
        account_lifecycle: crate::AccountLifecycleState::default(),
        chat_settings: crate::ChatSettingsState::default(),
        chat_invites: None,
        admin_log: crate::AdminLogState::default(),
        chat_stats: crate::ChatStatsState::default(),
        community_discovery: crate::CommunityDiscoveryState::default(),
        channel_feed: crate::ChannelFeedState::default(),
        bot_management: crate::BotManagementState::default(),
        ai_assist: crate::AiAssistState::default(),
        stories: crate::StoriesState::default(),
        group_moderation: crate::GroupModerationState::default(),
        member_actions: crate::MemberActionsState::default(),
        active_sessions: Vec::new(),
        sessions_loading: false,
        websites: Arc::default(),
        blocked: Default::default(),
        self_extended_profile: crate::SelfExtendedProfileState::default(),
        default_history_ttl: crate::DefaultHistoryTtlState::default(),
        privacy_settings: crate::PrivacySettingsState::default(),
        notify_settings: crate::NotifySettingsState::default(),
        two_step: crate::TwoStepState::default(),
        profile_media: crate::ProfileMediaState::default(),
        archive_settings: crate::ArchiveSettingsState::default(),
        archived_mentions: Vec::new(),
        dialog_snooze_deadlines: Vec::new(),
        expression_picker: ExpressionPickerState::default(),
        sticker_gif_catalog: crate::StickerGifCatalogState::default(),
        message_read_by: None,
        poll_voters: None,
        unread_alerts: UnreadAlertsState::default(),
        deep_link_preview: crate::DeepLinkPreviewState::default(),
        send_as: None,
        instant_view: crate::InstantViewState::default(),
        forum_topics: Vec::new(),
        share_forum: None,
        forum_paging: crate::ForumPaging::Complete,
        forum_manage: crate::ForumManageState::default(),
        active_forum_topic_id: None,
        contact_search_results: Vec::new(),
        pending_export: None,
        calendar: None,
        downloads: Arc::default(),
        dark_theme_override: None,
        active_chat_reactions: Default::default(),
        star_reactions: Default::default(),
        reaction_catalog: Default::default(),
        ephemeral_viewer: None,
        effects_dice_emoji: crate::EffectsDiceEmojiState::default(),
        message_reactions: None,
        has_more_dialogs: false,
        dialogs_loading: false,
        contacts_sync: crate::ContactsSyncState::default(),
        top_peers: crate::TopPeersState::default(),
        transcribe_translate: crate::TranscribeTranslateState::default(),
        bot_chat: crate::BotChatState::default(),
        bot_inline_keyboards: Vec::new(),
        bot_extensions: crate::BotExtensionsState::default(),
        emoji_suggestions: crate::EmojiSuggestionsState::default(),
        data_usage: crate::DataUsageSettingsState::default(),
        proxy_diagnostics: crate::ProxyDiagnosticsState::default(),
        data_portability: crate::DataPortabilityState::default(),
        appearance_prefs: crate::AppearancePrefsState::default(),
        localization: crate::LocalizationState::default(),
        mini_apps: crate::MiniAppsState::default(),
        passkeys: crate::PasskeysState::default(),
        passport: crate::PassportState::default(),
        rich_documents: crate::RichDocumentsState::default(),
        album_composer: crate::AlbumComposerState::default(),
        channel_direct_messages: crate::ChannelDirectMessagesState::default(),
        group_ephemeral: crate::GroupEphemeralState::default(),
        chat_peek: None,
        venue_search: crate::VenueSearchState::default(),
        accounts: crate::AccountsState::default(),
        watch_companion: crate::WatchCompanionState::default(),
    }
}

pub(crate) fn random_i64() -> i64 {
    let mut buf = [0u8; 8];
    if let Err(err) = fill_random(&mut buf) {
        log::warn!("entropy unavailable for random_i64: {err}");
    }
    i64::from_le_bytes(buf)
}

pub(crate) fn random_i32() -> i32 {
    let mut buf = [0u8; 4];
    if let Err(err) = fill_random(&mut buf) {
        log::warn!("entropy unavailable for random_i32: {err}");
    }
    i32::from_le_bytes(buf)
}
