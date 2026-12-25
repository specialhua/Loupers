mod fast;
pub use fast::{inspect, inspect_with_rules};
pub mod cache;
mod extract;
pub mod fixtures;
mod raw;
pub use raw::{full_estimate, Estimate};
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Source {
    #[default]
    Rendered,
    Embedded,
    Companion,
    Half,
    Sensor,
}
pub struct Frame {
    pub image: DecodedImage,
    pub source: Source,
    pub warning: Option<String>,
}
impl Frame {
    fn new(image: DecodedImage, source: Source) -> Self {
        Self {
            image,
            source,
            warning: None,
        }
    }
}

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
fn sensor(
    p: &Path,
    half: bool,
    max_dim: Option<u32>,
    confirmed: Option<u64>,
) -> Result<DecodedImage, String> {
    let _permit = RAW_GATE.lock().unwrap_or_else(|e| e.into_inner());
    // Hold RAW_GATE across LibRaw decode and any downsampling so large
    // intermediate buffers never overlap across pool threads.
    raw::Raw::new()?.decode_scaled(p, half, max_dim, confirmed)
}
pub fn decode_full_demosaic(p: &Path) -> Result<DecodedImage, String> {
    detail(p, None, Some(u64::MAX), None, None, RawPreview::Auto).map(|f| f.image)
}
fn high_res(data: &[u8], o: u8, explicit: bool) -> Option<DynamicImage> {
    let reader = || ImageReader::with_format(std::io::Cursor::new(data), image::ImageFormat::Jpeg);
    let (w, h) = reader().into_dimensions().ok()?;
    if !explicit && w.max(h) < 1920 {
        return None;
    }
    // Decode straight into a single RGBA surface. zune is also the image
    // crate's JPEG backend, but going through RGB allocates another full frame.
    use zune_core::{bytestream::ZCursor, colorspace::ColorSpace, options::DecoderOptions};
    let pixels = w as u64 * h as u64;
    if pixels > 224_000_000 / 4 {
        return None;
    }
    let options = DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::RGBA);
    let mut decoder = zune_jpeg::JpegDecoder::new_with_options(ZCursor::new(data), options);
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
    oriented(out, w, h, rotation.unwrap_or(Orientation::NoTransforms))
}

// A quarter turn via DynamicImage would allocate a second full RGBA frame.
// Walk the permutation in place with just one visited bit per pixel.
fn oriented(mut out: Vec<u8>, w: u32, h: u32, rotation: Orientation) -> Option<DynamicImage> {
    use Orientation::*;
    if matches!(
        rotation,
        Rotate90 | Rotate270 | Rotate90FlipH | Rotate270FlipH
    ) {
        let (width, height) = (w as usize, h as usize);
        let pixels = out.as_chunks_mut::<4>().0;
        let mut seen = vec![0u64; pixels.len().div_ceil(64)];
        for start in 0..pixels.len() {
            if seen[start / 64] & (1 << (start % 64)) != 0 {
                continue;
            }
            let mut i = start;
            let mut pixel = pixels[i];
            loop {
                seen[i / 64] |= 1 << (i % 64);
                let (x, y) = (i % width, i / width);
                let row = if matches!(rotation, Rotate90 | Rotate90FlipH) {
                    x
                } else {
                    width - 1 - x
                };
                let col = if matches!(rotation, Rotate90 | Rotate270FlipH) {
                    height - 1 - y
                } else {
                    y
                };
                i = row * height + col;
                std::mem::swap(&mut pixels[i], &mut pixel);
                if i == start {
                    break;
                }
            }
        }
        return Some(DynamicImage::ImageRgba8(image::RgbaImage::from_raw(
            h, w, out,
        )?));
    }
    let mut img = DynamicImage::ImageRgba8(image::RgbaImage::from_raw(w, h, out)?);
    img.apply_orientation(rotation);
    Some(img)
}
#[test]
fn jpeg_orientation_matches_reference() {
    for (w, h) in [(1, 7), (5, 3), (4, 4), (8, 11)] {
        for o in 1..=8 {
            let rotation = Orientation::from_exif(o).unwrap();
            let data: Vec<_> = (0..w * h * 4).map(|i| i as u8).collect();
            let mut expected =
                DynamicImage::ImageRgba8(image::RgbaImage::from_raw(w, h, data.clone()).unwrap());
            expected.apply_orientation(rotation);
            assert_eq!(oriented(data, w, h, rotation).unwrap(), expected);
        }
    }
}

fn resized(mut img: DynamicImage, n: u32) -> DecodedImage {
    if img.width().max(img.height()) > n {
        img = img.thumbnail(n, n);
    }
    rgba(img)
}

fn embedded_preview(p: &Path, dim: Option<u32>, explicit: bool) -> Option<Frame> {
    let (data, o) = extract::embedded(p).ok()?;
    let data = data?;
    let img = match dim {
        Some(n) => resized(fast::bytes(&data, n, o)?, n),
        None => rgba(high_res(&data, o, explicit)?),
    };
    Some(Frame::new(img, Source::Embedded))
}

fn companion_preview(
    p: &Path,
    pair: Option<&Path>,
    dim: Option<u32>,
    explicit: bool,
) -> Option<Frame> {
    use std::io::Read;
    let mut candidates = pair.map(Path::to_owned).into_iter().chain(
        ["JPG", "jpg", "JPEG", "jpeg"]
            .into_iter()
            .filter(|_| pair.is_none())
            .map(|ext| p.with_extension(ext)),
    );
    candidates.find_map(|path| {
        let meta = std::fs::symlink_metadata(&path).ok()?;
        if !meta.is_file() {
            return None;
        }
        let img = match dim {
            Some(n) => resized(fast::file(&path, n)?, n),
            None => {
                if meta.len() > 32 << 20 {
                    return None;
                }
                let mut data = Vec::new();
                std::fs::File::open(&path)
                    .ok()?
                    .take(32 << 20)
                    .read_to_end(&mut data)
                    .ok()?;
                rgba(high_res(&data, 0, explicit)?)
            }
        };
        Some(Frame::new(img, Source::Companion))
    })
}

fn raw_preview(
    p: &Path,
    dim: Option<u32>,
    pair: Option<&Path>,
    preference: RawPreview,
) -> Result<Frame, String> {
    if dim == Some(0) {
        return Err("zero dimension".into());
    }
    use RawPreview::*;
    // Explicit JPEG choices allow a smaller image while retaining size/buffer limits.
    // Auto still prefers a suitable JPEG, then budgeted half-size RAW.
    let order = match preference {
        Auto | Embedded => [Embedded, Companion, Half],
        Companion => [Companion, Embedded, Half],
        Half => [Half, Embedded, Companion],
    };
    let mut backup: Option<Frame> = None;
    let mut error = None;
    for choice in order {
        let explicit = choice == preference;
        let frame = match choice {
            Embedded => embedded_preview(p, dim, explicit),
            Companion => companion_preview(p, pair, dim, explicit),
            Half => match sensor(p, true, dim, None) {
                Ok(img) => return Ok(Frame::new(img, Source::Half)),
                Err(e) => {
                    error = Some(e);
                    continue;
                }
            },
            Auto => unreachable!(),
        };
        let Some(frame) = frame else { continue };
        let long = frame.image.width.max(frame.image.height);
        if explicit || dim.is_none_or(|n| long >= n) {
            return Ok(frame);
        }
        if backup
            .as_ref()
            .is_none_or(|old| old.image.width.max(old.image.height) < long)
        {
            backup = Some(frame);
        }
    }
    if let Some(mut frame) = backup {
        frame.warning = error;
        Ok(frame)
    } else {
        Err(error.unwrap_or_else(|| "No usable RAW preview".into()))
    }
}

fn detail(
    p: &Path,
    platform: Option<&dyn Thumbnail>,
    confirmed: Option<u64>,
    stats: Option<&DetailStats>,
    pair: Option<&Path>,
    preference: RawPreview,
) -> Result<Frame, String> {
    let _permit = FULL_GATE.lock().unwrap_or_else(|e| e.into_inner());
    if catalog::RAW.contains(&catalog::ext(p).as_str()) {
        let frame = if confirmed.is_some() {
            Frame::new(sensor(p, false, None, confirmed)?, Source::Sensor)
        } else {
            raw_preview(p, None, pair, preference)?
        };
        if let Some(s) = stats {
            let counter = match frame.source {
                Source::Embedded => &s.embedded_full,
                Source::Companion => &s.companion_full,
                Source::Half => &s.libraw_half_full,
                Source::Sensor => &s.libraw_full_demosaic,
                Source::Rendered => unreachable!(),
            };
            counter.fetch_add(1, Ordering::Relaxed);
        }
        return Ok(frame);
    }
    if let Some(host) = platform {
        if let Ok(img) = host.scaled(p, 0) {
            if let Some(s) = stats {
                s.rendered_full.fetch_add(1, Ordering::Relaxed);
            }
            return Ok(Frame::new(img, Source::Rendered));
        }
    }
    let img = load(p, None)?;
    if let Some(s) = stats {
        s.rendered_full.fetch_add(1, Ordering::Relaxed);
    }
    Ok(Frame::new(img, Source::Rendered))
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
    let ext = catalog::ext(p);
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
        let mut reader = ImageReader::open(p).map_err(|e| e.to_string())?;
        if dim.is_some() {
            let mut limits = image::Limits::default();
            limits.max_alloc = Some(64 << 20);
            reader.limits(limits);
            let mut dec = reader.into_decoder().map_err(|e| e.to_string())?;
            let (w, h) = dec.dimensions();
            // Allow for orientation and thumbnail conversion before allocating a frame.
            check_thumbnail(w, h, dec.total_bytes())?;
            let orientation = dec.orientation().map_err(|e| e.to_string())?;
            let mut im = DynamicImage::from_decoder(dec).map_err(|e| e.to_string())?;
            im.apply_orientation(orientation);
            im
        } else {
            decode(reader, 0).map_err(|e| e.to_string())?
        }
    } else {
        return Err(format!("Unsupported image format: {ext}"));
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
fn check_thumbnail(w: u32, h: u32, bytes: u64) -> Result<(), String> {
    if w == 0
        || h == 0
        || bytes.max(u64::from(w).saturating_mul(h.into()).saturating_mul(4)) > 32 << 20
    {
        return Err(format!("Thumbnail {w}×{h} exceeds 64 MiB working budget"));
    }
    Ok(())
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
        if catalog::RAW.contains(&catalog::ext(p).as_str()) {
            return raw_preview(p, Some(n), None, RawPreview::Auto).map(|f| f.image);
        }
        load(p, Some(n))
    }
    fn decode_full_res(&self, p: &Path) -> Result<DecodedImage, String> {
        detail(p, None, None, None, None, RawPreview::Auto).map(|f| f.image)
    }
}
fn preview(
    path: &Path,
    n: u32,
    platform: Option<&dyn Thumbnail>,
    pair: Option<&Path>,
    preference: RawPreview,
) -> Result<Frame, String> {
    let ext = catalog::ext(path);
    let raw = catalog::RAW.contains(&ext.as_str());
    if n == 256 {
        if let Some(img) = fast::small(path) {
            return Ok(Frame::new(
                resized(img, n),
                if raw {
                    Source::Embedded
                } else {
                    Source::Rendered
                },
            ));
        }
        if raw {
            if let Some(img) = pair.and_then(fast::small) {
                return Ok(Frame::new(resized(img, n), Source::Companion));
            }
        }
    }
    if raw {
        return raw_preview(path, Some(n), pair, preference);
    }
    let embedded = matches!(ext.as_str(), "tif" | "tiff")
        .then(|| {
            let (data, o) = extract::embedded(path).ok()?;
            Some(resized(fast::bytes(&data?, n, o)?, n))
        })
        .flatten();
    embedded
        .or_else(|| platform?.scaled(path, n).ok())
        .map(Ok)
        .unwrap_or_else(|| load(path, Some(n)))
        .map(|img| Frame::new(img, Source::Rendered))
}
pub type Output = (Job, Result<Frame, String>);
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
                        let r = if n == 0 {
                            let before = stats.embedded_full.load(Ordering::Relaxed);
                            let res = detail(
                                &j.path,
                                platform.as_deref(),
                                j.confirmed_bytes.or(demosaic.then_some(u64::MAX)),
                                Some(&stats),
                                j.companion.as_deref(),
                                j.raw_preview,
                            );
                            let after = stats.embedded_full.load(Ordering::Relaxed);
                            if after > before {
                                embedded.fetch_add(after - before, Ordering::Relaxed);
                            }
                            res
                        } else {
                            preview(
                                &j.path,
                                n,
                                platform.as_deref(),
                                j.companion.as_deref(),
                                j.raw_preview,
                            )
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

#[test]
fn thumbnail_budget_counts_bit_depth_and_orientation_scratch() {
    assert!(check_thumbnail(2048, 2048, 32 << 20).is_ok());
    assert!(check_thumbnail(2048, 2048, 64 << 20).is_err());
    assert!(check_thumbnail(8000, 5100, 40_800_000).is_err());
    assert!(check_thumbnail(u32::MAX, u32::MAX, u64::MAX).is_err());
}
