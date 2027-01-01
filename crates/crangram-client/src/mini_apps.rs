//! Telegram Mini Apps, explicit launch/write permission prompts, close confirmation guards,
//! and attachment-menu bot management (`B02`).

use crate::model::ChatId;

/// Origin of a Telegram Mini App launch request.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum MiniAppLaunchSource {
    /// Launched from a bot's persistent WebApp menu button.
    #[default]
    BotMenuButton,
    /// Launched from an inline keyboard `web_app` button.
    InlineButton,
    /// Launched from the chat attachment menu.
    AttachMenu,
    /// Launched as the bot's Main Mini App (`messages.requestMainWebView`).
    MainApp,
}

/// Conversation scope where an attachment-menu Mini App may be launched.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AttachMenuPeerScope {
    /// Direct chat with the same bot.
    SameBotPm,
    /// Direct chat with other bots.
    BotPm,
    /// Private 1:1 user chats.
    PrivateChat,
    /// Basic groups and supergroups.
    Group,
    /// Broadcast channels.
    Channel,
}

/// Attachment-menu Mini App bot entry returned by `messages.getAttachMenuBots`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AttachMenuBotEntry {
    /// Bot user identifier.
    pub bot_id: i64,
    /// Bot access hash resolved from accompanying `users` list.
    pub access_hash: i64,
    /// Short display title for the attachment menu.
    pub short_name: String,
    /// Full bot display name.
    pub display_name: String,
    /// Optional public `@username`.
    pub username: Option<String>,
    /// Whether the bot is not yet added to the user's attachment menu.
    pub inactive: bool,
    /// Whether the bot exposes Mini App settings.
    pub has_settings: bool,
    /// Whether the bot requests write access when installed.
    pub request_write_access: bool,
    /// Whether the bot appears in the chat attachment menu.
    pub show_in_attach_menu: bool,
    /// Whether the bot appears in the app side menu.
    pub show_in_side_menu: bool,
    /// Whether the bot requires a side-menu disclaimer before adding.
    pub side_menu_disclaimer_needed: bool,
    /// Supported conversation types.
    pub peer_scopes: Vec<AttachMenuPeerScope>,
}

impl AttachMenuBotEntry {
    /// Returns whether this attachment-menu bot is compatible with `chat`.
    #[must_use]
    pub fn supports_chat(&self, chat: ChatId) -> bool {
        if chat.is_secret() {
            return false;
        }
        if self.peer_scopes.is_empty() {
            return true;
        }
        match chat {
            ChatId::User(uid) => {
                if uid == self.bot_id {
                    self.peer_scopes.contains(&AttachMenuPeerScope::SameBotPm)
                        || self.peer_scopes.contains(&AttachMenuPeerScope::BotPm)
                        || self.peer_scopes.contains(&AttachMenuPeerScope::PrivateChat)
                } else {
                    self.peer_scopes.contains(&AttachMenuPeerScope::PrivateChat)
                        || self.peer_scopes.contains(&AttachMenuPeerScope::BotPm)
                }
            }
            ChatId::Group(_) => self.peer_scopes.contains(&AttachMenuPeerScope::Group),
            ChatId::Channel(_) => {
                self.peer_scopes.contains(&AttachMenuPeerScope::Channel)
                    || self.peer_scopes.contains(&AttachMenuPeerScope::Group)
            }
            ChatId::Secret(_) => false,
        }
    }
}

/// User consent choice for allowing a bot to send messages.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum WriteAccessConsent {
    /// Do not grant write access.
    #[default]
    Declined,
    /// Explicitly allow the bot to send messages.
    Granted,
}

/// Action dispatched by `ClientCommand::ToggleAttachMenuBot`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AttachMenuToggleAction {
    /// Adds the bot to the attachment menu with explicit write-access decision.
    Install(WriteAccessConsent),
    /// Removes the bot from the attachment menu.
    Remove,
}

/// Close confirmation policy for an active Mini App session.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MiniAppCloseGuard {
    /// Ask the user to confirm before closing the Mini App so unsaved form state is not lost.
    #[default]
    RequireConfirm,
    /// Close immediately without prompting.
    AllowImmediate,
}

/// Request to show the explicit Mini App launch permission prompt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MiniAppLaunchRequest {
    /// Conversation context in which the Mini App is being opened.
    pub chat: ChatId,
    /// Bot user identifier (`0` falls back to `chat` when `chat` is a bot user).
    pub bot_id: i64,
    /// Display name of the bot.
    pub bot_name: String,
    /// Button or app title shown in the prompt.
    pub title: String,
    /// Optional explicit HTTPS Mini App URL (for menu/inline WebApp buttons).
    pub url: Option<String>,
    /// Optional `start_param` deep-link payload.
    pub start_param: Option<String>,
    /// Entry point triggering the launch.
    pub source: MiniAppLaunchSource,
}

/// Active permission confirmation prompt awaiting explicit user approval before RPC launch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MiniAppPermissionPrompt {
    /// Target conversation context.
    pub chat: ChatId,
    /// Target bot user identifier.
    pub bot_id: i64,
    /// Display name of the bot.
    pub bot_name: String,
    /// Mini App title.
    pub title: String,
    /// Optional validated HTTPS URL.
    pub url: Option<String>,
    /// Optional `start_param` value.
    pub start_param: Option<String>,
    /// Launch source.
    pub source: MiniAppLaunchSource,
    /// Whether the bot asks for permission to send messages.
    pub requests_write_access: bool,
    /// Whether launching from attach menu also adds the bot to the menu.
    pub needs_attach_install: bool,
    /// Whether a side-menu disclaimer applies.
    pub side_menu_disclaimer: bool,
}

/// Active launched Telegram Mini App session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActiveMiniAppSession {
    /// Conversation context.
    pub chat: ChatId,
    /// Target bot user identifier.
    pub bot_id: i64,
    /// Bot display name.
    pub bot_name: String,
    /// Mini App title.
    pub title: String,
    /// Telegram WebView query ID for `messages.prolongWebView` keepalive, if any.
    pub query_id: Option<i64>,
    /// Verified HTTPS launch URL returned by Telegram (`webViewResultUrl`).
    pub url: String,
    /// Whether Telegram requested full-height presentation.
    pub fullsize: bool,
    /// Whether Telegram requested fullscreen presentation.
    pub fullscreen: bool,
    /// Whether Telegram marked the URL same-origin.
    pub same_origin: bool,
    /// Close confirmation policy protecting unsaved Mini App state.
    pub close_guard: MiniAppCloseGuard,
    /// Whether a close request is currently waiting for explicit confirmation.
    pub close_confirmation_pending: bool,
}

/// Device or attachment capability requested by a Telegram Mini App (`L912`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MiniAppDeviceFeature {
    /// File / document attachment picker access inside the Mini App.
    FileAttachment,
    /// Geographic location access backed by `cranpose_services::location`.
    Location,
    /// Device orientation / motion sensor access backed by `cranpose_services::device_motion`.
    DeviceMotion,
}

impl MiniAppDeviceFeature {
    /// Human-readable capability name.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::FileAttachment => "File Attachments",
            Self::Location => "Location",
            Self::DeviceMotion => "Motion Sensors",
        }
    }
}

/// Independent permission decision for a single Mini App device feature (`L912`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum MiniAppPermissionDecision {
    /// User has not granted access yet.
    #[default]
    NotRequested,
    /// User explicitly granted this capability to the bot's Mini App.
    Granted,
    /// User explicitly revoked this capability; hardware/picker access stops immediately.
    Revoked,
}

impl MiniAppPermissionDecision {
    /// Returns whether access is currently allowed.
    #[must_use]
    pub const fn is_granted(self) -> bool {
        matches!(self, Self::Granted)
    }

    /// Short status label shown in the Mini App permissions drawer.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::NotRequested => "Not Granted",
            Self::Granted => "Allowed",
            Self::Revoked => "Revoked",
        }
    }
}

/// Independent per-bot file, location, and motion permission states (`L912`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MiniAppDevicePermissions {
    /// Permission for Mini App file attachment picker access.
    pub file_attachment: MiniAppPermissionDecision,
    /// Permission for Mini App geolocation access.
    pub location: MiniAppPermissionDecision,
    /// Permission for Mini App motion/orientation sensors.
    pub device_motion: MiniAppPermissionDecision,
}

impl MiniAppDevicePermissions {
    /// Reads the current decision for `feature`.
    #[must_use]
    pub const fn decision(self, feature: MiniAppDeviceFeature) -> MiniAppPermissionDecision {
        match feature {
            MiniAppDeviceFeature::FileAttachment => self.file_attachment,
            MiniAppDeviceFeature::Location => self.location,
            MiniAppDeviceFeature::DeviceMotion => self.device_motion,
        }
    }

    /// Updates a single capability independently without affecting the others.
    pub const fn set(
        &mut self,
        feature: MiniAppDeviceFeature,
        decision: MiniAppPermissionDecision,
    ) {
        match feature {
            MiniAppDeviceFeature::FileAttachment => self.file_attachment = decision,
            MiniAppDeviceFeature::Location => self.location = decision,
            MiniAppDeviceFeature::DeviceMotion => self.device_motion = decision,
        }
    }
}

/// Regional video verification, scoped to the current account and Mini App visit.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum AgeCheck {
    /// No verification is open.
    #[default]
    Closed,
    /// A restricted profile needs an explicit tap before checking access.
    Profile(ChatId),
    /// A request to Telegram is outstanding.
    Checking,
    /// Telegram does not currently require a video check.
    NotRequired,
    /// Consent is required before opening the designated bot.
    Offer {
        /// Bot name supplied by Telegram.
        username: String,
        /// Regional minimum age returned by Telegram.
        minimum: u32,
        /// Region that requires verification.
        region: String,
    },
    /// The verification Mini App is open for this bot ID.
    Active(i64),
    /// The policy or verification bot could not be loaded.
    Unavailable,
}

/// Public snapshot slice for Telegram Mini Apps and attachment-menu bots (`B02`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MiniAppsState {
    /// Current regional verification prompt.
    pub age_check: AgeCheck,
    /// Available and installed attachment-menu bots (`messages.getAttachMenuBots`).
    pub attach_menu_bots: Vec<AttachMenuBotEntry>,
    /// Server hash for `messages.getAttachMenuBots`.
    pub attach_menu_hash: i64,
    /// Whether `messages.getAttachMenuBots` is currently in flight.
    pub loading_attach_menu: bool,
    /// Bot currently being added or removed via `messages.toggleBotInAttachMenu`.
    pub toggling_bot_id: Option<i64>,
    /// Pending explicit launch permission prompt awaiting user approval.
    pub permission_prompt: Option<MiniAppPermissionPrompt>,
    /// Whether `messages.requestWebView` / `messages.requestMainWebView` is in flight.
    pub launching: bool,
    /// Active launched Mini App session, if open.
    pub active_session: Option<ActiveMiniAppSession>,
    /// Minimized Mini App sessions kept alive for quick switching without losing state.
    pub minimized_sessions: Vec<ActiveMiniAppSession>,
    /// Independent per-bot file/location/motion permission decisions (`(bot_id, permissions)`).
    pub device_permissions: Vec<(i64, MiniAppDevicePermissions)>,
    /// Transient confirmation banner inside Mini App UI.
    pub status_message: Option<String>,
    /// Last Mini App validation or RPC error, if any.
    pub error: Option<String>,
}

impl MiniAppsState {
    /// Returns the independent file/location/motion permissions recorded for `bot_id`.
    #[must_use]
    pub fn device_permissions_for(&self, bot_id: i64) -> MiniAppDevicePermissions {
        self.device_permissions
            .iter()
            .find(|(id, _)| *id == bot_id)
            .map_or_else(MiniAppDevicePermissions::default, |(_, perms)| *perms)
    }
}

/// Validates a Mini App URL against HTTPS-only and free-feature safety rules.
///
/// Rejects non-HTTPS schemes and paid Telegram Stars / Wallet / invoice checkout links.
pub fn validate_mini_app_url(url: &str) -> Result<String, &'static str> {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return Err("Mini App URL is empty.");
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("ton://")
        || lower.contains("tg://invoice")
        || lower.contains("t.me/$")
        || lower.contains("t.me/wallet")
        || lower.contains("wallet.tg")
    {
        return Err("Paid checkout and wallet Mini Apps are not authorized in CranGram.");
    }
    if !lower.starts_with("https://") {
        return Err("Only HTTPS Mini App URLs are permitted.");
    }
    let host = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("HTTPS://"))
        .unwrap_or("")
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("");
    if host.is_empty() || host.contains(char::is_whitespace) {
        return Err("Mini App URL has an invalid host.");
    }
    Ok(trimmed.to_owned())
}

/// Extracts the display host from an HTTPS Mini App URL for permission prompts.
#[must_use]
pub fn mini_app_display_host(url: &str) -> String {
    let trimmed = url.trim();
    trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("HTTPS://"))
        .unwrap_or(trimmed)
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("telegram.org")
        .to_owned()
}
