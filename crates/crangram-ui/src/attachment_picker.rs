//! One file chooser for all chat panes. Keep the destination and permission
//! from the original tap, including across an unlocked system chooser.
use crangram_client::{AttachmentOptions, ChatId, ClientCommand};
use cranpose::prelude::{
    FileFilter, FilePickerOptions, MutableState, composable, rememberMutableStateOf,
    rememberOpenFileLauncher,
};
use cranpose_coroflow::{Handle, rememberCoroutineScope};
use cranpose_services::OpenFileLauncher;

use crate::{
    data::{AppServices, IncomingFile, PickerAccess, TelegramRepository},
    presentation::{AttachmentKind, AttachmentTarget, MediaEditorViewModel},
};

#[derive(Clone, PartialEq, Eq)]
struct Request {
    access: PickerAccess,
    target: AttachmentTarget,
    options: AttachmentOptions,
}

impl Request {
    fn fallback_name(&self) -> &'static str {
        match self.target {
            AttachmentTarget::RoundVideo(_) => "video.mp4",
            AttachmentTarget::Ringtone => "sound.mp3",
            _ if self.options.kind == AttachmentKind::File => "attachment",
            _ => "photo.jpg",
        }
    }

    fn dispatch(
        self,
        repo: &TelegramRepository,
        editor: Handle<MediaEditorViewModel>,
        result: Result<IncomingFile, &'static str>,
    ) {
        if !self.access.current(repo) {
            return;
        }
        let file = match result {
            Ok(file) => file,
            Err(reason) => {
                repo.dispatch(ClientCommand::IncomingFileError(reason));
                return;
            }
        };
        match self.target {
            AttachmentTarget::MediaEditor(target) => {
                editor
                    .get()
                    .on_open(target, file.name, file.mime, file.bytes);
            }
            AttachmentTarget::ReplaceMessageMedia {
                chat, message_id, ..
            } if !can_replace_media_target(repo, chat, message_id) => {
                repo.dispatch(ClientCommand::IncomingFileError(
                    "This message can no longer be edited.",
                ));
            }
            target => repo.dispatch(target.send(self.options, file.name, file.mime, file.bytes)),
        }
    }
}

#[derive(Clone)]
pub(crate) struct AttachmentPicker {
    services: Handle<AppServices>,
    pending: MutableState<Option<Request>>,
    launcher: OpenFileLauncher,
}

impl AttachmentPicker {
    pub(crate) fn choose(
        &self,
        access: PickerAccess,
        target: AttachmentTarget,
        options: AttachmentOptions,
    ) {
        if self.launcher.is_in_flight() || !access.current(&self.services.get().telegram) {
            return;
        }
        let picker = chooser(&target, options.kind);
        self.pending.set(Some(Request {
            access,
            target,
            options,
        }));
        self.launcher.launch(picker);
    }
}

#[composable]
pub(crate) fn rememberAttachmentPicker(
    services: Handle<AppServices>,
    editor: Handle<MediaEditorViewModel>,
) -> AttachmentPicker {
    // The platform can return after this shell has left the composition.
    let scope = std::rc::Rc::downgrade(&rememberCoroutineScope().get());
    let pending = rememberMutableStateOf(|| None::<Request>);
    let launcher = rememberOpenFileLauncher("crangram.attach-file", move |picked| {
        let Some(scope) = scope.upgrade() else {
            return;
        };
        let Some(request) = pending.update(Option::take) else {
            return;
        };
        let repo = services.get().telegram.clone();
        if !request.access.current(&repo) {
            return;
        }
        let handle = match picked {
            Ok(Some(handle)) => handle,
            Ok(None) => return,
            Err(_) => {
                repo.dispatch(ClientCommand::IncomingFileError(
                    "Could not open this file. Please choose it again.",
                ));
                return;
            }
        };
        scope.launch(async move {
            let result = IncomingFile::picked(handle, request.fallback_name(), || {
                request.access.unlocked(&repo)
            })
            .await;
            request.dispatch(&repo, editor, result);
        });
    });
    AttachmentPicker {
        services,
        pending,
        launcher,
    }
}

fn chooser(target: &AttachmentTarget, kind: AttachmentKind) -> FilePickerOptions {
    use AttachmentTarget::*;
    let picker = FilePickerOptions::default();
    let (title, label, extensions): (_, _, &[&str]) = match target {
        RoundVideo(_) => ("Choose round video note", "Videos", &["mp4", "mov"]),
        Ringtone => (
            "Choose notification sound",
            "Audio",
            &["mp3", "ogg", "m4a", "wav", "opus", "aac"],
        ),
        ContactPhoto { .. } => (
            "Choose contact photo",
            "Images",
            &["jpg", "jpeg", "png", "webp", "bmp"],
        ),
        MediaEditor(_) => (
            "Edit photo or video",
            "Photos & Videos",
            &["jpg", "jpeg", "png", "webp", "bmp", "mp4", "mov"],
        ),
        Disappearing(..) => (
            "Choose disappearing photo",
            "Photos",
            &["jpg", "jpeg", "png", "webp"],
        ),
        ReplaceMessageMedia { .. } if kind == AttachmentKind::File => {
            return picker.with_title("Choose replacement media");
        }
        ReplaceMessageMedia { .. } => (
            "Choose replacement photo or video",
            "Photos & Videos",
            &[
                "jpg", "jpeg", "png", "webp", "gif", "bmp", "mp4", "mov", "webm",
            ],
        ),
        _ if kind == AttachmentKind::File => return picker.with_title("Choose file"),
        Album(_) => (
            "Add photo or video to album",
            "Photos & Videos",
            &["jpg", "jpeg", "png", "webp", "mp4", "mov", "webm"],
        ),
        _ => (
            "Choose photo",
            "Images",
            &["jpg", "jpeg", "png", "webp", "gif", "bmp"],
        ),
    };
    picker
        .with_title(title)
        .with_filter(media_filter(label, extensions))
}

pub(crate) fn media_filter(label: &str, extensions: &[&str]) -> FileFilter {
    // Android filters by MIME. Desktop file panels generally use extensions.
    let mut mime_types = Vec::new();
    for extension in extensions {
        let mime = crate::data::mime_from_file_name(extension);
        if !mime_types.contains(&mime) {
            mime_types.push(mime);
        }
    }
    FileFilter::new(label, extensions).with_mime_types(&mime_types)
}

fn can_replace_media_target(repo: &TelegramRepository, chat: ChatId, message_id: i64) -> bool {
    let can_post = repo
        .dialogs()
        .value()
        .find_dialog(chat)
        .is_none_or(|d| d.can_post);
    let messages = repo.messages().value();
    let active_hit = (repo.active_chat().value() == Some(chat))
        .then(|| messages.active_messages.iter().find(|m| m.id == message_id))
        .flatten();
    let found = active_hit.cloned().or_else(|| {
        let disc = repo.discussion().value()?;
        if disc.group_chat == Some(chat) {
            disc.messages.iter().find(|m| m.id == message_id).cloned()
        } else if disc.root_chat == Some(chat) {
            disc.root_messages
                .iter()
                .find(|m| m.id == message_id)
                .cloned()
        } else {
            None
        }
    });
    can_post && found.is_some_and(|msg| msg.can_replace_media(chat))
}
