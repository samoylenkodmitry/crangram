//! Device playback preferences stay separate from Telegram's network profiles.
use cranpose_services::blob_store;

use super::{DataUsageSettingsState, DirtySlices, TelegramClient};
use crate::{
    AutoplayMedia, MediaAutoplay,
    storage::{self, MEDIA_AUTOPLAY, STORE_NAMESPACE, SessionRecord, account_blob_key},
};

fn key(session: &SessionRecord) -> Option<String> {
    session
        .account_key()
        .map(|owner| account_blob_key(owner, MEDIA_AUTOPLAY))
}

pub(super) fn clear(session: &SessionRecord) {
    if let Some(name) = key(session) {
        let _ = storage::remove_and_flush(&name);
    }
}

pub(super) fn restore(session: &SessionRecord, state: &mut DataUsageSettingsState) {
    let Some(name) = key(session) else { return };
    match blob_store().read(STORE_NAMESPACE, &name) {
        Ok(None) => return,
        Ok(Some(bytes)) => {
            if let Ok((gifs, videos)) = serde_json::from_slice::<(bool, bool)>(&bytes) {
                state.autoplay = MediaAutoplay { gifs, videos };
                return;
            }
        }
        Err(_) => {}
    }
    state.autoplay = MediaAutoplay {
        gifs: false,
        videos: false,
    };
    state.error = Some("Could not read playback preferences. Autoplay is off.".into());
}

pub(in crate::client) fn set_autoplay(c: &mut TelegramClient, change: AutoplayMedia) {
    let state = &mut c.data_usage.state;
    let mut next = state.autoplay;
    match change {
        AutoplayMedia::Gifs(enabled) => next.gifs = enabled,
        AutoplayMedia::Videos(enabled) => next.videos = enabled,
    }
    if next == state.autoplay {
        return;
    }
    let saved = key(&c.session).is_some_and(|name| {
        serde_json::to_vec(&(next.gifs, next.videos))
            .is_ok_and(|bytes| storage::write_and_flush(&name, &bytes).is_ok())
    });
    if saved {
        state.autoplay = next;
    } else {
        state.error = Some("Could not save playback preferences on this device.".into());
    }
    c.mark_dirty_slices(DirtySlices::DATA_USAGE);
}
