//! The OS delivers notifications and Telegram URLs through a single Cranpose inbox.

use std::sync::Arc;

use cranpose::{
    prelude::{
        CollectEvents, Column, ColumnSpec, LinearArrangement, Modifier, ScrollState, Text,
        composable, key, remember,
    },
    text::FontWeight,
};
use cranpose_coroflow::{Handle, StateFlowCollect, ViewModelStoreOwner, viewModel};
use cranpose_services::{rememberNotificationResponses, rememberOpenedLinks};

use crate::{
    data::AppServices,
    list_actions::ActionDialog,
    presentation::{AppMessages, CallViewModel, IncomingLinkViewModel},
    theme::{CrangramPalette, text_style},
    widgets::{Callback, PillButton, PillButtonEnabled, glass_modal_modifier},
};

#[composable]
pub(crate) fn IncomingLinkSlot(
    services: Handle<AppServices>,
    messages: Handle<AppMessages>,
    calls: Handle<CallViewModel>,
    palette: CrangramPalette,
    on_navigate: impl Fn() + Copy + 'static,
) {
    // Cranpose retains launch events until an unlocked account can collect them.
    let profile = services
        .get()
        .telegram
        .profile()
        .collectAsStateWithLifecycle();
    let Some((user_id, environment)) =
        profile.read(|p| p.as_ref().map(|p| (p.user_id, p.environment.clone())))
    else {
        return;
    };
    key((user_id, &environment), || {
        ViewModelStoreOwner(|| {
            let vm = viewModel((), |_| {
                IncomingLinkViewModel::new(services.get().telegram.clone(), user_id, &environment)
            });
            // Cranpose retains native responses during a cold launch. A URL never triggers a reply.
            let connection = vm.get().connection().collectAsStateWithLifecycle();
            // A different account may need to connect. The client queues actions
            // until that account has an authenticated link and a writable dialog.
            CollectEvents(rememberNotificationResponses(), (), move |response| {
                if let Some((link, action)) =
                    crangram_client::NotificationQuickAction::from_system(response)
                {
                    vm.get().on_notification_action(link, action);
                }
            });
            CollectEvents(rememberOpenedLinks(), (), move |input| {
                if AppMessages::open_notification(&services.get().telegram, &calls.get(), &input) {
                    vm.get().on_cancel();
                    on_navigate();
                } else {
                    vm.get().on_link(input);
                }
            });
            let Some(link) = vm.get().pending().collectAsStateWithLifecycle().get() else {
                return;
            };
            let (name, blocked) = if let Some(owner) = link.switch_owner() {
                let services = services.get();
                let repo = &services.telegram;
                let account = repo
                    .accounts()
                    .collectAsStateWithLifecycle()
                    .read(|accounts| {
                        accounts.find(owner).map(|entry| {
                            let name = entry
                                .username
                                .as_ref()
                                .filter(|name| !name.is_empty())
                                .map_or_else(
                                    || entry.display_name.clone(),
                                    |name| format!("@{name}"),
                                );
                            format!("{name} · {}", owner.environment_label())
                        })
                    });
                let protected = repo.app_lock().is_some_and(|lock| {
                    lock.state()
                        .collectAsStateWithLifecycle()
                        .get()
                        .hides_alerts()
                });
                let Some(name) = account.filter(|_| !protected) else {
                    cranpose::LaunchedEffect(owner, async move |_| vm.get().on_cancel_shown(&link));
                    return;
                };
                let call = repo
                    .call()
                    .collectAsStateWithLifecycle()
                    .read(Option::is_some);
                let room = repo
                    .group_call()
                    .collectAsStateWithLifecycle()
                    .read(|group| {
                        group.busy || group.room.as_ref().is_some_and(|room| room.joined)
                    });
                let recording = repo
                    .recording()
                    .collectAsStateWithLifecycle()
                    .read(|state| state.voice_recorder.is_active());
                let blocked = if call || room {
                    Some("Finish the call first")
                } else if recording {
                    Some("Finish recording first")
                } else {
                    None
                };
                (name, blocked)
            } else {
                let name = profile.read(|p| {
                    p.as_ref()
                        .map(|p| {
                            p.username.as_ref().map_or_else(
                                || {
                                    format!("{} {}", p.first_name, p.last_name)
                                        .trim()
                                        .to_owned()
                                },
                                |name| format!("@{name}"),
                            )
                        })
                        .unwrap_or_default()
                });
                let blocked = (link.requires_connection
                    && !connection.read(|s| s.can_submit_message()))
                .then_some("Connecting…");
                (name, blocked)
            };
            let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);
            let dismissed = Arc::clone(&link);
            ActionDialog(
                Callback::new(move || vm.get().on_cancel_shown(&dismissed)),
                move |place| {
                    let link = Arc::clone(&link);
                    let name = name.clone();
                    Column(
                        glass_modal_modifier(
                            place
                                .padding(16.0)
                                .width_in(0.0, 340.0)
                                .test_tag("opened-link-dialog"),
                            22.0,
                            palette,
                        )
                        .vertical_scroll(scroll, false)
                        .padding(16.0),
                        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(12.0)),
                        move || {
                            Text(
                                link.title,
                                Modifier::empty(),
                                text_style(17.0, FontWeight::SEMI_BOLD, palette.text_primary),
                            );
                            Text(
                                link.detail.clone(),
                                Modifier::empty().test_tag("opened-link-detail"),
                                text_style(14.0, FontWeight::MEDIUM, palette.text_primary),
                            );
                            Text(
                                format!("Account · {name}"),
                                Modifier::empty().test_tag("opened-link-account"),
                                text_style(13.0, FontWeight::MEDIUM, palette.text_secondary),
                            );
                            let shown = Arc::clone(&link);
                            PillButtonEnabled(
                                blocked.unwrap_or(link.confirm).into(),
                                palette.accent,
                                palette.text_on_accent,
                                blocked.is_none(),
                                Modifier::empty()
                                    .fill_max_width()
                                    .test_tag("opened-link-confirm"),
                                move || {
                                    vm.get().on_confirm(&shown, &messages.get(), on_navigate);
                                },
                            );
                            let cancel = Arc::clone(&link);
                            PillButton(
                                "Cancel".into(),
                                palette.surface,
                                palette.text_secondary,
                                Modifier::empty()
                                    .fill_max_width()
                                    .test_tag("opened-link-cancel"),
                                move || vm.get().on_cancel_shown(&cancel),
                            );
                        },
                    );
                },
            );
        });
    });
}
