//! Cooperative pure-Rust Telegram client built strictly on Cranpose unified services.

#![deny(unsafe_code)]
#![deny(missing_docs)]

pub mod audio_bridge;
mod bot_interactions;
pub use bot_interactions::{
    BotCallbackFeedback, BotChatState, BotCommandItem, BotMenuAction, InlineBotResultItem,
    InlineButtonAction, InlineKeyboardButton, InlineQueryState, InlineSwitchPmPrompt,
    MAX_BOT_START_PARAM_BYTES, MessageInlineKeyboard, ReplyKeyboardButton, ReplyKeyboardButtonKind,
    ReplyKeyboardState, parse_inline_bot_trigger, validate_start_param,
};
mod calendar;
pub use calendar::{CalendarPage, CalendarSource, CalendarStatus, CalendarWindow};
mod cdn;
pub mod client;
pub mod dc_link;
mod deep_link;
pub mod discussion;
pub mod error;
mod fact_check;
pub use fact_check::MessageFactCheck;
pub mod forum;
mod forum_list;
pub use forum_list::{ForumList, ForumPaging, ForumRequest};
mod saved;
pub use saved::{
    SavedAction, SavedBrowser, SavedFilter, SavedHistory, SavedOffset, SavedReaction, SavedSource,
    SavedTag,
};
mod global_search;
pub use global_search::{
    GlobalCursor, GlobalFilters, GlobalHit, GlobalSearch, SearchFolder, SearchPeers,
};
mod history_day;
pub use history_day::{HistoryDay, SearchDates};
mod history_page;
pub use history_page::HistoryExtent;
mod link_preview;
pub use link_preview::{LinkPreview, PreviewLayout, PreviewSize, preview_links};
pub mod media;
mod media_stream;
pub use media_stream::MediaStream;
mod message_filter;
pub use message_filter::{ChatQuery, SearchFilters, SearchKind};
mod message_quote;
pub use message_quote::MessageQuote;
pub mod model;
mod notification_link;
pub use notification_link::NotificationLink;
mod pinned;
pub use pinned::PinnedListState;
pub mod polls;
pub mod qr;
mod rich_message;
pub mod rich_text;
pub mod scheduled;
mod search;
pub mod storage;
mod stream_queue;
mod topic_history;
pub use topic_history::TopicHistory;
pub mod updates;

pub use client::TelegramClient;
pub use discussion::{
    Discussion, DiscussionAction, DiscussionStatus, DiscussionTarget, PageSpan, PostComments,
    Posting,
};
pub use error::ClientError;
pub use model::*;
pub use polls::{
    MAX_POLL_OPTION_CHARS, MAX_POLL_OPTIONS, MAX_POLL_QUESTION_CHARS, MAX_POLL_SOLUTION_CHARS,
    MIN_POLL_OPTIONS, PollDraft, PollValidationError, PollVoterEntry, PollVotersState,
};
pub use qr::QrMatrix;
pub use rich_text::{
    RichText, encode_entities, parse_clipboard_html, parse_markdown, rebase_spans,
};
pub use scheduled::*;
pub use updates::base64url_encode;
