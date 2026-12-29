//! Collaborative checklists (`messageMediaToDo`, `messages.toggleTodoCompleted`,
//! `messages.appendTodoList`, `inputMediaTodo`, `B06`).

use crate::ChatId;

/// Maximum checklist title length in Unicode scalar values.
pub const MAX_CHECKLIST_TITLE_CHARS: usize = 255;
/// Maximum individual task title length in Unicode scalar values.
pub const MAX_CHECKLIST_ITEM_CHARS: usize = 100;
/// Maximum number of tasks allowed in one checklist.
pub const MAX_CHECKLIST_ITEMS: usize = 30;

/// One task item inside a collaborative checklist (`TodoItem` + optional `TodoCompletion`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChecklistItemView {
    /// Stable Telegram item ID within the checklist.
    pub id: i32,
    /// Task label text.
    pub title: String,
    /// Whether this task has been marked completed.
    pub completed: bool,
    /// Peer who completed the task, when completed.
    pub completed_by: Option<ChatId>,
    /// Display name of the peer who completed the task, when available.
    pub completed_by_name: Option<String>,
    /// Unix timestamp in seconds when the task was completed, if known.
    pub completed_date: Option<i32>,
}

/// Draft payload for creating a new collaborative checklist (`inputMediaTodo`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChecklistDraft {
    /// Target cloud chat.
    pub chat: ChatId,
    /// Checklist title.
    pub title: String,
    /// Initial task titles (`1..=MAX_CHECKLIST_ITEMS`).
    pub items: Vec<String>,
    /// Whether other chat participants may append new tasks.
    pub others_can_append: bool,
    /// Whether other chat participants may mark tasks complete or incomplete.
    pub others_can_complete: bool,
    /// Optional message ID being replied to.
    pub reply_to_id: Option<i64>,
}

/// Draft payload for editing an existing outgoing collaborative checklist (`messages.editMessage`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChecklistEditDraft {
    /// Target cloud chat.
    pub chat: ChatId,
    /// Server message ID of the checklist message.
    pub message_id: i64,
    /// Updated checklist title.
    pub title: String,
    /// Updated `(id, title)` list (`id <= 0` assigns a fresh positive ID past existing IDs).
    pub items: Vec<(i32, String)>,
    /// Whether other participants may append tasks.
    pub others_can_append: bool,
    /// Whether other participants may toggle task completion.
    pub others_can_complete: bool,
}

/// Validation failure returned before dispatching a checklist RPC.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChecklistValidationError {
    /// Checklist title is blank.
    EmptyTitle,
    /// Checklist title exceeds [`MAX_CHECKLIST_TITLE_CHARS`].
    TitleTooLong,
    /// Checklist contains zero tasks.
    NoItems,
    /// Checklist exceeds [`MAX_CHECKLIST_ITEMS`].
    TooManyItems,
    /// One or more tasks have empty text.
    EmptyItem,
    /// One or more tasks exceed [`MAX_CHECKLIST_ITEM_CHARS`].
    ItemTooLong,
}

impl ChecklistValidationError {
    /// Human-readable validation message for inline UI feedback.
    #[must_use]
    pub const fn message(self) -> &'static str {
        match self {
            Self::EmptyTitle => "Enter a checklist title",
            Self::TitleTooLong => "Checklist title is too long (max 255 characters)",
            Self::NoItems => "Add at least one checklist task",
            Self::TooManyItems => "Checklists support at most 30 tasks",
            Self::EmptyItem => "Every checklist task needs a title",
            Self::ItemTooLong => "A checklist task is too long (max 100 characters)",
        }
    }
}

impl ChecklistDraft {
    /// Validates title and task items, returning normalized trimmed `(title, items)`.
    ///
    /// # Errors
    /// Returns [`ChecklistValidationError`] if the title or any task violates Telegram limits.
    pub fn validate(&self) -> Result<(String, Vec<String>), ChecklistValidationError> {
        let title = self.title.trim().to_owned();
        if title.is_empty() {
            return Err(ChecklistValidationError::EmptyTitle);
        }
        if title.chars().count() > MAX_CHECKLIST_TITLE_CHARS {
            return Err(ChecklistValidationError::TitleTooLong);
        }
        if self.items.is_empty() {
            return Err(ChecklistValidationError::NoItems);
        }
        if self.items.len() > MAX_CHECKLIST_ITEMS {
            return Err(ChecklistValidationError::TooManyItems);
        }
        let mut normalized = Vec::with_capacity(self.items.len());
        for raw in &self.items {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return Err(ChecklistValidationError::EmptyItem);
            }
            if trimmed.chars().count() > MAX_CHECKLIST_ITEM_CHARS {
                return Err(ChecklistValidationError::ItemTooLong);
            }
            normalized.push(trimmed.to_owned());
        }
        Ok((title, normalized))
    }
}

impl ChecklistEditDraft {
    /// Validates edited checklist fields, preserving positive IDs and assigning fresh IDs to new items.
    ///
    /// # Errors
    /// Returns [`ChecklistValidationError`] if the title or any task violates Telegram limits.
    pub fn validate(&self) -> Result<(String, Vec<(i32, String)>), ChecklistValidationError> {
        let title = self.title.trim().to_owned();
        if title.is_empty() {
            return Err(ChecklistValidationError::EmptyTitle);
        }
        if title.chars().count() > MAX_CHECKLIST_TITLE_CHARS {
            return Err(ChecklistValidationError::TitleTooLong);
        }
        if self.items.is_empty() {
            return Err(ChecklistValidationError::NoItems);
        }
        if self.items.len() > MAX_CHECKLIST_ITEMS {
            return Err(ChecklistValidationError::TooManyItems);
        }
        let mut next_id = self
            .items
            .iter()
            .map(|(id, _)| *id)
            .filter(|&id| id > 0)
            .max()
            .unwrap_or(0)
            .saturating_add(1);
        let mut normalized = Vec::with_capacity(self.items.len());
        for (id, raw) in &self.items {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return Err(ChecklistValidationError::EmptyItem);
            }
            if trimmed.chars().count() > MAX_CHECKLIST_ITEM_CHARS {
                return Err(ChecklistValidationError::ItemTooLong);
            }
            let assigned = if *id > 0 {
                *id
            } else {
                let fresh = next_id;
                next_id = next_id.saturating_add(1);
                fresh
            };
            normalized.push((assigned, trimmed.to_owned()));
        }
        Ok((title, normalized))
    }
}

/// Validates a batch of appended checklist tasks against the current task count and limits.
///
/// # Errors
/// Returns [`ChecklistValidationError`] if the appended batch is empty, exceeds item limits, or has blank text.
pub fn validate_append_items(
    existing_count: usize,
    raw_items: &[String],
) -> Result<Vec<String>, ChecklistValidationError> {
    if raw_items.is_empty() {
        return Err(ChecklistValidationError::NoItems);
    }
    if existing_count.saturating_add(raw_items.len()) > MAX_CHECKLIST_ITEMS {
        return Err(ChecklistValidationError::TooManyItems);
    }
    let mut normalized = Vec::with_capacity(raw_items.len());
    for raw in raw_items {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err(ChecklistValidationError::EmptyItem);
        }
        if trimmed.chars().count() > MAX_CHECKLIST_ITEM_CHARS {
            return Err(ChecklistValidationError::ItemTooLong);
        }
        normalized.push(trimmed.to_owned());
    }
    Ok(normalized)
}
