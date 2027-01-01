//! Only Telegram parts accepted by the progressive reader count as playback traffic.
//! The clock runs from dispatch through the current group of parallel requests.

use cranpose_services::monotonic_nanos;

use crate::media_stream::PendingStream;

pub(super) struct PlaybackRate {
    reader: PendingStream,
    batch: Option<Batch>,
    previous: Option<u32>,
}

struct Batch {
    start: u64,
    outstanding: usize,
    accepted: usize,
    bytes: u64,
}

impl Batch {
    fn start(now: u64, outstanding: usize) -> Self {
        Self {
            start: now,
            outstanding,
            accepted: 0,
            bytes: 0,
        }
    }
}

impl PlaybackRate {
    pub(super) fn new(reader: PendingStream) -> Self {
        Self {
            reader,
            batch: None,
            previous: None,
        }
    }

    pub(super) fn reset(&mut self) {
        self.previous = None;
        self.batch = None;
        if let Some(reader) = self.reader.reader() {
            reader.observe_bandwidth(None);
        }
    }

    pub(super) fn requested(&mut self, outstanding: usize) {
        let batch = self
            .batch
            .get_or_insert_with(|| Batch::start(monotonic_nanos(), outstanding));
        if batch.accepted == 0 {
            batch.outstanding = outstanding;
        }
    }

    pub(super) fn delivered(&mut self, bytes: usize, outstanding: usize) {
        let Some(batch) = &mut self.batch else { return };
        batch.bytes = batch.bytes.saturating_add(bytes as u64);
        batch.accepted += 1;
        if batch.accepted < batch.outstanding && outstanding > 0 {
            return;
        }
        let now = monotonic_nanos();
        let elapsed = now.saturating_sub(batch.start);
        let total = batch.bytes;
        // Continue across overlapping requests. An idle reader has no running clock.
        self.batch = (outstanding > 0).then(|| Batch::start(now, outstanding));
        let Some(rate) = (u128::from(total) * 8 * std::time::Duration::from_secs(1).as_nanos())
            .checked_div(u128::from(elapsed))
        else {
            return;
        };
        let rate = u32::try_from(rate).unwrap_or(u32::MAX);
        // An upgrade needs another batch at the higher rate. A slowdown applies immediately.
        if let Some(previous) = self.previous.replace(rate)
            && let Some(reader) = self.reader.reader()
        {
            reader.observe_bandwidth(Some(previous.min(rate)));
        }
    }
}
