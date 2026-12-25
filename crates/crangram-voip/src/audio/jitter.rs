use crate::audio::{AudioPipeError, MAX_OPUS_PACKET};

const FRAME_MS: f64 = 20.0;
const MIN_DELAY_FRAMES: usize = 2;
const MAX_DELAY_FRAMES: usize = 12;
const DEFAULT_RING_CAPACITY: usize = 32;
const STABLE_FRAMES_BEFORE_SHRINK: usize = 50;
const MAX_CONSECUTIVE_EMPTY_BEFORE_REPRIME: u32 = 16;
const MAX_SEQ_JUMP_FOR_JITTER: i32 = 1000;

/// Telemetry snapshot reported by [`JitterBuffer::stats`].
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct JitterStats {
    /// Smoothed round-trip time estimate in milliseconds.
    pub rtt_ms: f32,
    /// Exponentially smoothed frame loss rate in `0.0..=1.0`.
    pub loss_rate: f32,
    /// RFC 3550 interarrival jitter estimate in milliseconds.
    pub jitter_ms: f32,
    /// Current adaptive playout depth target in 20 ms frames (`2..=12`).
    pub target_delay_frames: usize,
    /// Total missing frames concealed or recovered via FEC.
    pub concealed_frames: u64,
    /// Total packets dropped because they arrived after playout moved past them.
    pub late_drops: u64,
}

/// Output produced by [`JitterBuffer::pop`] on each 20 ms playout tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PopResult<'a> {
    /// Next in-order packet payload ready for normal decoding.
    Packet(&'a [u8]),
    /// Next sequence packet payload available for in-band FEC recovery of the missing frame.
    Fec(&'a [u8]),
    /// Frame is missing with no FEC payload available; run packet-loss concealment.
    Lost,
    /// Buffer is priming or idle; output silence.
    Empty,
}

#[derive(Debug)]
struct JitterSlot {
    occupied: bool,
    seq: u32,
    len: usize,
    data: [u8; MAX_OPUS_PACKET],
}

impl JitterSlot {
    fn empty() -> Self {
        Self {
            occupied: false,
            seq: 0,
            len: 0,
            data: [0; MAX_OPUS_PACKET],
        }
    }
}

/// Adaptive 20 ms frame reorder buffer with zero per-packet allocation after creation.
#[derive(Debug)]
pub struct JitterBuffer {
    slots: Vec<JitterSlot>,
    mask: usize,
    initialized: bool,
    priming: bool,
    next_play_seq: u32,
    buffered_count: usize,
    target_delay_frames: usize,
    stable_packets: usize,
    empty_streak: u32,
    prev_seq: Option<u32>,
    prev_arrival_ms: f64,
    jitter_ms: f64,
    rtt_ms: f32,
    loss_rate: f32,
    concealed_frames: u64,
    late_drops: u64,
}

impl JitterBuffer {
    /// Creates a jitter buffer with power-of-two capacity at least `16` slots.
    pub fn new(capacity: usize) -> Self {
        let cap = capacity.max(16).next_power_of_two();
        let mut slots = Vec::with_capacity(cap);
        slots.resize_with(cap, JitterSlot::empty);
        Self {
            slots,
            mask: cap - 1,
            initialized: false,
            priming: true,
            next_play_seq: 0,
            buffered_count: 0,
            target_delay_frames: MIN_DELAY_FRAMES,
            stable_packets: 0,
            empty_streak: 0,
            prev_seq: None,
            prev_arrival_ms: 0.0,
            jitter_ms: 0.0,
            rtt_ms: 0.0,
            loss_rate: 0.0,
            concealed_frames: 0,
            late_drops: 0,
        }
    }

    /// Creates a jitter buffer with the default 32-frame capacity.
    pub fn with_default_capacity() -> Self {
        Self::new(DEFAULT_RING_CAPACITY)
    }

    /// Returns the number of queued packets currently buffered.
    pub fn len(&self) -> usize {
        self.buffered_count
    }

    /// Returns `true` when no packets are buffered.
    pub fn is_empty(&self) -> bool {
        self.buffered_count == 0
    }

    /// Updates the smoothed round-trip time estimate in milliseconds.
    pub fn update_rtt_ms(&mut self, rtt_ms: f32) {
        if !rtt_ms.is_finite() || rtt_ms < 0.0 {
            return;
        }
        self.rtt_ms = if self.rtt_ms == 0.0 {
            rtt_ms
        } else {
            self.rtt_ms * 0.875 + rtt_ms * 0.125
        };
    }

    /// Inserts an arriving packet keyed by wrapping sequence number `seq`.
    ///
    /// Returns `Ok(true)` if stored, or `Ok(false)` if dropped as late.
    pub fn push(
        &mut self,
        seq: u32,
        payload: &[u8],
        arrival_ms: f64,
    ) -> Result<bool, AudioPipeError> {
        if payload.len() > MAX_OPUS_PACKET {
            return Err(AudioPipeError::FrameTooLarge);
        }

        self.update_jitter_estimate(seq, arrival_ms);

        if !self.initialized {
            self.initialized = true;
            self.priming = true;
            self.next_play_seq = seq;
        }

        let delta = seq_diff(seq, self.next_play_seq);
        if delta < 0 {
            self.late_drops = self.late_drops.saturating_add(1);
            return Ok(false);
        }

        if delta as usize >= self.slots.len() {
            let new_next = seq.wrapping_sub(self.target_delay_frames as u32);
            self.advance_past(new_next);
        }

        let idx = (seq as usize) & self.mask;
        let slot = &mut self.slots[idx];
        if !slot.occupied {
            self.buffered_count += 1;
        } else if slot.seq == seq {
            return Ok(true);
        }
        slot.occupied = true;
        slot.seq = seq;
        slot.len = payload.len();
        slot.data[..payload.len()].copy_from_slice(payload);
        Ok(true)
    }

    /// Pops the next 20 ms playout action without allocating.
    pub fn pop(&mut self) -> PopResult<'_> {
        if !self.initialized {
            return PopResult::Empty;
        }
        if self.priming {
            if self.buffered_count < self.target_delay_frames {
                return PopResult::Empty;
            }
            self.priming = false;
            self.empty_streak = 0;
        }

        let seq = self.next_play_seq;
        let idx = (seq as usize) & self.mask;
        let has_current = self.slots[idx].occupied && self.slots[idx].seq == seq;
        if has_current {
            self.next_play_seq = seq.wrapping_add(1);
            self.buffered_count = self.buffered_count.saturating_sub(1);
            self.empty_streak = 0;
            self.loss_rate *= 0.98;
            let slot = &mut self.slots[idx];
            slot.occupied = false;
            return PopResult::Packet(&slot.data[..slot.len]);
        }

        if self.buffered_count == 0 {
            self.empty_streak = self.empty_streak.saturating_add(1);
            if self.empty_streak >= MAX_CONSECUTIVE_EMPTY_BEFORE_REPRIME {
                self.priming = true;
                self.empty_streak = 0;
                return PopResult::Empty;
            }
            self.record_loss();
            return PopResult::Lost;
        }

        self.next_play_seq = seq.wrapping_add(1);
        self.record_loss();
        self.empty_streak = 0;

        let next_seq = seq.wrapping_add(1);
        let next_idx = (next_seq as usize) & self.mask;
        let next_slot = &self.slots[next_idx];
        if next_slot.occupied && next_slot.seq == next_seq {
            PopResult::Fec(&next_slot.data[..next_slot.len])
        } else {
            PopResult::Lost
        }
    }

    /// Returns a snapshot of jitter, loss, delay target, and counters.
    pub fn stats(&self) -> JitterStats {
        JitterStats {
            rtt_ms: self.rtt_ms,
            loss_rate: self.loss_rate,
            jitter_ms: self.jitter_ms as f32,
            target_delay_frames: self.target_delay_frames,
            concealed_frames: self.concealed_frames,
            late_drops: self.late_drops,
        }
    }

    /// Clears all buffered frames and resets jitter estimation state.
    pub fn reset(&mut self) {
        for slot in &mut self.slots {
            slot.occupied = false;
            slot.seq = 0;
            slot.len = 0;
        }
        self.initialized = false;
        self.priming = true;
        self.next_play_seq = 0;
        self.buffered_count = 0;
        self.target_delay_frames = MIN_DELAY_FRAMES;
        self.stable_packets = 0;
        self.empty_streak = 0;
        self.prev_seq = None;
        self.prev_arrival_ms = 0.0;
        self.jitter_ms = 0.0;
        self.rtt_ms = 0.0;
        self.loss_rate = 0.0;
        self.concealed_frames = 0;
        self.late_drops = 0;
    }

    fn update_jitter_estimate(&mut self, seq: u32, arrival_ms: f64) {
        if !arrival_ms.is_finite() {
            return;
        }
        if let Some(prev_seq) = self.prev_seq {
            let step = seq_diff(seq, prev_seq);
            if step != 0 && step.abs() <= MAX_SEQ_JUMP_FOR_JITTER {
                let transit = (arrival_ms - self.prev_arrival_ms) - f64::from(step) * FRAME_MS;
                self.jitter_ms += (transit.abs() - self.jitter_ms) / 16.0;
            }
        }
        self.prev_seq = Some(seq);
        self.prev_arrival_ms = arrival_ms;

        let desired = ((self.jitter_ms / FRAME_MS) * 2.0).ceil() as usize + MIN_DELAY_FRAMES;
        let clamped = desired.clamp(MIN_DELAY_FRAMES, MAX_DELAY_FRAMES);
        if clamped > self.target_delay_frames {
            self.target_delay_frames = clamped;
            self.stable_packets = 0;
        } else if clamped < self.target_delay_frames {
            self.stable_packets += 1;
            if self.stable_packets >= STABLE_FRAMES_BEFORE_SHRINK {
                self.target_delay_frames -= 1;
                self.stable_packets = 0;
            }
        } else {
            self.stable_packets = 0;
        }
    }

    fn advance_past(&mut self, new_next: u32) {
        let mut count = 0;
        for slot in &mut self.slots {
            if slot.occupied && seq_diff(slot.seq, new_next) < 0 {
                slot.occupied = false;
            } else if slot.occupied {
                count += 1;
            }
        }
        self.buffered_count = count;
        self.next_play_seq = new_next;
    }

    fn record_loss(&mut self) {
        self.concealed_frames = self.concealed_frames.saturating_add(1);
        self.loss_rate = self.loss_rate * 0.98 + 0.02;
    }
}

fn seq_diff(a: u32, b: u32) -> i32 {
    a.wrapping_sub(b) as i32
}
