//! A single search identity for cached matches and every page fetched from Telegram.

use crangram_tl::api::{enums, types};

use crate::{ChatId, ChatMessage, MessageAttachment, SharedMediaTab, TextStyleKind};

/// The subset of Telegram message types that can also be identified offline.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SearchKind {
    /// Any non-service message.
    #[default]
    All,
    /// Photos and ordinary video clips.
    Media,
    /// Still images.
    Photos,
    /// Ordinary video clips.
    Videos,
    /// Uploaded files.
    Files,
    /// Messages with a web address.
    Links,
    /// Audio tracks.
    Music,
    /// Voice recordings.
    Voice,
    /// Round video notes.
    VideoNotes,
    /// Animated clips.
    Gifs,
    /// Polls and quizzes.
    Polls,
    /// Pinned messages.
    Pinned,
    /// Contacts.
    Contacts,
    /// Places and shared locations.
    Locations,
}

impl From<SharedMediaTab> for SearchKind {
    fn from(tab: SharedMediaTab) -> Self {
        match tab {
            SharedMediaTab::Media => Self::Media,
            SharedMediaTab::Photos => Self::Photos,
            SharedMediaTab::Videos => Self::Videos,
            SharedMediaTab::Gifs => Self::Gifs,
            SharedMediaTab::Voice => Self::Voice,
            SharedMediaTab::VideoNotes => Self::VideoNotes,
            SharedMediaTab::Files => Self::Files,
            SharedMediaTab::Links => Self::Links,
            SharedMediaTab::Audio => Self::Music,
            SharedMediaTab::Polls => Self::Polls,
        }
    }
}

impl SearchKind {
    pub(crate) fn telegram(self) -> enums::MessagesFilter {
        use enums::MessagesFilter as Filter;
        match self {
            Self::All => Filter::InputMessagesFilterEmpty(types::InputMessagesFilterEmpty),
            Self::Media => {
                Filter::InputMessagesFilterPhotoVideo(types::InputMessagesFilterPhotoVideo)
            }
            Self::Photos => Filter::InputMessagesFilterPhotos(types::InputMessagesFilterPhotos),
            Self::Videos => Filter::InputMessagesFilterVideo(types::InputMessagesFilterVideo),
            Self::Files => Filter::InputMessagesFilterDocument(types::InputMessagesFilterDocument),
            Self::Links => Filter::InputMessagesFilterUrl(types::InputMessagesFilterUrl),
            Self::Music => Filter::InputMessagesFilterMusic(types::InputMessagesFilterMusic),
            Self::Voice => Filter::InputMessagesFilterVoice(types::InputMessagesFilterVoice),
            Self::VideoNotes => {
                Filter::InputMessagesFilterRoundVideo(types::InputMessagesFilterRoundVideo)
            }
            Self::Gifs => Filter::InputMessagesFilterGif(types::InputMessagesFilterGif),
            Self::Polls => Filter::InputMessagesFilterPoll(types::InputMessagesFilterPoll),
            Self::Pinned => Filter::InputMessagesFilterPinned(types::InputMessagesFilterPinned),
            Self::Contacts => {
                Filter::InputMessagesFilterContacts(types::InputMessagesFilterContacts)
            }
            Self::Locations => Filter::InputMessagesFilterGeo(types::InputMessagesFilterGeo),
        }
    }

    pub(crate) fn matches(self, msg: &ChatMessage) -> bool {
        use MessageAttachment as Media;
        let attachment = msg.attachment.as_ref();
        match self {
            Self::All => true,
            Self::Media => Self::Photos.matches(msg) || Self::Videos.matches(msg),
            Self::Photos => matches!(attachment, Some(Media::Photo { .. })),
            Self::Videos => matches!(
                attachment,
                Some(Media::Video {
                    is_gif: false,
                    is_round: false,
                    ..
                })
            ),
            Self::Files => matches!(attachment, Some(Media::Document { .. })),
            Self::Links => {
                matches!(attachment, Some(Media::WebPage { .. }))
                    || msg
                        .entities
                        .iter()
                        .any(|e| matches!(e.kind, TextStyleKind::Link(_)))
                    || msg.text.split_whitespace().any(|s| {
                        s.starts_with("https://")
                            || s.starts_with("http://")
                            || s.starts_with("t.me/")
                    })
            }
            Self::Music => matches!(attachment, Some(Media::Audio { .. })),
            Self::Voice => matches!(attachment, Some(Media::VoiceNote { .. })),
            Self::VideoNotes => matches!(attachment, Some(Media::Video { is_round: true, .. })),
            Self::Gifs => matches!(attachment, Some(Media::Video { is_gif: true, .. })),
            Self::Polls => matches!(attachment, Some(Media::Poll { .. })),
            Self::Pinned => msg.pinned,
            Self::Contacts => matches!(attachment, Some(Media::Contact { .. })),
            Self::Locations => matches!(
                attachment,
                Some(Media::GeoPoint { .. } | Media::GeoLive { .. } | Media::Venue { .. })
            ),
        }
    }
}

/// Filters that can narrow a keyword search or run without a keyword.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SearchFilters {
    /// Which message types to include.
    pub kind: SearchKind,
    /// The exact author, including posts made on behalf of a channel.
    pub sender: Option<ChatId>,
    /// Optional UTC boundaries shared with global search.
    pub dates: crate::SearchDates,
}

impl SearchFilters {
    /// Whether the text field is the only search constraint.
    #[must_use]
    pub fn is_empty(self) -> bool {
        self == Self::default()
    }

    pub(crate) fn matches(self, message: &ChatMessage) -> bool {
        !message.is_service
            && self
                .sender
                .is_none_or(|peer| message.sender_id == Some(peer))
            && self.dates.matches(message.date)
            && self.kind.matches(message)
    }
}

/// The full identity of an in-chat search. Pages may only join the same query.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChatQuery {
    /// Text to find. Whitespace at both ends is ignored.
    pub text: String,
    /// Independent constraints on the results.
    pub filters: SearchFilters,
}

impl ChatQuery {
    /// Clearing both the keyword and the filters closes the results.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.filters.is_empty() && self.text.trim().is_empty()
    }
}

impl From<&str> for ChatQuery {
    fn from(value: &str) -> Self {
        Self {
            text: value.trim().into(),
            ..Self::default()
        }
    }
}
