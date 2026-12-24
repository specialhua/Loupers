mod fast;
pub use fast::{inspect, inspect_with_rules};
pub mod cache;
mod extract;
pub mod fixtures;
mod raw;
use image::{metadata::Orientation, DynamicImage, ImageDecoder, ImageReader};
use loupers_core::*;
use std::{
    path::Path,
    sync::{mpsc, Arc},
    thread,
};
pub struct Decoder;
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Mutex,
};
static FULL_GATE: Mutex<()> = Mutex::new(());
static RAW_GATE: Mutex<()> = Mutex::new(());
#[derive(Default)]
pub struct DetailStats {
    pub embedded_full: AtomicU64,
    pub companion_full: AtomicU64,
    pub libraw_half_full: AtomicU64,
    pub libraw_full_demosaic: AtomicU64,
    pub rendered_full: AtomicU64,
}
fn sensor(p: &Path, half: bool, max_dim: Option<u32>) -> Result<DecodedImage, String> {
    let _permit = RAW_GATE.lock().unwrap_or_else(|e| e.into_inner());
    // Hold RAW_GATE across LibRaw decode and any downsampling so large
    // intermediate buffers never overlap across pool threads.
    raw::Raw::new().decode_scaled(p, half, max_dim)
}
pub fn decode_full_demosaic(p: &Path) -> Result<DecodedImage, String> {
    detail(p, None, true, None)
}
fn high_res(p: &Path) -> Option<DynamicImage> {
    let (data, o) = extract::embedded(p).ok()?;
    let data = data?;
    let reader = || ImageReader::with_format(std::io::Cursor::new(&data), image::ImageFormat::Jpeg);
    let (w, h) = reader().into_dimensions().ok()?;
    if w.max(h) < 1920 {
        return None;
    }
    // Decode straight into a single RGBA surface. zune is also the image
    // crate's JPEG backend, but going through RGB allocates another full frame.
    use zune_core::{bytestream::ZCursor, colorspace::ColorSpace, options::DecoderOptions};
    let pixels = w as u64 * h as u64;
    if pixels > 100_000_000 {
        return None;
    }
    let options = DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::RGBA);
    let mut decoder =
        zune_jpeg::JpegDecoder::new_with_options(ZCursor::new(data.as_slice()), options);
    decoder.decode_headers().ok()?;
    if decoder.output_buffer_size() != Some(pixels as usize * 4) {
        return decode(reader(), o).ok();
    }
    let mut out = vec![0; pixels as usize * 4];
    if decoder.decode_into(&mut out).is_err() {
        drop(out);
        return decode(reader(), o).ok();
    }
    let rotation =
        Orientation::from_exif(o).or_else(|| reader().into_decoder().ok()?.orientation().ok());
    let mut img = DynamicImage::ImageRgba8(image::RgbaImage::from_raw(w, h, out)?);
    if let Some(rotation) = rotation {
        img.apply_orientation(rotation)
    }
    Some(img)
}
fn detail(
    p: &Path,
    platform: Option<&dyn Thumbnail>,
    demosaic: bool,
    stats: Option<&DetailStats>,
) -> Result<DecodedImage, String> {
    let _permit = FULL_GATE.lock().unwrap_or_else(|e| e.into_inner());

    let ext = catalog::ext(p);
    if catalog::RAW.contains(&ext.as_str()) {
        if !demosaic {
            if let Some(img) = high_res(p) {
                if let Some(s) = stats {
                    s.embedded_full.fetch_add(1, Ordering::Relaxed);
                }
                return Ok(rgba(img));
            }
            for suffix in ["JPG", "jpg", "JPEG", "jpeg"] {
                let pair = p.with_extension(suffix);
                if !pair.is_file() || pair.is_symlink() {
                    continue;
                }
                if let Some(host) = platform {
                    if let Ok(img) = host.scaled(&pair, 0) {
                        if img.width.max(img.height) >= 1920 {
                            if let Some(s) = stats {
                                s.companion_full.fetch_add(1, Ordering::Relaxed);
                            }
                            return Ok(img);
                        }
                    }
                }
                if let Ok(img) = load_mode(&pair, None, true) {
                    if img.width.max(img.height) >= 1920 {
                        if let Some(s) = stats {
                            s.companion_full.fetch_add(1, Ordering::Relaxed);
                        }
                        return Ok(img);
                    }
                }
            }
        }
        let img = sensor(p, !demosaic, None)?;
        if let Some(s) = stats {
            if demosaic {
                s.libraw_full_demosaic.fetch_add(1, Ordering::Relaxed);
            } else {
                s.libraw_half_full.fetch_add(1, Ordering::Relaxed);
            }
        }
        return Ok(img);
    }
    if let Some(host) = platform {
        if let Ok(img) = host.scaled(p, 0) {
            if let Some(s) = stats {
                s.rendered_full.fetch_add(1, Ordering::Relaxed);
            }
            return Ok(img);
        }
    }
    let img = load_mode(p, None, true)?;
    if let Some(s) = stats {
        s.rendered_full.fetch_add(1, Ordering::Relaxed);
    }
    Ok(img)
}
fn decode<R: std::io::BufRead + std::io::Seek>(
    r: ImageReader<R>,
    orientation: u8,
) -> Result<DynamicImage, image::ImageError> {
    let mut dec = r.into_decoder()?;
    let o = match Orientation::from_exif(orientation) {
        Some(o) => o,
        None => dec.orientation()?,
    };
    let mut img = DynamicImage::from_decoder(dec)?;
    img.apply_orientation(o);
    Ok(img)
}
fn load(p: &Path, dim: Option<u32>) -> Result<DecodedImage, String> {
    load_mode(p, dim, false)
}
fn load_mode(p: &Path, dim: Option<u32>, half: bool) -> Result<DecodedImage, String> {
    let ext = p
        .extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase();
    let embedded = dim.and_then(|n| {
        if n <= 256 {
            if let Some(img) = fast::small(p) {
                return Some(img);
            }
        }
        match ext.as_str() {
            "jpg" | "jpeg" | "raf" => fast::file(p, n),
            "png" => None,
            _ => {
                let (data, o) = extract::embedded(p).ok()?;
                fast::bytes(&data?, n, o)
            }
        }
    });
    let mut img = if let Some(img) = embedded {
        img
    } else if matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "tif" | "tiff") {
        if dim.is_some() && matches!(ext.as_str(), "jpg" | "jpeg") {
            return Err("Cannot decode JPEG within scaled budget".into());
        }
        decode(ImageReader::open(p).map_err(|e| e.to_string())?, 0).map_err(|e| e.to_string())?
    } else {
        return sensor(p, half || dim.is_some(), dim);
    };
    if let Some(n) = dim {
        if n == 0 {
            return Err("zero dimension".into());
        }
        if img.width().max(img.height()) > n {
            img = img.thumbnail(n, n)
        }
    }
    Ok(rgba(img))
}
fn rgba(img: DynamicImage) -> DecodedImage {
    DecodedImage {
        width: img.width(),
        height: img.height(),
        rgba8: img.into_rgba8().into_raw(),
    }
}
impl MediaDecoder for Decoder {
    fn extract_embedded_jpeg(&self, p: &Path) -> Result<Option<Vec<u8>>, String> {
        extract::embedded(p).map(|x| x.0).map_err(|e| e.to_string())
    }
    fn decode_thumbnail(&self, p: &Path, n: u32) -> Result<DecodedImage, String> {
        load(p, Some(n))
    }
    fn decode_full_res(&self, p: &Path) -> Result<DecodedImage, String> {
        detail(p, None, false, None)
    }
}
pub type Output = (Job, Result<DecodedImage, String>);
pub struct Pool {
    pub embedded_full: Arc<AtomicU64>,
    pub detail_stats: Arc<DetailStats>,
    pub queue: Arc<Scheduler>,
    pub rx: mpsc::Receiver<Output>,
    threads: Vec<thread::JoinHandle<()>>,
}
impl Pool {
    pub fn new(count: usize, wake: impl Fn() + Send + Sync + 'static) -> Self {
        Self::with_platform(count, wake, None, false)
    }
    pub fn with_platform(
        count: usize,
        wake: impl Fn() + Send + Sync + 'static,
        platform: Option<Arc<dyn Thumbnail>>,
        demosaic: bool,
    ) -> Self {
        let wake = Arc::new(wake);
        let queue = Arc::new(Scheduler::default());
        let (tx, rx) = mpsc::sync_channel(8);
        let embedded_full = Arc::<AtomicU64>::default();
        let detail_stats = Arc::<DetailStats>::default();
        let threads = (0..count.clamp(1, 16))
            .map(|_| {
                let embedded = embedded_full.clone();
                let stats = detail_stats.clone();
                let platform = platform.clone();
                let (q, tx, wake) = (queue.clone(), tx.clone(), wake.clone());
                thread::spawn(move || {
                    while let Some(j) = q.next() {
                        if !q.begin(&j) {
                            continue;
                        }
                        let n = match j.tier {
                            DecodeTier::Thumb256 => 256,
                            DecodeTier::Preview1024 => 1024,
                            DecodeTier::PreviewScreen => 1536,
                            DecodeTier::FullRes => 0,
                        };
                        let ext = catalog::ext(&j.path);
                        let r = if n == 0 {
                            let before = stats.embedded_full.load(Ordering::Relaxed);
                            let res = detail(&j.path, platform.as_deref(), demosaic, Some(&stats));
                            let after = stats.embedded_full.load(Ordering::Relaxed);
                            if after > before {
                                embedded.fetch_add(after - before, Ordering::Relaxed);
                            }
                            res
                        } else {
                            if n == 256 {
                                fast::small(&j.path).map(|im| {
                                    rgba(if im.width().max(im.height()) > 256 {
                                        im.thumbnail(256, 256)
                                    } else {
                                        im
                                    })
                                })
                            } else {
                                None
                            }
                            .map(Ok)
                            .unwrap_or_else(|| {
                                if ext == "raf" && n > 0 {
                                    if let Some(im) = fast::file(&j.path, n) {
                                        return Ok(rgba(im.thumbnail(n, n)));
                                    }
                                }
                                if let Some(ref platform) = platform {
                                    if (!catalog::RAW.contains(&ext.as_str())
                                        || n > 0 && ext != "dng")
                                        && !matches!(ext.as_str(), "tif" | "tiff")
                                    {
                                        if let Ok(img) = platform.scaled(&j.path, n) {
                                            return Ok(img);
                                        }
                                    }
                                }
                                load_mode(&j.path, Some(n), true)
                            })
                        };
                        if q.finish(&j) {
                            if tx.send((j, r)).is_err() {
                                break;
                            }
                            wake()
                        }
                    }
                })
            })
            .collect();
        Self {
            queue,
            rx,
            threads,
            embedded_full,
            detail_stats,
        }
    }
}
impl Drop for Pool {
    fn drop(&mut self) {
        self.queue.close();
        self.rx = mpsc::channel().1;
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
    }
}
pub mod similar;
