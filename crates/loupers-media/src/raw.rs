use loupers_core::DecodedImage;
use std::{
    ffi::{c_char, c_int, c_void, CString},
    path::Path,
};
type Handle = *mut c_void;
const MAX_RGBA_BYTES: u64 = 1 << 30;
extern "C" {
    fn loupers_raw_sizes(p: Handle, dims: *mut u32, limit_mb: u32);
    fn loupers_raw_config(p: Handle, half: c_int);
    fn loupers_raw_format(
        p: Handle,
        w: *mut c_int,
        h: *mut c_int,
        colors: *mut c_int,
        bps: *mut c_int,
    ) -> c_int;
    fn loupers_raw_copy_rgb(p: Handle, dst: *mut c_void, stride: c_int) -> c_int;
    fn libraw_init(flags: u32) -> Handle;
    fn libraw_close(p: Handle);
    fn libraw_recycle(p: Handle);
    fn libraw_recycle_datastream(p: Handle);
    fn libraw_open_file(p: Handle, path: *const c_char) -> c_int;
    fn libraw_unpack(p: Handle) -> c_int;
    fn libraw_dcraw_process(p: Handle) -> c_int;
}

// Buffer limits, excluding UI, allocator and GPU overhead. Keep room for
// a 40.8 MP mosaic at half size and a 100 MP mosaic in explicit mode.
fn budget(half: bool) -> u64 {
    if half {
        224_000_000
    } else {
        1_500_000_000
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Estimate {
    pub width: u32,
    pub height: u32,
    pub bytes: u64,
}
fn estimate([rw, rh, w, h, bpp]: [u32; 5], half: bool) -> Result<Estimate, String> {
    if [rw, rh, w, h].iter().any(|&n| n == 0 || n > 32768) {
        return Err("Unsafe RAW dimensions".into());
    }
    let sensor = u64::from(rw) * u64::from(rh) * u64::from(bpp);
    let divisor = if half { 2 } else { 1 };
    let pixels = u64::from(w.div_ceil(divisor)) * u64::from(h.div_ceil(divisor));
    let bytes = sensor + pixels * (8 + 4);
    if bytes > budget(half) || pixels * 4 > 512 << 20 {
        return Err(format!(
            "RAW {}×{} needs ~{} MB, buffer limit {} MB",
            rw,
            rh,
            bytes.div_ceil(1_000_000),
            budget(half) / 1_000_000
        ));
    }
    Ok(Estimate {
        width: rw,
        height: rh,
        bytes,
    })
}
pub fn full_estimate(path: &Path) -> Result<Estimate, String> {
    Raw::new()?.open(path, false)
}
#[test]
fn raw_buffer_limits() {
    let dims = [8000, 5100, 8000, 5100, 2];
    assert_eq!(estimate(dims, true).unwrap().bytes, 204_000_000);
    assert_eq!(estimate(dims, false).unwrap().bytes, 571_200_000);
    assert!(estimate([10000, 6100, 10000, 6100, 2], true).is_err());
    assert!(estimate([10000, 10000, 10000, 10000, 2], false).is_ok());
    assert!(estimate([32768; 5], false).is_err());
    assert!(estimate([0; 5], true).is_err());
}
pub struct Raw(Handle);
impl Drop for Raw {
    fn drop(&mut self) {
        unsafe { libraw_close(self.0) }
    }
}
fn expand_rgb_rows_in_place(buf: &mut [u8], width: usize) {
    for row in buf.chunks_exact_mut(width * 4) {
        for x in (0..width).rev() {
            let src = x * 3;
            let dst = x * 4;
            let r = row[src];
            let g = row[src + 1];
            let b = row[src + 2];
            row[dst] = r;
            row[dst + 1] = g;
            row[dst + 2] = b;
            row[dst + 3] = 255;
        }
    }
}
fn downsample_rgb_to_rgba(rgb: &[u8], w: usize, h: usize, max_dim: u32) -> DecodedImage {
    let scale = max_dim as f64 / w.max(h) as f64;
    let tw = ((w as f64 * scale).round() as usize)
        .max(1)
        .min(max_dim as usize);
    let th = ((h as f64 * scale).round() as usize)
        .max(1)
        .min(max_dim as usize);
    let mut out = vec![0u8; tw * th * 4];
    for ty in 0..th {
        let y0 = ty * h / th;
        let y1 = (((ty + 1) * h).div_ceil(th)).min(h).max(y0 + 1);
        for tx in 0..tw {
            let x0 = tx * w / tw;
            let x1 = (((tx + 1) * w).div_ceil(tw)).min(w).max(x0 + 1);
            let (mut r, mut g, mut b, mut n) = (0u64, 0u64, 0u64, 0u64);
            for y in y0..y1 {
                let row = y * w * 3;
                for x in x0..x1 {
                    let p = row + x * 3;
                    r += rgb[p] as u64;
                    g += rgb[p + 1] as u64;
                    b += rgb[p + 2] as u64;
                    n += 1;
                }
            }
            let dst = (ty * tw + tx) * 4;
            out[dst] = (r / n) as u8;
            out[dst + 1] = (g / n) as u8;
            out[dst + 2] = (b / n) as u8;
            out[dst + 3] = 255;
        }
    }
    DecodedImage {
        width: tw as u32,
        height: th as u32,
        rgba8: out,
    }
}
impl Raw {
    pub fn new() -> Result<Self, String> {
        let p = unsafe { libraw_init(0) };
        if p.is_null() {
            return Err("LibRaw allocation failed".into());
        }
        Ok(Self(p))
    }
    fn open(&self, path: &Path, half: bool) -> Result<Estimate, String> {
        let name = CString::new(path.as_os_str().as_encoded_bytes()).map_err(|e| e.to_string())?;
        let mut dims = [0; 5];
        unsafe {
            let rc = libraw_open_file(self.0, name.as_ptr());
            if rc != 0 {
                return Err(format!("LibRaw open error {rc}"));
            }
            loupers_raw_sizes(self.0, dims.as_mut_ptr(), (budget(half) >> 20) as u32);
        }
        estimate(dims, half)
    }
    /// Decode directly into a single RGBA buffer without allocating a LibRaw
    /// `mem_image` or intermediate `RgbImage`. When `max_dim` requires
    /// downsampling, copies packed RGB (3 Bpp), recycles LibRaw first, then
    /// box-downsamples directly to the small RGBA output so large buffers
    /// never escape `RAW_GATE`.
    pub fn decode_scaled(
        &self,
        path: &Path,
        half: bool,
        max_dim: Option<u32>,
        confirmed: Option<u64>,
    ) -> Result<DecodedImage, String> {
        if max_dim == Some(0) {
            return Err("zero dimension".into());
        }
        let estimate = self.open(path, half)?;
        if !half && confirmed.is_none_or(|limit| estimate.bytes > limit) {
            return Err("RAW estimate changed; confirm again".into());
        }
        unsafe {
            let p = self.0;
            let check = |n| {
                if n == 0 {
                    Ok(())
                } else {
                    Err(format!("LibRaw error {n}"))
                }
            };
            let copied = (|| -> Result<(u32, u32, Vec<u8>, bool), String> {
                loupers_raw_config(p, half as c_int);
                check(libraw_unpack(p))?;
                libraw_recycle_datastream(p);
                check(libraw_dcraw_process(p))?;
                let (mut w, mut h, mut colors, mut bps) = (0, 0, 0, 0);
                check(loupers_raw_format(p, &mut w, &mut h, &mut colors, &mut bps))?;
                if w <= 0 || h <= 0 || colors != 3 || bps != 8 {
                    return Err("invalid RGB bitmap".into());
                }
                let (w_u32, h_u32) = (w as u32, h as u32);
                let scale_down = max_dim.is_some_and(|n| w_u32.max(h_u32) > n);
                let bpp: u64 = if scale_down { 3 } else { 4 };
                let stride = (w_u32 as u64)
                    .checked_mul(bpp)
                    .ok_or_else(|| "invalid RGB bitmap".to_string())?;
                let total = stride
                    .checked_mul(h_u32 as u64)
                    .ok_or_else(|| "invalid RGB bitmap".to_string())?;
                if total > MAX_RGBA_BYTES.min(budget(half)).min(512 << 20)
                    || stride > c_int::MAX as u64
                {
                    return Err("bitmap exceeds safety limit".into());
                }
                let mut buf = vec![0u8; total as usize];
                check(loupers_raw_copy_rgb(
                    p,
                    buf.as_mut_ptr().cast::<c_void>(),
                    stride as c_int,
                ))?;
                Ok((w_u32, h_u32, buf, scale_down))
            })();
            // Free LibRaw's processed 4×u16 image before touching output rows.
            libraw_recycle(p);
            let (width, height, mut buf, scale_down) = copied?;
            if scale_down {
                let target = max_dim.unwrap();
                Ok(downsample_rgb_to_rgba(
                    &buf,
                    width as usize,
                    height as usize,
                    target,
                ))
            } else {
                expand_rgb_rows_in_place(&mut buf, width as usize);
                Ok(DecodedImage {
                    width,
                    height,
                    rgba8: buf,
                })
            }
        }
    }
}

#[cfg(test)]
#[test]
fn in_place_rgb_to_rgba_and_downsample_preserve_pixels() {
    // 3x2 image, RGB packed at the start of each 12-byte RGBA row.
    let mut buf = vec![
        10, 20, 30, 40, 50, 60, 70, 80, 90, 0, 0, 0, // row 0
        1, 2, 3, 4, 5, 6, 7, 8, 9, 0, 0, 0, // row 1
    ];
    expand_rgb_rows_in_place(&mut buf, 3);
    assert_eq!(
        buf,
        vec![
            10, 20, 30, 255, 40, 50, 60, 255, 70, 80, 90, 255, // row 0
            1, 2, 3, 255, 4, 5, 6, 255, 7, 8, 9, 255, // row 1
        ]
    );
    // 4x2 uniform RGB downsampled to max_dim=2 yields 2x1 RGBA with identical color.
    let rgb = [120u8, 180, 240].repeat(8);
    let ds = downsample_rgb_to_rgba(&rgb, 4, 2, 2);
    assert_eq!((ds.width, ds.height), (2, 1));
    assert_eq!(ds.rgba8, vec![120, 180, 240, 255, 120, 180, 240, 255]);
}
