// Cross-platform screen capture privacy, screenshot notifications, and OS unread icon badge
// backed directly by Cranpose's service APIs.

use crangram_client::model::ClientCommand;
use cranpose::prelude::{
    AppBadgeCount, CollectEvents, ProtectScreenCapture, composable, rememberScreenshotEvents,
};
use cranpose_coroflow::{Handle, StateFlowCollect};
use cranpose_services::{
    ScreenCaptureEvent, ScreenCaptureKind, ScreenCaptureState, rememberScreenCaptureEvents,
};

use crate::data::AppServices;

// Keeps platform screen-capture protection (`FLAG_SECURE` / `set_content_protected`),
// OS screenshot notifications (`messages.sendEncryptedService` for secret chats),
// and the OS application icon unread badge synchronized with active Telegram state.
#[composable]
pub(crate) fn AppPrivacyAndBadgeEffects(services: Handle<AppServices>) {
    let active_chat = services
        .get()
        .telegram
        .active_chat()
        .collectAsStateWithLifecycle()
        .get();
    let dialogs_slice = services
        .get()
        .telegram
        .dialogs()
        .collectAsStateWithLifecycle()
        .get();
    let messages_slice = services
        .get()
        .telegram
        .messages()
        .collectAsStateWithLifecycle()
        .get();

    let active_protected = active_chat.is_some_and(|chat| {
        chat.is_secret()
            || messages_slice
                .active_messages
                .iter()
                .any(|msg| msg.protected)
    });
    ProtectScreenCapture(active_protected);

    let total_unread: u32 = dialogs_slice
        .dialogs
        .iter()
        .filter(|dialog| !dialog.muted && dialog.folder_id != 1)
        .fold(0u32, |acc, dialog| {
            let count = if dialog.unread_count > 0 {
                dialog.unread_count
            } else if dialog.unread_mark {
                1
            } else {
                0
            };
            acc.saturating_add(count)
        });
    AppBadgeCount(total_unread);

    // A permission denial or a system stop may never emit a final frame.
    CollectEvents(rememberScreenCaptureEvents(), (), move |event| {
        let reason = match event {
            ScreenCaptureEvent::StateChanged(ScreenCaptureState::Idle) => None,
            ScreenCaptureEvent::Failed {
                kind: ScreenCaptureKind::Stream,
                reason,
            } => Some(reason),
            _ => return,
        };
        services
            .get()
            .telegram
            .dispatch(ClientCommand::ScreenCaptureEnded { reason });
    });

    CollectEvents(rememberScreenshotEvents(), (), move |_| {
        if let Some(chat) = services.get().telegram.active_chat().value() {
            services
                .get()
                .telegram
                .dispatch(ClientCommand::ReportScreenshot { chat });
        }
    });
}
