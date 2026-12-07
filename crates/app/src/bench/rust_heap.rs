pub(super) struct RustHeap {
    pub(super) current: u64,
    pub(super) peak: u64,
}

#[cfg(feature = "count-heap")]
mod counting {
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::sync::atomic::{AtomicUsize, Ordering};

    pub(super) static CURRENT: AtomicUsize = AtomicUsize::new(0);
    pub(super) static PEAK: AtomicUsize = AtomicUsize::new(0);

    struct Counting;

    #[global_allocator]
    static COUNTING: Counting = Counting;

    fn grew(bytes: usize) {
        let now = CURRENT.fetch_add(bytes, Ordering::Relaxed) + bytes;
        PEAK.fetch_max(now, Ordering::Relaxed);
    }

    unsafe impl GlobalAlloc for Counting {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            let pointer = unsafe { System.alloc(layout) };
            if !pointer.is_null() {
                grew(layout.size());
            }
            pointer
        }

        unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
            let pointer = unsafe { System.alloc_zeroed(layout) };
            if !pointer.is_null() {
                grew(layout.size());
            }
            pointer
        }

        unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
            unsafe { System.dealloc(pointer, layout) };
            CURRENT.fetch_sub(layout.size(), Ordering::Relaxed);
        }

        unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
            let moved = unsafe { System.realloc(pointer, layout, new_size) };
            if !moved.is_null() {
                CURRENT.fetch_sub(layout.size(), Ordering::Relaxed);
                grew(new_size);
            }
            moved
        }
    }
}

#[cfg(feature = "count-heap")]
pub(super) fn read() -> Option<RustHeap> {
    use std::sync::atomic::Ordering;
    Some(RustHeap {
        current: counting::CURRENT.load(Ordering::Relaxed) as u64,
        peak: counting::PEAK.load(Ordering::Relaxed) as u64,
    })
}

#[cfg(not(feature = "count-heap"))]
pub(super) fn read() -> Option<RustHeap> {
    None
}

#[cfg(feature = "count-heap")]
pub(super) fn restart_peak() {
    use std::sync::atomic::Ordering;
    let current = counting::CURRENT.load(Ordering::Relaxed);
    counting::PEAK.store(current, Ordering::Relaxed);
}

#[cfg(not(feature = "count-heap"))]
pub(super) fn restart_peak() {}
