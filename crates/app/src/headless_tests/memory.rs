use std::sync::{Condvar, Mutex, PoisonError};

const MOST_DECODING_TURNS: usize = 2;
static TURNS_TAKEN: Mutex<usize> = Mutex::new(0);
static TURN_RETURNED: Condvar = Condvar::new();

pub(super) struct DecodingTurn;

pub(super) fn wait_for_a_decoding_turn() -> DecodingTurn {
    let taken = TURNS_TAKEN.lock().unwrap_or_else(PoisonError::into_inner);
    let mut taken = TURN_RETURNED
        .wait_while(taken, |taken| *taken == MOST_DECODING_TURNS)
        .unwrap_or_else(PoisonError::into_inner);
    *taken += 1;
    DecodingTurn
}

impl Drop for DecodingTurn {
    fn drop(&mut self) {
        *TURNS_TAKEN.lock().unwrap_or_else(PoisonError::into_inner) -= 1;
        TURN_RETURNED.notify_one();
    }
}

// glibc raises its mmap threshold as pictures are freed, then retains them in per-thread arenas.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
pub(super) fn keep_freed_pictures_out_of_allocator_arenas() {
    const OWN_MAPPING_FROM_BYTES: libc::c_int = 128 * 1024;
    static FIXED: std::sync::Once = std::sync::Once::new();
    FIXED.call_once(|| {
        let accepted = unsafe { libc::mallopt(libc::M_MMAP_THRESHOLD, OWN_MAPPING_FROM_BYTES) };
        assert_eq!(accepted, 1, "glibc accepts a fixed mmap threshold");
    });
}

#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
pub(super) fn keep_freed_pictures_out_of_allocator_arenas() {}
