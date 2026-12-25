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
    y: Box<[u8; 4096]>,
}
impl Feature {
    fn new(img: DecodedImage) -> Self {
        let pixels = image::RgbaImage::from_raw(img.width, img.height, img.rgba8).unwrap();
        let small = image::imageops::resize(&pixels, 64, 64, image::imageops::FilterType::Triangle);
        let mut f = Self {
            hash: 0,
            bins: [0; 48],
            y: Box::new([0; 4096]),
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
use std::{
    collections::{HashMap, HashSet},
    num::NonZeroUsize,
    path::PathBuf,
};

/// The caller assigns a fresh id whenever the file or its companion changes.
pub struct Input {
    pub id: PhotoId,
    pub path: PathBuf,
    companion: Option<PathBuf>,
    pub video: bool,
    pub date: Option<i64>,
}
impl Input {
    pub fn new(id: PhotoId, p: &Photo) -> Self {
        Self {
            id,
            path: p.path.clone(),
            companion: p
                .companions
                .iter()
                .find(|p| matches!(catalog::ext(p).as_str(), "jpg" | "jpeg"))
                .cloned(),
            video: p.video,
            date: timestamp(&p.info.date),
        }
    }
}
struct Entry {
    hash: u64,
    time: Option<i64>,
    // Only the previous candidate list, including negative comparisons.
    scores: Vec<(PhotoId, f32)>,
}
pub struct Index {
    entries: HashMap<PhotoId, Entry>,
    samples: lru::LruCache<PhotoId, Feature>,
    pub extracted: usize,
}
impl Default for Index {
    fn default() -> Self {
        Self {
            entries: HashMap::new(),
            samples: lru::LruCache::new(NonZeroUsize::new(1024).unwrap()),
            extracted: 0,
        }
    }
}

pub struct Options<'a> {
    pub workers: usize,
    pub host: &'a dyn Thumbnail,
    pub stop: &'a AtomicBool,
    pub foreground: Option<&'a Scheduler>,
    pub thumbnails: Option<&'a dyn ByteCache>,
}
impl Options<'_> {
    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }
    fn extract(&self, p: &Input) -> Option<Feature> {
        // Give interactive work first access to the drive. Keep one bounded
        // delay so that continuous scrolling cannot starve a scan.
        for _ in 0..8 {
            if self.stopped() {
                return None;
            }
            if !self.foreground.is_some_and(|q| q.counts().active > 0) {
                break;
            }
            thread::sleep(std::time::Duration::from_millis(2));
        }
        if let Some(frame) = self.thumbnails.and_then(|c| cache::thumb(c, p.id, true)) {
            return Some(Feature::new(frame.image));
        }
        let frame = preview(
            &p.path,
            256,
            Some(self.host),
            p.companion.as_deref(),
            RawPreview::Auto,
        )
        .ok()?;
        let img = frame.image;
        if let Some(c) = self.thumbnails {
            cache::save_thumb(c, p.id, &img, frame.source, false)
        }
        Some(Feature::new(img))
    }
}
impl Index {
    pub fn scan(
        &mut self,
        files: &[Input],
        opt: Options<'_>,
        progress: impl Fn(usize),
    ) -> Option<Graph> {
        let ids: HashSet<_> = files.iter().map(|p| p.id).collect();
        self.entries.retain(|id, _| ids.contains(id));
        let stale: Vec<_> = self
            .samples
            .iter()
            .filter_map(|(&id, _)| (!ids.contains(&id)).then_some(id))
            .collect();
        for id in stale {
            self.samples.pop(&id);
        }
        self.extracted = 0;
        let mut tree = BkTree::default();
        let mut times = BTreeMap::new();
        let mut graph = Graph::new(files.len());
        let workers = opt.workers.clamp(2, 4);
        let missing: Vec<_> = files
            .iter()
            .map(|p| !p.video && !self.entries.contains_key(&p.id))
            .collect();
        // One bounded lane per worker. Drain in catalog order regardless of
        // completion order, including ties in the BK tree and capture times.
        thread::scope(|scope| {
            let lanes: Vec<_> = (0..workers)
                .map(|lane| {
                    let (tx, rx) = mpsc::sync_channel(2);
                    let opt = &opt;
                    let missing = &missing;
                    scope.spawn(move || {
                        for i in (lane..files.len()).step_by(workers) {
                            if opt.stopped() {
                                break;
                            }
                            if missing[i] {
                                let p = &files[i];
                                let value = opt.extract(p).map(|f| {
                                    let t = p.date.or_else(|| timestamp(&inspect(&p.path).date));
                                    (f, t)
                                });
                                if tx.send(value).is_err() {
                                    break;
                                }
                            }
                        }
                    });
                    rx
                })
                .collect();
            for (i, p) in files.iter().enumerate() {
                if opt.stopped() {
                    return None;
                }
                if missing[i] {
                    self.extracted += 1;
                    if let Some((f, time)) = lanes[i % workers].recv().ok()? {
                        self.entries.insert(
                            p.id,
                            Entry {
                                hash: f.hash,
                                time,
                                scores: vec![],
                            },
                        );
                        self.samples.put(p.id, f);
                    } else {
                        graph.errors += 1
                    }
                }
                if let Some(entry) = self.entries.get_mut(&p.id) {
                    let mut candidates = tree.near(entry.hash, 14);
                    if let Some(t) = entry.time {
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
                        times.insert((t, i), ());
                    }
                    candidates.sort_unstable();
                    candidates.dedup();
                    let mut scores = Vec::with_capacity(candidates.len());
                    for j in candidates {
                        if opt.stopped() {
                            return None;
                        }
                        let prev = &files[j];
                        let score = if let Some((_, score)) =
                            entry.scores.iter().find(|e| e.0 == prev.id)
                        {
                            *score
                        } else {
                            for input in [p, prev] {
                                if !self.samples.contains(&input.id) {
                                    self.extracted += 1;
                                    if let Some(f) = opt.extract(input) {
                                        self.samples.put(input.id, f);
                                    }
                                }
                                self.samples.get(&input.id);
                            }
                            let (Some(a), Some(b)) =
                                (self.samples.peek(&p.id), self.samples.peek(&prev.id))
                            else {
                                graph.errors += 1;
                                continue;
                            };
                            a.score(b)
                        };
                        scores.push((prev.id, score));
                        graph.link(j, i, score);
                    }
                    entry.scores = scores;
                    tree.add(entry.hash, i);
                }
                progress(i + 1);
            }
            (!opt.stopped()).then_some(graph)
        })
    }
}
pub fn detect(
    files: &[Photo],
    host: &dyn Thumbnail,
    stop: &AtomicBool,
    progress: impl Fn(usize),
) -> Option<Graph> {
    let list: Vec<_> = files
        .iter()
        .enumerate()
        .map(|(i, p)| Input::new(i as u64, p))
        .collect();
    Index::default().scan(
        &list,
        Options {
            workers: 2,
            host,
            stop,
            foreground: None,
            thumbnails: None,
        },
        progress,
    )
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

#[test]
fn incremental_edits_match_cold_scan_with_eviction() {
    struct Host;
    impl Thumbnail for Host {
        fn scaled(&self, _: &Path, _: u32) -> Result<DecodedImage, String> {
            Err("use software".into())
        }
    }
    let tmp = tempfile::tempdir().unwrap();
    let bytes = fixtures::jpeg(42, 1);
    for i in 0..10 {
        std::fs::write(tmp.path().join(format!("{i}.jpg")), &bytes).unwrap();
    }
    let mut list: Vec<_> = catalog::scan(tmp.path())
        .unwrap()
        .iter()
        .enumerate()
        .map(|(i, p)| Input::new(i as u64, p))
        .collect();
    let stop = AtomicBool::new(false);
    let cache = cache::Ram::new(4 << 20);
    let run = |index: &mut Index, list: &[Input], workers| {
        let graph = index
            .scan(
                list,
                Options {
                    workers,
                    host: &Host,
                    stop: &stop,
                    foreground: None,
                    thumbnails: Some(&cache),
                },
                |_| {},
            )
            .unwrap();
        assert_eq!(graph.errors, 0);
        [50, 65, 75, 90].map(|p| graph.groups(p))
    };
    let mut index = Index::default();
    index.samples.resize(NonZeroUsize::new(2).unwrap());
    let cold = run(&mut index, &list, 2);
    assert_eq!(index.samples.len(), 2);
    assert_eq!(run(&mut index, &list, 4), cold);
    assert_eq!(index.extracted, 0);
    std::fs::write(&list[2].path, fixtures::jpeg(202, 6)).unwrap();
    list[2].id = 100;
    list.remove(4);
    let changed = run(&mut index, &list, 3);
    assert!(!index.entries.contains_key(&2) && !index.entries.contains_key(&4));
    assert!(cache.stats().hits > 0);
    cache.clear_all();
    assert_eq!(run(&mut Index::default(), &list, 4), changed);
}
