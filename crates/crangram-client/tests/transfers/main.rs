//! Files travel between a chat and a data center in memory.

// Message content and layout.
mod link_previews;
mod quotes;

mod comments;
mod downloads;
mod fact_check;
mod member_directory;
mod notifications;
mod notify_settings;
mod photos;
mod pinned_list;
mod reactions;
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

mod admin_log;
mod archive_snooze;
mod blocked;
mod bot_interactions;
mod calendar;
mod deep_link_preview;
mod chat_settings;
mod checklists;
mod dialog_mark;
mod dialogs;
mod drafts;
mod extended_profile;
#[path = "../support/forum.rs"]
mod forum;
mod forum_manage;
mod global_search;
mod location_contact;
mod invite_links;
mod instant_view;
mod group_moderation;
mod peer_mentions;
mod member_actions;
mod polls;
mod profile_media;
mod saved_sources;
mod top_peers;
mod send_as;
mod shared_folders;
mod stickers_gifs;
mod topic_actions;
mod topic_links;
mod transcribe_translate;
mod two_step;

mod devices;
mod websites;
