//! Bot URL login confirmation (`messages.requestUrlAuth` / `messages.acceptUrlAuth`),
//! requested peer selection (`messages.sendBotRequestedPeer`), and Telegram Games
//! high-score leaderboards, score updates, and score sharing (`B03`).

use crate::ChatId;

/// Maximum number of peers a bot peer-picker request may ask for.
pub const MAX_REQUESTED_PEERS_LIMIT: usize = 10;

/// Target button and URL for Telegram bot login confirmation (`messages.requestUrlAuth`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UrlAuthTarget {
    /// Owning chat of the message carrying the login button, if triggered from a message.
    pub chat: Option<ChatId>,
    /// Message ID carrying the button, if triggered from a message.
    pub message_id: Option<i64>,
    /// Inline button identifier (`InlineButtonTypeUrlAuth.button_id`), if present.
    pub button_id: Option<i32>,
    /// Target website URL.
    pub url: String,
}

/// Pending Telegram website / bot login confirmation prompt returned by `messages.requestUrlAuth`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UrlAuthPrompt {
    /// Original target button / URL.
    pub target: UrlAuthTarget,
    /// Bot user ID requesting login authorization.
    pub bot_id: i64,
    /// Bot display name.
    pub bot_title: String,
    /// Optional bot `@username` without leading `@`.
    pub bot_username: Option<String>,
    /// Website domain requesting Telegram Login authorization.
    pub domain: String,
    /// Whether the bot also requests permission to send direct messages.
    pub request_write_access: bool,
    /// Whether the website requests sharing the user's phone number.
    pub request_phone_number: bool,
    /// Whether Telegram requires selecting/entering a verification match code first.
    pub match_codes_first: bool,
    /// Whether the target is an in-app integration.
    pub is_app: bool,
    /// Whether the prompt requested an unsupported wallet session (surfaced honestly; never auto-authorized).
    pub request_wallet: bool,
    /// Optional browser string reported by Telegram.
    pub browser: Option<String>,
    /// Optional OS/platform string reported by Telegram.
    pub platform: Option<String>,
    /// Optional geographic region reported by Telegram.
    pub region: Option<String>,
    /// Candidate match codes supplied by Telegram when `match_codes_first` is set.
    pub match_codes: Vec<String>,
}

/// Explicit user choices submitted to `messages.acceptUrlAuth`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UrlAuthDecision {
    /// Whether the user opted into allowing the bot to send direct messages.
    pub write_allowed: bool,
    /// Whether the user opted into sharing their phone number with the website.
    pub share_phone_number: bool,
    /// Selected verification match code when required by Telegram.
    pub match_code: Option<String>,
}

/// Eligibility filter advertised by a bot's `RequestPeer` reply-keyboard button.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RequestedPeerFilter {
    /// Requests one or more Telegram users or bots.
    User {
        /// Optional bot requirement (`Some(true)` = bots only, `Some(false)` = people only).
        bot: Option<bool>,
        /// Optional Premium requirement (`Some(true)` = Premium users only).
        premium: Option<bool>,
    },
    /// Requests one or more groups or supergroups.
    Group {
        /// Must be created/owned by the logged-in user.
        creator: bool,
        /// Bot must already be a participant.
        bot_participant: bool,
        /// Optional public username requirement.
        has_username: Option<bool>,
        /// Optional forum requirement.
        forum: Option<bool>,
    },
    /// Requests one or more broadcast channels.
    Broadcast {
        /// Must be created/owned by the logged-in user.
        creator: bool,
        /// Optional public username requirement.
        has_username: Option<bool>,
    },
    /// Requests creating a managed bot (surfaced explicitly with suggested defaults).
    CreateBot {
        /// Optional suggested bot display name.
        suggested_name: Option<String>,
        /// Optional suggested bot username.
        suggested_username: Option<String>,
    },
}

impl RequestedPeerFilter {
    /// Short human-readable summary of the peer kind requested by the bot.
    #[must_use]
    pub fn summary(&self) -> &'static str {
        match self {
            Self::User {
                bot: Some(true), ..
            } => "Select a bot",
            Self::User {
                bot: Some(false), ..
            } => "Select a person",
            Self::User { bot: None, .. } => "Select a user",
            Self::Group {
                forum: Some(true), ..
            } => "Select a forum group",
            Self::Group { creator: true, .. } => "Select a group you own",
            Self::Group { .. } => "Select a group",
            Self::Broadcast { creator: true, .. } => "Select a channel you own",
            Self::Broadcast { .. } => "Select a channel",
            Self::CreateBot { .. } => "Create or select a managed bot",
        }
    }
}

/// Active peer-selection prompt opened when the user taps a bot's `RequestPeer` button.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RequestedPeerRequest {
    /// Bot conversation where the button lives.
    pub chat: ChatId,
    /// Message ID carrying the reply keyboard.
    pub message_id: i64,
    /// Button identifier required by `messages.sendBotRequestedPeer`.
    pub button_id: i32,
    /// Original button label displayed on the bot keyboard.
    pub button_text: String,
    /// Eligibility filter advertised by the bot.
    pub filter: RequestedPeerFilter,
    /// Maximum number of peers that may be selected (`1..=10`).
    pub max_quantity: usize,
}

/// One candidate peer eligible for selection in a bot's requested-peer picker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RequestedPeerCandidate {
    /// Peer chat identifier.
    pub chat: ChatId,
    /// Display name or chat title.
    pub title: String,
    /// Optional public `@username` without leading `@`.
    pub username: Option<String>,
    /// True when the candidate is a bot user.
    pub is_bot: bool,
    /// True when the candidate is a group or megagroup.
    pub is_group: bool,
    /// True when the candidate is a broadcast channel.
    pub is_broadcast: bool,
    /// True when the candidate is a forum supergroup.
    pub is_forum: bool,
    /// True when the logged-in user owns this group or channel.
    pub is_creator: bool,
    /// Deterministic avatar palette color index.
    pub avatar_color: u8,
}

/// Filters locally known peers against a bot's [`RequestedPeerFilter`].
#[must_use]
pub fn filter_requested_peer_candidates(
    filter: &RequestedPeerFilter,
    candidates: &[RequestedPeerCandidate],
) -> Vec<RequestedPeerCandidate> {
    let mut matched: Vec<RequestedPeerCandidate> = candidates
        .iter()
        .filter(|cand| match filter {
            RequestedPeerFilter::User { bot, .. } => {
                matches!(cand.chat, ChatId::User(_))
                    && bot.is_none_or(|want_bot| cand.is_bot == want_bot)
            }
            RequestedPeerFilter::Group {
                creator,
                has_username,
                forum,
                ..
            } => {
                cand.is_group
                    && (!*creator || cand.is_creator)
                    && has_username.is_none_or(|want| cand.username.is_some() == want)
                    && forum.is_none_or(|want| cand.is_forum == want)
            }
            RequestedPeerFilter::Broadcast {
                creator,
                has_username,
            } => {
                cand.is_broadcast
                    && (!*creator || cand.is_creator)
                    && has_username.is_none_or(|want| cand.username.is_some() == want)
            }
            RequestedPeerFilter::CreateBot { .. } => {
                matches!(cand.chat, ChatId::User(_)) && cand.is_bot
            }
        })
        .cloned()
        .collect();
    matched.sort_by_key(|a| a.title.to_lowercase());
    matched
}

/// One row on a Telegram Game high-score leaderboard (`messages.getGameHighScores`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GameHighScoreRow {
    /// 1-based rank position on the leaderboard.
    pub pos: i32,
    /// Telegram user ID of the player.
    pub user_id: i64,
    /// Resolved display name of the player.
    pub display_name: String,
    /// Numeric score value.
    pub score: i32,
    /// Whether this row belongs to the logged-in user.
    pub is_self: bool,
}

/// Score submission payload for `messages.setGameScore`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GameScoreUpdate {
    /// New numeric score (must be non-negative).
    pub score: i32,
    /// Whether Telegram should update the embedded game message with the new leaderboard.
    pub edit_message: bool,
    /// Whether to allow lowering a previous higher score (`force = true`).
    pub force: bool,
}

/// Active Telegram Game modal state (metadata, launch URL, and leaderboard).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActiveGameSession {
    /// Chat hosting the game message.
    pub chat: ChatId,
    /// Message ID of the game message.
    pub message_id: i64,
    /// Game title extracted from the message.
    pub title: String,
    /// Game description extracted from the message.
    pub description: String,
    /// Launch URL returned by `messages.getBotCallbackAnswer { game: true }`, if any.
    pub launch_url: Option<String>,
    /// Current high-score rows ordered by leaderboard rank.
    pub scores: Vec<GameHighScoreRow>,
    /// Whether high scores or the launch URL are currently loading.
    pub loading: bool,
    /// Whether a `messages.setGameScore` update is currently in flight.
    pub submitting_score: bool,
}

/// Formats a readable game score summary suitable for sharing into a chat.
#[must_use]
pub fn format_game_score_share(title: &str, score: i32, rank: Option<i32>) -> String {
    let clean_title = title.trim();
    let game_name = if clean_title.is_empty() {
        "Telegram Game"
    } else {
        clean_title
    };
    match rank {
        Some(pos) if pos > 0 => format!("I scored {score} (#{pos}) in {game_name}!"),
        _ => format!("I scored {score} in {game_name}!"),
    }
}

/// Public snapshot slice for bot login confirmation, requested peer selection,
/// and Telegram Games (`B03`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BotExtensionsState {
    /// Whether `messages.requestUrlAuth` or `messages.acceptUrlAuth` is currently in flight.
    pub url_auth_loading: bool,
    /// Pending bot/website login confirmation modal, if open.
    pub url_auth_prompt: Option<UrlAuthPrompt>,
    /// Authorized destination URL returned by `messages.acceptUrlAuth` (ready to open).
    pub url_auth_accepted_url: Option<String>,
    /// Pending requested-peer picker modal, if open.
    pub peer_picker: Option<RequestedPeerRequest>,
    /// Eligible local peers matching `peer_picker.filter`.
    pub peer_candidates: Vec<RequestedPeerCandidate>,
    /// Whether `messages.sendBotRequestedPeer` is currently in flight.
    pub submitting_peers: bool,
    /// Active Telegram Game leaderboard / score-sharing modal, if open.
    pub active_game: Option<ActiveGameSession>,
    /// Transient confirmation banner for bot extension actions.
    pub status_message: Option<String>,
    /// Inline error message for failed bot extension actions.
    pub error: Option<String>,
}
