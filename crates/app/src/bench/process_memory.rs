use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread::{JoinHandle, sleep, spawn};
use std::time::Duration;

const SAMPLING_INTERVAL: Duration = Duration::from_millis(2);

#[derive(Debug, Clone, Copy, Default)]
pub(super) struct ProcessMemory {
    pub(super) resident: u64,
    pub(super) peak_resident: u64,
    pub(super) private: u64,
}

pub(super) struct PeakWatch {
    highest_sampled: Arc<AtomicU64>,
    stopped: Arc<AtomicBool>,
    sampler: JoinHandle<()>,
}

impl PeakWatch {
    pub(super) fn start() -> Self {
        restart_the_systems_peak();
        let highest_sampled = Arc::new(AtomicU64::new(read().resident));
        let stopped = Arc::new(AtomicBool::new(false));
        let sampler = spawn({
            let highest_sampled = Arc::clone(&highest_sampled);
            let stopped = Arc::clone(&stopped);
            move || sample_until_stopped(&highest_sampled, &stopped)
        });
        Self {
            highest_sampled,
            stopped,
            sampler,
        }
    }

    pub(super) fn highest(self) -> u64 {
        self.stopped.store(true, Ordering::Relaxed);
        self.sampler.join().ok();
        let sampled = self.highest_sampled.load(Ordering::Relaxed);
        sampled.max(systems_peak_since_restart().unwrap_or(0))
    }
}

fn sample_until_stopped(highest_sampled: &AtomicU64, stopped: &AtomicBool) {
    while !stopped.load(Ordering::Relaxed) {
        highest_sampled.fetch_max(read().resident, Ordering::Relaxed);
        sleep(SAMPLING_INTERVAL);
    }
}

#[cfg(target_os = "linux")]
pub(super) fn read() -> ProcessMemory {
    let Ok(status) = std::fs::read_to_string("/proc/self/status") else {
        return ProcessMemory::default();
    };
    ProcessMemory {
        resident: status_bytes(&status, "VmRSS:"),
        peak_resident: status_bytes(&status, "VmHWM:"),
        private: status_bytes(&status, "RssAnon:"),
    }
}

#[cfg(target_os = "linux")]
fn status_bytes(status: &str, field: &str) -> u64 {
    let kilobytes = status
        .lines()
        .find_map(|line| line.strip_prefix(field))
        .and_then(|value| value.split_whitespace().next())
        .and_then(|number| number.parse::<u64>().ok());
    kilobytes.unwrap_or(0) * 1024
}

#[cfg(target_os = "linux")]
fn restart_the_systems_peak() {
    const RESET_THE_PEAK_RESIDENT_SIZE: &str = "5";
    std::fs::write("/proc/self/clear_refs", RESET_THE_PEAK_RESIDENT_SIZE).ok();
}

#[cfg(target_os = "linux")]
fn systems_peak_since_restart() -> Option<u64> {
    Some(read().peak_resident)
}

#[cfg(windows)]
pub(super) fn read() -> ProcessMemory {
    use windows::Win32::System::ProcessStatus::{
        GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
    };
    use windows::Win32::System::Threading::GetCurrentProcess;

    let size = std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
    let mut counters = PROCESS_MEMORY_COUNTERS_EX {
        cb: size,
        ..Default::default()
    };
    let counters_pointer = (&raw mut counters).cast::<PROCESS_MEMORY_COUNTERS>();
    let read = unsafe { GetProcessMemoryInfo(GetCurrentProcess(), counters_pointer, size) };
    match read {
        Ok(()) => ProcessMemory {
            resident: counters.WorkingSetSize as u64,
            peak_resident: counters.PeakWorkingSetSize as u64,
            private: counters.PrivateUsage as u64,
        },
        Err(_) => ProcessMemory::default(),
    }
}

#[cfg(windows)]
fn restart_the_systems_peak() {}

#[cfg(windows)]
fn systems_peak_since_restart() -> Option<u64> {
    None
}

#[cfg(not(any(target_os = "linux", windows)))]
pub(super) fn read() -> ProcessMemory {
    ProcessMemory::default()
}

#[cfg(not(any(target_os = "linux", windows)))]
fn restart_the_systems_peak() {}

#[cfg(not(any(target_os = "linux", windows)))]
fn systems_peak_since_restart() -> Option<u64> {
    None
}

pub(super) struct CHeap {
    pub(super) in_use: u64,
    pub(super) free_in_arenas: u64,
}

#[cfg(all(target_os = "linux", target_env = "gnu"))]
pub(super) fn c_heap() -> Option<CHeap> {
    let info = unsafe { libc::mallinfo2() };
    Some(CHeap {
        in_use: (info.uordblks + info.hblkhd) as u64,
        free_in_arenas: info.fordblks as u64,
    })
}

#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
pub(super) fn c_heap() -> Option<CHeap> {
    None
}

#[cfg(all(target_os = "linux", target_env = "gnu"))]
pub(super) fn return_free_memory_to_the_system() {
    unsafe { libc::malloc_trim(0) };
}

#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
pub(super) fn return_free_memory_to_the_system() {}
