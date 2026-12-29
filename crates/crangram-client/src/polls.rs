//! Pure poll creation drafts, validation, and voter-list view models.

use crate::model::{ChatId, PollOptionView, SharedBytes};

/// Maximum UTF-8 characters allowed in a Telegram poll question.
pub const MAX_POLL_QUESTION_CHARS: usize = 255;

/// Maximum UTF-8 characters allowed in a single poll answer option.
pub const MAX_POLL_OPTION_CHARS: usize = 100;

/// Maximum UTF-8 characters allowed in a quiz explanation.
pub const MAX_POLL_SOLUTION_CHARS: usize = 200;

/// Minimum options required to create a poll.
pub const MIN_POLL_OPTIONS: usize = 2;

/// Maximum options allowed in a single Telegram poll.
pub const MAX_POLL_OPTIONS: usize = 12;

/// User-authored poll or quiz payload sent through `messages.sendMedia`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PollDraft {
    /// Target conversation identifier.
    pub chat: ChatId,
    /// Optional forum topic root message id.
    pub topic_id: Option<i32>,
    /// Question prompt (supports Markdown formatting converted to entities).
    pub question: String,
    /// Ordered answer texts (supports Markdown formatting converted to entities).
    pub options: Vec<String>,
    /// When `true`, votes are anonymous (`public_voters = false`).
    pub anonymous: bool,
    /// When `true` (and `quiz` is `false`), voters may pick multiple answers.
    pub multiple_choice: bool,
    /// When `true`, the poll is a quiz with one correct option and optional explanation.
    pub quiz: bool,
    /// Zero-based index into `options` marking the correct quiz answer.
    pub correct_option: Option<usize>,
    /// Optional quiz explanation revealed after answering.
    pub solution: String,
}

/// Validation failure returned before sending a poll creation RPC.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum PollValidationError {
    /// Polls are not supported in secret chats.
    #[error("Polls are not supported in secret chats")]
    SecretChatUnsupported,
    /// Empty poll question.
    #[error("Enter a poll question")]
    EmptyQuestion,
    /// Question exceeds Telegram's character limit.
    #[error("Poll question cannot exceed {MAX_POLL_QUESTION_CHARS} characters")]
    QuestionTooLong,
    /// Fewer than two non-empty options.
    #[error("Add at least {MIN_POLL_OPTIONS} non-empty options")]
    TooFewOptions,
    /// More than the maximum number of options.
    #[error("A poll can have at most {MAX_POLL_OPTIONS} options")]
    TooManyOptions,
    /// One option exceeds Telegram's character limit.
    #[error("Poll options cannot exceed {MAX_POLL_OPTION_CHARS} characters")]
    OptionTooLong,
    /// Quiz requires selecting a valid correct option.
    #[error("Choose the correct answer for the quiz")]
    MissingCorrectOption,
    /// Quiz explanation exceeds Telegram's character limit.
    #[error("Quiz explanation cannot exceed {MAX_POLL_SOLUTION_CHARS} characters")]
    SolutionTooLong,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ValidatedPollDraft {
    pub(crate) chat: ChatId,
    pub(crate) topic_id: Option<i32>,
    pub(crate) question: String,
    pub(crate) options: Vec<String>,
    pub(crate) public_voters: bool,
    pub(crate) multiple_choice: bool,
    pub(crate) quiz: bool,
    pub(crate) correct_option: Option<usize>,
    pub(crate) solution: Option<String>,
}

impl PollDraft {
    /// Validates and normalizes the draft before dispatching `messages.sendMedia`.
    pub fn validate(&self) -> Result<(), PollValidationError> {
        self.validated().map(|_| ())
    }

    pub(crate) fn validated(&self) -> Result<ValidatedPollDraft, PollValidationError> {
        if self.chat.is_secret() {
            return Err(PollValidationError::SecretChatUnsupported);
        }
        let question = self.question.trim().to_owned();
        if question.is_empty() {
            return Err(PollValidationError::EmptyQuestion);
        }
        if question.chars().count() > MAX_POLL_QUESTION_CHARS {
            return Err(PollValidationError::QuestionTooLong);
        }
        let mut options = Vec::with_capacity(self.options.len());
        let mut remapped_correct = None;
        for (idx, raw) in self.options.iter().enumerate() {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                continue;
            }
            if trimmed.chars().count() > MAX_POLL_OPTION_CHARS {
                return Err(PollValidationError::OptionTooLong);
            }
            if self.correct_option == Some(idx) {
                remapped_correct = Some(options.len());
            }
            options.push(trimmed.to_owned());
        }
        if options.len() < MIN_POLL_OPTIONS {
            return Err(PollValidationError::TooFewOptions);
        }
        if options.len() > MAX_POLL_OPTIONS {
            return Err(PollValidationError::TooManyOptions);
        }
        let correct_option = if self.quiz {
            let Some(idx) = remapped_correct.filter(|&i| i < options.len()) else {
                return Err(PollValidationError::MissingCorrectOption);
            };
            Some(idx)
        } else {
            None
        };
        let solution = if self.quiz {
            let trimmed = self.solution.trim();
            if trimmed.chars().count() > MAX_POLL_SOLUTION_CHARS {
                return Err(PollValidationError::SolutionTooLong);
            }
            (!trimmed.is_empty()).then(|| trimmed.to_owned())
        } else {
            None
        };
        Ok(ValidatedPollDraft {
            chat: self.chat,
            topic_id: self.topic_id,
            question,
            options,
            public_voters: !self.anonymous,
            multiple_choice: !self.quiz && self.multiple_choice,
            quiz: self.quiz,
            correct_option,
            solution,
        })
    }
}

/// One voter returned by `messages.getPollVotes`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PollVoterEntry {
    /// Voter peer identifier (user, channel, or group).
    pub chat: ChatId,
    /// Display name resolved from Telegram `users`/`chats`.
    pub name: String,
    /// Optional public `@username` (without leading `@`).
    pub username: Option<String>,
    /// Option label(s) selected by this voter.
    pub option_labels: Vec<String>,
    /// Short formatted vote timestamp.
    pub date_label: String,
    /// Fallback avatar palette index.
    pub avatar_color: u8,
    /// Cached avatar bytes if already available locally.
    pub avatar_bytes: Option<SharedBytes>,
}

/// Active public-poll voter list modal state backed by `messages.getPollVotes`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PollVotersState {
    /// Conversation owning the poll message.
    pub chat: ChatId,
    /// Message identifier of the poll.
    pub message_id: i64,
    /// Telegram poll identifier.
    pub poll_id: i64,
    /// Poll question text for the modal header.
    pub question: String,
    /// Poll options available for per-option filtering.
    pub options: Vec<PollOptionView>,
    /// Active option filter (`None` shows voters across all options).
    pub selected_option: Option<Vec<u8>>,
    /// Server-reported total voter count for the current filter.
    pub total_count: i32,
    /// Loaded voter rows.
    pub voters: Vec<PollVoterEntry>,
    /// Cursor passed to `messages.getPollVotes` for the next page, if any.
    pub next_offset: Option<String>,
    /// Whether a voter-list RPC is currently in flight.
    pub loading: bool,
    /// Recoverable error message if the last fetch failed.
    pub error: Option<String>,
}
