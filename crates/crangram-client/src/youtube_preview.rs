//! Timed links for Telegram's YouTube preview cards.

use std::time::Duration;

use url::Url;

/// Whether a web page can handle a timestamp in a message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PreviewVideo {
    /// Telegram has yet to resolve the card.
    Pending,
    /// The resolved page has no supported video.
    Unavailable,
    /// A direct link to a video.
    YouTube(YouTubePreview),
}

/// Video identity from the preview selected by Telegram. A page can omit the length.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct YouTubePreview {
    video: String,
    duration: Option<Duration>,
}

impl YouTubePreview {
    /// Accept a direct video URL. A site title or an arbitrary embed URL is insufficient.
    pub fn from_url(input: &str, duration: Option<i32>) -> Option<Self> {
        let url = Url::parse(input).ok()?;
        if !matches!(url.scheme(), "http" | "https")
            || !url.username().is_empty()
            || url.password().is_some()
            || url.port().is_some()
        {
            return None;
        }
        let path = url.path().strip_prefix('/')?.trim_end_matches('/');
        let video = match url.host_str()? {
            "youtu.be" | "www.youtu.be" => path.to_owned(),
            "youtube.com" | "www.youtube.com" | "m.youtube.com" | "music.youtube.com" => {
                if path == "watch" {
                    let mut ids = url.query_pairs().filter(|(key, _)| key == "v");
                    let id = ids.next()?.1;
                    if ids.next().is_some() {
                        return None;
                    }
                    id.into_owned()
                } else {
                    let (kind, id) = path.split_once('/')?;
                    if !matches!(kind, "embed" | "shorts" | "live" | "v") {
                        return None;
                    }
                    id.to_owned()
                }
            }
            "youtube-nocookie.com" | "www.youtube-nocookie.com" => {
                path.strip_prefix("embed/")?.to_owned()
            }
            _ => return None,
        };
        if video.is_empty()
            || !video
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        {
            return None;
        }
        let duration = duration
            .filter(|n| *n > 0)
            .map(|n| Duration::from_secs(n as u64));
        Some(Self { video, duration })
    }

    /// End of the playable interval when the server supplied a length.
    pub fn duration(&self) -> Option<Duration> {
        self.duration
    }

    /// Make a direct watch link. Drop old start times and unrelated tracking parameters.
    pub fn url_at(&self, position: Duration) -> Option<String> {
        if self.duration.is_some_and(|end| position >= end) {
            return None;
        }
        Some(format!(
            "https://www.youtube.com/watch?v={}&t={}s",
            self.video,
            position.as_secs()
        ))
    }
}
