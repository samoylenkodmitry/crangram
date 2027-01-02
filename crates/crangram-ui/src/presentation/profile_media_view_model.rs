//! Store-scoped ViewModel for account usernames and profile photo/video management (`D06`).

use std::{sync::Arc, time::Duration};

use coroflow::{MainScope, MutableStateFlow, StateFlow};
use crangram_client::{ClientCommand, ProfileMediaState, ProfilePhotoVisibility, SharedBytes};

use crate::data::{AppServices, PickerAccess, TelegramRepository};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ProfileSource {
    Photo,
    Video,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ProfilePick {
    pub(crate) source: ProfileSource,
    pub(crate) visibility: ProfilePhotoVisibility,
    access: PickerAccess,
}

#[derive(PartialEq, Eq)]
pub(crate) struct ProfilePreview {
    pub(crate) pick: ProfilePick,
    pub(crate) name: String,
    pub(crate) bytes: SharedBytes,
    pub(crate) mime: &'static str,
    pub(crate) frames: Vec<Duration>,
}

impl ProfilePreview {
    pub(crate) fn prepare(
        pick: ProfilePick,
        name: String,
        bytes: Vec<u8>,
    ) -> Result<Self, &'static str> {
        let (mime, frames) = if pick.source == ProfileSource::Video {
            let frames = crangram_client::profile_video_frames(&bytes)
                .ok_or("Could not read video frames. Choose an MP4 or MOV video.")?;
            let mime = if bytes.get(8..12) == Some(b"qt  ") {
                "video/quicktime"
            } else {
                "video/mp4"
            };
            (mime, frames)
        } else {
            let mime = if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
                "image/jpeg"
            } else if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
                "image/png"
            } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
                "image/webp"
            } else {
                return Err("Choose a JPEG, PNG or WebP photo.");
            };
            (mime, Vec::new())
        };
        Ok(Self {
            pick,
            name,
            mime,
            bytes: SharedBytes::from(bytes),
            frames,
        })
    }
}

pub(crate) struct ProfileMediaViewModel {
    telegram: TelegramRepository,
    preview: MutableStateFlow<Option<Arc<ProfilePreview>>>,
    _scope: MainScope,
}

impl ProfileMediaViewModel {
    pub(crate) fn new(scope: MainScope, services: &AppServices) -> Self {
        Self {
            telegram: services.telegram.clone(),
            preview: MutableStateFlow::new(None),
            _scope: scope,
        }
    }

    pub(crate) fn state(&self) -> StateFlow<ProfileMediaState> {
        self.telegram.profile_media()
    }

    pub(crate) fn on_check_username(&self, username: String) {
        self.telegram
            .dispatch(ClientCommand::CheckAccountUsername(username));
    }

    pub(crate) fn on_update_username(&self, username: String) {
        self.telegram
            .dispatch(ClientCommand::UpdateAccountUsername(username));
    }

    pub(crate) fn on_activate_public_username(&self, username: String) {
        self.telegram.dispatch(ClientCommand::TogglePublicUsername {
            username,
            active: true,
        });
    }

    pub(crate) fn on_deactivate_public_username(&self, username: String) {
        self.telegram.dispatch(ClientCommand::TogglePublicUsername {
            username,
            active: false,
        });
    }

    pub(crate) fn on_reorder_usernames(&self, order: Vec<String>) {
        self.telegram
            .dispatch(ClientCommand::ReorderPublicUsernames(order));
    }

    pub(crate) fn on_refresh_photos(&self) {
        self.telegram
            .dispatch(ClientCommand::LoadProfilePhotos { load_more: false });
    }

    pub(crate) fn on_load_more_photos(&self) {
        self.telegram
            .dispatch(ClientCommand::LoadProfilePhotos { load_more: true });
    }

    pub(crate) fn pick(
        &self,
        source: ProfileSource,
        visibility: ProfilePhotoVisibility,
    ) -> Option<ProfilePick> {
        let access = PickerAccess::capture(&self.telegram)?;
        Some(ProfilePick {
            source,
            visibility,
            access,
        })
    }

    pub(crate) fn accepts(&self, pick: &ProfilePick) -> bool {
        pick.access.current(&self.telegram)
    }

    pub(crate) fn preview(&self) -> StateFlow<Option<Arc<ProfilePreview>>> {
        self.preview.as_state_flow()
    }

    pub(crate) fn on_preview(&self, preview: ProfilePreview) {
        if self.accepts(&preview.pick) {
            self.preview.set(Some(Arc::new(preview)));
        }
    }

    pub(crate) fn on_dismiss(&self) {
        self.preview.set(None);
    }

    pub(crate) fn on_publish(&self, shown: &Arc<ProfilePreview>, frame: usize) {
        if !self
            .preview
            .value()
            .is_some_and(|current| Arc::ptr_eq(&current, shown))
            || !self.accepts(&shown.pick)
            || self.state().value().photo_busy
        {
            return;
        }
        let video_start_ts = if shown.pick.source == ProfileSource::Video {
            let Some(time) = shown.frames.get(frame) else {
                return;
            };
            Some(time.as_secs_f64())
        } else {
            None
        };
        self.on_dismiss();
        self.telegram.dispatch(ClientCommand::UploadProfileMedia {
            file_name: shown.name.clone(),
            mime_type: shown.mime.into(),
            bytes: shown.bytes.as_slice().to_vec(),
            visibility: shown.pick.visibility,
            video_start_ts,
        });
    }

    pub(crate) fn on_set_active_photo(&self, photo_id: i64, visibility: ProfilePhotoVisibility) {
        self.telegram
            .dispatch(ClientCommand::SetActiveProfilePhoto {
                photo_id,
                visibility,
            });
    }

    pub(crate) fn on_delete_photo(&self, photo_id: i64) {
        self.telegram
            .dispatch(ClientCommand::DeleteProfilePhotos(vec![photo_id]));
    }
}
