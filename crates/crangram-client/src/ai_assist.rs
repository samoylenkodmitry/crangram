//! AI text editing (`messages.composeMessageWithAI`) and post/article summarization
//! (`messages.summarizeText`) with explicit style choice, cancellation, data disclosure,
//! availability signaling, and preserved access to original text (`L1132`, `L1133`).

use crate::model::ChatId;

/// Explicit disclosure notice shown before sending content for remote AI processing.
pub const AI_DATA_DISCLOSURE_NOTICE: &str = "Selected text or post content is sent to Telegram's AI service to generate an edited version or summary. Your original text remains intact locally.";

/// Supported editing modes for `messages.composeMessageWithAI` (`L1132`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AiComposeMode {
    /// Rewrite the selected text in the chosen tone/style.
    #[default]
    Rewrite,
    /// Fix spelling and grammar while keeping meaning unchanged.
    Proofread,
    /// Add context-appropriate emojis to the text.
    Emojify,
    /// Translate the text into a chosen target language.
    Translate,
}

impl AiComposeMode {
    /// Human-readable label for mode pills.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Rewrite => "Rewrite",
            Self::Proofread => "Proofread",
            Self::Emojify => "Emojify",
            Self::Translate => "Translate",
        }
    }
}

/// Supported tone / writing style choices for AI editing (`L1132`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum AiComposeTone {
    /// Balanced neutral phrasing.
    #[default]
    Neutral,
    /// Professional and formal phrasing.
    Formal,
    /// Relaxed conversational phrasing.
    Casual,
    /// Short, concise wording.
    Concise,
    /// Warm and friendly phrasing.
    Friendly,
    /// User-supplied custom single-use prompt.
    Custom(String),
}

impl AiComposeTone {
    /// Canonical Telegram `inputAiComposeToneDefault` tone identifier, when built-in.
    #[must_use]
    pub fn wire_tone(&self) -> Option<&str> {
        match self {
            Self::Neutral => Some("neutral"),
            Self::Formal => Some("formal"),
            Self::Casual => Some("casual"),
            Self::Concise => Some("concise"),
            Self::Friendly => Some("friendly"),
            Self::Custom(_) => None,
        }
    }

    /// Human-readable label for style chips.
    #[must_use]
    pub fn label(&self) -> &str {
        match self {
            Self::Neutral => "Neutral",
            Self::Formal => "Formal",
            Self::Casual => "Casual",
            Self::Concise => "Concise",
            Self::Friendly => "Friendly",
            Self::Custom(_) => "Custom",
        }
    }
}

/// Server availability state for Telegram AI editing or summarization.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum AiFeatureAvailability {
    /// Available on the connected Telegram account/server.
    #[default]
    Available,
    /// Unavailable on the connected account/server with explicit user explanation.
    Unavailable(String),
}

/// Request payload dispatched to `messages.composeMessageWithAI` (`L1132`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AiEditRequest {
    /// Selected or full draft text to transform.
    pub source_text: String,
    /// Transformation mode (Rewrite, Proofread, Emojify, Translate).
    pub mode: AiComposeMode,
    /// Selected tone / style.
    pub tone: AiComposeTone,
    /// ISO target language code when translating (e.g. `"en"`, `"es"`, `"de"`).
    pub translate_to_lang: Option<String>,
}

/// State of the AI text editor modal (`L1132`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AiEditState {
    /// Whether the AI text editing dialog is currently open.
    pub open: bool,
    /// Original selected/draft text preserved untouched for revert/cancellation.
    pub source_text: String,
    /// Transformed text returned by Telegram, if ready.
    pub result_text: Option<String>,
    /// Optional server diff preview returned by `ComposedMessageWithAI.diff_text`.
    pub diff_text: Option<String>,
    /// Last requested editing mode.
    pub mode: AiComposeMode,
    /// Last requested style/tone.
    pub tone: AiComposeTone,
    /// Selected target translation language code.
    pub translate_to_lang: String,
    /// Whether an AI editing RPC is in flight.
    pub loading: bool,
    /// Sequence guard used to drop cancelled or superseded responses.
    pub active_seq: u64,
    /// Whether the most recent request was explicitly cancelled by the user.
    pub cancelled: bool,
    /// Server availability status for AI editing.
    pub availability: AiFeatureAvailability,
    /// Last error message, if any.
    pub error: Option<String>,
}

/// Target content being summarized (`L1133`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SummaryTarget {
    /// A channel post or chat message summarized via `messages.summarizeText`.
    Message {
        /// Owning conversation or channel.
        chat: ChatId,
        /// Server message ID.
        message_id: i32,
        /// Display heading (e.g. channel name).
        title: String,
    },
    /// An Instant View web article summarized with preserved original text access.
    Article {
        /// Source article URL.
        url: String,
        /// Article title.
        title: String,
        /// Optional backing Telegram message when opened from a chat post.
        backing_message: Option<(ChatId, i32)>,
    },
}

/// Which view is currently shown inside the summary modal (`L1133`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SummaryViewMode {
    /// Display the generated summary alongside original access toggle.
    #[default]
    Summary,
    /// Display the full unmodified original post/article text.
    Original,
}

/// State of the post/article summary sheet (`L1133`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SummaryState {
    /// Whether the summarization sheet is open.
    pub open: bool,
    /// Target post or article being summarized.
    pub target: Option<SummaryTarget>,
    /// Complete original post/article text retained locally so the user can always view it.
    pub original_text: String,
    /// Server-generated summary text, if available.
    pub summary_text: Option<String>,
    /// Whether the summary or original text is currently focused in the sheet.
    pub view_mode: SummaryViewMode,
    /// Optional target language for translated summaries.
    pub to_lang: Option<String>,
    /// Optional summary tone hint.
    pub tone: Option<String>,
    /// Whether `messages.summarizeText` is currently in flight.
    pub loading: bool,
    /// Sequence guard for cancellation / target changes.
    pub active_seq: u64,
    /// Server availability status for summarization.
    pub availability: AiFeatureAvailability,
    /// Whether the user acknowledged the remote-processing disclosure before generating.
    pub disclosure_acknowledged: bool,
    /// Last error message, if any.
    pub error: Option<String>,
}

/// Combined AI assistance snapshot slice (`L1132` & `L1133`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AiAssistState {
    /// AI text editor state.
    pub edit: AiEditState,
    /// Post/article summarization state.
    pub summary: SummaryState,
}
