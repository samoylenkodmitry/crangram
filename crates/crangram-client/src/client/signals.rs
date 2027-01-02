use std::time::Duration;

use coroflow::{Receiver, delay, select, yield_now};
use cranpose_services::unix_time_ms;

use super::{TelegramClient, data_usage::deferred_saves, proxy_diagnostics, voip};
use crate::effects_dice_emoji::EFFECT_BURST_DURATION_MS;

/// One cancellable wait. The owner can release all client borrows before suspending.
pub struct ClientWake {
    pub(super) events: Receiver<()>,
    pub(super) deadline: Option<Duration>,
}

impl ClientWake {
    /// Suspends until the first readiness event or a pending protocol or display deadline.
    pub async fn wait(self) {
        if let Some(duration) = self.deadline {
            if !duration.is_zero() {
                let _ = select(self.events.recv(), delay(duration)).await;
            }
        } else {
            let _ = self.events.recv().await;
        }
        // A deep incoming queue or an export can already have the next batch ready.
        yield_now().await;
    }
}

// A countdown displays ceil(remaining / 1000). Wake on the next displayed second.
fn countdown(deadline: u64, now: u64) -> u64 {
    let full = deadline.saturating_sub(now).saturating_sub(1) / 1000;
    deadline.saturating_sub(full * 1000)
}

impl TelegramClient {
    pub(super) fn next_expiry(&self, now: u64) -> Option<u64> {
        self.secret_expiry_ms
            .values()
            .map(|&at| countdown(at, now))
            .chain(self.typing_labels.values().map(|(_, at)| *at))
            .chain(self.slow_mode.next_expiry())
            .chain(super::stories::tray::next_expiry(self))
            .chain(super::group_call_stream::policy::next_expiry(self))
            .chain(self.mutes.next_expiry().map(|at| at.saturating_mul(1000)))
            .chain(
                self.group_ephemeral
                    .next_expiry()
                    .map(|at| at.saturating_mul(1000)),
            )
            .min()
    }

    /// Returns the next wake for the single repository driver after a client step.
    #[must_use]
    pub fn next_wake(&mut self) -> ClientWake {
        let now = unix_time_ms();
        let call = voip::deadline(self, now);
        let viewer = self
            .active_ephemeral
            .as_ref()
            .and_then(|session| session.expires_at_ms)
            .map(|at| countdown(at, now));
        let bursts = self
            .effects_dice_emoji
            .state
            .active_reaction_bursts
            .iter()
            .map(|burst| burst.started_at_ms.saturating_add(EFFECT_BURST_DURATION_MS));
        let at = self
            .link
            .deadline_ms()
            .into_iter()
            .chain(
                self.media_links
                    .values()
                    .filter_map(|dc| dc.link.deadline_ms()),
            )
            .chain(proxy_diagnostics::deadline(self))
            .chain(self.media.retry_ms().filter(|_| self.link.is_ready()))
            .chain(call)
            .chain(self.next_expiry(now))
            .chain(viewer)
            .chain(bursts)
            .chain(deferred_saves::deadline(self))
            .min();
        ClientWake {
            events: self.events.clone(),
            deadline: at.map(|at| Duration::from_millis(at.saturating_sub(now))),
        }
    }
}
