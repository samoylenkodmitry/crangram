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
mod notify_settings;
mod offline_composer;
mod outbox_edits;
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

mod account_lifecycle;
mod admin_log;
mod archive_snooze;
mod blocked;
mod bot_extensions;
mod bot_interactions;
mod calendar;
mod chat_settings;
mod chat_stats;
mod checklists;
mod community_discovery;
mod contacts_manage;
mod deep_link_preview;
mod dialog_batch;
mod dialog_mark;
mod dialogs;
mod drafts;
mod ephemeral_media;
mod effects_dice_emoji;
mod extended_profile;
mod folders;
#[path = "../support/forum.rs"]
mod forum;
mod forum_manage;
mod global_search;
mod group_moderation;
mod history_cleanup;
mod instant_view;
mod invite_links;
mod location_contact;
mod member_actions;
mod peer_mentions;
mod polls;
mod privacy;
mod profile_media;
mod saved_sources;
mod send_as;
mod shared_folders;
mod stickers_gifs;
mod stories;
mod top_peers;
mod topic_actions;
mod topic_links;
mod transcribe_translate;
mod two_step;

mod devices;
mod websites;
