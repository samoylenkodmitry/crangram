//! Offline integration tests for voice recording controls (lock, pause/resume, preview,
//! seek, discard, send) and circular round video note uploads (`M14`).

use std::sync::{Arc, Mutex};

use crangram_client::{
    ClientCommand, RoundVideoUpload, SendDeliveryMode, VoiceRecordingPhase,
    client::DraftTarget,
    model::{ChatId, MessageAttachment},
};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{
        enums,
        functions::{
            messages::{GetDialogs, GetHistory, SendMedia},
            upload::SaveFilePart,
        },
        types,
    },
};
use cranpose_audio::backend::{
    AudioInputBackend, AudioOutputBackend, AudioSink, AudioSource, InputFormat, InputPreset,
    Recorder, Renderer, clear_platform_input, clear_platform_output, set_platform_input,
    set_platform_output,
};
use cranpose_services::{AudioError, AudioFocus};

use super::support::{Reply, SignedIn, blobs::lock};

const PEER_USER_ID: i64 = 7_700_333;
const PEER_ACCESS_HASH: i64 = 77_333;

struct FakeSource;
impl AudioSource for FakeSource {
    fn is_running(&self) -> bool {
        true
    }
}

struct FakeSink;
impl AudioSink for FakeSink {
    fn is_running(&self) -> bool {
        true
    }
}

struct FakeMicBackend {
    amplitude: f32,
}

impl AudioInputBackend for FakeMicBackend {
    fn open(
        &self,
        mut recorder: Box<dyn Recorder>,
        _preset: InputPreset,
    ) -> Result<Box<dyn AudioSource>, AudioError> {
        // Push 24_000 mono samples (0.5 s at 48 kHz) immediately on open so pause/resume appends cleanly.
        let samples: Vec<f32> = (0..24_000)
            .map(|i| ((i as f32 * 0.05).sin()) * self.amplitude)
            .collect();
        recorder.record(
            &samples,
            InputFormat {
                sample_rate: 48_000.0,
                channels: 1,
            },
            None,
        );
        Ok(Box::new(FakeSource))
    }
}

struct FakeSpeakerBackend {
    rendered_samples: Arc<Mutex<usize>>,
}

impl AudioOutputBackend for FakeSpeakerBackend {
    fn open(&self, mut renderer: Box<dyn Renderer>) -> Result<Box<dyn AudioSink>, AudioError> {
        let mut buf = vec![0.0_f32; 960];
        let _ = renderer.render(&mut buf);
        *lock(&self.rendered_samples) += buf.len();
        Ok(Box::new(FakeSink))
    }
}

struct AudioGuard(cranpose_services::LifecycleState);
impl Drop for AudioGuard {
    fn drop(&mut self) {
        cranpose_services::dispatch_lifecycle_state(self.0);
        clear_platform_input();
        clear_platform_output();
    }
}

fn peer_user() -> enums::User {
    enums::User::User(Box::new(types::User {
        self_: false,
        contact: true,
        mutual_contact: true,
        deleted: false,
        bot: false,
        bot_chat_history: false,
        bot_nochats: false,
        verified: false,
        restricted: false,
        min: false,
        bot_inline_geo: false,
        support: false,
        scam: false,
        apply_min_photo: false,
        fake: false,
        bot_attach_menu: false,
        premium: false,
        attach_menu_enabled: false,
        bot_can_edit: false,
        close_friend: false,
        stories_hidden: false,
        stories_unavailable: false,
        contact_require_premium: false,
        bot_business: false,
        bot_has_main_app: false,
        bot_forum_view: false,
        bot_forum_can_manage_topics: false,
        bot_can_manage_bots: false,
        bot_guestchat: false,
        bot_guard: false,
        bot_forum_sidebar: false,
        id: PEER_USER_ID,
        access_hash: Some(PEER_ACCESS_HASH),
        first_name: Some("Bob".into()),
        last_name: None,
        username: Some("bob".into()),
        phone: None,
        photo: None,
        status: None,
        bot_info_version: None,
        restriction_reason: None,
        bot_inline_placeholder: None,
        lang_code: None,
        emoji_status: None,
        usernames: None,
        stories_max_id: None,
        color: None,
        profile_color: None,
        bot_active_users: None,
        bot_verification_icon: None,
        send_paid_messages_stars: None,
        linked_community_id: None,
    }))
}

fn dialogs_reply() -> Reply {
    Reply::Result(
        enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
            dialogs: vec![enums::Dialog::Dialog(Box::new(types::Dialog {
                pinned: false,
                unread_mark: false,
                view_forum_as_messages: false,
                spam: false,
                peer: enums::Peer::User(types::PeerUser {
                    user_id: PEER_USER_ID,
                }),
                top_message: 1,
                read_inbox_max_id: 1,
                read_outbox_max_id: 1,
                unread_count: 0,
                unread_mentions_count: 0,
                unread_reactions_count: 0,
                unread_poll_votes_count: 0,
                notify_settings: types::PeerNotifySettings {
                    show_previews: None,
                    silent: None,
                    mute_until: None,
                    ios_sound: None,
                    android_sound: None,
                    other_sound: None,
                    stories_muted: None,
                    stories_hide_sender: None,
                    stories_ios_sound: None,
                    stories_android_sound: None,
                    stories_other_sound: None,
                },
                pts: None,
                draft: None,
                folder_id: None,
                ttl_period: None,
            }))],
            messages: vec![],
            chats: vec![],
            users: vec![peer_user()],
            topics: None,
        }))
        .to_bytes(),
    )
}

#[test]
fn voice_recording_supports_lock_pause_resume_preview_seek_discard_and_send() {
    let rendered = Arc::new(Mutex::new(0usize));
    set_platform_input(Arc::new(FakeMicBackend { amplitude: 0.4 }));
    set_platform_output(Arc::new(FakeSpeakerBackend {
        rendered_samples: Arc::clone(&rendered),
    }));
    let _audio_guard = AudioGuard(cranpose_services::current_lifecycle_state());
    cranpose_services::dispatch_lifecycle_state(cranpose_services::LifecycleState::Resumed);

    let sent_voice = Arc::new(Mutex::new(None));
    let sent_c = Arc::clone(&sent_voice);
    let mut app = SignedIn::new(move |body| {
        if let Ok(req) = GetDialogs::from_bytes(body) {
            if req.folder_id == Some(1) {
                return Reply::Result(
                    enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
                        dialogs: vec![],
                        messages: vec![],
                        chats: vec![],
                        users: vec![],
                        topics: None,
                    }))
                    .to_bytes(),
                );
            }
            return dialogs_reply();
        }
        if GetHistory::from_bytes(body).is_ok() {
            return Reply::Result(
                enums::messages::Messages::Messages(Box::new(types::messages::Messages {
                    messages: vec![],
                    topics: vec![],
                    chats: vec![],
                    users: vec![peer_user()],
                }))
                .to_bytes(),
            );
        }
        if SaveFilePart::from_bytes(body).is_ok() {
            return Reply::Result(true.to_bytes());
        }
        if let Ok(send) = SendMedia::from_bytes(body) {
            if let enums::InputMedia::UploadedDocument(doc) = send.media {
                for attr in doc.attributes {
                    if let enums::DocumentAttribute::Audio(audio) = attr {
                        *lock(&sent_c) =
                            Some((audio.voice, audio.duration, send.schedule_date, send.silent));
                    }
                }
            }
            return Reply::Result(
                enums::Updates::Updates(Box::new(types::Updates {
                    updates: vec![enums::Update::MessageId(types::UpdateMessageId {
                        id: 700,
                        random_id: send.random_id,
                    })],
                    users: vec![],
                    chats: vec![],
                    date: 1_700_000_500,
                    seq: 1,
                }))
                .to_bytes(),
            );
        }
        Reply::Silence
    });

    let chat = ChatId::User(PEER_USER_ID);
    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.iter().any(|d| d.id == chat)));
    app.client.dispatch(ClientCommand::OpenChat(Some(chat)));

    // 1. Start, lock, pause, and check waveform + audio presence.
    app.client.dispatch(ClientCommand::StartVoiceRecording);
    app.client.tick();
    assert_eq!(
        app.client.snapshot_ref().voice_recorder.phase,
        VoiceRecordingPhase::Recording
    );
    assert!(!app.client.snapshot_ref().voice_recorder.locked);

    app.client.dispatch(ClientCommand::LockVoiceRecording);
    app.client.tick();
    assert!(app.client.snapshot_ref().voice_recorder.locked);

    app.client.dispatch(ClientCommand::PauseVoiceRecording);
    app.client.tick();
    let paused = app.client.snapshot_ref().voice_recorder.clone();
    assert_eq!(paused.phase, VoiceRecordingPhase::Paused);
    assert!(paused.has_audio);
    assert_eq!(paused.waveform.len(), 32);

    // A delayed second start must preserve the current recording and its waveform.
    app.client.dispatch(ClientCommand::StartVoiceRecording);
    app.client.tick();
    let preserved = &app.client.snapshot_ref().voice_recorder;
    assert_eq!(preserved.phase, VoiceRecordingPhase::Paused);
    assert_eq!(preserved.waveform, paused.waveform);

    // 2. Preview playback + seek inside preview + pause preview.
    app.client
        .dispatch(ClientCommand::ToggleVoiceRecordingPreview);
    app.client.tick();
    assert_eq!(
        app.client.snapshot_ref().voice_recorder.phase,
        VoiceRecordingPhase::PreviewPlaying
    );
    assert!(*lock(&rendered) > 0, "preview must push audio to output");

    app.client
        .dispatch(ClientCommand::SeekVoiceRecordingPreview { fraction: 0.65 });
    app.client.tick();
    assert!((app.client.snapshot_ref().voice_recorder.preview_progress - 0.65).abs() < 0.05);

    // A call interrupts the preview. A rapid gain must not rewind it or start capture.
    app.client
        .dispatch(ClientCommand::VoiceAudioFocus(AudioFocus::LostTransient));
    app.client
        .dispatch(ClientCommand::VoiceAudioFocus(AudioFocus::Gained));
    app.client.tick();
    let interrupted = &app.client.snapshot_ref().voice_recorder;
    assert_eq!(interrupted.phase, VoiceRecordingPhase::Paused);
    assert!((interrupted.preview_progress - 0.65).abs() < 0.05);

    // 3. Resume appends the new half-second after the middle quarter-second.
    app.client.dispatch(ClientCommand::SetVoiceRecordingTrim {
        start: 0.25,
        end: 0.75,
    });
    app.client.dispatch(ClientCommand::ResumeVoiceRecording);
    app.client.tick();
    assert_eq!(
        app.client.snapshot_ref().voice_recorder.phase,
        VoiceRecordingPhase::Recording
    );
    app.client
        .dispatch(ClientCommand::VoiceAudioFocus(AudioFocus::Ducked));
    app.client.tick();
    assert_eq!(
        app.client.snapshot_ref().voice_recorder.phase,
        VoiceRecordingPhase::Recording
    );
    app.client
        .dispatch(ClientCommand::VoiceAudioFocus(AudioFocus::Lost));
    app.client
        .dispatch(ClientCommand::VoiceAudioFocus(AudioFocus::Gained));
    app.client.tick();
    let recording = &app.client.snapshot_ref().voice_recorder;
    assert_eq!(recording.phase, VoiceRecordingPhase::Paused);
    assert!(recording.locked && recording.has_audio);
    assert!(recording.has_cuts);
    assert_eq!(
        recording.audio_duration,
        std::time::Duration::from_millis(750)
    );
    assert_eq!((recording.trim_start, recording.trim_end), (0.0, 1.0));
    app.client.dispatch(ClientCommand::ResetVoiceRecordingTrim);
    app.client.tick();
    let restored = &app.client.snapshot_ref().voice_recorder;
    assert!(!restored.has_cuts);
    assert_eq!(restored.audio_duration, std::time::Duration::from_secs(1));
    app.client.dispatch(ClientCommand::CancelVoiceRecording);
    app.client.tick();
    assert_eq!(
        app.client.snapshot_ref().voice_recorder.phase,
        VoiceRecordingPhase::Idle
    );
    assert!(!app.client.snapshot_ref().recording_voice);

    // 4. Record -> pause -> resume -> stop & send directly from Paused state.
    app.client.dispatch(ClientCommand::StartVoiceRecording);
    app.client.tick();
    app.client.dispatch(ClientCommand::PauseVoiceRecording);
    app.client.tick();
    app.client.dispatch(ClientCommand::ResumeVoiceRecording);
    app.client.tick();
    app.client.dispatch(ClientCommand::PauseVoiceRecording);
    app.client.tick();
    app.client
        .dispatch(ClientCommand::StopAndSendVoiceRecording { chat });
    assert!(app.tick_until(|_| lock(&sent_voice).is_some()));

    let (is_voice, duration, date, silent) = lock(&sent_voice).take().expect("voice note sent");
    assert_eq!(date, None);
    assert!(!silent);
    assert!(is_voice);
    assert!(
        duration >= 1,
        "resumed voice note must carry >= 1s duration"
    );
    assert_eq!(
        app.client.snapshot_ref().voice_recorder.phase,
        VoiceRecordingPhase::Idle
    );

    // An invalid date must keep the samples and never fall through to an immediate send.
    app.client.dispatch(ClientCommand::StartVoiceRecording);
    app.client.tick();
    let target = DraftTarget {
        chat,
        topic_id: None,
    };
    let voice = |delivery| ClientCommand::SendVoiceRecording {
        target,
        reply: None,
        delivery,
    };
    let now = i32::try_from(crangram_client::schedule_now()).expect("timestamp");
    let feedback = app
        .client
        .dispatch_with_feedback(voice(SendDeliveryMode::Scheduled(now)));
    assert_eq!(
        feedback,
        crangram_client::client::DispatchFeedback::KeepDraft
    );
    app.client.tick();
    let saved = &app.client.snapshot_ref().voice_recorder;
    assert_eq!(saved.phase, VoiceRecordingPhase::Paused);
    assert!(saved.has_audio);
    assert!(lock(&sent_voice).is_none());
    let history = app.client.snapshot_ref().active_messages.len();
    let at = now + 3600;
    app.client.dispatch(voice(SendDeliveryMode::Scheduled(at)));
    assert!(app.tick_until(|_| lock(&sent_voice).is_some()));
    let (voice_flag, _, date, silent) = lock(&sent_voice).take().expect("scheduled recording");
    assert!(voice_flag && !silent);
    assert_eq!(date, Some(at));
    assert_eq!(app.client.snapshot_ref().active_messages.len(), history);

    app.client.dispatch(ClientCommand::StartVoiceRecording);
    app.client.tick();
    app.client.dispatch(voice(SendDeliveryMode::Silent));
    assert!(app.tick_until(|_| lock(&sent_voice).is_some()));
    let (_, _, date, silent) = lock(&sent_voice).take().expect("silent recording");
    assert!(silent);
    assert_eq!(date, None);
}

#[test]
fn send_round_video_sets_round_message_attribute_and_dimensions() {
    let observed_video = Arc::new(Mutex::new(Option::<(bool, i32, i32, f64)>::None));
    let vid_c = Arc::clone(&observed_video);

    let mut app = SignedIn::new(move |body| {
        if let Ok(req) = GetDialogs::from_bytes(body) {
            if req.folder_id == Some(1) {
                return Reply::Result(
                    enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
                        dialogs: vec![],
                        messages: vec![],
                        chats: vec![],
                        users: vec![],
                        topics: None,
                    }))
                    .to_bytes(),
                );
            }
            return dialogs_reply();
        }
        if GetHistory::from_bytes(body).is_ok() {
            return Reply::Result(
                enums::messages::Messages::Messages(Box::new(types::messages::Messages {
                    messages: vec![],
                    topics: vec![],
                    chats: vec![],
                    users: vec![peer_user()],
                }))
                .to_bytes(),
            );
        }
        if SaveFilePart::from_bytes(body).is_ok() {
            return Reply::Result(true.to_bytes());
        }
        if let Ok(send) = SendMedia::from_bytes(body) {
            if let enums::InputMedia::UploadedDocument(doc) = send.media {
                for attr in doc.attributes {
                    if let enums::DocumentAttribute::Video(video) = attr {
                        *lock(&vid_c) =
                            Some((video.round_message, video.w, video.h, video.duration));
                    }
                }
            }
            return Reply::Result(
                enums::Updates::Updates(Box::new(types::Updates {
                    updates: vec![enums::Update::MessageId(types::UpdateMessageId {
                        id: 701,
                        random_id: send.random_id,
                    })],
                    users: vec![],
                    chats: vec![],
                    date: 1_700_000_501,
                    seq: 2,
                }))
                .to_bytes(),
            );
        }
        Reply::Silence
    });

    let chat = ChatId::User(PEER_USER_ID);
    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.iter().any(|d| d.id == chat)));
    app.client.dispatch(ClientCommand::OpenChat(Some(chat)));

    app.client.dispatch(ClientCommand::SendRoundVideo {
        target: DraftTarget {
            chat,
            topic_id: None,
        },
        video: Box::new(RoundVideoUpload {
            file_name: "note.mp4".to_owned(),
            mime_type: "video/mp4".to_owned(),
            bytes: b"\x00\x00\x00\x18ftypmp42round-video-data".to_vec(),
            duration_secs: 12,
            width: 384,
            height: 384,
            delivery: crangram_client::SendDeliveryMode::Normal,
            reply: None,
        }),
    });

    assert!(app.tick_until(|_| lock(&observed_video).is_some()));
    let (is_round, w, h, dur) = lock(&observed_video).expect("round video sent");
    assert!(is_round, "round_message attribute must be true");
    assert_eq!((w, h), (384, 384));
    assert!((dur - 12.0).abs() < 0.01);

    let snap = app.client.snapshot_ref();
    assert!(snap.active_messages.iter().any(|m| matches!(
        m.attachment,
        Some(MessageAttachment::Video { is_round: true, .. })
    )));
}

#[test]
fn recorded_notes_keep_their_wire_format_after_interrupted_upload_and_lost_receipt() {
    use crangram_client::{ConnectionStatus, DeliveryState, MessageRecovery};

    use super::{
        offline_composer::{accepted, restart},
        support::CHAT,
    };

    for is_voice in [true, false] {
        let mut part = None;
        let mut submitted = None;
        let mut app = SignedIn::new(move |body| {
            if let Ok(chunk) = SaveFilePart::from_bytes(body) {
                assert_eq!(chunk.file_part, 0);
                if let Some(previous) = &part {
                    assert_eq!(previous, body);
                    return Reply::Result(true.to_bytes());
                }
                part = Some(body.to_vec());
                return Reply::Disconnect;
            }
            if let Ok(send) = SendMedia::from_bytes(body) {
                assert!(send.silent);
                let enums::InputMedia::UploadedDocument(doc) = send.media else {
                    panic!("expected a recorded note");
                };
                assert!(doc.attributes.iter().any(|attr| match attr {
                    enums::DocumentAttribute::Audio(audio) =>
                        is_voice
                            && audio.voice
                            && audio.waveform.as_ref().is_some_and(|w| !w.is_empty()),
                    enums::DocumentAttribute::Video(video) =>
                        !is_voice
                            && video.round_message
                            && (video.w, video.h, video.duration) == (240, 240, 7.0),
                    _ => false,
                }));
                if let Some(previous) = &submitted {
                    assert_eq!(previous, body);
                    return accepted();
                }
                submitted = Some(body.to_vec());
                return Reply::Disconnect;
            }
            Reply::Silence
        });
        let _guard = AudioGuard(cranpose_services::current_lifecycle_state());
        cranpose_services::dispatch_lifecycle_state(cranpose_services::LifecycleState::Resumed);
        let target = DraftTarget {
            chat: CHAT,
            topic_id: None,
        };
        if is_voice {
            set_platform_input(Arc::new(FakeMicBackend { amplitude: 0.4 }));
            app.client.dispatch(ClientCommand::StartVoiceRecording);
            app.client.tick();
            app.client.dispatch(ClientCommand::SendVoiceRecording {
                target,
                reply: None,
                delivery: SendDeliveryMode::Silent,
            });
        } else {
            app.client.dispatch(ClientCommand::SendRoundVideo {
                target,
                video: Box::new(RoundVideoUpload {
                    file_name: "round.mp4".into(),
                    mime_type: "video/mp4".into(),
                    duration_secs: 7,
                    width: 240,
                    height: 240,
                    bytes: vec![5; 1024],
                    reply: None,
                    delivery: SendDeliveryMode::Silent,
                }),
            });
        }
        for stage in [DeliveryState::UploadPaused, DeliveryState::Unconfirmed] {
            assert!(
                app.tick_until(|c| matches!(
                    c.snapshot_ref().connection,
                    ConnectionStatus::Error(_)
                ))
            );
            restart(&mut app);
            let row = &app.client.snapshot_ref().active_messages[0];
            assert_eq!(row.delivery, stage);
            let random_id = row.id;
            app.client.dispatch(ClientCommand::RecoverMessage {
                chat: CHAT,
                random_id,
                action: MessageRecovery::Retry,
            });
        }
        assert!(app.tick_until(|c| {
            c.snapshot_ref()
                .active_messages
                .iter()
                .any(|m| m.delivery == DeliveryState::Sent)
        }));
        let attachment = app.client.snapshot_ref().active_messages[0]
            .attachment
            .as_ref();
        if is_voice {
            assert!(matches!(
                attachment,
                Some(MessageAttachment::VoiceNote {
                    ogg_bytes: Some(_),
                    ..
                })
            ));
        } else {
            assert!(matches!(
                attachment,
                Some(MessageAttachment::Video {
                    is_round: true,
                    duration_secs: 7,
                    ..
                })
            ));
        }
    }
}
