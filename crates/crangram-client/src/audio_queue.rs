//! Persistent audio player queue, shuffle ordering, repeat modes, and serialization (`C04`).

use cranpose_services::blob_store;

use crate::model::ChatId;

/// Maximum number of tracks retained in the persistent audio playback queue.
pub const MAX_AUDIO_QUEUE_TRACKS: usize = 200;

const QUEUE_NAMESPACE: &str = "crangram";
const QUEUE_MAGIC: &[u8; 4] = b"CGAQ";
const LEGACY_QUEUE_VERSION: u8 = 1;
const QUEUE_VERSION: u8 = 2;
const FORWARD: u8 = 0;
const SHUFFLED: u8 = 1;
const REVERSED: u8 = 2;

/// Repeat behavior for the persistent audio player queue (`C04`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AudioRepeatMode {
    /// Stop at the end of the queue.
    #[default]
    Off,
    /// Loop back to the first track after the last track ends.
    All,
    /// Repeat the currently playing track indefinitely on auto-finish.
    One,
}

impl AudioRepeatMode {
    /// Advances through `Off -> All -> One -> Off`.
    #[must_use]
    pub const fn cycle(self) -> Self {
        match self {
            Self::Off => Self::All,
            Self::All => Self::One,
            Self::One => Self::Off,
        }
    }

    /// Short display label for the audio bar toggle.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Off => "Repeat: Off",
            Self::All => "Repeat: All",
            Self::One => "Repeat: 1",
        }
    }

    const fn to_byte(self) -> u8 {
        match self {
            Self::Off => 0,
            Self::All => 1,
            Self::One => 2,
        }
    }

    const fn from_byte(byte: u8) -> Self {
        match byte {
            1 => Self::All,
            2 => Self::One,
            _ => Self::Off,
        }
    }
}

/// Whether track advancement was triggered manually by the user/lock-screen or automatically on EOF.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AudioStepTrigger {
    /// Explicit Next button or lock-screen skip command.
    Manual,
    /// Automatic track completion (`PlayerState::Ended`).
    AutoEnd,
}

/// One audio track entry stored inside [`AudioQueueState`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AudioQueueTrack {
    /// Owning chat.
    pub chat: ChatId,
    /// Owning message ID.
    pub message_id: i64,
    /// Track display title.
    pub title: String,
    /// Optional performer / artist name.
    pub performer: Option<String>,
    /// MIME type string (e.g. `"audio/mpeg"`).
    pub mime_type: String,
    /// File size in bytes.
    pub size_bytes: i64,
    /// Track duration in seconds.
    pub duration_secs: i32,
}

/// Persistent audio playback queue with shuffle and repeat state (`C04`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AudioQueueState {
    /// Ordered playlist entries.
    pub tracks: Vec<AudioQueueTrack>,
    /// Active index into `tracks`, if any.
    pub current_index: Option<usize>,
    /// Whether shuffle playback order is enabled.
    pub shuffle: bool,
    /// Whether the playlist runs from the most recent message toward the oldest.
    pub reversed: bool,
    /// Active repeat policy (`Off`, `All`, `One`).
    pub repeat: AudioRepeatMode,
    /// Active permutation of `0..tracks.len()` used when `shuffle` is enabled.
    pub shuffle_order: Vec<usize>,
}

impl AudioQueueState {
    /// Returns the currently selected track, if any.
    #[must_use]
    pub fn current(&self) -> Option<&AudioQueueTrack> {
        self.current_index.and_then(|idx| self.tracks.get(idx))
    }

    /// Find the message in the current order, even after the queue was reordered.
    #[must_use]
    pub fn index_of(&self, chat: ChatId, id: i64) -> Option<usize> {
        self.tracks
            .iter()
            .position(|track| track.chat == chat && track.message_id == id)
    }

    /// Match all search terms against the artist or title. Results retain playlist indices.
    #[must_use]
    pub fn matching_indices(&self, query: &str) -> Vec<usize> {
        let query = query.trim().to_lowercase();
        if query.is_empty() {
            return (0..self.tracks.len()).collect();
        }
        self.tracks
            .iter()
            .enumerate()
            .filter_map(|(index, track)| {
                let title = track.title.to_lowercase();
                let artist = track
                    .performer
                    .as_deref()
                    .unwrap_or_default()
                    .to_lowercase();
                query
                    .split_whitespace()
                    .all(|term| title.contains(term) || artist.contains(term))
                    .then_some(index)
            })
            .collect()
    }

    /// Starts a new playlist with a fresh order if shuffle is enabled.
    pub fn start_playlist(&mut self, tracks: Vec<AudioQueueTrack>, chat: ChatId, message_id: i64) {
        let seed = self.shuffle_seed(self.shuffle);
        self.load_playlist(tracks, chat, message_id, seed);
    }

    /// Replaces the queue with `tracks` (capped and deduplicated) and selects `(chat, message_id)`.
    pub fn load_playlist(
        &mut self,
        tracks: Vec<AudioQueueTrack>,
        target_chat: ChatId,
        target_message_id: i64,
        shuffle_seed: u64,
    ) -> Option<&AudioQueueTrack> {
        // Keep a bounded window around the tapped song, even in long histories.
        let mut seen = std::collections::HashSet::new();
        let mut tracks = tracks;
        tracks.retain(|t| seen.insert((t.chat, t.message_id)));
        let target = tracks
            .iter()
            .position(|t| t.chat == target_chat && t.message_id == target_message_id);
        let start = target
            .unwrap_or_default()
            .saturating_sub(MAX_AUDIO_QUEUE_TRACKS / 2)
            .min(tracks.len().saturating_sub(MAX_AUDIO_QUEUE_TRACKS));
        self.tracks = tracks
            .into_iter()
            .skip(start)
            .take(MAX_AUDIO_QUEUE_TRACKS)
            .collect();
        if self.reversed {
            self.tracks.reverse();
        }
        self.current_index = match target {
            Some(index) if self.reversed => Some(self.tracks.len() - 1 - (index - start)),
            Some(index) => Some(index - start),
            None => (!self.tracks.is_empty()).then_some(0),
        };
        self.rebuild_shuffle_order(shuffle_seed);
        self.current()
    }

    /// Adds a newer track at the chronological end, up to [`MAX_AUDIO_QUEUE_TRACKS`].
    pub fn enqueue(&mut self, track: AudioQueueTrack) {
        if self.tracks.len() >= MAX_AUDIO_QUEUE_TRACKS {
            return;
        }
        if self
            .tracks
            .iter()
            .any(|t| t.chat == track.chat && t.message_id == track.message_id)
        {
            return;
        }
        if self.reversed {
            self.tracks.insert(0, track);
            self.current_index = self.current_index.map(|i| i + 1);
            return;
        }
        let new_idx = self.tracks.len();
        self.tracks.push(track);
        if self.shuffle {
            self.shuffle_order.push(new_idx);
        }
    }

    /// Selects the track at `index`, returning it when valid.
    pub fn select_index(&mut self, index: usize) -> Option<&AudioQueueTrack> {
        if index >= self.tracks.len() {
            return None;
        }
        self.current_index = Some(index);
        self.tracks.get(index)
    }

    /// Removes the track at `index`, adjusting `current_index` and `shuffle_order`.
    ///
    /// Returns `true` if the removed track was the currently active track.
    pub fn remove_at(&mut self, index: usize) -> bool {
        if index >= self.tracks.len() {
            return false;
        }
        let was_current = self.current_index == Some(index);
        let shuffle_position = self.shuffle_order.iter().position(|&slot| slot == index);
        self.tracks.remove(index);
        self.shuffle_order.retain(|&idx| idx != index);
        for slot in &mut self.shuffle_order {
            if *slot > index {
                *slot -= 1;
            }
        }
        self.current_index = match self.current_index {
            None => None,
            Some(_) if self.tracks.is_empty() => None,
            Some(cur) if cur == index => {
                let position = shuffle_position.unwrap_or(index);
                let next = if position == self.tracks.len() && self.repeat == AudioRepeatMode::All {
                    0
                } else {
                    position.min(self.tracks.len() - 1)
                };
                Some(self.shuffle_order.get(next).copied().unwrap_or(next))
            }
            Some(cur) if cur > index => Some(cur - 1),
            Some(cur) => Some(cur),
        };
        was_current
    }

    /// Reverses playback and display order without switching the playing song.
    pub fn toggle_reverse(&mut self) {
        self.shuffle = false;
        self.shuffle_order.clear();
        self.reversed = !self.reversed;
        self.tracks.reverse();
        let len = self.tracks.len();
        self.current_index = self.current_index.filter(|&i| i < len).map(|i| len - 1 - i);
    }

    /// Toggle shuffle with a fresh permutation each time it is enabled.
    pub fn change_shuffle(&mut self) {
        self.toggle_shuffle(self.shuffle_seed(!self.shuffle));
    }

    fn shuffle_seed(&self, randomize: bool) -> u64 {
        let mut bytes = [0_u8; size_of::<u64>()];
        if randomize && cranpose_services::fill_random(&mut bytes).is_ok() {
            u64::from_ne_bytes(bytes)
        } else {
            account_seed(self)
        }
    }

    /// Toggles shuffle mode and computes a deterministic permutation keeping the active track first.
    pub fn toggle_shuffle(&mut self, seed: u64) {
        if self.reversed {
            self.toggle_reverse();
        }
        self.shuffle = !self.shuffle;
        self.rebuild_shuffle_order(seed);
    }

    /// Cycles repeat mode (`Off -> All -> One -> Off`).
    pub fn cycle_repeat(&mut self) {
        self.repeat = self.repeat.cycle();
    }

    /// Advances to the next track respecting shuffle and repeat settings.
    pub fn step_next(&mut self, trigger: AudioStepTrigger) -> Option<&AudioQueueTrack> {
        if self.tracks.is_empty() {
            self.current_index = None;
            return None;
        }
        let cur = self.current_index.unwrap_or(0).min(self.tracks.len() - 1);
        if trigger == AudioStepTrigger::AutoEnd && self.repeat == AudioRepeatMode::One {
            self.current_index = Some(cur);
            return self.tracks.get(cur);
        }
        let next_idx = if self.shuffle && self.shuffle_order.len() == self.tracks.len() {
            let pos = self
                .shuffle_order
                .iter()
                .position(|&idx| idx == cur)
                .unwrap_or(0);
            if pos + 1 < self.shuffle_order.len() {
                Some(self.shuffle_order[pos + 1])
            } else if self.repeat == AudioRepeatMode::All {
                self.shuffle_order.first().copied()
            } else {
                None
            }
        } else if cur + 1 < self.tracks.len() {
            Some(cur + 1)
        } else if self.repeat == AudioRepeatMode::All {
            Some(0)
        } else {
            None
        };
        let next = next_idx?;
        self.current_index = Some(next);
        self.tracks.get(next)
    }

    /// Steps backward to the previous track respecting shuffle and repeat settings.
    pub fn step_previous(&mut self) -> Option<&AudioQueueTrack> {
        if self.tracks.is_empty() {
            self.current_index = None;
            return None;
        }
        let cur = self.current_index.unwrap_or(0).min(self.tracks.len() - 1);
        let prev_idx = if self.shuffle && self.shuffle_order.len() == self.tracks.len() {
            let pos = self
                .shuffle_order
                .iter()
                .position(|&idx| idx == cur)
                .unwrap_or(0);
            if pos > 0 {
                Some(self.shuffle_order[pos - 1])
            } else if self.repeat == AudioRepeatMode::All {
                self.shuffle_order.last().copied()
            } else {
                Some(cur)
            }
        } else if cur > 0 {
            Some(cur - 1)
        } else if self.repeat == AudioRepeatMode::All {
            Some(self.tracks.len() - 1)
        } else {
            Some(0)
        };
        let prev = prev_idx?;
        self.current_index = Some(prev);
        self.tracks.get(prev)
    }

    /// Clears all tracks while preserving the user's shuffle and repeat preferences.
    pub fn clear_tracks(&mut self) {
        self.tracks.clear();
        self.current_index = None;
        self.shuffle_order.clear();
    }

    fn rebuild_shuffle_order(&mut self, seed: u64) {
        self.shuffle_order.clear();
        if !self.shuffle || self.tracks.is_empty() {
            return;
        }
        let mut rest: Vec<usize> = (0..self.tracks.len()).collect();
        if let Some(cur) = self.current_index.filter(|&i| i < rest.len()) {
            rest.remove(cur);
            self.shuffle_order.push(cur);
        }
        // Deterministic splitmix64 Fisher-Yates shuffle.
        let mut state = seed ^ 0x9E37_79B9_7F4A_7C15;
        for i in (1..rest.len()).rev() {
            state = splitmix64(state);
            let j = (state as usize) % (i + 1);
            rest.swap(i, j);
        }
        self.shuffle_order.extend(rest);
    }
}

const fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

fn queue_blob_key(account_id: i64) -> String {
    format!("audio_queue_v1_{account_id}")
}

/// Persists non-secret audio queue tracks and shuffle/repeat preferences to `blob_store()`.
pub fn save_audio_queue(account_id: i64, state: &AudioQueueState) {
    write_queue(&queue_blob_key(account_id), state);
}

fn account_blob(account: crate::AccountKey) -> String {
    format!("audio_queue_v2_{}", account.storage_suffix())
}

/// Stores playback order separately for each Telegram environment and account.
pub fn persist_account_queue(account: crate::AccountKey, state: &AudioQueueState) {
    write_queue(&account_blob(account), state);
}

pub(crate) fn remove_account_queue(account: crate::AccountKey) {
    let _ = blob_store().remove(QUEUE_NAMESPACE, &account_blob(account));
}

/// Restores a registered account's queue. Only migrate an unambiguous legacy queue.
#[must_use]
pub fn restore_account_queue(accounts: &crate::AccountsState) -> AudioQueueState {
    let Some(key) = accounts.active_account else {
        return AudioQueueState::default();
    };
    let store = blob_store();
    let target = account_blob(key);
    match store.read(QUEUE_NAMESPACE, &target) {
        Ok(Some(bytes)) => return decode_audio_queue(&bytes).unwrap_or_default(),
        Err(_) => return AudioQueueState::default(),
        Ok(None) => {}
    }
    if !accounts.has_account(key)
        || accounts
            .accounts
            .iter()
            .any(|other| other.key != key && other.key.user_id == key.user_id)
    {
        return AudioQueueState::default();
    }
    let source = queue_blob_key(key.user_id);
    let Ok(Some(bytes)) = store.read(QUEUE_NAMESPACE, &source) else {
        return AudioQueueState::default();
    };
    let Some(queue) = decode_audio_queue(&bytes) else {
        return AudioQueueState::default();
    };
    if store.write(QUEUE_NAMESPACE, &target, &bytes).is_ok() {
        let _ = store.remove(QUEUE_NAMESPACE, &source);
    }
    queue
}

fn write_queue(key: &str, state: &AudioQueueState) {
    let mut persisted_tracks = Vec::new();
    let mut mapped_current: Option<u32> = None;
    let mut remap = vec![None; state.tracks.len()];
    for (idx, track) in state.tracks.iter().enumerate() {
        if track.chat.is_secret() {
            continue;
        }
        remap[idx] = u32::try_from(persisted_tracks.len()).ok();
        if state.current_index == Some(idx) {
            mapped_current = remap[idx];
        }
        persisted_tracks.push(track);
    }
    let mut out = Vec::new();
    out.extend_from_slice(QUEUE_MAGIC);
    out.push(QUEUE_VERSION);
    out.push(if state.shuffle {
        SHUFFLED
    } else if state.reversed {
        REVERSED
    } else {
        FORWARD
    });
    out.push(state.repeat.to_byte());
    out.extend_from_slice(&mapped_current.unwrap_or(u32::MAX).to_le_bytes());
    out.extend_from_slice(&(persisted_tracks.len() as u32).to_le_bytes());
    for track in persisted_tracks {
        let (chat_tag, chat_num) = encode_chat_id(track.chat);
        out.push(chat_tag);
        out.extend_from_slice(&chat_num.to_le_bytes());
        out.extend_from_slice(&track.message_id.to_le_bytes());
        write_str(&mut out, &track.title);
        write_opt_str(&mut out, track.performer.as_deref());
        write_str(&mut out, &track.mime_type);
        out.extend_from_slice(&track.size_bytes.to_le_bytes());
        out.extend_from_slice(&track.duration_secs.to_le_bytes());
    }
    // Save the actual remaining order. Re-seeding at restore loses shuffle history.
    if state.shuffle {
        for &slot in &state.shuffle_order {
            if let Some(Some(index)) = remap.get(slot) {
                out.extend_from_slice(&index.to_le_bytes());
            }
        }
    }
    if let Err(err) = blob_store().write(QUEUE_NAMESPACE, key, &out) {
        log::warn!("failed to persist audio queue: {err}");
    }
}

/// Loads the persisted audio queue for `account_id`, returning an empty default on absence or corruption.
#[must_use]
pub fn load_audio_queue(account_id: i64) -> AudioQueueState {
    let Ok(Some(bytes)) = blob_store().read(QUEUE_NAMESPACE, &queue_blob_key(account_id)) else {
        return AudioQueueState::default();
    };
    decode_audio_queue(&bytes).unwrap_or_default()
}

/// Removes the persisted audio queue for `account_id`.
pub fn clear_audio_queue_storage(account_id: i64) {
    let _ = blob_store().remove(QUEUE_NAMESPACE, &queue_blob_key(account_id));
}

fn decode_audio_queue(bytes: &[u8]) -> Option<AudioQueueState> {
    if bytes.len() < 15 || &bytes[0..4] != QUEUE_MAGIC {
        return None;
    }
    let legacy = match bytes[4] {
        LEGACY_QUEUE_VERSION => true,
        QUEUE_VERSION => false,
        _ => return None,
    };
    let (shuffle, reversed) = match bytes[5] {
        FORWARD => (false, false),
        SHUFFLED => (true, false),
        REVERSED if !legacy => (false, true),
        _ => return None,
    };
    let repeat = AudioRepeatMode::from_byte(bytes[6]);
    let current_raw = u32::from_le_bytes([bytes[7], bytes[8], bytes[9], bytes[10]]);
    let count = u32::from_le_bytes([bytes[11], bytes[12], bytes[13], bytes[14]]) as usize;
    if count > MAX_AUDIO_QUEUE_TRACKS {
        return None;
    }
    let mut cursor = 15usize;
    let mut tracks = Vec::with_capacity(count);
    for _ in 0..count {
        let tag = *bytes.get(cursor)?;
        cursor += 1;
        let chat_num = read_i64(bytes, &mut cursor)?;
        let chat = decode_chat_id(tag, chat_num)?;
        let message_id = read_i64(bytes, &mut cursor)?;
        let title = read_str(bytes, &mut cursor)?;
        let title = if legacy && crate::storage::sniff_media_mime(&[], &title).starts_with("audio/")
        {
            crate::track_metadata::file_title(&title)
        } else {
            title
        };
        let performer = read_opt_str(bytes, &mut cursor)?;
        let mime_type = read_str(bytes, &mut cursor)?;
        let size_bytes = read_i64(bytes, &mut cursor)?;
        let duration_secs = read_i32(bytes, &mut cursor)?;
        tracks.push(AudioQueueTrack {
            chat,
            message_id,
            title,
            performer,
            mime_type,
            size_bytes,
            duration_secs,
        });
    }
    let current_index = if current_raw == u32::MAX {
        None
    } else {
        let idx = current_raw as usize;
        (idx < tracks.len()).then_some(idx)
    };
    let mut state = AudioQueueState {
        tracks,
        current_index,
        shuffle,
        reversed,
        repeat,
        shuffle_order: Vec::new(),
    };
    if legacy {
        state.rebuild_shuffle_order(account_seed(&state));
    } else if shuffle {
        let mut seen = vec![false; count];
        for _ in 0..count {
            let slot = usize::try_from(read_i32(bytes, &mut cursor)?).ok()?;
            if std::mem::replace(seen.get_mut(slot)?, true) {
                return None;
            }
            state.shuffle_order.push(slot);
        }
    }
    (cursor == bytes.len()).then_some(state)
}

fn account_seed(state: &AudioQueueState) -> u64 {
    state
        .tracks
        .first()
        .map_or(1, |t| t.message_id as u64 ^ (state.tracks.len() as u64))
}

fn encode_chat_id(chat: ChatId) -> (u8, i64) {
    match chat {
        ChatId::User(id) => (1, id),
        ChatId::Group(id) => (2, id),
        ChatId::Channel(id) => (3, id),
        ChatId::Secret(id) => (4, i64::from(id)),
    }
}

fn decode_chat_id(tag: u8, num: i64) -> Option<ChatId> {
    match tag {
        1 => Some(ChatId::User(num)),
        2 => Some(ChatId::Group(num)),
        3 => Some(ChatId::Channel(num)),
        _ => None,
    }
}

fn write_str(out: &mut Vec<u8>, s: &str) {
    let bytes = s.as_bytes();
    out.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(bytes);
}

fn write_opt_str(out: &mut Vec<u8>, s: Option<&str>) {
    match s {
        Some(value) => {
            out.push(1);
            write_str(out, value);
        }
        None => out.push(0),
    }
}

fn read_i32(bytes: &[u8], cursor: &mut usize) -> Option<i32> {
    let slice = bytes.get(*cursor..*cursor + 4)?;
    *cursor += 4;
    Some(i32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn read_i64(bytes: &[u8], cursor: &mut usize) -> Option<i64> {
    let slice = bytes.get(*cursor..*cursor + 8)?;
    *cursor += 8;
    Some(i64::from_le_bytes([
        slice[0], slice[1], slice[2], slice[3], slice[4], slice[5], slice[6], slice[7],
    ]))
}

fn read_str(bytes: &[u8], cursor: &mut usize) -> Option<String> {
    let len = read_i32(bytes, cursor).and_then(|n| usize::try_from(n).ok())?;
    if len > 65_536 {
        return None;
    }
    let slice = bytes.get(*cursor..*cursor + len)?;
    *cursor += len;
    String::from_utf8(slice.to_vec()).ok()
}

fn read_opt_str(bytes: &[u8], cursor: &mut usize) -> Option<Option<String>> {
    let present = *bytes.get(*cursor)?;
    *cursor += 1;
    if present == 0 {
        Some(None)
    } else {
        read_str(bytes, cursor).map(Some)
    }
}
