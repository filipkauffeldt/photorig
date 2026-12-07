#[cfg(feature = "mimalloc")]
type Underlying = mimalloc::MiMalloc;
#[cfg(all(feature = "count-heap", not(feature = "mimalloc")))]
type Underlying = std::alloc::System;

#[cfg(feature = "mimalloc")]
const UNDERLYING: Underlying = mimalloc::MiMalloc;
#[cfg(all(feature = "count-heap", not(feature = "mimalloc")))]
const UNDERLYING: Underlying = std::alloc::System;

pub(crate) const NAME: &str = if cfg!(feature = "mimalloc") {
    "mimalloc"
} else {
    "system"
};

#[cfg(feature = "count-heap")]
mod counting {
    use std::alloc::{GlobalAlloc, Layout};
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::{UNDERLYING, Underlying};

    pub(super) static CURRENT: AtomicUsize = AtomicUsize::new(0);
    pub(super) static PEAK: AtomicUsize = AtomicUsize::new(0);

    pub(super) struct Counting(Underlying);

    #[global_allocator]
    static COUNTING: Counting = Counting(UNDERLYING);

    fn grew(bytes: usize) {
        let now = CURRENT.fetch_add(bytes, Ordering::Relaxed) + bytes;
        PEAK.fetch_max(now, Ordering::Relaxed);
    }

    unsafe impl GlobalAlloc for Counting {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            let pointer = unsafe { self.0.alloc(layout) };
            if !pointer.is_null() {
                grew(layout.size());
            }
            pointer
        }

        unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
            let pointer = unsafe { self.0.alloc_zeroed(layout) };
            if !pointer.is_null() {
                grew(layout.size());
            }
            pointer
        }

        unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
            unsafe { self.0.dealloc(pointer, layout) };
            CURRENT.fetch_sub(layout.size(), Ordering::Relaxed);
        }

        unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
            let moved = unsafe { self.0.realloc(pointer, layout, new_size) };
            if !moved.is_null() {
                CURRENT.fetch_sub(layout.size(), Ordering::Relaxed);
                grew(new_size);
            }
            moved
        }
    }
}

#[cfg(all(feature = "mimalloc", not(feature = "count-heap")))]
#[global_allocator]
static MIMALLOC: Underlying = UNDERLYING;

pub(crate) struct HeapReading {
    pub(crate) current: usize,
    pub(crate) peak: usize,
}

#[cfg(feature = "count-heap")]
pub(crate) fn rust_heap() -> Option<HeapReading> {
    use std::sync::atomic::Ordering;
    Some(HeapReading {
        current: counting::CURRENT.load(Ordering::Relaxed),
        peak: counting::PEAK.load(Ordering::Relaxed),
    })
}

#[cfg(not(feature = "count-heap"))]
pub(crate) fn rust_heap() -> Option<HeapReading> {
    None
}

#[cfg(feature = "count-heap")]
pub(crate) fn restart_rust_heap_peak() {
    use std::sync::atomic::Ordering;
    let current = counting::CURRENT.load(Ordering::Relaxed);
    counting::PEAK.store(current, Ordering::Relaxed);
}

#[cfg(not(feature = "count-heap"))]
pub(crate) fn restart_rust_heap_peak() {}

pub(crate) struct CHeapReading {
    pub(crate) in_use: usize,
    pub(crate) free_in_arenas: usize,
    pub(crate) own_mappings: usize,
}

#[cfg(all(target_os = "linux", target_env = "gnu"))]
pub(crate) fn c_heap() -> Option<CHeapReading> {
    let info = unsafe { libc::mallinfo2() };
    Some(CHeapReading {
        in_use: info.uordblks + info.hblkhd,
        free_in_arenas: info.fordblks,
        own_mappings: info.hblkhd,
    })
}

#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
pub(crate) fn c_heap() -> Option<CHeapReading> {
    None
}

#[cfg(all(target_os = "linux", target_env = "gnu"))]
pub(crate) fn return_free_memory_to_the_system() {
    unsafe { libc::malloc_trim(0) };
}

#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
pub(crate) fn return_free_memory_to_the_system() {}
