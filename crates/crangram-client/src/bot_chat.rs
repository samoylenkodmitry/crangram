//! Account-owned bot access to one private chat.

/// State reported by Telegram or a pending access change.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BotChatStatus {
    /// Telegram can deliver messages from this chat to the bot.
    Active,
    /// The bot is temporarily paused.
    Paused,
    /// A change is awaiting acknowledgement.
    Changing,
    /// Telegram did not confirm the last change.
    RefreshRequired,
}

/// A change to an existing business connection in a private chat.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BotChatAction {
    /// Temporarily stop delivery.
    Pause,
    /// Resume a paused connection.
    Resume,
    /// Exclude this chat until the account owner reconnects the bot.
    Exclude,
}

/// Bot and access level reported by the private chat's peer settings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BotChatAccess {
    /// Current revision of the chat's access state.
    pub revision: u64,
    /// Display name of the bot that manages this chat.
    pub name: String,
    /// Whether the bot may send replies.
    pub can_reply: bool,
    /// Current state including any pending change.
    pub status: BotChatStatus,
}
