//! Per-lookup bot grant. Editing a draft cannot submit it.
use coroflow::{MainScope, MutableStateFlow, StateFlow};
use crangram_client::{BusinessBotGrant, BusinessBotPermission, ClientCommand};

use crate::data::TelegramRepository;

pub(crate) struct BusinessGrantEditor {
    _scope: MainScope,
    telegram: TelegramRepository,
    form: MutableStateFlow<BusinessBotGrant>,
}
impl BusinessGrantEditor {
    pub(crate) fn new(
        scope: MainScope,
        telegram: TelegramRepository,
        bot: i64,
        revision: u64,
    ) -> Self {
        Self {
            _scope: scope,
            telegram,
            form: MutableStateFlow::new(BusinessBotGrant {
                revision,
                bot,
                audience: Default::default(),
                permissions: Default::default(),
            }),
        }
    }
    pub(crate) fn form(&self) -> StateFlow<BusinessBotGrant> {
        self.form.as_state_flow()
    }
    pub(crate) fn edit(&self, change: impl FnOnce(&mut BusinessBotGrant)) {
        let mut value = self.form.value();
        change(&mut value);
        self.form.set(value);
    }
    pub(crate) fn on_permission(&self, permission: BusinessBotPermission) {
        self.edit(|f| {
            if !f.permissions.remove(&permission) {
                f.permissions.insert(permission);
            }
        });
    }
    pub(crate) fn on_confirm(&self, review: BusinessBotGrant) {
        if review == self.form.value() && !review.audience.is_empty() {
            self.telegram
                .dispatch(ClientCommand::ConnectBusinessBot(review));
        }
    }
}
