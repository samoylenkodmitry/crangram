//! The live-location controls stay available when the original chat closes.

use coroflow::{MainScope, StateFlow};
use crangram_client::{
    AccountKey, AccountsState, ClientCommand, LiveLocationAction,
    client::{DeviceLocations, DeviceShare},
};

use crate::data::{DialogsSlice, TelegramRepository};

pub(crate) struct LiveLocationsViewModel {
    telegram: TelegramRepository,
}

impl LiveLocationsViewModel {
    pub(crate) fn new(_scope: MainScope, telegram: TelegramRepository) -> Self {
        Self { telegram }
    }

    pub(crate) fn accounts(&self) -> StateFlow<AccountsState> {
        self.telegram.accounts()
    }

    pub(crate) fn locations(&self) -> StateFlow<DeviceLocations> {
        self.telegram.device_locations()
    }

    pub(crate) fn dialogs(&self) -> StateFlow<DialogsSlice> {
        self.telegram.dialogs()
    }

    pub(crate) fn on_stop(&self, owner: AccountKey, shares: &[DeviceShare]) {
        if self.accounts().value().active_account != Some(owner) {
            return;
        }
        let current = self.locations().value();
        for share in shares {
            if current.state(owner, share.chat, share.message_id) == Some(share.state) {
                self.telegram.dispatch(ClientCommand::UpdateLiveLocation {
                    account: owner,
                    chat: share.chat,
                    message_id: share.message_id,
                    action: LiveLocationAction::Stop,
                });
            }
        }
    }
}
