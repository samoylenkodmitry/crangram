//! Responsive Cranpose composable UI for CranGram.

#![deny(unsafe_code)]
#![deny(missing_docs)]

mod app;
mod auth_view;
mod call_view;
mod dialog_list;
mod icons;
mod message_content;
mod message_view;
mod secret_sheet;
mod settings_view;
mod theme;
mod widgets;

pub use app::CrangramApp;
