// Root one-shot event bus coordinating overlays, chat dismissal, and search focus across ViewModels.

use coroflow::{MutableSharedFlow, SharedFlow};
pub(crate) use crangram_client::AttachmentKind;
use crangram_client::{
    AttachmentOptions, ChatId, ClientCommand, ContactPhotoAction, DiscussionAction,
    DiscussionTarget, NotificationLink, ProfilePhotoVisibility, client::DraftTarget,
};

use super::CallViewModel;
use crate::data::{PickerAccess, TelegramRepository};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum NewChatStart {
    Contacts,
    Secret,
    Invite(String),
}

const EVENT_BUFFER: usize = 16;

/// Only the client needs the original file reference and access hash.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct GifPreview {
    pub(crate) doc_id: i64,
    pub(crate) dimensions: Option<(u32, u32)>,
    pub(crate) thumb: Option<crangram_client::SharedBytes>,
}

impl From<&crangram_client::SavedGifItem> for GifPreview {
    fn from(gif: &crangram_client::SavedGifItem) -> Self {
        Self {
            doc_id: gif.doc_id,
            dimensions: (gif.width > 0 && gif.height > 0).then_some((gif.width, gif.height)),
            thumb: gif.thumb_bytes.clone(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct EditorTarget {
    pub(crate) draft: DraftTarget,
    pub(crate) reply: Option<crangram_client::DraftReply>,
    pub(crate) delivery: crangram_client::SendDeliveryMode,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum RoundVideoTarget {
    Chat(DraftTarget),
    Quoted(DraftTarget, crangram_client::SelectedQuote),
    Discussion(DiscussionTarget),
}

impl RoundVideoTarget {
    pub(crate) fn command(self, upload: crangram_client::RoundVideoUpload) -> ClientCommand {
        let video = Box::new(upload);
        match self {
            Self::Chat(target) => ClientCommand::SendRoundVideo { target, video },
            Self::Quoted(target, selection) => ClientCommand::SendQuotedRoundVideo {
                target,
                selection,
                video,
            },
            Self::Discussion(target) => {
                ClientCommand::Discussion(target, DiscussionAction::SendRoundVideo(video))
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum AttachmentTarget {
    Chat(DraftTarget),
    Quoted(DraftTarget, crangram_client::SelectedQuote),
    Disappearing(ChatId, crangram_client::EphemeralMediaMode),
    ProfilePhoto(ProfilePhotoVisibility),
    ProfileVideo(ProfilePhotoVisibility),
    Discussion(DiscussionTarget),
    ContactPhoto {
        user_id: i64,
        action: ContactPhotoAction,
    },
    Ringtone,
    Album(ChatId),
    MediaEditor(EditorTarget),
    RoundVideo(RoundVideoTarget),
    ReplaceMessageMedia {
        chat: ChatId,
        message_id: i64,
        caption: Option<String>,
    },
}

impl AttachmentTarget {
    pub(crate) fn send(
        self,
        options: AttachmentOptions,
        file_name: String,
        mime_type: String,
        bytes: Vec<u8>,
    ) -> ClientCommand {
        let caption = String::new();
        match self {
            Self::ProfilePhoto(visibility) | Self::ProfileVideo(visibility) => {
                ClientCommand::UploadProfileMedia {
                    file_name,
                    mime_type,
                    bytes,
                    visibility,
                    video_start_ts: matches!(self, Self::ProfileVideo(_)).then_some(0.0),
                }
            }
            Self::ContactPhoto { user_id, action } => ClientCommand::SetContactProfilePhoto {
                user_id,
                action,
                file_name: Some(file_name),
                bytes: Some(bytes),
            },
            Self::Disappearing(chat, mode) => {
                ClientCommand::SendEphemeralMedia(crangram_client::EphemeralMediaSend {
                    chat,
                    mode,
                    reply: options.reply,
                    file_name,
                    mime_type,
                    bytes,
                    caption,
                    video_shape: crangram_client::EphemeralVideoShape::Standard,
                })
            }
            Self::Quoted(target, selection) => ClientCommand::SendQuotedAttachment {
                target,
                selection,
                kind: options.kind,
                delivery: options.delivery,
                file_name,
                mime_type,
                bytes,
            },
            Self::Chat(target) => ClientCommand::SendAttachment {
                target,
                options,
                file_name,
                mime_type,
                bytes,
                caption,
            },
            Self::Discussion(target) => ClientCommand::Discussion(
                target,
                DiscussionAction::SendAttachment {
                    options,
                    file_name,
                    mime_type,
                    bytes,
                    caption,
                },
            ),
            Self::Ringtone => ClientCommand::UploadRingtone {
                file_name,
                mime_type,
                bytes,
            },
            Self::Album(chat) if options.kind == AttachmentKind::File => {
                ClientCommand::AddAlbumFile {
                    chat,
                    file_name,
                    mime_type,
                    bytes,
                    caption,
                }
            }
            Self::Album(chat) => ClientCommand::AddAlbumItem {
                chat,
                file_name,
                mime_type,
                bytes,
                caption,
                spoiler: crangram_client::AlbumSpoilerMode::Visible,
            },
            Self::MediaEditor(target) => ClientCommand::SendEditedMedia {
                target: target.draft,
                request: Box::new(crangram_client::EditedMediaRequest {
                    effect_id: None,
                    file_name,
                    mime_type,
                    bytes,
                    decoded_rgba: None,
                    caption,
                    spec: crangram_client::MediaEditSpec::default(),
                    reply: target.reply,
                    delivery: target.delivery,
                }),
            },
            Self::RoundVideo(target) => target.command(crangram_client::RoundVideoUpload {
                file_name,
                mime_type,
                bytes,
                duration_secs: 0,
                width: 384,
                height: 384,
                reply: options.reply,
                delivery: options.delivery,
            }),
            Self::ReplaceMessageMedia {
                chat,
                message_id,
                caption,
            } => ClientCommand::ReplaceMessageMedia(Box::new(
                crangram_client::ReplaceMessageMediaDraft {
                    chat,
                    message_id,
                    caption,
                    kind: options.kind,
                    file_name,
                    mime_type,
                    bytes,
                },
            )),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum AppEvent {
    OpenAudioQueue,
    PickAttachment {
        access: PickerAccess,
        target: AttachmentTarget,
        options: AttachmentOptions,
    },
    EditGif {
        access: PickerAccess,
        target: EditorTarget,
        gif: GifPreview,
    },
    OpenSettings(crangram_client::SettingsLink),
    OpenNewChat(NewChatStart),
    OpenSecretSheet,
    CloseActiveChat,
    FocusSearch,
    SearchInChat(ChatId),
    SearchQuery(String),
    PopoutChat {
        chat: ChatId,
        topic_id: Option<i32>,
        title: String,
    },
    OpenExternalLink {
        url: String,
        title: Option<String>,
        source: crangram_client::BrowserTabSource,
    },
    OpenInAppBrowserTab {
        url: String,
        title: Option<String>,
        source: crangram_client::BrowserTabSource,
    },
    DismissBrowserOverlay,
    ApplyAiComposedText(String),
    ToggleShortcutHints,
}

pub(crate) struct AppMessages {
    telegram: TelegramRepository,
    events: MutableSharedFlow<AppEvent>,
}

impl AppMessages {
    pub(crate) fn new(telegram: TelegramRepository) -> Self {
        Self {
            telegram,
            events: MutableSharedFlow::new(0, EVENT_BUFFER),
        }
    }

    pub(crate) fn pick(&self, target: AttachmentTarget, options: AttachmentOptions) {
        if let Some(access) = PickerAccess::capture(&self.telegram) {
            self.send(AppEvent::PickAttachment {
                access,
                target,
                options,
            });
        }
    }

    pub(crate) fn edit_gif(&self, target: EditorTarget, gif: GifPreview) {
        if let Some(access) = PickerAccess::capture(&self.telegram) {
            self.send(AppEvent::EditGif {
                access,
                target,
                gif,
            });
        }
    }

    pub(crate) fn events(&self) -> SharedFlow<AppEvent> {
        self.events.as_shared_flow()
    }

    pub(crate) fn sponsor_link(
        &self,
        telegram: &TelegramRepository,
        card: &crangram_client::SponsoredCard,
        url: &str,
        target: crangram_client::SponsoredTarget,
    ) {
        let internal = crangram_client::parse_telegram_link(url).is_some();
        if !internal && crangram_client::validate_browser_url(url).is_none() {
            return;
        }
        telegram.dispatch(ClientCommand::Sponsored(
            card.key.clone(),
            crangram_client::SponsoredAction::Open(target),
        ));
        if internal {
            self.open_link(telegram, url.to_owned());
        } else {
            self.send(AppEvent::OpenExternalLink {
                url: url.to_owned(),
                title: None,
                source: crangram_client::BrowserTabSource::Chat {
                    chat: card.key.chat,
                    chat_title: card.title.clone(),
                },
            });
        }
    }

    pub(crate) fn open_link(&self, telegram: &TelegramRepository, input: String) {
        use crangram_client::{ClientCommand, TelegramDeepLink, parse_telegram_link};
        match parse_telegram_link(&input) {
            Some(TelegramDeepLink::Settings(page)) => self.open_settings(telegram, page),
            Some(TelegramDeepLink::Invite { .. }) => {
                self.send(AppEvent::OpenNewChat(NewChatStart::Invite(input)));
            }
            Some(_) => telegram.dispatch(ClientCommand::OpenTelegramLink(input)),
            None => {}
        }
    }

    pub(crate) fn open_settings(
        &self,
        telegram: &TelegramRepository,
        page: crangram_client::SettingsLink,
    ) {
        if page == crangram_client::SettingsLink::SavedMessages {
            if let Some(profile) = telegram.profile().value() {
                telegram.dispatch(ClientCommand::OpenChat(Some(ChatId::User(profile.user_id))));
            }
        } else {
            self.send(AppEvent::OpenSettings(page));
        }
    }

    pub(crate) fn open_notification(
        telegram: &TelegramRepository,
        calls: &CallViewModel,
        input: &str,
    ) -> bool {
        let accounts = telegram.accounts().value();
        let profile = telegram.profile().value();
        let link = NotificationLink::for_accounts(input, &accounts.accounts).or_else(|| {
            profile
                .as_ref()
                .and_then(|active| NotificationLink::for_profile(input, active))
        });
        let Some(link) = link else {
            return false;
        };
        let is_active_account = profile.as_ref().is_some_and(|active| {
            link.account_key().user_id == active.user_id
                && link.account_key().environment_label() == active.environment
        });
        if let Some(id) = link.call_id() {
            return is_active_account && calls.on_notification(id);
        }
        if calls.call().value().is_some() {
            calls.on_set_minimized(true);
        }
        telegram.dispatch(ClientCommand::OpenNotification(link));
        true
    }

    pub(crate) fn send(&self, event: AppEvent) {
        let _ = self.events.try_emit(event);
    }
}
