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
            if connection
                .read(|state| matches!(state, crangram_client::ConnectionStatus::Connected))
            {
                CollectEvents(rememberNotificationResponses(), (), move |response| {
                    if let Some((link, action)) =
                        crangram_client::NotificationQuickAction::from_system(response)
                    {
                        vm.get().on_notification_action(link, action);
                    }
                });
            }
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
            let ready =
                !link.target.requires_connection || connection.read(|s| s.can_submit_message());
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
            let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);
            ActionDialog(Callback::new(move || vm.get().on_cancel()), move |place| {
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
                            link.target.title,
                            Modifier::empty(),
                            text_style(17.0, FontWeight::SEMI_BOLD, palette.text_primary),
                        );
                        Text(
                            link.target.detail.clone(),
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
                            if ready { "Continue" } else { "Connecting…" }.into(),
                            palette.accent,
                            palette.text_on_accent,
                            ready,
                            Modifier::empty()
                                .fill_max_width()
                                .test_tag("opened-link-confirm"),
                            move || {
                                vm.get().on_confirm(&shown, &messages.get(), on_navigate);
                            },
                        );
                        PillButton(
                            "Cancel".into(),
                            palette.surface,
                            palette.text_secondary,
                            Modifier::empty()
                                .fill_max_width()
                                .test_tag("opened-link-cancel"),
                            move || vm.get().on_cancel(),
                        );
                    },
                );
            });
        });
    });
}
