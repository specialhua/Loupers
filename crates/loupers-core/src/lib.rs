use std::{
    collections::BinaryHeap,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering::SeqCst},
        Condvar, Mutex,
    },
};
pub type PhotoId = u64;
pub type MediaError = String;
pub type PlatformError = String;
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Ord, PartialOrd)]
pub enum DecodeTier {
    Thumb256,
    Preview1024,
    PreviewScreen,
    FullRes,
}
#[derive(Debug, Clone)]
pub struct DecodedImage {
    pub width: u32,
    pub height: u32,
    pub rgba8: Vec<u8>,
}
#[derive(Debug, Clone, Copy, Default)]
pub struct CacheStats {
    pub entries: usize,
    pub bytes_used: usize,
    pub budget_bytes: usize,
    pub hits: u64,
    pub misses: u64,
}
pub trait MediaDecoder: Send + Sync {
    fn extract_embedded_jpeg(&self, path: &Path) -> Result<Option<Vec<u8>>, MediaError>;
    fn decode_thumbnail(&self, path: &Path, max_dim: u32) -> Result<DecodedImage, MediaError>;
    fn decode_full_res(&self, path: &Path) -> Result<DecodedImage, MediaError>;
}
pub trait ByteCache: Send + Sync {
    fn get(&self, key: &str) -> Option<Vec<u8>>;
    fn put(&self, key: String, data: Vec<u8>);
    fn clear_prefix(&self, prefix: &str);
    fn clear_all(&self) {
        self.clear_prefix("")
    }
    fn stats(&self) -> CacheStats;
}
pub trait PlatformServices: Send + Sync {
    fn process_rss_bytes(&self) -> Option<u64>;
    fn move_to_trash(&self, path: &Path) -> Result<(), PlatformError>;
    fn open_in_external_app(&self, path: &Path, app_id: Option<&str>) -> Result<(), PlatformError>;
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Priority {
    Prefetch,
    Visible,
    Preview,
}
/// Display preference only. Full-sensor work still requires confirmed_bytes.
#[derive(
    Debug,
    Default,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    serde::Serialize,
    serde::Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum RawPreview {
    #[default]
    Auto,
    Companion,
    Embedded,
    Half,
}
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Job {
    pub priority: Priority,
    pub generation: u64,
    pub id: PhotoId,
    pub path: PathBuf,
    pub tier: DecodeTier,
    pub companion: Option<PathBuf>,
    pub raw_preview: RawPreview,
    /// Only valid for an explicitly confirmed FullRes request.
    pub confirmed_bytes: Option<u64>,
}
#[derive(Default, Copy, Clone, Debug)]
pub struct Counts {
    pub submitted: u64,
    pub completed: u64,
    pub cancelled_before_decode: u64,
    pub discarded_stale: u64,
    pub active: usize,
    pub full_active: usize,
    pub full_peak: usize,
    pub full_started: u64,
    pub preview_active: usize,
    pub preview_peak: usize,
}
const MAX_CONCURRENT_PREVIEWS: usize = 2;
fn is_preview_tier(tier: DecodeTier) -> bool {
    matches!(tier, DecodeTier::Preview1024 | DecodeTier::PreviewScreen)
}
#[derive(Default)]
struct State {
    jobs: BinaryHeap<Job>,
    closed: bool,
    counts: Counts,
}
#[derive(Default)]
pub struct Scheduler {
    gen: AtomicU64,
    state: Mutex<State>,
    ready: Condvar,
}
impl Scheduler {
    pub fn generation(&self) -> u64 {
        self.gen.load(SeqCst)
    }
    pub fn advance(&self) -> u64 {
        let mut s = self.state.lock().unwrap();
        s.counts.cancelled_before_decode += s.jobs.len() as u64;
        s.jobs.clear();
        self.gen.fetch_add(1, SeqCst) + 1
    }
    pub fn submit(&self, job: Job) {
        let mut s = self.state.lock().unwrap();
        s.counts.submitted += 1;
        if s.closed || job.generation != self.generation() {
            s.counts.cancelled_before_decode += 1;
            return;
        }
        s.jobs.push(job);
        self.ready.notify_one()
    }
    pub fn next(&self) -> Option<Job> {
        let mut s = self.state.lock().unwrap();
        loop {
            if s.closed {
                return None;
            }
            // The scheduler mutex owns a single FullRes permit and bounds
            // concurrent preview decodes (pausing new previews while FullRes
            // is active). Waiting jobs remain in the heap for viewport pruning.
            let mut waiting = vec![];
            while let Some(peek) = s.jobs.peek() {
                let blocked = (peek.tier == DecodeTier::FullRes && s.counts.full_active != 0)
                    || (peek.priority == Priority::Prefetch && s.counts.full_active != 0)
                    || (is_preview_tier(peek.tier)
                        && (s.counts.full_active != 0
                            || s.counts.preview_active >= MAX_CONCURRENT_PREVIEWS));
                if !blocked {
                    break;
                }
                waiting.push(s.jobs.pop().unwrap());
            }
            let next = s.jobs.pop();
            s.jobs.extend(waiting);
            if let Some(j) = next {
                if j.tier == DecodeTier::FullRes {
                    s.counts.full_active += 1;
                    s.counts.full_peak = s.counts.full_peak.max(s.counts.full_active);
                } else if is_preview_tier(j.tier) {
                    s.counts.preview_active += 1;
                    s.counts.preview_peak = s.counts.preview_peak.max(s.counts.preview_active);
                }
                s.counts.active += 1;
                return Some(j);
            }
            s = self.ready.wait(s).unwrap()
        }
    }
    pub fn begin(&self, j: &Job) -> bool {
        let mut s = self.state.lock().unwrap();
        if j.generation == self.generation() && !s.closed {
            if j.tier == DecodeTier::FullRes {
                s.counts.full_started += 1;
            }
            true
        } else {
            if j.tier == DecodeTier::FullRes {
                s.counts.full_active -= 1;
                self.ready.notify_all();
            } else if is_preview_tier(j.tier) {
                s.counts.preview_active -= 1;
                self.ready.notify_all();
            }
            s.counts.active -= 1;
            s.counts.cancelled_before_decode += 1;
            false
        }
    }
    pub fn finish(&self, j: &Job) -> bool {
        let mut s = self.state.lock().unwrap();
        s.counts.active -= 1;
        if j.tier == DecodeTier::FullRes {
            s.counts.full_active -= 1;
            self.ready.notify_all();
        } else if is_preview_tier(j.tier) {
            s.counts.preview_active -= 1;
            self.ready.notify_all();
        }
        if j.generation == self.generation() {
            s.counts.completed += 1;
            true
        } else {
            s.counts.discarded_stale += 1;
            false
        }
    }
    pub fn accept(&self, j: &Job) -> bool {
        let mut s = self.state.lock().unwrap();
        if j.generation == self.generation() {
            true
        } else {
            s.counts.discarded_stale += 1;
            false
        }
    }
    pub fn counts(&self) -> Counts {
        self.state.lock().unwrap().counts
    }
    pub fn close(&self) {
        let mut s = self.state.lock().unwrap();
        s.closed = true;
        self.ready.notify_all()
    }
}
#[test]
fn ordering_and_cancel() {
    let q = Scheduler::default();
    for priority in [Priority::Visible, Priority::Prefetch, Priority::Preview] {
        q.submit(Job {
            companion: None,
            raw_preview: Default::default(),
            confirmed_bytes: None,
            priority,
            generation: 0,
            id: 0,
            path: "a".into(),
            tier: DecodeTier::Thumb256,
        });
    }
    let p = q.next().unwrap();
    assert_eq!(p.priority, Priority::Preview);
    assert!(q.begin(&p));
    let v = q.next().unwrap();
    assert_eq!(v.priority, Priority::Visible);
    q.advance();
    assert!(!q.begin(&v));
    assert!(!q.finish(&p));
    assert_eq!(q.counts().cancelled_before_decode, 2);
    assert_eq!(q.counts().discarded_stale, 1);
}

#[test]
fn finished_before_switch_never_uploads_after_switch() {
    let q = Scheduler::default();
    q.submit(Job {
        companion: None,
        raw_preview: Default::default(),
        confirmed_bytes: None,
        priority: Priority::Visible,
        generation: 0,
        id: 1,
        path: "a".into(),
        tier: DecodeTier::Thumb256,
    });
    let j = q.next().unwrap();
    assert!(q.begin(&j));
    assert!(q.finish(&j));
    q.advance();
    assert!(!q.accept(&j));
    q.submit(j);
    assert_eq!(q.counts().discarded_stale, 1);
    assert_eq!(q.counts().cancelled_before_decode, 1);
}

pub mod catalog;
pub mod exif_rules;
pub trait Thumbnail: Send + Sync {
    fn scaled(&self, p: &Path, n: u32) -> Result<DecodedImage, String>;
}
impl Scheduler {
    /// Only queued work can be pruned. Running jobs keep their generation.
    pub fn prune(
        &self,
        mut wanted: impl FnMut(PhotoId, DecodeTier) -> Option<Priority>,
    ) -> Vec<(PhotoId, DecodeTier)> {
        let mut s = self.state.lock().unwrap();
        let mut dropped = vec![];
        s.jobs = std::mem::take(&mut s.jobs)
            .into_iter()
            .filter_map(|mut j| {
                if let Some(priority) = wanted(j.id, j.tier) {
                    j.priority = priority;
                    Some(j)
                } else {
                    dropped.push((j.id, j.tier));
                    None
                }
            })
            .collect();
        s.counts.cancelled_before_decode += dropped.len() as u64;
        dropped
    }
}
#[test]
fn viewport_overlap() {
    let q = Scheduler::default();
    for id in 0..6 {
        q.submit(Job {
            companion: None,
            raw_preview: Default::default(),
            confirmed_bytes: None,
            generation: 0,
            id,
            tier: DecodeTier::Thumb256,
            path: "a".into(),
            priority: Priority::Visible,
        });
    }
    let running = q.next().unwrap();
    assert!(q.begin(&running));
    assert_eq!(
        q.prune(|id, _| (id >= 2).then_some(Priority::Visible))
            .len(),
        2
    );
    assert!(q.finish(&running));
    assert!(q.accept(&running));
    assert_eq!(q.counts().submitted, 6)
}

#[test]
fn preview_concurrency_bounded_and_paused_during_full_res() {
    let q = Scheduler::default();
    let job = |id, tier, priority| Job {
        companion: None,
        raw_preview: Default::default(),
        confirmed_bytes: None,
        generation: 0,
        id,
        tier,
        path: "a".into(),
        priority,
    };
    for id in 0..4 {
        q.submit(job(id, DecodeTier::PreviewScreen, Priority::Preview));
    }
    q.submit(job(10, DecodeTier::Thumb256, Priority::Visible));
    let p1 = q.next().unwrap();
    assert!(q.begin(&p1));
    let p2 = q.next().unwrap();
    assert!(q.begin(&p2));
    assert_eq!(q.counts().preview_active, 2);
    // Third preview stays queued while two previews are active; thumb still runs.
    let thumb = q.next().unwrap();
    assert_eq!(thumb.tier, DecodeTier::Thumb256);
    assert!(q.begin(&thumb));
    assert!(q.finish(&thumb));
    assert!(q.finish(&p1));
    assert!(q.finish(&p2));
    assert_eq!(q.counts().preview_peak, 2);

    // While FullRes is active, queued previews are paused and thumbs can still drain.
    q.submit(job(20, DecodeTier::FullRes, Priority::Preview));
    q.submit(job(21, DecodeTier::Thumb256, Priority::Visible));
    let full = q.next().unwrap();
    assert_eq!(full.tier, DecodeTier::FullRes);
    assert!(q.begin(&full));
    let thumb2 = q.next().unwrap();
    assert_eq!(thumb2.tier, DecodeTier::Thumb256);
    assert!(q.begin(&thumb2));
    assert!(q.finish(&thumb2));
    assert_eq!(q.counts().preview_active, 0);
    assert!(q.finish(&full));
    // Once FullRes finishes, queued previews resume.
    let p3 = q.next().unwrap();
    assert_eq!(p3.tier, DecodeTier::PreviewScreen);
    assert!(q.begin(&p3));
    assert!(q.finish(&p3));
    assert_eq!(q.counts().full_peak, 1);
    assert_eq!(q.counts().preview_peak, 2);
}
pub mod archive;
pub mod burst;
pub mod xmp;
