use image::{DynamicImage, RgbImage};
use std::{
    ffi::{c_char, c_void, CString},
    path::Path,
};
type Handle = *mut c_void;
#[repr(C)]
struct Bitmap {
    kind: i32,
    height: u16,
    width: u16,
    colors: u16,
    bits: u16,
    size: u32,
    data: [u8; 0],
}
extern "C" {
    fn loupers_raw_config(p: Handle, half: i32);
    fn libraw_init(flags: u32) -> Handle;
    fn libraw_close(p: Handle);
    fn libraw_recycle(p: Handle);
    fn libraw_open_file(p: Handle, path: *const c_char) -> i32;
    fn libraw_unpack(p: Handle) -> i32;
    fn libraw_dcraw_process(p: Handle) -> i32;
    fn libraw_dcraw_make_mem_image(p: Handle, err: *mut i32) -> *mut Bitmap;
    fn libraw_dcraw_clear_mem(b: *mut Bitmap);
}
pub struct Raw(Handle);
impl Drop for Raw {
    fn drop(&mut self) {
        unsafe { libraw_close(self.0) }
    }
}
impl Raw {
    pub fn new() -> Self {
        let p = unsafe { libraw_init(0) };
        assert!(!p.is_null());
        Self(p)
    }
    pub fn decode(&self, path: &Path, half: bool) -> Result<DynamicImage, String> {
        let name = CString::new(path.as_os_str().as_encoded_bytes()).map_err(|e| e.to_string())?;
        // Handle never leaves this worker. Copy before releasing the C allocation.
        unsafe {
            let p = self.0;
            let out = (|| {
                let check = |n| {
                    if n == 0 {
                        Ok(())
                    } else {
                        Err(format!("LibRaw error {n}"))
                    }
                };
                check(libraw_open_file(p, name.as_ptr()))?;
                loupers_raw_config(p, half as i32);
                check(libraw_unpack(p))?;
                check(libraw_dcraw_process(p))?;
                let mut err = 0;
                let b = libraw_dcraw_make_mem_image(p, &mut err);
                if b.is_null() {
                    return Err(format!("LibRaw bitmap {err}"));
                }
                let (w, h) = ((*b).width as u32, (*b).height as u32);
                let result = if (*b).kind == 2
                    && (*b).bits == 8
                    && (*b).colors == 3
                    && (*b).size as u64 == w as u64 * h as u64 * 3
                    && (*b).size <= 1 << 30
                {
                    let bytes = std::slice::from_raw_parts((*b).data.as_ptr(), (*b).size as usize);
                    RgbImage::from_raw(w, h, bytes.to_vec()).map(DynamicImage::ImageRgb8)
                } else {
                    None
                };
                libraw_dcraw_clear_mem(b);
                result.ok_or("invalid RGB bitmap".into())
            })();
            libraw_recycle(p);
            out
        }
    }
}
