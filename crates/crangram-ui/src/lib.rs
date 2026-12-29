//! Responsive Cranpose composable UI for CranGram.

#![deny(unsafe_code)]
#![deny(missing_docs)]

mod app;
mod arrivals;
mod auth_view;
mod calendar_days;
mod call_view;
mod chat_bars;
mod chat_info_extended;
mod chat_info_view;
mod chat_menu;
mod chat_settings_dialog;
mod checklist_card;
mod checklist_dialogs;
mod comment_thread_view;
mod composer_assist;
mod composer_preview;
mod data;
mod deep_link_sheet;
mod device_dialog;
mod dialog_list;
mod dialog_rows;
mod drop_handler;
mod dye;
mod expression_picker;
mod fact_check_card;
mod file_progress;
mod folder_tabs;
mod forum_manage_dialog;
mod forum_topics;
mod forward_dialog;
mod glass;
mod glass_panel;
mod global_filters;
mod group_moderation_dialog;
mod header_blur;
mod icons;
mod invite_links_dialog;
mod list_actions;
mod live_glass;
mod location_contact_dialog;
mod look_picker;
mod media_album;
mod media_cards;
mod media_gallery;
mod media_player;
mod message_content;
mod message_selection;
mod message_view;
mod motion;
mod paste_handler;
mod photo_request;
mod pinned_sheet;
mod poll_dialogs;
mod presentation;
#[cfg(feature = "preview")]
mod preview;
mod public_post_prompt;
mod reading_order;
mod recent_searches;
mod registration_form;
mod report_dialog;
mod save_files;
mod schedule_picker;
mod scheduled_view;
mod search_dates;
mod search_filters;
mod search_header;
mod secret_sheet;
mod send_as_picker;
mod settings_view;
mod shared_folders_dialog;
mod tab_lens;
mod theme;
mod tide;
mod unread_alerts_overlay;
mod top_peers_strip;
mod transcribe_translate_ui;
mod verification_form;
mod wallpaper;
mod widgets;

pub use app::CrangramApp;
pub use photo_request::photo_request;
#[cfg(feature = "preview")]
pub use preview::{CrangramPreview, PreviewCommands, PreviewOverlays};
