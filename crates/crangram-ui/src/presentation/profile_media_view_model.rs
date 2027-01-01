//! Store-scoped ViewModel for account usernames and profile photo/video management (`D06`).

use std::rc::Rc;

use coroflow::{MainScope, StateFlow};
use crangram_client::{ClientCommand, ProfileMediaState, ProfilePhotoVisibility};

use crate::{
    data::{AppServices, TelegramRepository},
    presentation::{AppMessages, AttachmentTarget},
};

pub(crate) struct ProfileMediaViewModel {
    telegram: TelegramRepository,
    messages: Rc<AppMessages>,
    _scope: MainScope,
}

impl ProfileMediaViewModel {
    pub(crate) fn new(scope: MainScope, services: &AppServices, messages: Rc<AppMessages>) -> Self {
        Self {
            telegram: services.telegram.clone(),
            messages,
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

    pub(crate) fn on_pick_profile_photo(&self, visibility: ProfilePhotoVisibility) {
        self.messages.pick(
            AttachmentTarget::ProfilePhoto(visibility),
            Default::default(),
        );
    }

    pub(crate) fn on_pick_profile_video(&self, visibility: ProfilePhotoVisibility) {
        self.messages.pick(
            AttachmentTarget::ProfileVideo(visibility),
            Default::default(),
        );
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
