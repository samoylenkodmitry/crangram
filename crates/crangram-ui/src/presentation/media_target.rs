//! Resolve caption and reply timestamps against the current conversation.

use std::time::Duration;

use crangram_client::{ChatId, ChatMessage, ClientCommand, Discussion, MessageAttachment};

use crate::data::MessagesSlice;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum PendingClip {
    Ogg(ChatId, i64),
    Voice(MediaTarget, Duration),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct MediaTarget {
    pub(super) chat: ChatId,
    pub(super) message: i64,
    pub(crate) duration: Duration,
    kind: TimedKind,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TimedKind {
    Video(i64),
    Voice,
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
            _ => return None,
        };
        let duration = Duration::from_secs(u64::try_from(seconds).ok()?);
        (!duration.is_zero()).then_some(Self {
            chat,
            message: msg.id,
            duration,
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

pub(super) enum Completion {
    Dismiss,
    Play(ClientCommand),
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
