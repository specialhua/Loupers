mod fast;
pub use fast::inspect;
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
thread_local! {static RAW:raw::Raw=raw::Raw::new();}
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
        RAW.with(|r| r.decode(p, half || dim.is_some()))?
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
        load(p, None)
    }
}
pub type Output = (Job, Result<DecodedImage, String>);
pub struct Pool {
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
        half: bool,
    ) -> Self {
        let wake = Arc::new(wake);
        let queue = Arc::new(Scheduler::default());
        let (tx, rx) = mpsc::sync_channel(8);
        let threads = (0..count.clamp(1, 16))
            .map(|_| {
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
                        let r = if n == 256 {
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
                                if (!catalog::RAW.contains(&ext.as_str()) || n > 0 && ext != "dng")
                                    && !matches!(ext.as_str(), "tif" | "tiff")
                                {
                                    if let Ok(img) = platform.scaled(&j.path, n) {
                                        return Ok(img);
                                    }
                                }
                            }
                            load_mode(&j.path, (n > 0).then_some(n), half)
                        });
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
        Self { queue, rx, threads }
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
