//! Resolve caption and reply timestamps against the current conversation.

use std::time::Duration;

use crangram_client::{
    ChatId, ChatMessage, ClientCommand, Discussion, MessageAttachment, PreviewVideo,
};

use crate::data::{MessagesSlice, TelegramRepository};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum PendingClip {
    Ogg(ChatId, i64),
    Voice(MediaTarget, Duration),
    Preview {
        chat: ChatId,
        topic: Option<i32>,
        message: i64,
        page: i64,
        position: Duration,
    },
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct MediaTarget {
    pub(super) chat: ChatId,
    pub(super) message: i64,
    pub(crate) duration: Option<Duration>,
    kind: TimedKind,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TimedKind {
    Video(i64),
    Voice,
    YouTube(i64),
}

impl MediaTarget {
    pub(super) fn from_message(chat: ChatId, msg: &ChatMessage) -> Option<Self> {
        let (seconds, kind) = match msg.attachment.as_ref()? {
            MessageAttachment::Video {
                is_gif: false,
                size_bytes,
                duration_secs,
                ..
            } => (*duration_secs, TimedKind::Video(*size_bytes)),
            MessageAttachment::VoiceNote { duration_secs, .. } => {
                (*duration_secs, TimedKind::Voice)
            }
            MessageAttachment::WebPage {
                page_id,
                video: PreviewVideo::YouTube(video),
                ..
            } if msg.ttl_seconds == 0 && msg.ttl_remaining_secs.is_none() => {
                return Some(Self {
                    chat,
                    message: msg.id,
                    duration: video.duration(),
                    kind: TimedKind::YouTube(*page_id),
                });
            }
            _ => return None,
        };
        let duration = Duration::from_secs(u64::try_from(seconds).ok()?);
        (!duration.is_zero()).then_some(Self {
            chat,
            message: msg.id,
            duration: Some(duration),
            kind,
        })
    }
}

pub(super) fn find_message<'a>(
    messages: &'a MessagesSlice,
    thread: Option<&'a Discussion>,
    chat: ChatId,
    id: i64,
) -> Option<&'a ChatMessage> {
    if let Some(view) = thread {
        if view.group_chat == Some(chat)
            && let Some(row) = view.messages.iter().find(|msg| msg.id == id)
        {
            return Some(row);
        }
        if view.root_chat == Some(chat)
            && let Some(row) = view.root_messages.iter().find(|msg| msg.id == id)
        {
            return Some(row);
        }
    }
    if messages.source != Some(chat) {
        return None;
    }
    messages.active_messages.iter().find(|m| m.id == id)
}

pub(super) struct TimedPreview {
    chat: ChatId,
    url: String,
    title: Option<String>,
}

impl TimedPreview {
    pub(super) fn at(chat: ChatId, row: &ChatMessage, position: Duration) -> Option<Self> {
        let MessageAttachment::WebPage {
            video: PreviewVideo::YouTube(video),
            title,
            ..
        } = row.attachment.as_ref()?
        else {
            return None;
        };
        if row.ttl_seconds != 0 || row.ttl_remaining_secs.is_some() {
            return None;
        }
        Some(Self {
            chat,
            url: video.url_at(position)?,
            title: title.clone(),
        })
    }

    pub(super) fn open(self, telegram: &TelegramRepository, messages: &super::AppMessages) {
        use crangram_client::BrowserTabSource;
        let dialogs = telegram.dialogs().value();
        let source = dialogs
            .find_dialog(self.chat)
            .map_or(BrowserTabSource::ChatLink, |dialog| {
                BrowserTabSource::Chat {
                    chat: self.chat,
                    chat_title: dialog.title.clone(),
                }
            });
        messages.send(super::AppEvent::OpenExternalLink {
            url: self.url,
            title: self.title,
            source,
        });
    }
}

pub(super) enum Completion {
    Dismiss,
    Play(ClientCommand),
    Preview(TimedPreview),
}

impl PendingClip {
    pub(super) fn resolve(
        self,
        messages: &MessagesSlice,
        thread: Option<&Discussion>,
    ) -> Option<Completion> {
        let (chat, message_id) = match self {
            Self::Voice(target, _) => (target.chat, target.message),
            Self::Ogg(chat, id) => (chat, id),
            Self::Preview {
                chat,
                topic,
                message,
                page,
                position,
            } => {
                if messages.source != Some(chat)
                    || messages.active_forum_topic_id != topic
                    || messages
                        .jump_target_message_id
                        .is_some_and(|id| id != message)
                {
                    return Some(Completion::Dismiss);
                }
                let Some(row) = messages
                    .active_messages
                    .iter()
                    .find(|row| row.id == message)
                else {
                    return Some(Completion::Dismiss);
                };
                let Some(MessageAttachment::WebPage { page_id, video, .. }) = &row.attachment
                else {
                    return Some(Completion::Dismiss);
                };
                if *page_id != page || row.ttl_seconds != 0 || row.ttl_remaining_secs.is_some() {
                    return Some(Completion::Dismiss);
                }
                if matches!(video, PreviewVideo::Pending) {
                    return None;
                }
                return Some(
                    TimedPreview::at(chat, row, position)
                        .map_or(Completion::Dismiss, Completion::Preview),
                );
            }
        };
        let Some(message) = find_message(messages, thread, chat, message_id) else {
            return Some(Completion::Dismiss);
        };
        match (self, &message.attachment) {
            (
                Self::Voice(target, position),
                Some(MessageAttachment::VoiceNote { ogg_bytes, .. }),
            ) if MediaTarget::from_message(chat, message) == Some(target) => {
                ogg_bytes.as_ref().map(|_| {
                    Completion::Play(ClientCommand::PlayVoiceAt {
                        chat,
                        message_id,
                        position,
                    })
                })
            }
            (
                Self::Ogg(..),
                Some(MessageAttachment::Audio {
                    downloaded,
                    downloading,
                    ..
                }),
            ) if *downloaded || *downloading => {
                downloaded.then_some(Completion::Play(ClientCommand::ToggleVoicePlayback {
                    chat,
                    message_id,
                }))
            }
            _ => Some(Completion::Dismiss),
        }
    }
}
