#[cfg(all(target_os = "linux", target_env = "gnu"))]
pub(crate) fn return_freed_pictures_to_the_system() {
    const OWN_MAPPING_FROM_BYTES: libc::c_int = 512 * 1024;
    unsafe { libc::mallopt(libc::M_MMAP_THRESHOLD, OWN_MAPPING_FROM_BYTES) };
}

#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
pub(crate) fn return_freed_pictures_to_the_system() {}
