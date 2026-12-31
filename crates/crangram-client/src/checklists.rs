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

const ASSIGNEE_PREFIX: &str = " [Assigned: ";

/// Splits a checklist task title into `(base_title, optional_assignee)` when an assignment marker is present (`L480`).
#[must_use]
pub fn parse_checklist_task_assignee(title: &str) -> (&str, Option<&str>) {
    if let Some(stripped) = title.strip_suffix(']')
        && let Some((base, assignee)) = stripped.rsplit_once(ASSIGNEE_PREFIX)
    {
        let assignee = assignee.trim();
        if !assignee.is_empty() && !base.trim().is_empty() {
            return (base.trim_end(), Some(assignee));
        }
    }
    (title, None)
}

/// Formats a checklist task title with an optional assignee while respecting [`MAX_CHECKLIST_ITEM_CHARS`] (`L480`).
#[must_use]
pub fn format_checklist_task_with_assignee(base_title: &str, assignee: Option<&str>) -> String {
    let (clean_base, _) = parse_checklist_task_assignee(base_title.trim());
    let Some(raw_assignee) = assignee.map(str::trim).filter(|s| !s.is_empty()) else {
        return clean_base.to_owned();
    };
    let suffix = format!("{ASSIGNEE_PREFIX}{raw_assignee}]");
    let suffix_chars = suffix.chars().count();
    let max_base_chars = MAX_CHECKLIST_ITEM_CHARS.saturating_sub(suffix_chars);
    let trimmed_base: String = clean_base.chars().take(max_base_chars).collect();
    format!("{}{suffix}", trimmed_base.trim_end())
}

/// Human-readable assignment or reassignment notice emitted when a checklist task owner changes (`L480`).
#[must_use]
pub fn checklist_assignment_notice(
    task_title: &str,
    previous_assignee: Option<&str>,
    next_assignee: Option<&str>,
) -> String {
    let (clean_task, _) = parse_checklist_task_assignee(task_title);
    match (previous_assignee, next_assignee) {
        (Some(prev), Some(next)) if prev != next => {
            format!("Reassigned \"{clean_task}\" from {prev} to {next}")
        }
        (_, Some(next)) => format!("Assigned \"{clean_task}\" to {next}"),
        (Some(prev), None) => format!("Unassigned \"{clean_task}\" (was {prev})"),
        (None, None) => format!("Updated task \"{clean_task}\""),
    }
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
    /// Original `(id, title)` rows captured when editing started, used for conflict detection and ID reservation.
    pub base_items: Vec<(i32, String)>,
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
    /// Another participant modified the checklist while editing was in progress.
    Conflict,
    /// Allocating a fresh task ID would overflow `i32::MAX`.
    IdOverflow,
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
            Self::Conflict => {
                "Checklist changed while you were editing; reopen to review the latest tasks"
            }
            Self::IdOverflow => "Checklist task IDs have reached their maximum limit",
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
    /// Validates edited checklist fields, preserving positive IDs and reserving all IDs from `base_items`.
    ///
    /// # Errors
    /// Returns [`ChecklistValidationError`] if the title, tasks, or newly allocated IDs violate limits.
    pub fn validate(&self) -> Result<(String, Vec<(i32, String)>), ChecklistValidationError> {
        self.validate_with_reserved(&[])
    }

    /// Validates an edit against the current live checklist items, rejecting concurrent changes and reserving all known IDs.
    ///
    /// # Errors
    /// Returns [`ChecklistValidationError::Conflict`] if the live items changed since `base_items` was captured,
    /// or another [`ChecklistValidationError`] if fields or ID allocation fail validation.
    pub fn validate_against(
        &self,
        current_items: &[ChecklistItemView],
    ) -> Result<(String, Vec<(i32, String)>), ChecklistValidationError> {
        let current_snapshot: Vec<(i32, String)> = current_items
            .iter()
            .map(|it| (it.id, it.title.clone()))
            .collect();
        if self.base_items != current_snapshot {
            return Err(ChecklistValidationError::Conflict);
        }
        let current_ids: Vec<i32> = current_items.iter().map(|it| it.id).collect();
        self.validate_with_reserved(&current_ids)
    }

    fn validate_with_reserved(
        &self,
        extra_reserved_ids: &[i32],
    ) -> Result<(String, Vec<(i32, String)>), ChecklistValidationError> {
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
        let mut high_water = self
            .items
            .iter()
            .map(|(id, _)| *id)
            .chain(self.base_items.iter().map(|(id, _)| *id))
            .chain(extra_reserved_ids.iter().copied())
            .filter(|&id| id > 0)
            .max()
            .unwrap_or(0);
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
                let fresh = high_water
                    .checked_add(1)
                    .ok_or(ChecklistValidationError::IdOverflow)?;
                high_water = fresh;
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
