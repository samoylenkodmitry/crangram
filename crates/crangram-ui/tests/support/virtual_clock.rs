use std::sync::Arc;

use coroflow::Clock;
use cranpose_services::ClockProvider;

pub(super) struct VirtualClock(pub(super) Arc<dyn Clock>);

impl ClockProvider for VirtualClock {
    fn unix_time_ms(&self) -> u64 {
        u64::try_from(self.0.now().as_millis()).expect("virtual milliseconds")
    }

    fn monotonic_nanos(&self) -> u64 {
        u64::try_from(self.0.now().as_nanos()).expect("virtual nanoseconds")
    }
}
