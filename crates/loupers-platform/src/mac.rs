use super::*;
use std::ffi::{c_char, CStr, CString};
extern "C" {
    fn im_attributes(a: i32, b: i32) -> bool;
    fn im_image(p: *const c_char, n: u32, w: *mut u32, h: *mut u32) -> *mut u8;
    fn im_read(p: *const c_char, r: *mut i32) -> *mut c_char;
    fn im_write(
        p: *const c_char,
        tmp: *const c_char,
        r: i32,
        l: *const c_char,
        d: *const c_char,
    ) -> i32;
    fn im_trash(p: *const c_char) -> *mut c_char;
    fn im_restore(a: *const c_char, b: *const c_char) -> i32;
    fn im_pick() -> *mut c_char;
    fn im_volume(
        p: *const c_char,
        local: *mut i32,
        internal: *mut i32,
        removable: *mut i32,
        secure_digital: *mut i32,
        name_out: *mut *mut c_char,
    ) -> i32;
}
fn path(p: &Path) -> Result<CString, String> {
    CString::new(p.as_os_str().as_encoded_bytes()).map_err(|e| e.to_string())
}
unsafe fn owned(p: *mut c_char) -> Result<Vec<u8>, String> {
    if p.is_null() {
        return Err("macOS operation failed".into());
    }
    let s = CStr::from_ptr(p).to_bytes().to_vec();
    libc::free(p.cast());
    Ok(s)
}
fn from_bytes(b: Vec<u8>) -> PathBuf {
    use std::os::unix::ffi::OsStringExt;
    std::ffi::OsString::from_vec(b).into()
}
pub fn trash(p: &Path) -> Result<PathBuf, String> {
    unsafe { owned(im_trash(path(p)?.as_ptr())).map(from_bytes) }
}
pub fn restore(a: &Path, b: &Path) -> Result<(), String> {
    if unsafe { im_restore(path(a)?.as_ptr(), path(b)?.as_ptr()) } == 0 {
        Err(format!("Could not restore {}", b.display()))
    } else {
        Ok(())
    }
}
pub fn pick() -> Option<PathBuf> {
    unsafe { owned(im_pick()).ok().map(from_bytes) }
}
pub fn volume(p: &Path) -> VolumeInfo {
    let Ok(cpath) = path(p) else {
        return VolumeInfo::offline();
    };
    let (mut local, mut internal, mut removable, mut secure_digital) = (-1, -1, -1, 0);
    let mut name_ptr: *mut c_char = std::ptr::null_mut();
    let online = unsafe {
        im_volume(
            cpath.as_ptr(),
            &mut local,
            &mut internal,
            &mut removable,
            &mut secure_digital,
            &mut name_ptr,
        )
    } != 0;
    let name = if !name_ptr.is_null() {
        unsafe { owned(name_ptr) }
            .ok()
            .map(|b| String::from_utf8_lossy(&b).trim().to_owned())
            .unwrap_or_default()
    } else {
        String::new()
    };
    if !online {
        return VolumeInfo::offline();
    }
    let tri = |v: i32| match v {
        1 => Some(true),
        0 => Some(false),
        _ => None,
    };
    let kind = classify_volume(VolumeFlags {
        local: tri(local),
        internal: tri(internal),
        removable: tri(removable),
        secure_digital: secure_digital != 0,
    });
    VolumeInfo {
        kind,
        name,
        online: true,
    }
}
impl Thumbnail for Host {
    fn scaled(&self, p: &Path, n: u32) -> Result<DecodedImage, String> {
        let (mut width, mut height) = (0, 0);
        unsafe {
            let data = im_image(path(p)?.as_ptr(), n, &mut width, &mut height);
            if data.is_null() {
                return Err("ImageIO decode failed".into());
            }
            let mut rgba8 =
                std::slice::from_raw_parts(data, width as usize * height as usize * 4).to_vec();
            libc::free(data.cast());
            for px in rgba8.chunks_exact_mut(4) {
                let a = px[3] as u16;
                if a != 255 && a != 0 {
                    for c in &mut px[..3] {
                        *c = ((*c as u16 * 255) / a).min(255) as u8
                    }
                }
            }
            Ok(DecodedImage {
                width,
                height,
                rgba8,
            })
        }
    }
}
impl Embedded for Host {
    fn preserve_attributes(&self, source: &Path, staged: &Path) -> Result<(), String> {
        use std::os::{fd::AsRawFd, unix::fs::OpenOptionsExt};
        let open = |p: &Path, write| {
            std::fs::OpenOptions::new()
                .read(true)
                .write(write)
                .custom_flags(libc::O_NOFOLLOW)
                .open(p)
                .map_err(|e| e.to_string())
        };
        let a = open(source, false)?;
        let b = open(staged, true)?;
        if unsafe { im_attributes(a.as_raw_fd(), b.as_raw_fd()) } {
            Ok(())
        } else {
            Err(format!(
                "Cannot safely replace {} (hard link, ACL or extended attributes)",
                source.display()
            ))
        }
    }
    fn read_native(&self, p: &Path) -> Result<Marks, String> {
        let mut r = 0;
        let label = unsafe { owned(im_read(path(p)?.as_ptr(), &mut r))? };
        Ok(Marks {
            rating: r as i8,
            label: String::from_utf8_lossy(&label).into_owned(),
        })
    }
    fn copy_native(&self, p: &Path, tmp: &Path, m: &Marks, d: &str) -> Result<(), String> {
        let label = CString::new(m.label.as_bytes()).map_err(|e| e.to_string())?;
        let date = CString::new(d).map_err(|e| e.to_string())?;
        if unsafe {
            im_write(
                path(p)?.as_ptr(),
                path(tmp)?.as_ptr(),
                m.rating as i32,
                label.as_ptr(),
                date.as_ptr(),
            )
        } == 0
        {
            Err("ImageIO cannot safely copy metadata for this image".into())
        } else {
            Ok(())
        }
    }
}

// Only map OS-managed font files. macOS installs new MobileAsset versions in
// separate directories. The mapping retains its vnode after a rename/unlink.
// egui holds a static borrow, so keep this one mapping for the process lifetime.
fn map(path: &Path) -> Option<&'static [u8]> {
    use std::{fs, os::fd::AsRawFd};
    let file = fs::File::open(path).ok()?;
    let meta = file.metadata().ok()?;
    let len = usize::try_from(meta.len()).ok()?;
    if !meta.is_file() || !(1..=256 << 20).contains(&len) {
        return None;
    }
    // SAFETY: immutable system font, read-only private pages, never unmapped.
    unsafe {
        let ptr = libc::mmap(
            std::ptr::null_mut(),
            len,
            libc::PROT_READ,
            libc::MAP_PRIVATE,
            file.as_raw_fd(),
            0,
        );
        if ptr == libc::MAP_FAILED || ptr.is_null() {
            return None;
        }
        Some(std::slice::from_raw_parts(ptr.cast(), len))
    }
}
pub(super) fn sfns() -> Option<&'static [u8]> {
    map(Path::new("/System/Library/Fonts/SFNS.ttf"))
}
pub(super) fn pingfang() -> Option<&'static [u8]> {
    use std::fs;
    if let Some(bytes) = map(Path::new("/System/Library/Fonts/PingFang.ttc")) {
        return Some(bytes);
    }
    for dir in fs::read_dir("/System/Library/AssetsV2").ok()?.flatten() {
        if !dir
            .file_name()
            .to_string_lossy()
            .starts_with("com_apple_MobileAsset_Font")
        {
            continue;
        }
        if let Ok(assets) = fs::read_dir(dir.path()) {
            for asset in assets.flatten() {
                if let Some(bytes) = map(&asset.path().join("AssetData/PingFang.ttc")) {
                    return Some(bytes);
                }
            }
        }
    }
    None
}
