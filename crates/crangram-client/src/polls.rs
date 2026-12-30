//! Pure poll creation drafts, validation, and voter-list view models.

use crate::model::{ChatId, PollOptionView, SharedBytes};

/// Maximum UTF-8 characters allowed in a Telegram poll question.
pub const MAX_POLL_QUESTION_CHARS: usize = 255;

/// Maximum UTF-8 characters allowed in a separate poll description/caption.
pub const MAX_POLL_DESCRIPTION_CHARS: usize = 4_096;

/// Maximum UTF-8 characters allowed in a single poll answer option.
pub const MAX_POLL_OPTION_CHARS: usize = 100;

/// Maximum UTF-8 characters allowed in a quiz explanation.
pub const MAX_POLL_SOLUTION_CHARS: usize = 200;

/// Minimum options required to create a poll.
pub const MIN_POLL_OPTIONS: usize = 2;

/// Maximum options allowed in a single Telegram poll.
pub const MAX_POLL_OPTIONS: usize = 12;

/// Minimum auto-close period accepted by Telegram polls (5 seconds).
pub const MIN_POLL_CLOSE_PERIOD_SECS: i32 = 5;

/// Maximum auto-close period accepted by Telegram polls (30 days).
pub const MAX_POLL_CLOSE_PERIOD_SECS: i32 = 30 * 86_400;

/// User-authored poll or quiz payload sent through `messages.sendMedia`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PollDraft {
    /// Target conversation identifier.
    pub chat: ChatId,
    /// Optional forum topic root message id.
    pub topic_id: Option<i32>,
    /// Question prompt (supports Markdown formatting converted to entities).
    pub question: String,
    /// Optional separate poll description sent as the message caption.
    pub description: String,
    /// Ordered answer texts (supports Markdown formatting converted to entities).
    pub options: Vec<String>,
    /// When `true`, votes are anonymous (`public_voters = false`).
    pub anonymous: bool,
    /// When `true` (and `quiz` is `false`), voters may pick multiple answers.
    pub multiple_choice: bool,
    /// When `true`, the poll is a quiz with one or more correct options and optional explanation.
    pub quiz: bool,
    /// Zero-based indices into `options` marking the correct quiz answer(s).
    pub correct_options: Vec<usize>,
    /// Optional quiz explanation revealed after answering.
    pub solution: String,
    /// Optional auto-close timer in seconds (`5..=2_592_000`).
    pub close_period_secs: Option<i32>,
    /// Randomize answer order for each voter.
    pub shuffle_answers: bool,
    /// Prevent voters from retracting or changing their vote.
    pub revoting_disabled: bool,
    /// Allow participants to add new options after publication (non-quiz polls only).
    pub open_answers: bool,
    /// Hide vote counts and percentages until the poll closes.
    pub hide_results_until_close: bool,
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
    /// Description exceeds Telegram's character limit.
    #[error("Poll description cannot exceed {MAX_POLL_DESCRIPTION_CHARS} characters")]
    DescriptionTooLong,
    /// Fewer than two non-empty options.
    #[error("Add at least {MIN_POLL_OPTIONS} non-empty options")]
    TooFewOptions,
    /// More than the maximum number of options.
    #[error("A poll can have at most {MAX_POLL_OPTIONS} options")]
    TooManyOptions,
    /// One option exceeds Telegram's character limit.
    #[error("Poll options cannot exceed {MAX_POLL_OPTION_CHARS} characters")]
    OptionTooLong,
    /// Quiz requires selecting at least one valid correct option.
    #[error("Choose at least one correct answer for the quiz")]
    MissingCorrectOption,
    /// Quiz explanation exceeds Telegram's character limit.
    #[error("Quiz explanation cannot exceed {MAX_POLL_SOLUTION_CHARS} characters")]
    SolutionTooLong,
    /// Auto-close timer outside Telegram's supported range.
    #[error("Time limit must be between {MIN_POLL_CLOSE_PERIOD_SECS} seconds and 30 days")]
    InvalidClosePeriod,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ValidatedPollDraft {
    pub(crate) chat: ChatId,
    pub(crate) topic_id: Option<i32>,
    pub(crate) question: String,
    pub(crate) description: Option<String>,
    pub(crate) options: Vec<String>,
    pub(crate) public_voters: bool,
    pub(crate) multiple_choice: bool,
    pub(crate) quiz: bool,
    pub(crate) correct_options: Vec<usize>,
    pub(crate) solution: Option<String>,
    pub(crate) close_period_secs: Option<i32>,
    pub(crate) shuffle_answers: bool,
    pub(crate) revoting_disabled: bool,
    pub(crate) open_answers: bool,
    pub(crate) hide_results_until_close: bool,
}

impl PollDraft {
    /// Creates an empty anonymous single-choice poll draft for `chat`.
    #[must_use]
    pub fn new(chat: ChatId, topic_id: Option<i32>) -> Self {
        Self {
            chat,
            topic_id,
            question: String::new(),
            description: String::new(),
            options: Vec::new(),
            anonymous: true,
            multiple_choice: false,
            quiz: false,
            correct_options: Vec::new(),
            solution: String::new(),
            close_period_secs: None,
            shuffle_answers: false,
            revoting_disabled: false,
            open_answers: false,
            hide_results_until_close: false,
        }
    }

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
        let description_trimmed = self.description.trim();
        if description_trimmed.chars().count() > MAX_POLL_DESCRIPTION_CHARS {
            return Err(PollValidationError::DescriptionTooLong);
        }
        let description = (!description_trimmed.is_empty()).then(|| description_trimmed.to_owned());

        if let Some(secs) = self.close_period_secs
            && !(MIN_POLL_CLOSE_PERIOD_SECS..=MAX_POLL_CLOSE_PERIOD_SECS).contains(&secs)
        {
            return Err(PollValidationError::InvalidClosePeriod);
        }

        let mut options = Vec::with_capacity(self.options.len());
        let mut remapped_correct = Vec::new();
        for (idx, raw) in self.options.iter().enumerate() {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                continue;
            }
            if trimmed.chars().count() > MAX_POLL_OPTION_CHARS {
                return Err(PollValidationError::OptionTooLong);
            }
            if self.correct_options.contains(&idx) {
                remapped_correct.push(options.len());
            }
            options.push(trimmed.to_owned());
        }
        if options.len() < MIN_POLL_OPTIONS {
            return Err(PollValidationError::TooFewOptions);
        }
        if options.len() > MAX_POLL_OPTIONS {
            return Err(PollValidationError::TooManyOptions);
        }
        let correct_options = if self.quiz {
            if remapped_correct.is_empty() {
                return Err(PollValidationError::MissingCorrectOption);
            }
            remapped_correct
        } else {
            Vec::new()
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
        let multiple_choice = if self.quiz {
            correct_options.len() > 1
        } else {
            self.multiple_choice
        };
        Ok(ValidatedPollDraft {
            chat: self.chat,
            topic_id: self.topic_id,
            question,
            description,
            options,
            public_voters: !self.anonymous,
            multiple_choice,
            quiz: self.quiz,
            correct_options,
            solution,
            close_period_secs: self.close_period_secs,
            shuffle_answers: self.shuffle_answers,
            revoting_disabled: self.revoting_disabled,
            open_answers: !self.quiz && self.open_answers,
            hide_results_until_close: self.hide_results_until_close,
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
