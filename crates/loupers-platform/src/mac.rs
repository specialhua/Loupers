use super::*;
use std::ffi::{c_char, CStr, CString};
extern "C" {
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
