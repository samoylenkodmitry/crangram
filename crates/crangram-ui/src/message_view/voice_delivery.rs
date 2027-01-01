//! Delivery choices for the paused microphone draft.
use crangram_client::{EphemeralMediaMode, ScheduleDate, ScheduledSend, SendDeliveryMode};
use cranpose::{
    prelude::{Modifier, composable, rememberMutableStateOf},
    widgets::{FlowRow, FlowSpec},
};
use cranpose_coroflow::{Handle, StateFlowCollect};

use crate::{
    presentation::ChatViewModel, schedule_picker::SchedulePicker, theme::CrangramPalette,
    widgets::PillButton,
};

pub(super) fn send_label(mode: SendDeliveryMode, expiry: EphemeralMediaMode) -> &'static str {
    match mode {
        SendDeliveryMode::Normal if expiry.is_ephemeral() => "Send one-time voice note",
        SendDeliveryMode::Normal => "Send voice note",
        SendDeliveryMode::Silent => "Send voice note silently",
        SendDeliveryMode::WhenOnline => "Send voice note when online",
        SendDeliveryMode::Scheduled(_) => "Schedule voice note",
        SendDeliveryMode::Recurring { .. } => "Schedule repeating voice note",
    }
}

#[composable]
pub(super) fn VoiceDelivery(
    mode: SendDeliveryMode,
    reminder: bool,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    let pending = vm
        .get()
        .scheduled_send()
        .collectAsStateWithLifecycle()
        .get()
        == ScheduledSend::Pending;
    let can_schedule = vm.get().can_schedule_voice() && !pending;
    let when_online = vm
        .get()
        .can_send_when_online()
        .collectAsStateWithLifecycle()
        .get();
    let online = can_schedule && !reminder && when_online;
    let open = rememberMutableStateOf(|| false);
    let at = match mode.schedule_date() {
        Some(ScheduleDate::At(at)) => Some(at),
        _ => None,
    };
    if can_schedule && open.get() {
        SchedulePicker(
            at,
            palette,
            move || open.set(false),
            move |time| {
                vm.get().on_delivery_time(time);
                open.set(false);
            },
        );
    }
    FlowRow(
        Modifier::empty().fill_max_width(),
        FlowSpec::new()
            .main_axis_spacing(6.0)
            .cross_axis_spacing(6.0),
        move || {
            if can_schedule {
                let label = if at.is_some() {
                    "Change time"
                } else if reminder {
                    "Set reminder"
                } else {
                    "Schedule"
                };
                PillButton(
                    label.into(),
                    palette.accent_soft,
                    palette.accent_text,
                    Modifier::empty().test_tag("voice-record-schedule-btn"),
                    move || open.set(true),
                );
            }
            if online && mode != SendDeliveryMode::WhenOnline {
                PillButton(
                    "When online".into(),
                    palette.surface,
                    palette.text_primary,
                    Modifier::empty().test_tag("voice-record-online-btn"),
                    move || vm.get().on_set_delivery_mode(SendDeliveryMode::WhenOnline),
                );
            }
            if !reminder && mode != SendDeliveryMode::Silent {
                PillButton(
                    "Silent".into(),
                    palette.surface,
                    palette.text_primary,
                    Modifier::empty().test_tag("voice-record-silent-btn"),
                    move || vm.get().on_toggle_silent_send(),
                );
            }
        },
    );
}
