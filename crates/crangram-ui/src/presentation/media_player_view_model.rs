// Shell-scoped ViewModel coordinating video fullscreen, inline round video notes, persistent cross-chat audio, and one-tap download-to-play.

use std::{cell::RefCell, rc::Rc, sync::Arc};

use coroflow::{FlowExt, MainScope, MutableStateFlow, StateFlow};
use crangram_client::{
    Discussion,
    model::{ChatId, ChatMessage, ClientCommand, MessageAttachment, SharedBytes},
    storage::{load_cached_message_media, sniff_media_mime},
};

use crate::data::{MessagesSlice, TelegramRepository};

#[derive(Clone, PartialEq)]
pub(crate) struct VideoPlayRequest {
    pub(crate) chat: ChatId,
    pub(crate) message_id: i64,
    pub(crate) file_name: String,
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
    pub(crate) duration_secs: i32,
    pub(crate) downloaded: bool,
}

#[derive(Clone, PartialEq)]
pub(crate) struct ActiveVideo {
    pub(crate) chat: ChatId,
    pub(crate) message_id: i64,
    pub(crate) title: String,
    pub(crate) mime_type: &'static str,
    pub(crate) bytes: SharedBytes,
    pub(crate) thumb_bytes: Option<SharedBytes>,
    pub(crate) is_gif: bool,
    pub(crate) is_round: bool,
    pub(crate) duration_secs: i32,
}

#[derive(Clone, PartialEq)]
pub(crate) struct ActiveAudio {
    pub(crate) chat: ChatId,
    pub(crate) message_id: i64,
    pub(crate) title: String,
    pub(crate) performer: Option<String>,
    pub(crate) mime_type: &'static str,
    pub(crate) bytes: SharedBytes,
    pub(crate) duration_secs: i32,
}

#[derive(Clone, PartialEq)]
pub(crate) struct ActiveRoundVideo {
    pub(crate) chat: ChatId,
    pub(crate) message_id: i64,
    pub(crate) mime_type: &'static str,
    pub(crate) bytes: SharedBytes,
    pub(crate) duration_secs: i32,
}

#[derive(Clone, Default, PartialEq)]
pub(crate) struct MediaPlaybackState {
    pub(crate) active_video: Option<ActiveVideo>,
    pub(crate) active_audio: Option<ActiveAudio>,
    pub(crate) active_round: Option<ActiveRoundVideo>,
    pub(crate) pending_play: Option<(ChatId, i64)>,
    pub(crate) audio_toggle_nonce: u64,
}

#[derive(Clone)]
enum PendingTarget {
    VideoFullscreen(VideoPlayRequest),
    RoundVideo(VideoPlayRequest),
    Audio(AudioPlayRequest),
}

impl PendingTarget {
    const fn target_key(&self) -> (ChatId, i64) {
        match self {
            Self::VideoFullscreen(req) | Self::RoundVideo(req) => (req.chat, req.message_id),
            Self::Audio(req) => (req.chat, req.message_id),
        }
    }
}

pub(crate) struct MediaPlayerViewModel {
    telegram: TelegramRepository,
    state: MutableStateFlow<MediaPlaybackState>,
    pending: Rc<RefCell<Option<PendingTarget>>>,
    _scope: MainScope,
}

impl MediaPlayerViewModel {
    pub(crate) fn new(scope: MainScope, telegram: TelegramRepository) -> Self {
        let state = MutableStateFlow::new(MediaPlaybackState::default());
        let pending = Rc::new(RefCell::new(None::<PendingTarget>));

        let messages_flow = telegram.messages();
        let state_watch = state.clone();
        let pending_watch = Rc::clone(&pending);
        let telegram_watch = telegram.clone();
        scope.launch(async move {
            messages_flow
                .collect(move |slice: MessagesSlice| {
                    check_pending_media(
                        &slice.active_messages,
                        &pending_watch,
                        &state_watch,
                        &telegram_watch,
                    );
                })
                .await;
        });

        let discussion_flow = telegram.discussion();
        let state_disc = state.clone();
        let pending_disc = Rc::clone(&pending);
        let telegram_disc = telegram.clone();
        scope.launch(async move {
            discussion_flow
                .collect(move |disc: Option<Arc<Discussion>>| {
                    let Some(view) = disc else {
                        return;
                    };
                    check_pending_media(&view.messages, &pending_disc, &state_disc, &telegram_disc);
                    check_pending_media(
                        &view.root_messages,
                        &pending_disc,
                        &state_disc,
                        &telegram_disc,
                    );
                })
                .await;
        });

        Self {
            telegram,
            state,
            pending,
            _scope: scope,
        }
    }

    pub(crate) fn state(&self) -> StateFlow<MediaPlaybackState> {
        self.state.as_state_flow()
    }

    pub(crate) fn on_play_video(&self, req: VideoPlayRequest) {
        if req.is_round {
            let current = self.state.value();
            if current
                .active_round
                .as_ref()
                .is_some_and(|r| r.chat == req.chat && r.message_id == req.message_id)
            {
                self.on_stop_round();
                return;
            }
            if req.downloaded
                && let Some(bytes) = load_cached_message_media(req.chat, req.message_id)
            {
                self.start_round_video(&req, bytes);
                return;
            }
            self.queue_download_and_play(PendingTarget::RoundVideo(req));
            return;
        }
        self.on_open_video_fullscreen(req);
    }

    pub(crate) fn on_open_video_fullscreen(&self, req: VideoPlayRequest) {
        if req.downloaded
            && let Some(bytes) = load_cached_message_media(req.chat, req.message_id)
        {
            self.start_video_fullscreen(&req, bytes);
            return;
        }
        self.queue_download_and_play(PendingTarget::VideoFullscreen(req));
    }

    pub(crate) fn on_play_shared_audio(&self, chat: ChatId, message_id: i64) -> bool {
        if self.telegram.active_chat().value() != Some(chat) {
            return false;
        }
        let messages = self.telegram.messages().value();
        let Some(MessageAttachment::Audio {
            title,
            performer,
            duration_secs,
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
            duration_secs: *duration_secs,
            downloaded: *downloaded,
        });
        true
    }

    pub(crate) fn on_play_audio(&self, req: AudioPlayRequest) {
        let current = self.state.value();
        if current
            .active_audio
            .as_ref()
            .is_some_and(|a| a.chat == req.chat && a.message_id == req.message_id)
        {
            let mut next = current;
            next.audio_toggle_nonce = next.audio_toggle_nonce.wrapping_add(1);
            self.state.set(next);
            return;
        }
        if req.downloaded
            && let Some(bytes) = load_cached_message_media(req.chat, req.message_id)
        {
            start_audio(&self.state, &self.telegram, &req, bytes);
            return;
        }
        self.queue_download_and_play(PendingTarget::Audio(req));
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

    fn queue_download_and_play(&self, target: PendingTarget) {
        let (chat, message_id) = target.target_key();
        *self.pending.borrow_mut() = Some(target);
        let mut next = self.state.value();
        next.pending_play = Some((chat, message_id));
        self.state.set(next);
        self.telegram
            .dispatch(ClientCommand::DownloadDocument { chat, message_id });
    }

    fn start_video_fullscreen(&self, req: &VideoPlayRequest, bytes: SharedBytes) {
        *self.pending.borrow_mut() = None;
        let mime_type = sniff_media_mime(&bytes, &req.file_name);
        let mut next = self.state.value();
        next.pending_play = None;
        next.active_round = None;
        next.active_audio = None;
        next.active_video = Some(ActiveVideo {
            chat: req.chat,
            message_id: req.message_id,
            title: req.file_name.clone(),
            mime_type,
            bytes,
            thumb_bytes: req.thumb_bytes.clone(),
            is_gif: req.is_gif,
            is_round: req.is_round,
            duration_secs: req.duration_secs,
        });
        self.state.set(next);
    }

    fn start_round_video(&self, req: &VideoPlayRequest, bytes: SharedBytes) {
        *self.pending.borrow_mut() = None;
        let mime_type = sniff_media_mime(&bytes, &req.file_name);
        let mut next = self.state.value();
        next.pending_play = None;
        next.active_audio = None;
        next.active_round = Some(ActiveRoundVideo {
            chat: req.chat,
            message_id: req.message_id,
            mime_type,
            bytes,
            duration_secs: req.duration_secs,
        });
        self.state.set(next);
    }
}

fn activate_downloaded(
    state: &MutableStateFlow<MediaPlaybackState>,
    telegram: &TelegramRepository,
    target: PendingTarget,
) {
    let (chat, msg_id) = target.target_key();
    let Some(bytes) = load_cached_message_media(chat, msg_id) else {
        let mut next = state.value();
        next.pending_play = None;
        state.set(next);
        return;
    };
    match target {
        PendingTarget::VideoFullscreen(req) => {
            let mime_type = sniff_media_mime(&bytes, &req.file_name);
            let mut next = state.value();
            next.pending_play = None;
            next.active_round = None;
            next.active_audio = None;
            next.active_video = Some(ActiveVideo {
                chat: req.chat,
                message_id: req.message_id,
                title: req.file_name,
                mime_type,
                bytes,
                thumb_bytes: req.thumb_bytes,
                is_gif: req.is_gif,
                is_round: req.is_round,
                duration_secs: req.duration_secs,
            });
            state.set(next);
        }
        PendingTarget::RoundVideo(req) => {
            let mime_type = sniff_media_mime(&bytes, &req.file_name);
            let mut next = state.value();
            next.pending_play = None;
            next.active_audio = None;
            next.active_round = Some(ActiveRoundVideo {
                chat: req.chat,
                message_id: req.message_id,
                mime_type,
                bytes,
                duration_secs: req.duration_secs,
            });
            state.set(next);
        }
        PendingTarget::Audio(req) => {
            start_audio(state, telegram, &req, bytes);
        }
    }
}

fn start_audio(
    state: &MutableStateFlow<MediaPlaybackState>,
    telegram: &TelegramRepository,
    req: &AudioPlayRequest,
    bytes: SharedBytes,
) {
    let mime_type = sniff_media_mime(&bytes, &req.title);
    if mime_type == "audio/ogg" {
        let mut next = state.value();
        next.pending_play = None;
        next.active_round = None;
        next.active_audio = None;
        state.set(next);
        telegram.dispatch(ClientCommand::ToggleVoicePlayback {
            chat: req.chat,
            message_id: req.message_id,
        });
        return;
    }
    let mut next = state.value();
    next.pending_play = None;
    next.active_round = None;
    next.audio_toggle_nonce = 0;
    next.active_audio = Some(ActiveAudio {
        chat: req.chat,
        message_id: req.message_id,
        title: req.title.clone(),
        performer: req.performer.clone(),
        mime_type,
        bytes,
        duration_secs: req.duration_secs,
    });
    state.set(next);
}

fn check_pending_media(
    messages: &[ChatMessage],
    pending_watch: &Rc<RefCell<Option<PendingTarget>>>,
    state_watch: &MutableStateFlow<MediaPlaybackState>,
    telegram_watch: &TelegramRepository,
) {
    let target = pending_watch.borrow().clone();
    let Some(target) = target else {
        return;
    };
    let (chat, msg_id) = target.target_key();
    let Some(msg) = messages.iter().find(|m| m.id == msg_id) else {
        return;
    };
    let Some(
        MessageAttachment::Video {
            downloaded,
            downloading,
            ..
        }
        | MessageAttachment::Audio {
            downloaded,
            downloading,
            ..
        },
    ) = msg.attachment
    else {
        return;
    };
    if downloaded {
        *pending_watch.borrow_mut() = None;
        activate_downloaded(state_watch, telegram_watch, target);
    } else if !downloading {
        *pending_watch.borrow_mut() = None;
        let mut next = state_watch.value();
        if next.pending_play == Some((chat, msg_id)) {
            next.pending_play = None;
            state_watch.set(next);
        }
    }
}
