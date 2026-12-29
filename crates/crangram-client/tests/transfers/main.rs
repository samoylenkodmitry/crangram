//! Files travel between a chat and a data center in memory.

// Message content and layout.
mod link_previews;
mod quotes;

mod comments;
mod downloads;
mod fact_check;
mod forwarding;
mod inactivity;
mod member_directory;
mod notifications;
mod offline_composer;
mod outbox_edits;
mod notify_settings;
mod photos;
mod pinned_list;
mod registration;
mod reporting;
mod search_dates;
mod search_filters;
mod shared_media;
mod streams;
mod support;
mod tags;
mod unread_alerts;
mod verification;

mod blocked;
mod calendar;
mod chat_settings;
mod checklists;
mod contacts_manage;
mod deep_link_preview;
mod dialog_batch;
mod dialog_mark;
mod dialogs;
mod drafts;
mod extended_profile;
mod folders;
#[path = "../support/forum.rs"]
mod forum;
mod forum_manage;
mod global_search;
mod history_cleanup;
mod invite_links;
mod location_contact;
mod instant_view;
mod polls;
mod privacy;
mod saved_sources;
mod send_as;
mod top_peers;
mod shared_folders;
mod topic_actions;
mod topic_links;
mod transcribe_translate;
mod two_step;

mod devices;
mod websites;
