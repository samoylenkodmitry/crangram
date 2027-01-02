//! A wall-clock deadline for content that expires while it is visible.
use std::time::Duration;

use cranpose::prelude::{composable, key};

// Recalculate the interval on lifecycle restart. An extension cancels the old deadline.
#[composable]
pub(crate) fn rememberBeforeDeadline(deadline: Option<i64>) -> bool {
    let Some(seconds) = deadline.and_then(|time| u64::try_from(time).ok()) else {
        return false;
    };
    rememberBeforeDeadlineMs(seconds.saturating_mul(1000))
}

#[composable]
pub(crate) fn rememberBeforeDeadlineMs(end: u64) -> bool {
    use cranpose_coroflow::FlowCollect;
    key(end, move || {
        coroflow::flow(async move |emitter| {
            let remaining = end.saturating_sub(cranpose_services::unix_time_ms());
            if remaining > 0 {
                coroflow::delay(Duration::from_millis(remaining)).await;
            }
            emitter.emit(false).await;
        })
        .collectAsStateWithLifecycle(cranpose_services::unix_time_ms() < end)
        .get()
    })
}
