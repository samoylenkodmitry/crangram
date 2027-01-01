//! What lies under the chat list: the user and the pages of the app.

use cranpose::{prelude::*, text::FontWeight};
use cranpose_coroflow::{Handle, StateFlowCollect, viewModel};

use crate::{
    bubble_avatar::BubbleAvatar,
    data::AppServices,
    icons::IconKind,
    line_icons::LineIcon,
    presentation::{AppMessages, MainMenuViewModel},
    row_group::{ActionRow, GroupRow, RowKind},
    side_drawer::Drawer,
    theme::{CrangramPalette, text_style},
    widgets::{AvatarSpec, Callback, single_line_options},
};

const PHOTO: f32 = 72.0;
const EDGE: f32 = 18.0;

/// Shows the user and the pages of the app. `on_calls` opens the list of calls.
#[composable]
pub(crate) fn MainMenu(
    services: Handle<AppServices>,
    messages: Handle<AppMessages>,
    drawer: Drawer,
    on_calls: Callback,
    palette: CrangramPalette,
) {
    let vm = viewModel("main-menu", move |scope| {
        MainMenuViewModel::new(scope, services.get().telegram.clone(), messages.get())
    });
    let insets = window_insets().safe_area;
    let scroll = remember(|| ScrollState::new(0.0)).with(|scroll| *scroll);
    Column(
        Modifier::empty()
            .fill_max_size()
            .vertical_scroll(scroll, false)
            .padding_each(insets.left, insets.top + 10.0, 0.0, insets.bottom + 16.0),
        ColumnSpec::new(),
        move || {
            Me(vm, palette);
            let leave = drawer.clone();
            let row = move |icon, name, tag, act: fn(&MainMenuViewModel)| {
                let drawer = leave.clone();
                ActionRow(
                    GroupRow::new(icon, name, tag).kind(RowKind::Acts),
                    palette,
                    move || {
                        drawer.close();
                        act(&vm.get());
                    },
                );
            };
            row(
                IconKind::Line(LineIcon::Bookmark),
                "Saved Messages",
                "menu-saved-messages",
                MainMenuViewModel::on_open_saved_messages,
            );
            row(
                IconKind::Play,
                "Music queue",
                "menu-audio-queue",
                MainMenuViewModel::on_open_audio_queue,
            );
            row(
                IconKind::Line(LineIcon::People),
                "Contacts",
                "menu-contacts",
                MainMenuViewModel::on_open_contacts,
            );
            let (calls, leave) = (on_calls.clone(), drawer.clone());
            ActionRow(
                GroupRow::new(IconKind::Phone, "Calls", "menu-calls").kind(RowKind::Acts),
                palette,
                move || {
                    leave.close();
                    calls.call();
                },
            );
            row(
                IconKind::Lock,
                "New Secret Chat",
                "menu-secret-chat",
                MainMenuViewModel::on_open_secret_chat,
            );
            row(
                IconKind::Archive,
                "Archive",
                "menu-archive",
                MainMenuViewModel::on_open_archive,
            );
            row(
                IconKind::Gear,
                "Settings",
                "open-settings-btn",
                MainMenuViewModel::on_open_settings,
            );
        },
    );
}

#[composable]
fn Me(vm: Handle<MainMenuViewModel>, palette: CrangramPalette) {
    let Some(profile) = vm.get().profile().collectAsStateWithLifecycle().get() else {
        return;
    };
    let name = format!("{} {}", profile.first_name, profile.last_name)
        .trim()
        .to_string();
    let detail = profile
        .phone
        .clone()
        .or_else(|| profile.username.as_deref().map(|known| format!("@{known}")))
        .unwrap_or_default();
    Column(
        Modifier::empty()
            .fill_max_width()
            .padding_each(EDGE, 0.0, EDGE, 16.0),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(4.0)),
        move || {
            BubbleAvatar(
                name.clone(),
                AvatarSpec {
                    color_index: (profile.user_id.unsigned_abs() % 8) as u8,
                    size: PHOTO,
                    online: false,
                    is_secret: false,
                    ring_color: palette.surface,
                    cache_key: Some(format!("avatar-self-{}", profile.user_id)),
                    image_bytes: profile.avatar_bytes.clone(),
                },
                palette,
            );
            Spacer(Modifier::empty().height(6.0));
            TextWithOptions(
                name.clone(),
                Modifier::empty(),
                text_style(22.0, FontWeight::BOLD, palette.text_primary),
                single_line_options(),
            );
            if !detail.is_empty() {
                TextWithOptions(
                    detail.clone(),
                    Modifier::empty(),
                    text_style(15.0, FontWeight::NORMAL, palette.text_secondary),
                    single_line_options(),
                );
            }
        },
    );
}
