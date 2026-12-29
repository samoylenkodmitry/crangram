//! Files travel between a chat and a data center in memory.

mod comments;
mod member_directory;
mod notifications;
mod photos;
mod search_dates;
mod search_filters;
mod shared_media;
mod streams;
mod support;

mod dialog_mark;
mod dialogs;
#[path = "../support/forum.rs"]
mod forum;
mod topic_actions;
