//! Delegated bot management, guest bot mentions, bot-to-bot communication permissions,
//! and automated group guard-bot moderation (`L1128`, `L1129`, `L1130`, `L1131`).

use crate::model::ChatId;

/// Masked placeholder rendered for bot tokens until explicitly revealed.
pub const MASKED_BOT_TOKEN: &str = "••••••••••:••••••••••••••••••••••••••••••";

/// Explicit binary setting choice for `bots.setBotSettings`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BotSettingToggle {
    /// Enable the capability for this bot.
    Allow,
    /// Disable the capability for this bot.
    Deny,
}

impl BotSettingToggle {
    /// Returns the TL boolean corresponding to this toggle.
    #[must_use]
    pub const fn as_bool(self) -> bool {
        matches!(self, Self::Allow)
    }
}

/// Action on a delegated bot's API token (`bots.exportBotToken`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BotTokenAction {
    /// Export and reveal the current active token without invalidating it.
    Reveal,
    /// Revoke the existing token and generate a replacement token.
    RevokeAndRotate,
}

/// Join-request moderation policy when assigning an automated group guard bot (`L1131`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GuardJoinPolicy {
    /// Require join approval and let the assigned guard bot enforce policy.
    #[default]
    RequireApproval,
    /// Apply join approval policy to existing invite links as well.
    RequireApprovalOnInvites,
    /// Disable automated guard-bot join gating.
    Disabled,
}

/// Summary of a bot owned or managed by the signed-in account (`bots.getAdminedBots`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ManagedBotItem {
    /// Telegram user ID of the bot.
    pub bot_id: i64,
    /// Access hash required for `bots.*` RPCs.
    pub access_hash: i64,
    /// Current display name.
    pub name: String,
    /// Public `@username` without leading `@`, if any.
    pub username: Option<String>,
    /// Human-readable ownership / delegation note.
    pub ownership_label: String,
    /// Whether this bot supports guest-chat `@mention` mode (`user.bot_guestchat`).
    pub guest_chat_enabled: bool,
    /// Whether this bot may communicate with other bots (`bot_to_bot_communication_mode`).
    pub bot_to_bot_enabled: bool,
    /// Whether this bot can create/manage delegated sub-bots (`user.bot_can_manage_bots`).
    pub can_manage_bots: bool,
    /// Whether this bot can act as an automated group guard moderator (`user.bot_guard`).
    pub guard_enabled: bool,
    /// Editable short about bio.
    pub about: String,
    /// Editable full description.
    pub description: String,
    /// Last exported token when revealed (`None` while hidden/unloaded).
    pub exported_token: Option<String>,
    /// Whether the exported token is currently revealed in UI.
    pub token_revealed: bool,
}

impl ManagedBotItem {
    /// Returns the masked token unless explicitly revealed.
    #[must_use]
    pub fn display_token(&self) -> &str {
        if self.token_revealed
            && let Some(ref token) = self.exported_token
        {
            return token.as_str();
        }
        MASKED_BOT_TOKEN
    }
}

/// Request to create a new delegated bot (`bots.createBot`, `L1130`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CreateDelegatedBotRequest {
    /// Bot display name.
    pub name: String,
    /// Bot public username (must end with `bot`).
    pub username: String,
    /// Optional manager user ID (`None` uses `InputUserSelf`).
    pub manager_user_id: Option<i64>,
}

/// Request to update a managed bot's name, about text, and description (`bots.setBotInfo`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateBotProfileRequest {
    /// Target bot user ID.
    pub bot_id: i64,
    /// Updated display name.
    pub name: String,
    /// Updated about bio.
    pub about: String,
    /// Updated description.
    pub description: String,
}

/// Request to update granular bot capability settings (`bots.setBotSettings`, `L1128`–`L1131`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateBotPermissionsRequest {
    /// Target bot user ID.
    pub bot_id: i64,
    /// Enable or disable guest-chat mentions.
    pub guest_chat: Option<BotSettingToggle>,
    /// Enable or disable bot-to-bot communication in shared chats.
    pub bot_to_bot: Option<BotSettingToggle>,
    /// Enable or disable delegated bot management.
    pub can_manage_bots: Option<BotSettingToggle>,
    /// Enable or disable automated group guard-bot capability.
    pub guard: Option<BotSettingToggle>,
}

/// Request to assign or clear an automated group moderator guard bot (`L1131`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AssignGuardBotRequest {
    /// Target supergroup or channel.
    pub chat: ChatId,
    /// Join-request gating policy.
    pub policy: GuardJoinPolicy,
    /// Selected guard bot user ID (`None` clears the assigned guard bot).
    pub guard_bot_id: Option<i64>,
}

/// Attribution record for a message sent via guest-bot mention (`message.guestchat_via_from`, `L1128`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GuestBotReplyAttribution {
    /// Conversation containing the message.
    pub chat: ChatId,
    /// Server message ID.
    pub message_id: i64,
    /// Originating guest-bot peer ID.
    pub guest_bot_peer: ChatId,
    /// Display label for the guest bot badge (e.g. `"@helper_bot"`).
    pub label: String,
}

/// Known guest-bot candidate discovered in cached users (`user.bot_guestchat`, `L1128`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GuestBotCandidate {
    /// Bot user ID.
    pub bot_id: i64,
    /// Bot display name.
    pub name: String,
    /// Bot `@username` without leading `@`.
    pub username: String,
    /// Whether this bot can also act as an automated group guard moderator.
    pub is_guard: bool,
}

/// Public snapshot slice for delegated bots, guest bots, and bot-to-bot settings.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BotManagementState {
    /// Whether the delegated bot management dialog is open.
    pub open: bool,
    /// Whether `bots.getAdminedBots` is loading.
    pub loading: bool,
    /// Whether a create/edit/permission/token mutation is in flight.
    pub busy: bool,
    /// Managed and delegated bots returned by Telegram.
    pub bots: Vec<ManagedBotItem>,
    /// Cached guest-capable or guard-capable bots observed in chats/contacts.
    pub known_special_bots: Vec<GuestBotCandidate>,
    /// Guest-bot reply attributions extracted from `message.guestchat_via_from`.
    pub guest_replies: Vec<GuestBotReplyAttribution>,
    /// Latest confirmation banner text.
    pub status_message: Option<String>,
    /// Latest validation or RPC error text.
    pub error: Option<String>,
}

impl BotManagementState {
    /// Finds guest-bot reply attribution for a specific message, if present.
    #[must_use]
    pub fn guest_reply_for(
        &self,
        chat: ChatId,
        message_id: i64,
    ) -> Option<&GuestBotReplyAttribution> {
        self.guest_replies
            .iter()
            .find(|entry| entry.chat == chat && entry.message_id == message_id)
    }

    /// Detects if `draft_text` mentions a known guest-capable bot (`@username`), returning its
    /// explicit message-scope notice so users see exactly which messages the bot receives.
    #[must_use]
    pub fn active_guest_mention(&self, draft_text: &str) -> Option<(String, String)> {
        let lower = draft_text.to_ascii_lowercase();
        for bot in &self.known_special_bots {
            let needle = format!("@{}", bot.username.to_ascii_lowercase());
            if lower.contains(&needle) {
                return Some((
                    format!("@{}", bot.username),
                    format!(
                        "Guest bot @{} receives only this message and direct replies to it — not prior chat history.",
                        bot.username
                    ),
                ));
            }
        }
        for bot in &self.bots {
            if bot.guest_chat_enabled
                && let Some(ref uname) = bot.username
            {
                let needle = format!("@{}", uname.to_ascii_lowercase());
                if lower.contains(&needle) {
                    return Some((
                        format!("@{uname}"),
                        format!(
                            "Guest bot @{uname} receives only this message and direct replies to it — not prior chat history."
                        ),
                    ));
                }
            }
        }
        None
    }
}

/// Validates a new bot username according to Telegram's naming rule (letters/digits/underscores,
/// 5..=32 chars, ending with `bot`).
///
/// # Errors
/// Returns a human-readable validation error if the username is malformed.
pub fn validate_bot_username(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim().trim_start_matches('@');
    if trimmed.len() < 5 || trimmed.len() > 32 {
        return Err("Bot username must be 5 to 32 characters long.".into());
    }
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_')
    {
        return Err("Bot username may contain only letters, digits, and underscores.".into());
    }
    if !trimmed.to_ascii_lowercase().ends_with("bot") {
        return Err("Bot username must end with 'bot'.".into());
    }
    Ok(trimmed.to_owned())
}
