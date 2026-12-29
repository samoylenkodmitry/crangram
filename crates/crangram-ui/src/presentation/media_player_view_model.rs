// Shell-scoped ViewModel of the full-screen video, the inline round video notes and the audio bar that stays across chats.

use std::sync::Arc;

use coroflow::{FlowExt, MainScope, MutableStateFlow, StateFlow};
use crangram_client::{
    Discussion, MediaStream,
    model::{ChatId, ChatMessage, ClientCommand, MessageAttachment, SharedBytes},
    storage::sniff_media_mime,
};

use crate::data::{MessagesSlice, TelegramRepository};

const OGG: &str = "audio/ogg";

#[derive(Clone, PartialEq)]
pub(crate) struct VideoPlayRequest {
    pub(crate) chat: ChatId,
    pub(crate) message_id: i64,
    pub(crate) file_name: String,
    pub(crate) mime_type: String,
    pub(crate) size_bytes: i64,
    pub(crate) duration_secs: i32,
    pub(crate) is_gif: bool,
    pub(crate) is_round: bool,
    pub(crate) thumb_bytes: Option<SharedBytes>,
    pub(crate) downloaded: bool,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct AudioPlayRequest {
    pub(crate) chat: ChatId,
    pub(crate) message_id: i64,
    pub(crate) title: String,
    pub(crate) performer: Option<String>,
    pub(crate) mime_type: String,
    pub(crate) size_bytes: i64,
    pub(crate) duration_secs: i32,
    pub(crate) downloaded: bool,
}

#[derive(Clone, PartialEq)]
pub(crate) struct ActiveVideo {
    pub(crate) stream: MediaStream,
    pub(crate) title: String,
    pub(crate) mime_type: String,
    pub(crate) thumb_bytes: Option<SharedBytes>,
    pub(crate) is_gif: bool,
    pub(crate) duration_secs: i32,
}

#[derive(Clone, PartialEq)]
pub(crate) struct ActiveAudio {
    pub(crate) stream: MediaStream,
    pub(crate) title: String,
    pub(crate) performer: Option<String>,
    pub(crate) mime_type: String,
    pub(crate) duration_secs: i32,
}

#[derive(Clone, PartialEq)]
pub(crate) struct ActiveRoundVideo {
    pub(crate) stream: MediaStream,
    pub(crate) mime_type: String,
}

#[derive(Clone, Default, PartialEq)]
pub(crate) struct MediaPlaybackState {
    pub(crate) active_video: Option<ActiveVideo>,
    pub(crate) active_audio: Option<ActiveAudio>,
    pub(crate) active_round: Option<ActiveRoundVideo>,
    /// The Ogg file that plays as a voice note as soon as all of it is here.
    pub(crate) pending_play: Option<(ChatId, i64)>,
    pub(crate) audio_toggle_nonce: u64,
}

pub(crate) struct MediaPlayerViewModel {
    telegram: TelegramRepository,
    state: MutableStateFlow<MediaPlaybackState>,
    _scope: MainScope,
}

impl MediaPlayerViewModel {
    pub(crate) fn new(scope: MainScope, telegram: TelegramRepository) -> Self {
        let state = MutableStateFlow::new(MediaPlaybackState::default());

        let messages = telegram.messages();
        let state_watch = state.clone();
        let telegram_watch = telegram.clone();
        scope.launch(async move {
            messages
                .collect(move |slice: MessagesSlice| {
                    play_pending(&slice.active_messages, &state_watch, &telegram_watch);
                })
                .await;
        });

        let discussion = telegram.discussion();
        let state_disc = state.clone();
        let telegram_disc = telegram.clone();
        scope.launch(async move {
            discussion
                .collect(move |disc: Option<Arc<Discussion>>| {
                    let Some(view) = disc else {
                        return;
                    };
                    play_pending(&view.messages, &state_disc, &telegram_disc);
                    play_pending(&view.root_messages, &state_disc, &telegram_disc);
                })
                .await;
        });

        Self {
            telegram,
            state,
            _scope: scope,
        }
    }

    pub(crate) fn state(&self) -> StateFlow<MediaPlaybackState> {
        self.state.as_state_flow()
    }

    pub(crate) fn on_play_video(&self, req: VideoPlayRequest) {
        if req.is_gif && !req.downloaded {
            // A GIF is a small file that plays in its message as soon as it is here.
            self.download(req.chat, req.message_id);
            return;
        }
        if !req.is_round {
            self.on_open_video_fullscreen(req);
            return;
        }
        let mut next = self.state.value();
        let playing = next.active_round.take();
        if playing.is_none_or(|round| !round.stream.is_of(req.chat, req.message_id)) {
            next.active_audio = None;
            next.active_round = Some(ActiveRoundVideo {
                stream: self.stream(req.chat, req.message_id, req.size_bytes),
                mime_type: playable_mime(&req.mime_type, &req.file_name),
            });
        }
        self.state.set(next);
    }

    pub(crate) fn on_open_video_fullscreen(&self, req: VideoPlayRequest) {
        let mut next = self.state.value();
        next.active_round = None;
        next.active_audio = None;
        next.active_video = Some(ActiveVideo {
            stream: self.stream(req.chat, req.message_id, req.size_bytes),
            mime_type: playable_mime(&req.mime_type, &req.file_name),
            title: req.file_name,
            thumb_bytes: req.thumb_bytes,
            is_gif: req.is_gif,
            duration_secs: req.duration_secs,
        });
        self.state.set(next);
    }

    pub(crate) fn on_play_shared_voice(&self, chat: ChatId, message_id: i64) -> bool {
        if self.telegram.active_chat().value() != Some(chat)
            || !self
                .telegram
                .messages()
                .value()
                .active_messages
                .iter()
                .any(|m| {
                    m.id == message_id
                        && matches!(m.attachment, Some(MessageAttachment::VoiceNote { .. }))
                })
        {
            return false;
        }
        toggle_voice(&self.telegram, chat, message_id);
        true
    }

    pub(crate) fn on_play_shared_audio(&self, chat: ChatId, message_id: i64) -> bool {
        if self.telegram.active_chat().value() != Some(chat) {
            return false;
        }
        let messages = self.telegram.messages().value();
        let Some(MessageAttachment::Audio {
            title,
            performer,
            mime_type,
            duration_secs,
            size_bytes,
            downloaded,
            ..
        }) = messages
            .active_messages
            .iter()
            .find(|m| m.id == message_id)
            .and_then(|m| m.attachment.as_ref())
        else {
            return false;
        };
        self.on_play_audio(AudioPlayRequest {
            chat,
            message_id,
            title: title.clone(),
            performer: performer.clone(),
            mime_type: mime_type.clone(),
            size_bytes: *size_bytes,
            duration_secs: *duration_secs,
            downloaded: *downloaded,
        });
        true
    }

    pub(crate) fn on_play_audio(&self, req: AudioPlayRequest) {
        let (chat, message_id) = (req.chat, req.message_id);
        let mut next = self.state.value();
        let active = next.active_audio.as_ref();
        if active.is_some_and(|audio| audio.stream.is_of(chat, message_id)) {
            next.audio_toggle_nonce = next.audio_toggle_nonce.wrapping_add(1);
            self.state.set(next);
            return;
        }
        let mime_type = playable_mime(&req.mime_type, &req.title);
        next.active_round = None;
        if mime_type != OGG {
            next.pending_play = None;
            next.audio_toggle_nonce = 0;
            next.active_audio = Some(ActiveAudio {
                stream: self.stream(chat, message_id, req.size_bytes),
                title: req.title,
                performer: req.performer,
                mime_type,
                duration_secs: req.duration_secs,
            });
        } else if req.downloaded {
            next.active_audio = None;
            toggle_voice(&self.telegram, chat, message_id);
        } else {
            next.pending_play = Some((chat, message_id));
            self.state.set(next);
            self.download(chat, message_id);
            return;
        }
        self.state.set(next);
    }

    pub(crate) fn on_close_video(&self) {
        let mut next = self.state.value();
        if next.active_video.take().is_some() {
            self.state.set(next);
        }
    }

    pub(crate) fn on_stop_round(&self) {
        let mut next = self.state.value();
        if next.active_round.take().is_some() {
            self.state.set(next);
        }
    }

    pub(crate) fn on_close_audio(&self) {
        let mut next = self.state.value();
        if next.active_audio.take().is_some() {
            self.state.set(next);
        }
    }

    pub(crate) fn on_export_media(&self, chat: ChatId, message_id: i64) {
        self.telegram
            .dispatch(ClientCommand::RequestExportMedia { chat, message_id });
    }

    fn download(&self, chat: ChatId, message_id: i64) {
        self.telegram
            .dispatch(ClientCommand::DownloadDocument { chat, message_id });
    }

    // The file starts to play before all of it is here.
    fn stream(&self, chat: ChatId, message_id: i64, size_bytes: i64) -> MediaStream {
        let size = u64::try_from(size_bytes).unwrap_or(0);
        let stream = MediaStream::new(chat, message_id, size);
        self.telegram
            .dispatch(ClientCommand::StreamMedia(stream.clone()));
        stream
    }
}

fn toggle_voice(telegram: &TelegramRepository, chat: ChatId, message_id: i64) {
    telegram.dispatch(ClientCommand::ToggleVoicePlayback { chat, message_id });
}

// The sender chooses the type of a file, so some files have none that a player knows.
fn playable_mime(mime_type: &str, file_name: &str) -> String {
    let given = mime_type.to_ascii_lowercase();
    if given.starts_with("video/") || given.starts_with("audio/") {
        given
    } else {
        sniff_media_mime(&[], file_name).to_owned()
    }
}

fn play_pending(
    messages: &[ChatMessage],
    state: &MutableStateFlow<MediaPlaybackState>,
    telegram: &TelegramRepository,
) {
    let mut next = state.value();
    let Some((chat, message_id)) = next.pending_play else {
        return;
    };
    let message = messages.iter().find(|message| message.id == message_id);
    let Some(MessageAttachment::Audio {
        downloaded,
        downloading,
        ..
    }) = message.and_then(|message| message.attachment.as_ref())
    else {
        return;
    };
    if *downloading && !downloaded {
        return;
    }
    next.pending_play = None;
    if *downloaded {
        next.active_round = None;
        next.active_audio = None;
    }
    state.set(next);
    if *downloaded {
        toggle_voice(telegram, chat, message_id);
    }
}
