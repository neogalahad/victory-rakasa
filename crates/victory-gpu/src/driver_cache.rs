//! NVIDIA mapped shader-cache working-set trimming, after Kumquat7/VIctory-Fork-exe.
//! Keep disk cache and mappings intact; never trim title or private allocations.
//! Unlike that fork, default to pressure-only and wait until startup has finished.
use std::sync::Once;

fn wants_trim(mode: &str, limited: bool, pressure: bool) -> bool {
    match mode { "trim" => true, "keep" | "0" => false, _ => limited && pressure }
}
fn cache_path(path: &str) -> bool {
    path.to_ascii_lowercase().contains("\\nvidia\\dxcache\\")
}
pub(crate) fn start() {
    static START: Once = Once::new();
    START.call_once(|| {
        let mode = std::env::var("VICTORY_DRIVER_CACHE").unwrap_or_else(|_| "pressure".into());
        if mode == "keep" || mode == "0" { return; }
        let _ = std::thread::Builder::new().name("victory-cache-trim".into()).spawn(move || loop {
            std::thread::sleep(std::time::Duration::from_secs(120));
            if wants_trim(&mode, crate::residency::limited_host_ram(), crate::residency::pressured()) {
                let (views, bytes) = trim_views();
                if views != 0 { tracing::info!(views, mapped_mib = bytes >> 20,
                    "NVIDIA disk-cache views offered for working-set trimming (not measured freed RAM)"); }
            }
        });
    });
}
fn trim_views() -> (usize, usize) {
    use std::ffi::c_void;
    use windows_sys::Win32::System::{Memory::{MEM_COMMIT, MEM_MAPPED, MEMORY_BASIC_INFORMATION, VirtualQuery, VirtualUnlock},
        ProcessStatus::GetMappedFileNameW, Threading::GetCurrentProcess};
    let (mut at, mut views, mut bytes) = (0usize, 0usize, 0usize);
    loop {
        // SAFETY: initialized output for a query of this process's own address space.
        let mut m: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: VirtualQuery does not dereference the queried address.
        if unsafe { VirtualQuery(at as *const c_void, &mut m, size_of::<MEMORY_BASIC_INFORMATION>()) } == 0 { break; }
        let base = m.BaseAddress as usize;
        if m.State == MEM_COMMIT && m.Type == MEM_MAPPED && m.RegionSize >= 64 << 20 {
            let mut name = [0u16; 32768];
            // SAFETY: valid output buffer, querying only this process.
            let n = unsafe { GetMappedFileNameW(GetCurrentProcess(), m.BaseAddress, name.as_mut_ptr(), name.len() as u32) } as usize;
            if n > 0 && n < name.len() && cache_path(&String::from_utf16_lossy(&name[..n])) {
                // SAFETY: only a committed mapped NVIDIA disk-cache region. Windows removes
                // unlocked pages from the working set even when it returns ERROR_NOT_LOCKED.
                // No unmap, write, cache disable or deletion is performed.
                unsafe { VirtualUnlock(m.BaseAddress, m.RegionSize); }
                views += 1; bytes += m.RegionSize;
            }
        }
        let Some(next) = base.checked_add(m.RegionSize).filter(|&next| next > at) else { break; };
        at = next;
    }
    (views, bytes)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn pressure_policy_keeps_cache_resident_without_pressure() {
        assert!(!wants_trim("pressure", true, false));
        assert!(!wants_trim("pressure", false, true));
        assert!(wants_trim("pressure", true, true));
        assert!(wants_trim("trim", false, false));
        assert!(!wants_trim("keep", true, true));
        assert!(!wants_trim("0", true, true));
    }
    #[test] fn only_nvidia_disk_cache_paths_are_selected() {
        assert!(cache_path(r"\Device\HarddiskVolume3\Users\a\NVIDIA\DXCache\a.bin"));
        for p in [r"C:\game\texture.bin", r"C:\NVIDIA\DXCacheBackup\a", r"C:\NVIDIA\other\a"] { assert!(!cache_path(p)); }
    }
}
