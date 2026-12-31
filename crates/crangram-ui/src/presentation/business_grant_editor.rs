//! Per-lookup bot grant. Editing a draft cannot submit it.
use coroflow::{MainScope, MutableStateFlow, StateFlow};
use crangram_client::{BusinessBotGrant, BusinessBotPermission, ClientCommand};

use crate::data::TelegramRepository;

pub(crate) struct BusinessGrantEditor {
    _scope: MainScope,
    telegram: TelegramRepository,
    form: MutableStateFlow<BusinessBotGrant>,
    initial: Option<BusinessBotGrant>,
}
impl BusinessGrantEditor {
    pub(crate) fn new(
        scope: MainScope,
        telegram: TelegramRepository,
        bot: i64,
        revision: u64,
        initial: Option<BusinessBotGrant>,
    ) -> Self {
        Self {
            _scope: scope,
            telegram,
            form: MutableStateFlow::new(initial.clone().unwrap_or_else(|| BusinessBotGrant {
                revision,
                bot,
                audience: Default::default(),
                permissions: Default::default(),
            })),
            initial,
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
    pub(crate) fn changed(&self, grant: &BusinessBotGrant) -> bool {
        self.initial.as_ref() != Some(grant) && !grant.audience.is_empty()
    }
    pub(crate) fn on_confirm(&self, review: BusinessBotGrant) {
        if review == self.form.value() && self.changed(&review) {
            self.telegram.dispatch(if self.initial.is_some() {
                ClientCommand::UpdateBusinessBot(review)
            } else {
                ClientCommand::ConnectBusinessBot(review)
            });
        }
    }
}
