//! Bot start parameters, command discovery, menu buttons, reply keyboards,
//! inline callback buttons, and inline query results (`B01`).

use crate::ChatId;

/// Maximum UTF-8 byte length for a Telegram bot `start_param` payload (`messages.startBot`).
pub const MAX_BOT_START_PARAM_BYTES: usize = 512;

/// One slash command advertised by a bot (`BotInfo.commands`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BotCommandItem {
    /// Command token without leading slash (e.g. `"help"`).
    pub command: String,
    /// Human-readable description shown in the command picker.
    pub description: String,
}

/// Menu button configuration advertised by a bot (`BotInfo.menu_button`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum BotMenuAction {
    /// Default Telegram behavior (commands button when commands exist).
    #[default]
    Default,
    /// Explicit commands menu button.
    Commands,
    /// Custom web-app / link menu button with display label and URL.
    WebApp {
        /// Button label.
        text: String,
        /// Target URL.
        url: String,
    },
}

/// Action carried by one button on a bot reply keyboard (`ReplyKeyboardMarkup`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReplyKeyboardButtonKind {
    /// Sends the button text as a regular message.
    Text,
    /// Requests the user's phone number (shows explicit notice; never shares without consent).
    RequestPhone,
    /// Requests the user's location (shows explicit notice; never shares without consent).
    RequestLocation,
    /// Requests creating a poll or quiz.
    RequestPoll {
        /// Whether Telegram requested a quiz specifically.
        quiz: Option<bool>,
    },
    /// Requests picking one or more peers matching a bot filter (`messages.sendBotRequestedPeer`).
    RequestPeer {
        /// Button identifier.
        button_id: i32,
        /// Eligibility filter advertised by the bot.
        filter: crate::RequestedPeerFilter,
        /// Maximum number of peers the user may select (`1..=10`).
        max_quantity: usize,
    },
    /// Opens a simple web view URL.
    WebView {
        /// Target URL.
        url: String,
    },
}

/// One button inside a row of a custom bot reply keyboard.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReplyKeyboardButton {
    /// Visible label.
    pub text: String,
    /// Semantic button kind.
    pub kind: ReplyKeyboardButtonKind,
}

/// Active custom reply keyboard for the open chat (`ReplyKeyboardMarkup`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReplyKeyboardState {
    /// Chat this keyboard belongs to.
    pub chat: ChatId,
    /// Source message ID that attached the keyboard.
    pub message_id: i64,
    /// Rows of reply keyboard buttons.
    pub rows: Vec<Vec<ReplyKeyboardButton>>,
    /// Hide the keyboard after the user taps a button.
    pub single_use: bool,
    /// Keep the keyboard visible even when normal keyboard is dismissed.
    pub persistent: bool,
    /// Optional custom input placeholder from the bot.
    pub placeholder: Option<String>,
}

/// Action carried by one inline button attached directly below a message (`ReplyInlineMarkup`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InlineButtonAction {
    /// Invokes `messages.getBotCallbackAnswer` with opaque callback payload.
    Callback {
        /// Opaque callback data bytes.
        data: Vec<u8>,
        /// Whether the bot requires 2FA password confirmation.
        requires_password: bool,
    },
    /// Opens an external or Telegram URL.
    Url(String),
    /// Requests Telegram Website/Bot Login confirmation before opening the URL (`B03`).
    UrlAuth {
        /// Target website URL.
        url: String,
        /// Inline button identifier (`InlineButtonTypeUrlAuth.button_id`), if present.
        button_id: Option<i32>,
        /// Optional replacement label shown when forwarded.
        fwd_text: Option<String>,
    },
    /// Switches the composer to an inline query (`@bot <query>`).
    SwitchInline {
        /// Prefilled inline query text.
        query: String,
        /// Whether to stay in the current chat (`same_peer`).
        same_peer: bool,
    },
    /// Copies text directly to the system clipboard.
    CopyText(String),
    /// Opens a bot web view URL.
    WebView(String),
    /// Opens a Telegram user profile.
    UserProfile(i64),
    /// Launches a Telegram HTML5 game callback.
    Game,
    /// Raw Buy button without a matching invoice.
    Buy,
    /// Review a specific unpaid invoice. The original total guards against stale forms.
    ReviewInvoice(crate::InvoiceOffer),
    /// Open an existing receipt in this conversation without initiating checkout.
    Receipt(i64),
    /// Disabled / non-interactive button.
    Disabled,
}

/// One inline button displayed underneath a Telegram message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InlineKeyboardButton {
    /// Visible label.
    pub text: String,
    /// Action executed on tap.
    pub action: InlineButtonAction,
}

/// Structured inline button grid attached to a single message.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MessageInlineKeyboard {
    /// Rows of inline buttons.
    pub rows: Vec<Vec<InlineKeyboardButton>>,
}

/// Feedback returned by `messages.getBotCallbackAnswer`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BotCallbackFeedback {
    /// Owning chat.
    pub chat: ChatId,
    /// Message whose inline button was pressed.
    pub message_id: i64,
    /// Optional feedback text returned by the bot.
    pub message: Option<String>,
    /// Whether Telegram requested an explicit modal alert (`alert = true`) rather than a toast.
    pub alert: bool,
    /// Optional URL returned by the bot (e.g. `t.me/...` deep link or game link).
    pub url: Option<String>,
}

/// One inline query result returned by `messages.getInlineBotResults`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InlineBotResultItem {
    /// Result ID required by `messages.sendInlineBotResult`.
    pub id: String,
    /// Telegram result type (e.g. `"article"`, `"photo"`, `"gif"`, `"sticker"`).
    pub result_type: String,
    /// Primary display title.
    pub title: String,
    /// Optional secondary description line.
    pub description: Option<String>,
}

/// Prompt advertised by an inline bot when PM setup is needed (`InlineBotSwitchPM`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InlineSwitchPmPrompt {
    /// Button text (e.g. `"Connect account"`).
    pub text: String,
    /// Deep-link `start_param` passed to `messages.startBot`.
    pub start_param: String,
}

/// Live inline query results panel (`@bot query`) for the active chat.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InlineQueryState {
    /// Target bot username (without `@`).
    pub bot_username: String,
    /// Resolved bot user ID when available.
    pub bot_user_id: Option<i64>,
    /// Active search query after `@bot `.
    pub query: String,
    /// Inline bot query ID required by `messages.sendInlineBotResult`.
    pub query_id: Option<i64>,
    /// Next pagination offset returned by the bot.
    pub next_offset: Option<String>,
    /// Optional switch-to-PM action button.
    pub switch_pm: Option<InlineSwitchPmPrompt>,
    /// Rendered inline results.
    pub results: Vec<InlineBotResultItem>,
    /// Whether an inline query RPC is currently in flight.
    pub loading: bool,
    /// Inline query error, if any.
    pub error: Option<String>,
}

/// Per-chat bot discovery metadata (`BotInfo`) and active composer keyboard state (`B01`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BotChatState {
    /// Whether the active chat is a bot conversation (or contains bots with commands).
    pub is_bot_chat: bool,
    /// Bot description shown before starting an empty bot chat.
    pub description: Option<String>,
    /// Discovered slash commands for the active chat.
    pub commands: Vec<BotCommandItem>,
    /// Menu button advertised by the active bot.
    pub menu_button: BotMenuAction,
    /// Active custom reply keyboard, if any (cleared on `ReplyKeyboardHide` or dismiss).
    pub reply_keyboard: Option<ReplyKeyboardState>,
    /// Active force-reply prompt from the bot, if any (`(message_id, placeholder)`).
    pub force_reply: Option<(i64, Option<String>)>,
    /// Inline button currently awaiting `messages.getBotCallbackAnswer`, if any.
    pub callback_in_flight: Option<(ChatId, i64)>,
    /// Most recent callback toast or modal alert.
    pub callback_feedback: Option<BotCallbackFeedback>,
    /// Receipt shown for a paid invoice in this conversation.
    pub receipt: Option<crate::PaymentReceipt>,
    /// Current invoice review. Contact values stay in the form.
    pub checkout: Option<crate::Checkout>,
    /// Live `@bot query` inline results state.
    pub inline_query: InlineQueryState,
    /// Whether `messages.startBot` is currently in flight.
    pub starting_bot: bool,
    /// Transient confirmation or info message for bot actions.
    pub status_message: Option<String>,
    /// Inline error from a failed bot action.
    pub error: Option<String>,
}

/// Parses an inline bot trigger from composer text (`"@botname query"`).
/// Returns `(bot_username, query)` when the text starts with `@<valid_username> `.
#[must_use]
pub fn parse_inline_bot_trigger(input: &str) -> Option<(String, String)> {
    let rest = input.strip_prefix('@')?;
    let space = rest.find(char::is_whitespace)?;
    let username = &rest[..space];
    if username.len() < 3
        || username.len() > 32
        || !username
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_')
    {
        return None;
    }
    let query = rest[space + 1..].to_owned();
    Some((username.to_owned(), query))
}

/// Validates a bot start parameter (`messages.startBot`).
pub fn validate_start_param(raw: &str) -> Result<String, &'static str> {
    let trimmed = raw.trim();
    if trimmed.len() > MAX_BOT_START_PARAM_BYTES {
        return Err("Bot start parameter is too long.");
    }
    Ok(trimmed.to_owned())
}
