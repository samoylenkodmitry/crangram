use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

/// Safe, lock-free single-producer single-consumer ring buffer for `f32` audio samples.
///
/// All storage is allocated once in [`Self::new`]; push, pop, and clear operations
/// never allocate or block.
#[derive(Debug)]
pub struct SampleRing {
    slots: Vec<AtomicU32>,
    head: AtomicUsize,
    tail: AtomicUsize,
}

impl SampleRing {
    /// Creates a ring buffer that can hold up to `capacity` samples simultaneously.
    pub fn new(capacity: usize) -> Self {
        // Reserve one sentinel slot so full and empty states stay distinguishable
        // without relying on wrapping arithmetic across non-power-of-two sizes.
        let ring_len = capacity.saturating_add(1);
        let mut slots = Vec::with_capacity(ring_len);
        slots.resize_with(ring_len, || AtomicU32::new(0));
        Self {
            slots,
            head: AtomicUsize::new(0),
            tail: AtomicUsize::new(0),
        }
    }

    /// Returns the maximum number of samples the ring can hold.
    pub fn capacity(&self) -> usize {
        self.slots.len().saturating_sub(1)
    }

    /// Returns the approximate number of queued samples currently readable.
    pub fn len(&self) -> usize {
        let head = self.head.load(Ordering::Acquire);
        let tail = self.tail.load(Ordering::Acquire);
        Self::distance(head, tail, self.slots.len())
    }

    /// Returns `true` when no samples are currently queued.
    pub fn is_empty(&self) -> bool {
        self.head.load(Ordering::Acquire) == self.tail.load(Ordering::Acquire)
    }

    /// Pushes a single sample, returning `false` if the buffer is full.
    pub fn push(&self, sample: f32) -> bool {
        let tail = self.tail.load(Ordering::Relaxed);
        let next = self.next_index(tail);
        if next == self.head.load(Ordering::Acquire) {
            return false;
        }
        self.slots[tail].store(sample.to_bits(), Ordering::Relaxed);
        self.tail.store(next, Ordering::Release);
        true
    }

    /// Pushes as many samples from `src` as fit, returning the count written.
    pub fn push_slice(&self, src: &[f32]) -> usize {
        let ring_len = self.slots.len();
        if ring_len <= 1 || src.is_empty() {
            return 0;
        }
        let tail = self.tail.load(Ordering::Relaxed);
        let head = self.head.load(Ordering::Acquire);
        let used = Self::distance(head, tail, ring_len);
        let available = (ring_len - 1).saturating_sub(used);
        let count = src.len().min(available);
        if count == 0 {
            return 0;
        }

        let first = count.min(ring_len - tail);
        for (slot, &sample) in self.slots[tail..tail + first].iter().zip(&src[..first]) {
            slot.store(sample.to_bits(), Ordering::Relaxed);
        }
        let second = count - first;
        if second > 0 {
            for (slot, &sample) in self.slots[..second].iter().zip(&src[first..count]) {
                slot.store(sample.to_bits(), Ordering::Relaxed);
            }
        }

        let new_tail = if tail + count >= ring_len {
            tail + count - ring_len
        } else {
            tail + count
        };
        self.tail.store(new_tail, Ordering::Release);
        count
    }

    /// Pops the oldest queued sample, or `None` if the buffer is empty.
    pub fn pop(&self) -> Option<f32> {
        let head = self.head.load(Ordering::Relaxed);
        if head == self.tail.load(Ordering::Acquire) {
            return None;
        }
        let bits = self.slots[head].load(Ordering::Relaxed);
        self.head.store(self.next_index(head), Ordering::Release);
        Some(f32::from_bits(bits))
    }

    /// Pops up to `dst.len()` samples into `dst`, returning the count read.
    pub fn pop_slice(&self, dst: &mut [f32]) -> usize {
        let ring_len = self.slots.len();
        if ring_len <= 1 || dst.is_empty() {
            return 0;
        }
        let head = self.head.load(Ordering::Relaxed);
        let tail = self.tail.load(Ordering::Acquire);
        let available = Self::distance(head, tail, ring_len);
        let count = dst.len().min(available);
        if count == 0 {
            return 0;
        }

        let first = count.min(ring_len - head);
        for (out, slot) in dst[..first].iter_mut().zip(&self.slots[head..head + first]) {
            *out = f32::from_bits(slot.load(Ordering::Relaxed));
        }
        let second = count - first;
        if second > 0 {
            for (out, slot) in dst[first..count].iter_mut().zip(&self.slots[..second]) {
                *out = f32::from_bits(slot.load(Ordering::Relaxed));
            }
        }

        let new_head = if head + count >= ring_len {
            head + count - ring_len
        } else {
            head + count
        };
        self.head.store(new_head, Ordering::Release);
        count
    }

    /// Discards all queued samples from the consumer side without racing the producer.
    pub fn clear(&self) {
        let tail = self.tail.load(Ordering::Acquire);
        self.head.store(tail, Ordering::Release);
    }

    fn next_index(&self, idx: usize) -> usize {
        let next = idx + 1;
        if next == self.slots.len() { 0 } else { next }
    }

    fn distance(head: usize, tail: usize, ring_len: usize) -> usize {
        if tail >= head {
            tail - head
        } else {
            ring_len - head + tail
        }
    }
}
