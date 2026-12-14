//! Double-buffered snapshot store isolating the EtherCAT master thread from control threads.

use std::sync::RwLock;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Safe double-buffered snapshot container with zero `unsafe` code.
///
/// The writer always updates the inactive slot and atomically flips the active index,
/// minimizing contention with concurrent readers.
pub struct DoubleBuffer<T> {
    slots: [RwLock<T>; 2],
    active: AtomicUsize,
}

impl<T: Clone> DoubleBuffer<T> {
    pub fn new(initial: T) -> Self {
        Self {
            slots: [RwLock::new(initial.clone()), RwLock::new(initial)],
            active: AtomicUsize::new(0),
        }
    }

    /// Write a new snapshot into the back buffer and atomically publish it.
    pub fn write(&self, value: T) {
        let next = 1 - self.active.load(Ordering::Acquire);
        if let Ok(mut guard) = self.slots[next].write() {
            *guard = value;
        }
        self.active.store(next, Ordering::Release);
    }

    /// Clone the latest published snapshot from the front buffer.
    pub fn read(&self) -> T {
        let idx = self.active.load(Ordering::Acquire);
        self.slots[idx]
            .read()
            .expect("double buffer lock poisoned")
            .clone()
    }

    /// Inspect the latest published snapshot in-place without cloning.
    pub fn read_with<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        let idx = self.active.load(Ordering::Acquire);
        let guard = self.slots[idx]
            .read()
            .expect("double buffer lock poisoned");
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
        buf.write(99);
        assert_eq!(buf.read(), 99);
    }
}
