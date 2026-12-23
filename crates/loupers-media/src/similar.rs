use super::*;
use loupers_core::{
    burst::{BkTree, Graph},
    catalog::Photo,
};
use std::{
    collections::BTreeMap,
    sync::atomic::{AtomicBool, Ordering},
};
struct Feature {
    hash: u64,
    bins: [u16; 48],
    y: [u8; 4096],
}
impl Feature {
    fn new(img: DecodedImage) -> Self {
        let pixels = image::RgbaImage::from_raw(img.width, img.height, img.rgba8).unwrap();
        let small = image::imageops::resize(&pixels, 64, 64, image::imageops::FilterType::Triangle);
        let mut f = Self {
            hash: 0,
            bins: [0; 48],
            y: [0; 4096],
        };
        for (i, p) in small.pixels().enumerate() {
            for k in 0..3 {
                f.bins[16 * k + (p[k] >> 4) as usize] += 1
            }
            f.y[i] = ((77 * p[0] as u32 + 150 * p[1] as u32 + 29 * p[2] as u32) >> 8) as u8;
        }
        let gray = image::GrayImage::from_raw(64, 64, f.y.to_vec()).unwrap();
        let thumb = image::imageops::resize(&gray, 9, 8, image::imageops::FilterType::Triangle);
        for row in thumb.rows() {
            let v: Vec<_> = row.map(|p| p[0]).collect();
            for pair in v.windows(2) {
                f.hash = (f.hash << 1) | u64::from(pair[0] > pair[1])
            }
        }
        f
    }
    fn score(&self, b: &Self) -> f32 {
        let hist = self
            .bins
            .iter()
            .zip(b.bins)
            .map(|(&a, v)| a.min(v) as u32)
            .sum::<u32>() as f64
            / 12288.;
        // SSIM over 64 non-overlapping 8x8 windows.
        let mut sum = 0.;
        for y in (0..64).step_by(8) {
            for x in (0..64).step_by(8) {
                let (mut a1, mut b1, mut aa, mut bb, mut ab) = (0, 0, 0, 0, 0);
                for j in y..y + 8 {
                    for i in j * 64 + x..j * 64 + x + 8 {
                        let (a, b) = (self.y[i] as u32, b.y[i] as u32);
                        a1 += a;
                        b1 += b;
                        aa += a * a;
                        bb += b * b;
                        ab += a * b;
                    }
                }
                let (a, b) = (a1 as f64 / 64., b1 as f64 / 64.);
                let lum = (2. * a * b + 6.5025) / (a * a + b * b + 6.5025);
                let structure = (2. * (ab as f64 / 64. - a * b) + 58.5225)
                    / ((aa + bb) as f64 / 64. - a * a - b * b + 58.5225);
                sum += lum * structure;
            }
        }
        (0.8 * sum / 64. + 0.2 * hist).clamp(0., 1.) as f32
    }
}
use loupers_core::catalog::capture_seconds as timestamp;
pub fn detect(
    files: &[Photo],
    host: &dyn Thumbnail,
    stop: &AtomicBool,
    progress: impl Fn(usize),
) -> Option<Graph> {
    let mut tree = BkTree::default();
    let mut times = BTreeMap::new();
    let mut graph = Graph::new(files.len());
    let mut features = Vec::<(usize, Feature)>::new();
    for (i, p) in files.iter().enumerate() {
        if stop.load(Ordering::Relaxed) {
            return None;
        }
        if !p.video {
            let img = fast::small(&p.path).map(rgba).map(Ok).unwrap_or_else(|| {
                host.scaled(&p.path, 256)
                    .or_else(|_| Decoder.decode_thumbnail(&p.path, 256))
            });
            if let Ok(img) = img {
                let f = Feature::new(img);
                let mut candidates = tree.near(f.hash, 14);
                let t = timestamp(&p.info.date).or_else(|| timestamp(&inspect(&p.path).date));
                if let Some(t) = t {
                    candidates.extend(
                        times
                            .range((t - 6, 0)..=(t, usize::MAX))
                            .rev()
                            .take(5)
                            .map(|(&(_, k), _)| k),
                    );
                    candidates.extend(
                        times
                            .range((t + 1, 0)..=(t + 6, usize::MAX))
                            .take(5)
                            .map(|(&(_, k), _)| k),
                    );
                    times.insert((t, features.len()), ());
                }
                candidates.sort_unstable();
                candidates.dedup();
                for k in candidates {
                    let (j, prev) = &features[k];
                    graph.link(*j, i, f.score(prev))
                }
                tree.add(f.hash, features.len());
                features.push((i, f));
            } else {
                graph.errors += 1
            }
        }
        progress(i + 1)
    }
    Some(graph)
}
#[test]
fn similarity() {
    let f = |v| {
        Feature::new(DecodedImage {
            width: 64,
            height: 64,
            rgba8: vec![v; 64 * 64 * 4],
        })
    };
    assert_eq!(f(30).score(&f(30)), 1.);
    assert!(f(0).score(&f(255)) < 0.5)
}
