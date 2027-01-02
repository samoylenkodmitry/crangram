// Shell-scoped ViewModel of the full-screen video, the inline round video notes and the audio bar that stays across chats.

use std::{cell::RefCell, collections::HashMap, time::Duration};

use coroflow::{
    FlowExt, MainScope, MutableSharedFlow, MutableStateFlow, SharedFlow, SharingStarted, StateFlow,
    combine3,
};
use crangram_client::{
    AudioQueueState, AudioQueueTrack, AudioStepTrigger, EphemeralMediaViewer, MediaStream,
    model::{ChatId, ChatMessage, ClientCommand, MessageAttachment, SharedBytes},
    persist_account_queue, restore_account_queue,
    storage::{OGG_MIME, animation_mime, playable_mime},
};

use super::media_target::{Completion, MediaTarget, PendingClip, TimedPreview, find_message};
use crate::data::TelegramRepository;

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
pub(crate) enum GifSource {
    Loading,
    Missing,
    Cached(SharedBytes),
    Stream(MediaStream),
}

#[derive(Clone, PartialEq)]
pub(crate) struct ActiveVideo {
    pub(crate) cursor: VideoCursor,
    pub(crate) automatic_quality: bool,
    pub(crate) stream: MediaStream,
    pub(crate) title: String,
    pub(crate) mime_type: String,
    pub(crate) thumb_bytes: Option<SharedBytes>,
    pub(crate) animation: Option<GifSource>,
    pub(crate) duration_secs: i32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum AudioTransport {
    Loading,
    Playing,
    Paused,
    Failed(Duration),
    Interrupted(Duration),
}

#[derive(Clone, PartialEq)]
pub(crate) struct ActiveAudio {
    pub(crate) start_position: Duration,
    pub(crate) transport: AudioTransport,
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
    may_leave_chat: bool,
    pub(crate) origin: Option<ChatId>,
}

impl ActiveRoundVideo {
    fn still_available(
        &self,
        messages: &crate::data::MessagesSlice,
        thread: Option<&crangram_client::Discussion>,
    ) -> bool {
        let chat = self.stream.chat();
        let Some(message) = find_message(messages, thread, chat, self.stream.message_id()) else {
            // Changing chats removes the old timeline. A deletion removes only its row.
            return self.may_leave_chat && messages.source != Some(chat);
        };
        (!self.may_leave_chat || message.can_save_attachment())
            && matches!(
                message.attachment,
                Some(MessageAttachment::Video { is_round: true, size_bytes, .. })
                    if u64::try_from(size_bytes).ok() == Some(self.stream.size())
            )
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum VideoRotation {
    #[default]
    Deg0,
    Deg90,
    Deg180,
    Deg270,
}

impl VideoRotation {
    pub(crate) const fn rotate_cw(self) -> Self {
        match self {
            Self::Deg0 => Self::Deg90,
            Self::Deg90 => Self::Deg180,
            Self::Deg180 => Self::Deg270,
            Self::Deg270 => Self::Deg0,
        }
    }

    pub(crate) const fn degrees(self) -> f32 {
        match self {
            Self::Deg0 => 0.0,
            Self::Deg90 => 90.0,
            Self::Deg180 => 180.0,
            Self::Deg270 => 270.0,
        }
    }

    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Deg0 => "0°",
            Self::Deg90 => "90°",
            Self::Deg180 => "180°",
            Self::Deg270 => "270°",
        }
    }
}

#[cfg(feature = "video")]
#[derive(Clone, Copy)]
pub(crate) enum VideoQualityChoice {
    Retry,
    Automatic,
    Fixed(crangram_client::VideoQuality),
    Measured(crangram_client::VideoQuality),
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct VideoCursor {
    pub(crate) position: Duration,
    pub(crate) playing: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum VideoDisplayMode {
    #[default]
    FullScreen,
    PictureInPicture,
}

#[derive(Clone, PartialEq)]
pub(crate) struct MediaPlaybackState {
    pub(crate) active_video: Option<ActiveVideo>,
    pub(crate) active_audio: Option<ActiveAudio>,
    pub(crate) active_round: Option<ActiveRoundVideo>,
    // A requested seek can precede either the media bytes or the resolved web card.
    pending: Option<PendingClip>,
    pub(crate) audio_toggle_nonce: u64,
    // Persistent audio playlist queue, shuffle, and repeat settings (`C04`).
    pub(crate) audio_queue: AudioQueueState,
    // Whether the expandable queue track list drawer is currently open.
    pub(crate) audio_queue_open: bool,
    // Active video rotation angle (`C05`).
    pub(crate) video_rotation: VideoRotation,
    // Whether subtitle/caption tracks are enabled for video playback (`C05`).
    pub(crate) video_captions_enabled: bool,
    // Full-screen modal vs floating Picture-in-Picture mini-player (`C05`).
    pub(crate) video_display_mode: VideoDisplayMode,
}

impl Default for MediaPlaybackState {
    fn default() -> Self {
        Self {
            active_video: None,
            active_audio: None,
            active_round: None,
            pending: None,
            audio_toggle_nonce: 0,
            audio_queue: AudioQueueState::default(),
            audio_queue_open: false,
            video_rotation: VideoRotation::Deg0,
            video_captions_enabled: true,
            video_display_mode: VideoDisplayMode::FullScreen,
        }
    }
}

impl MediaPlaybackState {
    // A voice note takes over playback without erasing the music queue.
    fn into_voice(self, pending: Option<PendingClip>) -> Self {
        Self {
            audio_queue: self.audio_queue,
            video_captions_enabled: self.video_captions_enabled,
            pending,
            ..Self::default()
        }
    }

    pub(crate) fn pending_voice(&self, chat: ChatId, message_id: i64) -> Option<f32> {
        let PendingClip::Voice(target, position) = self.pending? else {
            return None;
        };
        if target.chat != chat || target.message != message_id {
            return None;
        }
        Some(position.as_secs_f32() / target.duration?.as_secs_f32())
    }

    pub(crate) fn waiting_for(&self, chat: ChatId, message_id: i64) -> bool {
        self.pending == Some(PendingClip::Ogg(chat, message_id))
    }
}

type VideoKey = (ChatId, i64, u64, i32);

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct SaveActions {
    pub(crate) audio: Option<(ChatId, i64)>,
    pub(crate) video: Option<(ChatId, i64)>,
    #[cfg(feature = "video")]
    pub(crate) time_link: Option<(ChatId, i64)>,
}

pub(crate) struct MediaPlayerViewModel {
    #[cfg(feature = "video")]
    pub(crate) sponsorship: super::video_sponsorship::VideoSponsorship,
    // Session-local metadata only. No stream or media bytes survive player dismissal.
    positions: std::rc::Rc<RefCell<HashMap<VideoKey, Duration>>>,
    queue_owner: MutableStateFlow<Option<crangram_client::AccountKey>>,
    telegram: TelegramRepository,
    state: MutableStateFlow<MediaPlaybackState>,
    save_actions: StateFlow<SaveActions>,
    comment_jumps: MutableSharedFlow<(ChatId, i64)>,
    messages: std::rc::Rc<super::AppMessages>,
    _scope: MainScope,
}

impl MediaPlayerViewModel {
    pub(crate) fn new(
        scope: MainScope,
        telegram: TelegramRepository,
        messages: std::rc::Rc<super::AppMessages>,
    ) -> Self {
        let state = MutableStateFlow::new(MediaPlaybackState::default());

        let save_actions = combine3(
            state.as_state_flow(),
            telegram.messages(),
            telegram.discussion(),
            |player, messages, discussion| {
                let source = |stream: &MediaStream| {
                    let key = (stream.chat(), stream.message_id());
                    find_message(messages, discussion.as_deref(), key.0, key.1)
                        .filter(|message| message.can_save_attachment())
                        .map(|_| key)
                };
                let video = player
                    .active_video
                    .as_ref()
                    .and_then(|item| source(&item.stream));
                SaveActions {
                    audio: player
                        .active_audio
                        .as_ref()
                        .and_then(|item| source(&item.stream)),
                    video,
                    #[cfg(feature = "video")]
                    time_link: video.filter(|(chat, id)| {
                        matches!(chat, ChatId::Channel(_))
                            && *id > 0
                            && messages.source == Some(*chat)
                            && player
                                .active_video
                                .as_ref()
                                .is_some_and(|item| item.animation.is_none())
                    }),
                }
            },
        )
        .state_in(
            &scope,
            SharingStarted::while_subscribed(Duration::ZERO),
            SaveActions::default(),
        );

        let positions = std::rc::Rc::new(RefCell::new(HashMap::new()));
        let reset_positions = std::rc::Rc::clone(&positions);
        let queue_owner = MutableStateFlow::new(None);
        let active = queue_owner.clone();
        let queue_state = state.clone();
        let profile_updates = telegram.clone();
        scope.launch(async move {
            let mut loaded_account = None;
            profile_updates
                .accounts()
                .collect(move |accounts| {
                    let next_account = accounts.active_account;
                    if next_account == loaded_account {
                        return;
                    }
                    let switched_from_existing = loaded_account.is_some();
                    loaded_account = next_account;
                    active.set(next_account);
                    reset_positions.borrow_mut().clear();
                    if switched_from_existing {
                        let restored = restore_account_queue(&accounts);
                        queue_state.set(MediaPlaybackState {
                            audio_queue: restored,
                            ..MediaPlaybackState::default()
                        });
                    } else if next_account.is_some() {
                        let restored = restore_account_queue(&accounts);
                        let mut next = queue_state.value();
                        if next.audio_queue.tracks.is_empty() && next.audio_queue != restored {
                            next.audio_queue = restored;
                            queue_state.set(next);
                        }
                    }
                })
                .await;
        });

        let calls = telegram.call_audio();
        let held = state.clone();
        scope.launch(async move {
            calls
                .collect(move |reserved| {
                    if !reserved {
                        return;
                    }
                    let mut next = held.value();
                    // Keep the queue. A pending tap must never start audio after the call.
                    next.pending = None;
                    next.active_round = None;
                    next.active_video = None;
                    next.audio_queue_open = false;
                    if let Some(audio) = &mut next.active_audio {
                        let at = match audio.transport {
                            AudioTransport::Failed(at) | AudioTransport::Interrupted(at) => at,
                            _ => audio.start_position,
                        };
                        audio.transport = AudioTransport::Interrupted(at);
                    }
                    held.set(next);
                })
                .await;
        });
        let viewer = telegram.ephemeral_viewer();
        let playback = state.clone();
        scope.launch(async move {
            viewer
                .map(|item| {
                    item.as_ref()
                        .is_some_and(EphemeralMediaViewer::owns_playback)
                })
                .distinct_until_changed()
                .collect(move |active| {
                    if active {
                        // Dispose the public player and cancel any pending seek. Keep the playlist.
                        playback.set(playback.value().into_voice(None));
                    }
                })
                .await;
        });

        let pending = state.clone();
        let waiting = state.as_state_flow();
        let updates = telegram.clone();
        let preview_events = std::rc::Rc::clone(&messages);
        scope.launch(async move {
            updates
                .messages()
                .combine(updates.discussion(), move |slice, thread| {
                    let current = waiting.value();
                    let expired = current
                        .active_round
                        .filter(|round| !round.still_available(slice, thread.as_deref()))
                        .map(|round| round.stream);
                    let completion = current.pending.and_then(|request| {
                        request
                            .resolve(slice, thread.as_deref())
                            .map(|action| (request, action))
                    });
                    (expired, completion)
                })
                .collect(move |(expired, event)| {
                    if let Some(stream) = expired {
                        stop_round(&pending, &stream);
                    }
                    let Some((request, action)) = event else {
                        return;
                    };
                    let mut next = pending.value();
                    if next.pending != Some(request)
                        || updates.call_audio().value()
                        || updates
                            .ephemeral_viewer()
                            .value()
                            .as_ref()
                            .is_some_and(EphemeralMediaViewer::owns_playback)
                    {
                        return;
                    }
                    next.pending = None;
                    match action {
                        Completion::Dismiss => pending.set(next),
                        Completion::Preview(preview) => {
                            pending.set(next);
                            preview.open(&updates, &preview_events);
                        }
                        Completion::Play(command) => {
                            pending.set(next.into_voice(None));
                            updates.dispatch(command);
                        }
                    };
                })
                .await;
        });

        Self {
            #[cfg(feature = "video")]
            sponsorship: super::video_sponsorship::VideoSponsorship::new(
                &scope,
                telegram.clone(),
                std::rc::Rc::clone(&messages),
            ),
            messages,
            positions,
            queue_owner,
            save_actions,
            comment_jumps: MutableSharedFlow::new(0, 1),
            telegram,
            state,
            _scope: scope,
        }
    }

    pub(crate) fn active_chat(&self) -> StateFlow<Option<ChatId>> {
        self.telegram.active_chat()
    }

    // A transport event can arrive before the public player leaves composition.
    fn playback_reserved(&self) -> bool {
        self.call_audio().value()
            || self
                .telegram
                .ephemeral_viewer()
                .value()
                .as_ref()
                .is_some_and(EphemeralMediaViewer::owns_playback)
    }

    pub(crate) fn call_audio(&self) -> StateFlow<bool> {
        self.telegram.call_audio()
    }

    pub(crate) fn state(&self) -> StateFlow<MediaPlaybackState> {
        self.state.as_state_flow()
    }

    fn message<T>(
        &self,
        chat: ChatId,
        id: i64,
        read: impl FnOnce(&ChatMessage) -> Option<T>,
    ) -> Option<T> {
        let messages = self.telegram.messages().value();
        let discussion = self.telegram.discussion().value();
        find_message(&messages, discussion.as_deref(), chat, id).and_then(read)
    }

    pub(crate) fn target(&self, chat: ChatId, message: &ChatMessage) -> Option<MediaTarget> {
        if !message.text.contains(':') {
            return None;
        }
        if message.attachment.is_some() {
            return MediaTarget::from_message(chat, message);
        }
        self.message(chat, message.reply_to_id?, |msg| {
            MediaTarget::from_message(chat, msg)
        })
    }

    pub(crate) fn on_linked_playback(&self, chat: ChatId, message: i64, at: Duration) {
        if self.playback_reserved() {
            return;
        }
        let page = self.telegram.messages().value();
        if page.source != Some(chat)
            || page.jump_target_message_id != Some(message)
            || page.jump_media_time != Some(at)
        {
            return;
        }
        let Some(row) = page
            .active_messages
            .iter()
            .find(|row| row.id == message)
            .filter(|row| row.ttl_seconds == 0 && row.ttl_remaining_secs.is_none())
        else {
            return;
        };
        if let Some(MessageAttachment::WebPage {
            page_id,
            video: crangram_client::PreviewVideo::Pending,
            ..
        }) = &row.attachment
        {
            let mut next = self.state.value();
            next.pending = Some(PendingClip::Preview {
                chat,
                topic: page.active_forum_topic_id,
                message,
                page: *page_id,
                position: at,
            });
            self.state.set(next);
        } else if let Some(target) = MediaTarget::from_message(chat, row) {
            self.on_timestamp(target, at);
        }
    }

    #[cfg(feature = "video")]
    pub(crate) fn video_link(&self, chat: ChatId, id: i64, at: Duration) -> Option<String> {
        let page = self.telegram.messages().value();
        if page.source != Some(chat) {
            return None;
        }
        let row = page.active_messages.iter().find(|row| row.id == id)?;
        if !row.can_save_attachment()
            || !matches!(
                row.attachment,
                Some(MessageAttachment::Video { is_gif: false, .. })
            )
        {
            return None;
        }
        let dialogs = self.telegram.dialogs().value();
        let name = dialogs.find_dialog(chat)?.username.as_deref();
        crangram_client::TelegramDeepLink::video_url(chat, name, page.active_forum_topic_id, id, at)
    }

    pub(crate) fn on_timestamp(&self, target: MediaTarget, position: Duration) {
        if self.playback_reserved() {
            return;
        }
        if target.duration.is_some_and(|end| position >= end) {
            return;
        }
        let chat = target.chat;
        let message_id = target.message;
        self.message(chat, message_id, |message| {
            if MediaTarget::from_message(chat, message)? != target {
                return None;
            }
            match message.attachment.as_ref()? {
                MessageAttachment::WebPage { .. } => {
                    TimedPreview::at(chat, message, position)?.open(&self.telegram, &self.messages);
                }
                MessageAttachment::Video {
                    file_name,
                    mime_type,
                    size_bytes,
                    duration_secs,
                    thumb_bytes,
                    downloaded,
                    is_round,
                    ..
                } => {
                    self.open_video(
                        VideoPlayRequest {
                            chat,
                            message_id,
                            file_name: file_name.clone(),
                            mime_type: mime_type.clone(),
                            size_bytes: *size_bytes,
                            duration_secs: *duration_secs,
                            is_gif: false,
                            is_round: *is_round,
                            thumb_bytes: thumb_bytes.clone(),
                            downloaded: *downloaded,
                        },
                        Some(position),
                        None,
                    );
                }
                MessageAttachment::VoiceNote { ogg_bytes, .. } => {
                    if ogg_bytes.is_none() {
                        self.state.set(
                            self.state
                                .value()
                                .into_voice(Some(PendingClip::Voice(target, position))),
                        );
                        self.download(chat, message_id);
                    } else {
                        self.state.set(self.state.value().into_voice(None));
                        self.telegram.dispatch(ClientCommand::PlayVoiceAt {
                            chat,
                            message_id,
                            position,
                        });
                    }
                }
                _ => return None,
            }
            Some(())
        });
    }

    pub(crate) fn on_play_video(&self, req: VideoPlayRequest) {
        if self.playback_reserved() {
            return;
        }
        if req.is_gif && !req.downloaded {
            // The inline player joins this transfer when the client publishes its progress.
            self.download(req.chat, req.message_id);
            return;
        }
        if !req.is_round {
            self.on_open_video_fullscreen(req, None);
            return;
        }
        let mut next = self.state.value();
        next.pending = None;
        let playing = next.active_round.take();
        if playing.is_none_or(|round| !round.stream.is_of(req.chat, req.message_id)) {
            next.active_audio = None;
            let may_leave_chat = !req.chat.is_secret()
                && find_message(
                    &self.telegram.messages().value(),
                    self.telegram.discussion().value().as_deref(),
                    req.chat,
                    req.message_id,
                )
                .is_some_and(ChatMessage::can_save_attachment);
            next.active_round = Some(ActiveRoundVideo {
                may_leave_chat,
                origin: self.telegram.active_chat().value(),
                stream: self.stream(req.chat, req.message_id, req.size_bytes),
                mime_type: playable_mime(&req.mime_type, &req.file_name),
            });
        }
        self.state.set(next);
    }

    pub(crate) fn on_open_video_fullscreen(
        &self,
        req: VideoPlayRequest,
        source: Option<GifSource>,
    ) {
        self.open_video(req, None, source);
    }

    fn open_video(
        &self,
        req: VideoPlayRequest,
        position: Option<Duration>,
        source: Option<GifSource>,
    ) {
        if self.playback_reserved() {
            return;
        }
        let size = u64::try_from(req.size_bytes).unwrap_or_default();
        let mut mime_type = playable_mime(&req.mime_type, &req.file_name);
        let (stream, animation) = if req.is_gif {
            match source {
                Some(GifSource::Stream(stream))
                    if stream.is_of(req.chat, req.message_id) && stream.size() == size =>
                {
                    (stream.clone(), Some(GifSource::Stream(stream)))
                }
                Some(GifSource::Cached(bytes)) if req.downloaded => {
                    mime_type = animation_mime(&bytes, &mime_type).to_owned();
                    (
                        MediaStream::from_cached(req.chat, req.message_id, &bytes),
                        Some(GifSource::Cached(bytes)),
                    )
                }
                _ if req.downloaded => {
                    // A tap before autoplay or on an album still needs the container check.
                    (
                        MediaStream::new(req.chat, req.message_id, size),
                        Some(GifSource::Loading),
                    )
                }
                _ => {
                    let stream = self.stream(req.chat, req.message_id, req.size_bytes);
                    (stream.clone(), Some(GifSource::Stream(stream)))
                }
            }
        } else {
            (self.stream(req.chat, req.message_id, req.size_bytes), None)
        };
        let key = (req.chat, req.message_id, stream.size(), req.duration_secs);
        let start = position
            .or_else(|| self.positions.borrow_mut().remove(&key))
            .unwrap_or_default();
        let video = ActiveVideo {
            automatic_quality: true,
            cursor: VideoCursor {
                position: start,
                playing: true,
            },
            stream,
            mime_type,
            title: req.file_name,
            thumb_bytes: req.thumb_bytes,
            animation,
            duration_secs: req.duration_secs,
        };
        let prev = self.state.value();
        // A silent loop leaves the current track and its transport commands alone.
        let (active_audio, audio_toggle_nonce) = if video.animation.is_some() {
            (prev.active_audio, prev.audio_toggle_nonce)
        } else {
            (None, 0)
        };
        self.state.set(MediaPlaybackState {
            active_video: Some(video),
            active_audio,
            audio_toggle_nonce,
            audio_queue: prev.audio_queue,
            video_captions_enabled: prev.video_captions_enabled,
            ..Default::default()
        });
    }

    pub(crate) fn on_animation_loaded(&self, request: &MediaStream, file: Option<SharedBytes>) {
        if self.playback_reserved() {
            return;
        }
        let mut next = self.state.value();
        let Some(video) = next
            .active_video
            .as_mut()
            .filter(|v| &v.stream == request && matches!(v.animation, Some(GifSource::Loading)))
        else {
            return;
        };
        let chat = request.chat();
        let id = request.message_id();
        video.animation = Some(if let Some(bytes) = file {
            video.mime_type = animation_mime(&bytes, &video.mime_type).to_owned();
            video.stream = MediaStream::from_cached(chat, id, &bytes);
            GifSource::Cached(bytes)
        } else if !chat.is_secret()
            && let Ok(size) = i64::try_from(request.size())
            && crangram_client::storage::gif_supports_ranges(&video.mime_type, size)
        {
            // Telegram can keep MP4 animations only in its progressive range cache.
            video.stream = self.stream(chat, id, size);
            GifSource::Stream(video.stream.clone())
        } else {
            GifSource::Missing
        });
        self.state.set(next);
    }

    pub(crate) fn on_rotate_video(&self) {
        let mut next = self.state.value();
        if next.active_video.is_some() {
            next.video_rotation = next.video_rotation.rotate_cw();
            self.state.set(next);
        }
    }

    pub(crate) fn on_toggle_video_captions(&self) {
        let mut next = self.state.value();
        next.video_captions_enabled = !next.video_captions_enabled;
        self.state.set(next);
    }

    #[cfg(feature = "video")]
    pub(crate) fn on_video_quality(
        &self,
        source: &MediaStream,
        choice: VideoQualityChoice,
        cursor: VideoCursor,
    ) {
        let mut next = self.state.value();
        if self.playback_reserved() {
            return;
        }
        let Some(video) = next.active_video.as_mut().filter(|v| &v.stream == source) else {
            return;
        };
        let replacement = match choice {
            VideoQualityChoice::Retry => Some(source.reopened()),
            VideoQualityChoice::Automatic => {
                video.automatic_quality = true;
                self.state.set(next);
                return;
            }
            VideoQualityChoice::Measured(quality) if video.automatic_quality && cursor.playing => {
                source.with_video_quality(quality)
            }
            VideoQualityChoice::Measured(_) => return,
            VideoQualityChoice::Fixed(quality) => {
                if !source.video_qualities().value().contains(&quality) {
                    return;
                }
                video.automatic_quality = false;
                source.with_video_quality(quality)
            }
        };
        let Some(stream) = replacement else {
            // Pinning the resolution that is already playing needs no new reader.
            if matches!(choice, VideoQualityChoice::Fixed(_)) {
                self.state.set(next);
            }
            return;
        };
        video.cursor = cursor;
        if let Some(GifSource::Cached(bytes)) = &video.animation {
            video.stream = MediaStream::from_cached(source.chat(), source.message_id(), bytes);
        } else {
            self.telegram
                .dispatch(ClientCommand::StreamMedia(stream.clone()));
            if video.animation.is_some() {
                video.animation = Some(GifSource::Stream(stream.clone()));
            }
            video.stream = stream;
        }
        self.state.set(next);
    }

    pub(crate) fn on_toggle_video_pip(&self) {
        let mut next = self.state.value();
        if next.active_video.is_some() {
            next.video_display_mode = match next.video_display_mode {
                VideoDisplayMode::FullScreen => VideoDisplayMode::PictureInPicture,
                VideoDisplayMode::PictureInPicture => VideoDisplayMode::FullScreen,
            };
            self.state.set(next);
        }
    }

    pub(crate) fn on_expand_video_from_pip(&self) {
        let mut next = self.state.value();
        if next.active_video.is_some() {
            next.video_display_mode = VideoDisplayMode::FullScreen;
            self.state.set(next);
        }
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
        self.on_voice(chat, message_id, None);
        true
    }

    pub(crate) fn on_voice(&self, chat: ChatId, message_id: i64, cue: Option<f32>) {
        if self.playback_reserved() {
            return;
        }
        let mut current = self.state.value();
        if current.pending_voice(chat, message_id).is_some() {
            // Leave the shared file transfer alone. Only cancel the queued playback.
            current.pending = None;
            self.state.set(current);
            return;
        }
        let Some((target, missing)) = self.message(chat, message_id, |row| {
            let MessageAttachment::VoiceNote { ogg_bytes, .. } = row.attachment.as_ref()? else {
                return None;
            };
            Some((MediaTarget::from_message(chat, row), ogg_bytes.is_none()))
        }) else {
            return;
        };
        if (missing || cue.is_some())
            && let Some(target) = target
        {
            let position = target
                .duration
                .zip(cue)
                .map_or(Duration::ZERO, |(length, fraction)| {
                    if (0.0..1.0).contains(&fraction) {
                        length.mul_f32(fraction)
                    } else {
                        Duration::ZERO
                    }
                });
            self.on_timestamp(target, position);
        } else {
            self.state.set(current.into_voice(None));
            toggle_voice(&self.telegram, chat, message_id);
        }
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
        if self.playback_reserved() {
            return;
        }
        let (chat, message_id) = (req.chat, req.message_id);
        let mut next = self.state.value();
        next.pending = None;
        let active = next.active_audio.as_ref();
        if active.is_some_and(|audio| {
            audio.stream.is_of(chat, message_id)
                && !matches!(
                    audio.transport,
                    AudioTransport::Failed(_) | AudioTransport::Interrupted(_)
                )
        }) {
            next.audio_toggle_nonce = next.audio_toggle_nonce.wrapping_add(1);
            self.state.set(next);
            return;
        }
        let mime_type = playable_mime(&req.mime_type, &req.title);
        next.active_round = None;
        if mime_type != OGG_MIME {
            let track = AudioQueueTrack {
                chat,
                message_id,
                title: req.title,
                performer: req.performer,
                mime_type,
                size_bytes: req.size_bytes,
                duration_secs: req.duration_secs,
            };
            // A voice note or a restart can leave only part of the saved playlist on screen.
            if next.audio_queue.current() != Some(&track) {
                let playlist = self.collect_chat_audio_tracks(&track);
                next.audio_queue.start_playlist(playlist, chat, message_id);
            }
            self.activate_queue_track(&mut next, track);
        } else if req.downloaded {
            next.active_audio = None;
            toggle_voice(&self.telegram, chat, message_id);
        } else {
            next.pending = Some(PendingClip::Ogg(chat, message_id));
            self.state.set(next);
            self.download(chat, message_id);
            return;
        }
        self.state.set(next);
    }

    pub(crate) fn comment_jumps(&self) -> SharedFlow<(ChatId, i64)> {
        self.comment_jumps.as_shared_flow()
    }

    pub(crate) fn on_open_audio_source(&self, chat: ChatId, message_id: i64) {
        let current = self.state.value();
        if !current
            .active_audio
            .as_ref()
            .is_some_and(|audio| audio.stream.is_of(chat, message_id))
        {
            return;
        }
        if self.telegram.discussion().value().is_some_and(|thread| {
            thread.group_chat == Some(chat)
                && thread.messages.iter().any(|row| {
                    row.id == message_id
                        && matches!(row.attachment, Some(MessageAttachment::Audio { .. }))
                })
        }) {
            let _ = self.comment_jumps.try_emit((chat, message_id));
            return;
        }
        self.telegram
            .dispatch(ClientCommand::OpenAudioSource { chat, message_id });
    }

    #[cfg(feature = "video")]
    pub(crate) fn on_retry_audio(&self, source: &MediaStream) {
        let failed = self.state.value().active_audio.is_some_and(|current| {
            &current.stream == source && matches!(current.transport, AudioTransport::Failed(_))
        });
        if failed {
            self.on_select_queue_track(source.chat(), source.message_id());
        }
    }

    // Only the interrupted reader may supply a final position. An old player may
    // finish disposal after the queue has changed or an account has switched.
    #[cfg(feature = "video")]
    pub(crate) fn on_audio_interrupted(&self, stream: &MediaStream, position: Duration) {
        let mut next = self.state.value();
        if let Some(active) = next.active_audio.as_mut()
            && &active.stream == stream
            && matches!(active.transport, AudioTransport::Interrupted(_))
            && !position.is_zero()
        {
            active.transport = AudioTransport::Interrupted(position);
            self.state.set(next);
        }
    }

    #[cfg(feature = "video")]
    pub(crate) fn on_audio_transport(&self, stream: &MediaStream, transport: AudioTransport) {
        let mut next = self.state.value();
        if let Some(active) = &mut next.active_audio
            && active.stream == *stream
            && !matches!(active.transport, AudioTransport::Interrupted(_))
            && active.transport != transport
        {
            active.transport = transport;
            self.state.set(next);
        }
    }

    #[cfg(feature = "video")]
    pub(crate) fn on_audio_ended(&self, stream: &MediaStream) {
        if self
            .state
            .value()
            .active_audio
            .as_ref()
            .is_some_and(|active| {
                active.stream == *stream
                    && !matches!(active.transport, AudioTransport::Interrupted(_))
            })
        {
            self.on_audio_next(AudioStepTrigger::AutoEnd);
        }
    }

    pub(crate) fn on_audio_next(&self, trigger: AudioStepTrigger) {
        if self.playback_reserved() {
            return;
        }
        let mut next = self.state.value();
        let Some(track) = next.audio_queue.step_next(trigger).cloned() else {
            if trigger == AudioStepTrigger::AutoEnd {
                next.active_audio = None;
                self.state.set(next);
            }
            return;
        };
        self.activate_queue_track(&mut next, track);
        self.state.set(next);
    }

    pub(crate) fn on_audio_previous(&self) {
        if self.playback_reserved() {
            return;
        }
        let mut next = self.state.value();
        let Some(track) = next.audio_queue.step_previous().cloned() else {
            return;
        };
        self.activate_queue_track(&mut next, track);
        self.state.set(next);
    }

    pub(crate) fn on_reverse_audio_order(&self) {
        let mut next = self.state.value();
        next.audio_queue.toggle_reverse();
        self.persist_audio_queue(&next.audio_queue);
        self.state.set(next);
    }

    pub(crate) fn on_toggle_audio_shuffle(&self) {
        let mut next = self.state.value();
        next.audio_queue.change_shuffle();
        self.persist_audio_queue(&next.audio_queue);
        self.state.set(next);
    }

    pub(crate) fn on_cycle_audio_repeat(&self) {
        let mut next = self.state.value();
        next.audio_queue.cycle_repeat();
        self.persist_audio_queue(&next.audio_queue);
        self.state.set(next);
    }

    pub(crate) fn on_audio_queue_panel(&self, open: bool) {
        let mut next = self.state.value();
        next.audio_queue_open = open;
        self.state.set(next);
    }

    pub(crate) fn on_resume_audio(&self, source: &MediaStream) {
        if self
            .state
            .value()
            .active_audio
            .as_ref()
            .is_some_and(|audio| {
                &audio.stream == source && matches!(audio.transport, AudioTransport::Interrupted(_))
            })
        {
            self.on_select_queue_track(source.chat(), source.message_id());
        }
    }

    pub(crate) fn on_select_queue_track(&self, chat: ChatId, id: i64) {
        if self.playback_reserved() {
            return;
        }
        let mut next = self.state.value();
        let Some(index) = next.audio_queue.index_of(chat, id) else {
            return;
        };
        let Some(track) = next.audio_queue.select_index(index).cloned() else {
            return;
        };
        self.activate_queue_track(&mut next, track);
        self.state.set(next);
    }

    pub(crate) fn on_remove_queue_track(&self, chat: ChatId, id: i64) {
        let mut next = self.state.value();
        let Some(index) = next.audio_queue.index_of(chat, id) else {
            return;
        };
        let removed = next.audio_queue.remove_at(index);
        if removed
            && next
                .active_audio
                .as_ref()
                .is_some_and(|audio| audio.stream.is_of(chat, id))
        {
            if !self.playback_reserved()
                && let Some(replacement) = next.audio_queue.current().cloned()
            {
                self.activate_queue_track(&mut next, replacement);
                self.state.set(next);
                return;
            }
            next.active_audio = None;
        }
        if next.audio_queue.tracks.is_empty() {
            next.audio_queue_open = false;
        }
        self.persist_audio_queue(&next.audio_queue);
        self.state.set(next);
    }

    pub(crate) fn on_clear_audio_queue(&self) {
        let mut next = self.state.value();
        next.audio_queue.clear_tracks();
        next.active_audio = None;
        next.audio_queue_open = false;
        self.persist_audio_queue(&next.audio_queue);
        self.state.set(next);
    }

    fn activate_queue_track(&self, next: &mut MediaPlaybackState, track: AudioQueueTrack) {
        self.persist_audio_queue(&next.audio_queue);
        next.audio_toggle_nonce = 0;
        next.pending = None;
        next.active_round = None;
        let stream = MediaStream::new(
            track.chat,
            track.message_id,
            u64::try_from(track.size_bytes).unwrap_or_default(),
        );
        self.telegram.dispatch(ClientCommand::PlayQueueTrack {
            stream: stream.clone(),
            duration_secs: track.duration_secs,
        });
        // A failed or interrupted track can be restarted in the bar, its message or
        // the queue. A different file must never inherit its playhead.
        let start_position = if let Some(active) = next.active_audio.as_ref()
            && active.stream.is_of(track.chat, track.message_id)
            && active.stream.size() == stream.size()
            && active.duration_secs == track.duration_secs
            && let (AudioTransport::Failed(at) | AudioTransport::Interrupted(at)) = active.transport
            && u64::try_from(track.duration_secs).is_ok_and(|end| end == 0 || at.as_secs() < end)
        {
            at
        } else {
            Duration::ZERO
        };
        next.active_audio = Some(ActiveAudio {
            start_position,
            transport: AudioTransport::Loading,
            stream,
            title: track.title,
            performer: track.performer,
            mime_type: track.mime_type,
            duration_secs: track.duration_secs,
        });
    }

    fn collect_chat_audio_tracks(&self, clicked: &AudioQueueTrack) -> Vec<AudioQueueTrack> {
        let chat = clicked.chat;
        let messages = self.telegram.messages().value();
        let discussion = self.telegram.discussion().value();
        let rows: &[ChatMessage] = if let Some(thread) = discussion.as_deref().filter(|thread| {
            thread.group_chat == Some(chat)
                && thread
                    .messages
                    .iter()
                    .any(|msg| msg.id == clicked.message_id)
        }) {
            &thread.messages
        } else if messages.source == Some(chat) {
            &messages.active_messages
        } else {
            &[]
        };
        let mut tracks = Vec::new();
        for msg in rows {
            if msg.id == clicked.message_id {
                tracks.push(clicked.clone());
                continue;
            }
            if let Some(MessageAttachment::Audio {
                title,
                performer,
                mime_type,
                duration_secs,
                size_bytes,
                ..
            }) = &msg.attachment
            {
                let mime = playable_mime(mime_type, title);
                if mime != OGG_MIME {
                    tracks.push(AudioQueueTrack {
                        chat,
                        message_id: msg.id,
                        title: title.clone(),
                        performer: performer.clone(),
                        mime_type: mime,
                        size_bytes: *size_bytes,
                        duration_secs: *duration_secs,
                    });
                }
            }
        }
        if !tracks.iter().any(|t| t.message_id == clicked.message_id) {
            tracks.push(clicked.clone());
        }
        tracks
    }

    fn persist_audio_queue(&self, queue: &AudioQueueState) {
        if let Some(account) = self.queue_owner.value()
            && self.telegram.accounts().value().active_account == Some(account)
        {
            persist_account_queue(account, queue);
        }
    }

    #[cfg(feature = "video")]
    pub(crate) fn on_video_position(&self, stream: &MediaStream, seconds: i32, position: Duration) {
        let chat = stream.chat();
        let id = stream.message_id();
        let key = (chat, id, stream.original_size(), seconds);
        let mut positions = self.positions.borrow_mut();
        if matches!(
            self.telegram.auth().value().auth,
            crangram_client::AuthStage::Authorized
        ) && !chat.is_secret()
            && !position.is_zero()
            && u64::try_from(seconds).is_ok_and(|end| position.as_secs() < end)
        {
            positions.insert(key, position);
        } else {
            positions.remove(&key);
        }
    }

    pub(crate) fn on_leave_session(&self) {
        self.positions.borrow_mut().clear();
        self.state.set(MediaPlaybackState::default());
    }

    pub(crate) fn on_close_video(&self) {
        let mut next = self.state.value();
        if next.active_video.take().is_some() {
            self.state.set(next);
        }
    }

    pub(crate) fn on_stop_round(&self, stream: &MediaStream) {
        stop_round(&self.state, stream);
    }

    pub(crate) fn on_close_audio(&self) {
        let mut next = self.state.value();
        if next.active_audio.take().is_some() {
            next.audio_queue_open = false;
            self.state.set(next);
        }
    }

    pub(crate) fn save_actions(&self) -> StateFlow<SaveActions> {
        self.save_actions.clone()
    }

    pub(crate) fn on_export_media(&self, chat: ChatId, message_id: i64) {
        if self
            .message(chat, message_id, |msg| {
                msg.can_save_attachment().then_some(())
            })
            .is_none()
        {
            return;
        }
        self.telegram
            .dispatch(ClientCommand::RequestExportMedia { chat, message_id });
    }

    pub(crate) fn on_download_photo(&self, chat: ChatId, message_id: i64, photo_id: i64) {
        self.telegram.dispatch(ClientCommand::DownloadPhoto {
            chat,
            message_id,
            photo_id,
        });
    }

    pub(crate) fn on_retry_missing_gif(&self, chat: ChatId, id: i64) {
        if chat.is_secret() || self.playback_reserved() {
            return;
        }
        let active = self.state.value().active_video;
        if let Some(viewer) = active {
            if viewer.animation.is_none() || !viewer.stream.is_of(chat, id) {
                return;
            }
            self.on_close_video();
        }
        if find_message(
            &self.telegram.messages().value(),
            self.telegram.discussion().value().as_deref(),
            chat,
            id,
        )
        .is_some_and(|msg| {
            msg.local_document().is_none()
                && matches!(
                    msg.attachment,
                    Some(MessageAttachment::Video {
                        is_gif: true,
                        downloading: false,
                        ..
                    })
                )
        }) {
            self.download(chat, id);
        }
    }

    fn download(&self, chat: ChatId, message_id: i64) {
        self.telegram
            .dispatch(ClientCommand::DownloadDocument { chat, message_id });
    }

    #[cfg(feature = "video")]
    pub(crate) fn cached_video(&self, chat: ChatId, id: i64, size: u64) -> MediaStream {
        let stream = MediaStream::new(chat, id, size);
        self.telegram
            .dispatch(ClientCommand::PreviewCachedVideo(stream.clone()));
        stream
    }

    // The file starts to play before all of it is here.
    pub(crate) fn stream(&self, chat: ChatId, message_id: i64, size_bytes: i64) -> MediaStream {
        let size = u64::try_from(size_bytes).unwrap_or(0);
        let stream = MediaStream::new(chat, message_id, size);
        self.telegram
            .dispatch(ClientCommand::StreamMedia(stream.clone()));
        stream
    }
}

fn stop_round(state: &MutableStateFlow<MediaPlaybackState>, stream: &MediaStream) {
    let mut next = state.value();
    if next
        .active_round
        .as_ref()
        .is_some_and(|round| &round.stream == stream)
    {
        next.active_round = None;
        state.set(next);
    }
}

fn toggle_voice(telegram: &TelegramRepository, chat: ChatId, message_id: i64) {
    telegram.dispatch(ClientCommand::ToggleVoicePlayback { chat, message_id });
}
