//! The OS delivers notifications and Telegram URLs through a single Cranpose inbox.

use std::sync::Arc;

use cranpose::{
    prelude::{
        CollectEvents, Column, ColumnSpec, LinearArrangement, Modifier, Text, TextWithOptions,
        composable, key,
    },
    text::FontWeight,
};
use cranpose_coroflow::{Handle, StateFlowCollect, ViewModelStoreOwner, viewModel};
use cranpose_services::rememberOpenedLinks;

use crate::{
    data::AppServices,
    list_actions::ActionDialog,
    presentation::{AppMessages, CallViewModel, IncomingLinkViewModel},
    theme::{CrangramPalette, text_style},
    widgets::{Callback, PillButton, PillButtonEnabled, glass_modal_modifier, single_line_options},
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
            let ready = vm
                .get()
                .connection()
                .collectAsStateWithLifecycle()
                .read(|s| s.can_submit_message());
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
                    .padding(16.0),
                    ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(12.0)),
                    move || {
                        Text(
                            link.target.title,
                            Modifier::empty(),
                            text_style(17.0, FontWeight::SEMI_BOLD, palette.text_primary),
                        );
                        TextWithOptions(
                            link.target.detail.clone(),
                            Modifier::empty(),
                            text_style(14.0, FontWeight::MEDIUM, palette.text_primary),
                            single_line_options(),
                        );
                        TextWithOptions(
                            format!("Account · {name}"),
                            Modifier::empty(),
                            text_style(13.0, FontWeight::MEDIUM, palette.text_secondary),
                            single_line_options(),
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
                                if vm.get().on_confirm(&shown, &messages.get()) {
                                    on_navigate();
                                }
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
