//! Keeps glibc from holding on to large buffers after they are freed.

/// Buffers this size or larger get their own mapping, which goes back to the
/// system as soon as they are freed.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
const MMAP_THRESHOLD_BYTES: libc::c_int = 1024 * 1024;

/// Free space each heap may keep at its end. glibc stops adjusting this once
/// the other size is fixed, and at its default of 128 KiB every 256 KiB chunk
/// of a stream or download shrinks the heap and grows it again.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
const TRIM_THRESHOLD_BYTES: libc::c_int = 4 * 1024 * 1024;

/// Fixes the size above which glibc maps a buffer on its own.
///
/// By default glibc raises that size to match each large buffer it frees, up
/// to 32 MiB. After one login (Argon2 works in 19 MiB) or one cover decode,
/// later buffers of that size come from the heap of whichever thread asked,
/// and every thread keeps its own copy of the freed space.
///
/// Call this before any other thread starts. Allocator settings the owner put
/// in the environment are left alone.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
pub(crate) fn return_large_frees() {
    if std::env::vars_os().any(|(name, value)| tunes_glibc(&name, &value)) {
        return;
    }
    // SAFETY: mallopt only changes glibc's own settings, and no other thread
    // is running yet. If it refuses a value, the default stays in place.
    unsafe {
        libc::mallopt(libc::M_MMAP_THRESHOLD, MMAP_THRESHOLD_BYTES);
        libc::mallopt(libc::M_TRIM_THRESHOLD, TRIM_THRESHOLD_BYTES);
    }
}

/// Other C libraries do not adjust the size as they run.
#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
pub(crate) fn return_large_frees() {}

/// Whether an environment variable sets one of glibc's malloc options.
/// `mallopt` would override it, because glibc reads these at process start.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
fn tunes_glibc(name: &std::ffi::OsStr, value: &std::ffi::OsStr) -> bool {
    let name = name.to_string_lossy();
    name.starts_with("MALLOC_")
        || (name == "GLIBC_TUNABLES" && value.to_string_lossy().contains("glibc.malloc."))
}

#[cfg(all(test, target_os = "linux", target_env = "gnu"))]
mod tests {
    use super::tunes_glibc;

    #[test]
    fn only_malloc_settings_count_as_the_owners_tuning() {
        for (name, value, expected) in [
            ("MALLOC_MMAP_THRESHOLD_", "33554432", true),
            ("MALLOC_ARENA_MAX", "2", true),
            (
                "GLIBC_TUNABLES",
                "glibc.cpu.hwcaps=-AVX2:glibc.malloc.arena_max=2",
                true,
            ),
            ("GLIBC_TUNABLES", "glibc.cpu.hwcaps=-AVX2", false),
            ("PATH", "/opt/glibc.malloc.tools", false),
        ] {
            assert_eq!(
                tunes_glibc(name.as_ref(), value.as_ref()),
                expected,
                "{name}={value}"
            );
        }
    }
}
