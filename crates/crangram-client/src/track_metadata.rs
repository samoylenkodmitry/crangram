//! Chat messages and profile music share a display name. Downloads keep the original filename.

use crangram_tl::api::types::DocumentAttributeAudio;

use crate::storage::{playable_mime, sniff_media_mime};

pub(crate) struct TrackMetadata {
    pub(crate) title: String,
    pub(crate) performer: Option<String>,
    pub(crate) mime_type: String,
}

impl TrackMetadata {
    pub(crate) fn new(audio: Option<&DocumentAttributeAudio>, name: &str, mime: &str) -> Self {
        let name = name.trim();
        let title = audio
            .and_then(|a| a.title.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty() && *s != name && !matches_file_stem(s, name))
            .map_or_else(|| file_title(name), str::to_owned);
        let performer = audio
            .and_then(|a| a.performer.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        Self {
            title,
            performer,
            mime_type: playable_mime(mime.trim(), name),
        }
    }
}

fn matches_file_stem(title: &str, name: &str) -> bool {
    let leaf = name.rsplit(['/', '\\']).next().unwrap_or_default();
    leaf.rsplit_once('.').is_some_and(|(stem, _)| stem == title)
        && sniff_media_mime(&[], leaf).starts_with("audio/")
}

pub(crate) fn file_title(name: &str) -> String {
    let leaf = name.rsplit(['/', '\\']).next().unwrap_or_default().trim();
    if leaf.is_empty() {
        return "Audio".into();
    }
    let stem = match leaf.rsplit_once('.') {
        Some((stem, _))
            if !stem.is_empty() && sniff_media_mime(&[], leaf).starts_with("audio/") =>
        {
            stem
        }
        _ => leaf,
    };
    let label = stem.trim_matches(|ch: char| ch == '_' || ch.is_whitespace());
    if label.is_empty() {
        leaf.to_owned()
    } else {
        label.replace('_', " ")
    }
}
