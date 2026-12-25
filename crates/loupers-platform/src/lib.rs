use loupers_core::{catalog::Marks, xmp::Embedded, DecodedImage, Thumbnail};
use std::path::PathBuf;
#[cfg(target_os = "macos")]
mod mac;
mod services;
use loupers_core::PlatformServices;
pub use services::*;
use std::path::Path;
pub struct Host;
impl PlatformServices for Host {
    fn process_rss_bytes(&self) -> Option<u64> {
        #[cfg(target_os = "macos")]
        #[allow(deprecated)]
        // libc still exposes Darwin task_info and mach_task_self as a pair.
        unsafe {
            let mut info: libc::mach_task_basic_info = std::mem::zeroed();
            let mut n = libc::MACH_TASK_BASIC_INFO_COUNT;
            let rc = libc::task_info(
                libc::mach_task_self(),
                libc::MACH_TASK_BASIC_INFO,
                (&mut info as *mut libc::mach_task_basic_info).cast(),
                &mut n,
            );
            return (rc == 0).then_some(info.resident_size);
        }
        #[cfg(target_os = "linux")]
        {
            return std::fs::read_to_string("/proc/self/statm")
                .ok()?
                .split_whitespace()
                .nth(1)?
                .parse::<u64>()
                .ok()
                .map(|p| p * unsafe { libc::sysconf(libc::_SC_PAGESIZE) } as u64);
        }
        #[cfg(not(any(target_os = "macos", target_os = "linux")))]
        {
            None
        }
    }
    fn move_to_trash(&self, p: &Path) -> Result<(), String> {
        trash(vec![p.into()]).map(|_| ())
    }
    fn open_in_external_app(&self, p: &Path, id: Option<&str>) -> Result<(), String> {
        open(&[p.into()], id)
    }
}
#[cfg(unix)]
pub fn usage() -> (f64, u64) {
    unsafe {
        let mut r: libc::rusage = std::mem::zeroed();
        assert_eq!(libc::getrusage(libc::RUSAGE_SELF, &mut r), 0);
        let t = |v: libc::timeval| v.tv_sec as f64 + v.tv_usec as f64 / 1e6;
        (
            t(r.ru_utime) + t(r.ru_stime),
            r.ru_maxrss as u64 * if cfg!(target_os = "macos") { 1 } else { 1024 },
        )
    }
}
#[cfg(not(unix))]
pub fn usage() -> (f64, u64) {
    (f64::NAN, 0)
}

pub fn simplified_chinese() -> bool {
    static ZH: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ZH.get_or_init(|| {
        #[cfg(target_os = "macos")]
        {
            extern "C" {
                fn loupers_language() -> i32;
            }
            match unsafe { loupers_language() } {
                1 => return true,
                0 => return false,
                _ => {}
            }
        }
        ["LC_ALL", "LANG"]
            .into_iter()
            .filter_map(|k| std::env::var(k).ok())
            .find(|s| !s.is_empty())
            .is_some_and(|s| {
                let s = s.to_lowercase().replace('_', "-");
                s.starts_with("zh") && !["tw", "hk", "hant", "mo"].iter().any(|x| s.contains(x))
            })
    })
}
mod exclusive;
pub use exclusive::exclusive;

pub fn physical_footprint() -> Option<u64> {
    #[cfg(target_os = "macos")]
    {
        extern "C" {
            fn im_footprint() -> u64;
        }
        let bytes = unsafe { im_footprint() };
        (bytes > 0).then_some(bytes)
    }
    #[cfg(not(target_os = "macos"))]
    None
}

pub fn pingfang() -> Option<&'static [u8]> {
    #[cfg(target_os = "macos")]
    {
        static DATA: std::sync::OnceLock<Option<&'static [u8]>> = std::sync::OnceLock::new();
        *DATA.get_or_init(mac::pingfang)
    }
    #[cfg(not(target_os = "macos"))]
    None
}
pub fn sfns() -> Option<&'static [u8]> {
    #[cfg(target_os = "macos")]
    {
        static DATA: std::sync::OnceLock<Option<&'static [u8]>> = std::sync::OnceLock::new();
        *DATA.get_or_init(mac::sfns)
    }
    #[cfg(not(target_os = "macos"))]
    None
}
