//! Transfer totals and the times of cached files change with every file. Saving them each time
//! stopped a list that scrolled, so they are saved together.

use cranpose_services::unix_time_ms;

use super::{TelegramClient, persist_totals};
use crate::storage::media_times;

// The app loses at most this much when it dies without a notice.
const SAVE_AFTER_MS: u64 = 15_000;

pub(super) fn note_totals(c: &mut TelegramClient) {
    c.data_usage
        .unsaved_since_ms
        .get_or_insert_with(unix_time_ms);
}

pub(in crate::client) fn deadline(c: &TelegramClient) -> Option<u64> {
    c.data_usage
        .unsaved_since_ms
        .into_iter()
        .chain(media_times::unsaved_since_ms())
        .min()
        .map(|since| since.saturating_add(SAVE_AFTER_MS))
}

pub(in crate::client) fn tick(c: &mut TelegramClient, now_ms: u64) {
    if deadline(c).is_some_and(|at| at <= now_ms) {
        save_now(c);
    }
}

pub(in crate::client) fn save_now(c: &mut TelegramClient) {
    media_times::save_unsaved();
    if c.data_usage.unsaved_since_ms.take().is_some() {
        persist_totals(&c.session, &c.data_usage.state.usage);
    }
}
