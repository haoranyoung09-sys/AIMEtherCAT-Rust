//! Non-blocking triple-buffered snapshot store isolating the 1 kHz EtherCAT master thread
//! from upper-layer control and telemetry threads without priority inversion.

use std::sync::RwLock;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Safe multi-buffered snapshot container with zero `unsafe` code.
///
/// Internally maintains 3 slots (triple buffering) so the real-time producer can always
/// update an inactive slot in-place via [`DoubleBuffer::try_update_in_place`] without
/// blocking behind a slow non-RT reader (preventing priority inversion) and without
/// reallocating heap buffers on every 1 kHz cycle.
pub struct DoubleBuffer<T> {
    slots: [RwLock<T>; 3],
    active: AtomicUsize,
}

impl<T: Clone> DoubleBuffer<T> {
    pub fn new(initial: T) -> Self {
        Self {
            slots: [
                RwLock::new(initial.clone()),
                RwLock::new(initial.clone()),
                RwLock::new(initial),
            ],
            active: AtomicUsize::new(0),
        }
    }

    /// Write a new snapshot into an inactive slot and atomically publish it.
    ///
    /// Prefers an uncontended inactive slot via `try_write` to avoid blocking behind readers.
    pub fn write(&self, value: T) {
        let cur = self.active.load(Ordering::Acquire);
        let candidates = [(cur + 1) % 3, (cur + 2) % 3];
        for &slot_idx in &candidates {
            if let Ok(mut guard) = self.slots[slot_idx].try_write() {
                *guard = value;
                drop(guard);
                self.active.store(slot_idx, Ordering::Release);
                return;
            }
        }
        let fallback = candidates[0];
        let mut guard = self.slots[fallback]
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *guard = value;
        drop(guard);
        self.active.store(fallback, Ordering::Release);
    }

    /// Update an inactive slot in-place without ever blocking the real-time writer thread.
    ///
    /// Returns `true` if a free slot was updated and atomically published, or `false` if both
    /// inactive slots are concurrently held by stalled readers (allowing the RT loop to keep
    /// deterministic 1 kHz timing without priority inversion).
    pub fn try_update_in_place(&self, update: impl FnOnce(&mut T)) -> bool {
        let cur = self.active.load(Ordering::Acquire);
        for offset in [1usize, 2usize] {
            let slot_idx = (cur + offset) % 3;
            if let Ok(mut guard) = self.slots[slot_idx].try_write() {
                update(&mut guard);
                drop(guard);
                self.active.store(slot_idx, Ordering::Release);
                return true;
            }
        }
        false
    }

    /// Clone the latest published snapshot from the active front buffer.
    pub fn read(&self) -> T {
        let idx = self.active.load(Ordering::Acquire);
        self.slots[idx]
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    /// Inspect the latest published snapshot in-place without cloning.
    pub fn read_with<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        let idx = self.active.load(Ordering::Acquire);
        let guard = self.slots[idx]
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        f(&guard)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn double_buffer_publish_and_read() {
        let buf = DoubleBuffer::new(10u32);
        assert_eq!(buf.read(), 10);
        buf.write(42);
        assert_eq!(buf.read(), 42);
        assert!(buf.try_update_in_place(|v| *v = 99));
        assert_eq!(buf.read(), 99);
    }

    #[test]
    fn try_update_in_place_never_blocks_when_readers_hold_slots() {
        let buf = DoubleBuffer::new(0u32);
        // Active is slot 0; hold a slow reader on slot 0 while publishing slot 1, then slot 2
        let _slow_reader_0 = buf.slots[0].read().unwrap();
        assert!(buf.try_update_in_place(|v| *v = 1));
        assert_eq!(buf.read(), 1);

        // Even with slot 0 still locked by slow reader and slot 1 active, slot 2 is free!
        assert!(buf.try_update_in_place(|v| *v = 2));
        assert_eq!(buf.read(), 2);

        // If BOTH inactive slots (0 and 1) are simultaneously held by readers, try_update returns
        // false immediately instead of blocking the RT thread.
        let _slow_reader_1 = buf.slots[1].read().unwrap();
        assert!(!buf.try_update_in_place(|v| *v = 3));
        assert_eq!(buf.read(), 2);
    }
}
