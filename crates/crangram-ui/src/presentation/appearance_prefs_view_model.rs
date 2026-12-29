// Pure-Rust ViewModel for extended appearance, per-chat wallpapers, text scaling,
// and reduced motion / reduced transparency accessibility controls (X02).

use coroflow::{MainScope, StateFlow};
use crangram_client::{
    AppearanceAccent, AppearancePrefsState, AppearancePrefsUpdate, ChatId, ChatWallpaperAction,
    ChatWallpaperScope, ClientCommand, TelegramWallpaperEntry,
};

use crate::data::TelegramRepository;

pub(crate) struct AppearancePrefsViewModel {
    telegram: TelegramRepository,
    state: StateFlow<AppearancePrefsState>,
    _scope: MainScope,
}

impl AppearancePrefsViewModel {
    pub(crate) fn new(scope: MainScope, telegram: TelegramRepository) -> Self {
        let state = telegram.appearance_prefs();
        Self {
            telegram,
            state,
            _scope: scope,
        }
    }

    pub(crate) fn state(&self) -> StateFlow<AppearancePrefsState> {
        self.state.clone()
    }

    pub(crate) fn on_select_accent(&self, accent: AppearanceAccent) {
        self.telegram.dispatch(ClientCommand::UpdateAppearancePrefs(
            AppearancePrefsUpdate {
                accent_theme: Some(accent),
                ..Default::default()
            },
        ));
    }

    pub(crate) fn on_select_text_scale(&self, percent: u16) {
        self.telegram.dispatch(ClientCommand::UpdateAppearancePrefs(
            AppearancePrefsUpdate {
                text_scale_percent: Some(percent),
                ..Default::default()
            },
        ));
    }

    pub(crate) fn on_toggle_reduce_motion(&self) {
        let next = !self.state.value().reduce_motion;
        self.telegram.dispatch(ClientCommand::UpdateAppearancePrefs(
            AppearancePrefsUpdate {
                reduce_motion: Some(next),
                ..Default::default()
            },
        ));
    }

    pub(crate) fn on_toggle_reduce_transparency(&self) {
        let next = !self.state.value().reduce_transparency;
        self.telegram.dispatch(ClientCommand::UpdateAppearancePrefs(
            AppearancePrefsUpdate {
                reduce_transparency: Some(next),
                ..Default::default()
            },
        ));
    }

    pub(crate) fn on_load_wallpapers(&self) {
        self.telegram.dispatch(ClientCommand::LoadWallpapersCatalog);
    }

    pub(crate) fn on_set_chat_local(
        &self,
        chat: ChatId,
        local_backdrop: Option<String>,
        accent_override: Option<AppearanceAccent>,
    ) {
        self.telegram.dispatch(ClientCommand::SetChatWallpaper {
            chat,
            action: ChatWallpaperAction::SetLocal {
                local_backdrop,
                accent_override,
            },
        });
    }

    pub(crate) fn on_set_chat_telegram_wallpaper(
        &self,
        chat: ChatId,
        wallpaper: TelegramWallpaperEntry,
        scope: ChatWallpaperScope,
    ) {
        self.telegram.dispatch(ClientCommand::SetChatWallpaper {
            chat,
            action: ChatWallpaperAction::SetTelegram { wallpaper, scope },
        });
    }

    pub(crate) fn on_set_chat_theme(&self, chat: ChatId, emoticon: Option<String>) {
        self.telegram
            .dispatch(ClientCommand::SetChatThemeEmoticon { chat, emoticon });
    }

    pub(crate) fn on_revert_chat_wallpaper(&self, chat: ChatId) {
        self.telegram.dispatch(ClientCommand::SetChatWallpaper {
            chat,
            action: ChatWallpaperAction::Revert,
        });
    }
}
