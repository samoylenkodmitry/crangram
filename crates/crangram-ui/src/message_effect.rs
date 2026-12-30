//! Lifecycle-bound playback over the conversation. The canvas takes no pointer input.

use std::time::Duration;

use coroflow::FlowExt;
use crangram_client::ChatId;
use cranpose::prelude::{
    Canvas, LaunchedEffect, Modifier, composable, key, rememberLottieComposition,
};
use cranpose_animation::{Easing, animate_float_as_state_with_initial, tween};
use cranpose_coroflow::{CollectFlow, Handle, StateFlowCollect, snapshotFlow};

use crate::presentation::ChatViewModel;

#[composable]
pub(crate) fn MessageEffectOverlay(chat: ChatId, vm: Handle<ChatViewModel>) {
    let state = vm
        .get()
        .effects_dice_emoji()
        .collectAsStateWithLifecycle()
        .get();
    let Some(burst) = state
        .active_effect_burst
        .as_ref()
        .filter(|burst| burst.chat == chat)
    else {
        return;
    };
    let id = burst.playback_id;
    let reduced = crate::motion::is_motion_reduced();
    key((id, reduced), || {
        if reduced {
            LaunchedEffect(id, async move |_| vm.get().on_effect_finished(id));
            return;
        }
        let Some(bytes) = &burst.animation else {
            LaunchedEffect(id, async move |_| vm.get().on_effect_requested(id));
            return;
        };
        let Ok(composition) = rememberLottieComposition(bytes.as_slice()) else {
            LaunchedEffect(id, async move |_| vm.get().on_effect_finished(id));
            return;
        };
        let Some(duration) = Duration::try_from_secs_f32(composition.duration_seconds())
            .ok()
            .and_then(|d| u64::try_from(d.as_millis()).ok())
            .filter(|ms| *ms > 0)
        else {
            LaunchedEffect(id, async move |_| vm.get().on_effect_finished(id));
            return;
        };
        let progress = animate_float_as_state_with_initial(
            0.0,
            1.0,
            tween(duration, Easing::LinearEasing),
            "message effect",
        );
        CollectFlow(
            id,
            snapshotFlow(move || progress.get() >= 1.0)
                .filter(|finished| *finished)
                .take(1),
            move |_| vm.get().on_effect_finished(id),
        );
        Canvas(
            Modifier::empty()
                .fill_max_size()
                .test_tag("message-effect-animation"),
            move |scope| composition.draw_at_progress(scope, progress.get()),
        );
    });
}
