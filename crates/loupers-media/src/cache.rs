use super::{DecodedImage, Frame, PhotoId, Source};
use loupers_core::{ByteCache, CacheStats};
use lru::LruCache;
use std::{fs, io, path::Path, sync::Mutex};
/// Preview-derived thumbnails may be rendered but must never affect similarity
/// scores, which use the canonical 256px decoder independently of visit order.
pub fn save_thumb(
    cache: &dyn ByteCache,
    id: PhotoId,
    img: &DecodedImage,
    source: Source,
    derived: bool,
) {
    let mut data = Vec::with_capacity(img.rgba8.len() + 5);
    data.extend(img.width.to_le_bytes());
    data.push(
        match source {
            Source::Embedded => 1,
            Source::Companion => 2,
            Source::Half => 3,
            _ => 0,
        } | if derived { 128 } else { 0 },
    );
    data.extend_from_slice(&img.rgba8);
    cache.put(id.to_string(), data);
}
pub fn thumb(cache: &dyn ByteCache, id: PhotoId, canonical: bool) -> Option<Frame> {
    let mut data = cache.get(&id.to_string())?;
    let width = u32::from_le_bytes(data.get(..4)?.try_into().ok()?);
    let tag = *data.get(4)?;
    if canonical && tag & 128 != 0 {
        return None;
    }
    let source = match tag & 127 {
        1 => Source::Embedded,
        2 => Source::Companion,
        3 => Source::Half,
        _ => Source::Rendered,
    };
    data.drain(..5);
    if !(1..=256).contains(&width) {
        return None;
    }
    let stride = width as usize * 4;
    let height = data.len() / stride;
    if !(1..=256).contains(&height) || height * stride != data.len() {
        return None;
    }
    Some(Frame::new(
        DecodedImage {
            width,
            height: height as u32,
            rgba8: data,
        },
        source,
    ))
}
struct Data {
    entries: LruCache<String, Vec<u8>>,
    stats: CacheStats,
}
pub struct Ram(Mutex<Data>);
impl Ram {
    pub fn new(budget_bytes: usize) -> Self {
        Self(Mutex::new(Data {
            entries: LruCache::unbounded(),
            stats: CacheStats {
                budget_bytes,
                ..Default::default()
            },
        }))
    }
}
impl ByteCache for Ram {
    fn get(&self, k: &str) -> Option<Vec<u8>> {
        let mut d = self.0.lock().unwrap();
        let b = d.entries.get(k).cloned();
        if b.is_some() {
            d.stats.hits += 1
        } else {
            d.stats.misses += 1
        }
        b
    }
    fn put(&self, k: String, b: Vec<u8>) {
        let mut d = self.0.lock().unwrap();
        if let Some(v) = d.entries.pop(&k) {
            d.stats.bytes_used -= v.len()
        }
        if !b.is_empty() && b.len() <= d.stats.budget_bytes {
            while d.stats.bytes_used > d.stats.budget_bytes - b.len() {
                d.stats.bytes_used -= d.entries.pop_lru().unwrap().1.len()
            }
            d.stats.bytes_used += b.len();
            d.entries.put(k, b);
        }
        d.stats.entries = d.entries.len()
    }
    fn clear_prefix(&self, p: &str) {
        let mut d = self.0.lock().unwrap();
        let keys: Vec<_> = d
            .entries
            .iter()
            .filter(|(k, _)| k.starts_with(p))
            .map(|(k, _)| k.clone())
            .collect();
        for k in keys {
            d.stats.bytes_used -= d.entries.pop(&k).unwrap().len()
        }
        d.stats.entries = d.entries.len()
    }
    fn stats(&self) -> CacheStats {
        self.0.lock().unwrap().stats
    }
}

// Optional persistent store. Use short, versioned thumbnail keys including source mtime.
use std::{
    collections::{BTreeSet, HashMap},
    path::PathBuf,
    sync::Arc,
    time::{Duration, SystemTime},
};
pub struct Disk(Arc<Store>);
struct Store {
    root: PathBuf,
    data: Mutex<Account>,
}
#[derive(Default)]
struct Account {
    stats: CacheStats,
    sizes: HashMap<PathBuf, (SystemTime, usize)>,
    oldest: BTreeSet<(SystemTime, PathBuf)>,
    revision: u64,
}
impl Account {
    fn forget(&mut self, path: &Path) {
        if let Some((time, size)) = self.sizes.remove(path) {
            self.stats.bytes_used -= size;
            self.stats.entries -= 1;
            self.oldest.remove(&(time, path.to_owned()));
            self.revision += 1;
        }
    }
    fn record(&mut self, path: PathBuf, time: SystemTime, size: usize) {
        self.forget(&path);
        self.stats.bytes_used += size;
        self.stats.entries += 1;
        self.oldest.insert((time, path.clone()));
        self.sizes.insert(path, (time, size));
        self.revision += 1;
    }
    fn remove(&mut self, path: &Path) -> io::Result<()> {
        match fs::remove_file(path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => self.forget(path),
        }
        Ok(())
    }
    fn trim(&mut self, protect: Option<&Path>) -> io::Result<()> {
        if self.stats.bytes_used <= self.stats.budget_bytes {
            return Ok(());
        }
        let target = self.stats.budget_bytes - self.stats.budget_bytes / 10;
        while self.stats.bytes_used > target {
            let Some((_, p)) = self
                .oldest
                .iter()
                .find(|(_, p)| Some(p.as_path()) != protect)
                .cloned()
            else {
                break;
            };
            self.remove(&p)?;
        }
        Ok(())
    }
}
fn hex(s: &str) -> String {
    s.bytes().map(|b| format!("{b:02x}")).collect()
}
impl Store {
    fn reconcile(&self) -> io::Result<()> {
        let (rev, budget) = {
            let d = self.data.lock().unwrap();
            (d.revision, d.stats.budget_bytes)
        };
        let mut next = Account::default();
        next.stats.budget_bytes = budget;
        for e in fs::read_dir(&self.root)? {
            let e = e?;
            let path = e.path();
            if path.extension().is_none_or(|x| x != "thumb") || !e.file_type()?.is_file() {
                continue;
            }
            let meta = e.metadata()?;
            next.record(path, meta.modified()?, meta.len() as usize);
        }
        let mut d = self.data.lock().unwrap();
        // Don't overwrite a concurrent put/clear with an old snapshot.
        if d.revision == rev {
            next.stats.hits = d.stats.hits;
            next.stats.misses = d.stats.misses;
            next.revision = rev + 1;
            *d = next;
            d.trim(None)?;
        }
        Ok(())
    }
}
impl Disk {
    pub fn new(path: &Path, budget_bytes: usize) -> io::Result<Self> {
        let root = path.join("loupers-thumbs-v1");
        fs::create_dir_all(&root)?;
        let mut data = Account::default();
        data.stats.budget_bytes = budget_bytes;
        let store = Arc::new(Store {
            root,
            data: Mutex::new(data),
        });
        store.reconcile()?;
        let weak = Arc::downgrade(&store);
        std::thread::Builder::new()
            .name("thumbnail reconciliation".into())
            .spawn(move || loop {
                std::thread::sleep(Duration::from_secs(60));
                let Some(store) = weak.upgrade() else { break };
                let _ = store.reconcile();
            })?;
        Ok(Self(store))
    }
}
impl ByteCache for Disk {
    fn get(&self, k: &str) -> Option<Vec<u8>> {
        let mut d = self.0.data.lock().unwrap();
        let p = self.0.root.join(format!("{}.thumb", hex(k)));
        let v = fs::symlink_metadata(&p)
            .ok()
            .filter(|m| m.is_file() && m.len() <= d.stats.budget_bytes as u64)
            .and_then(|_| fs::read(p).ok());
        if v.is_some() {
            d.stats.hits += 1
        } else {
            d.stats.misses += 1
        }
        v
    }
    fn put(&self, k: String, b: Vec<u8>) {
        use io::Write;
        let mut d = self.0.data.lock().unwrap();
        if b.is_empty() || b.len() > d.stats.budget_bytes {
            return;
        }
        let p = self.0.root.join(format!("{}.thumb", hex(&k)));
        let tmp = p.with_extension("tmp");
        if let Ok(mut f) = fs::File::create_new(&tmp) {
            let wrote = f.write_all(&b).is_ok();
            drop(f);
            if wrote && fs::rename(&tmp, &p).is_ok() {
                d.record(p.clone(), SystemTime::now(), b.len());
                if d.trim(Some(&p)).is_err() {
                    let _ = d.remove(&p);
                }
            } else {
                let _ = fs::remove_file(tmp);
            }
        }
    }
    fn clear_prefix(&self, k: &str) {
        let mut d = self.0.data.lock().unwrap();
        let prefix = hex(k);
        let paths: Vec<_> = d
            .sizes
            .keys()
            .filter(|p| {
                p.file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with(&prefix)
            })
            .cloned()
            .collect();
        for path in paths {
            let _ = d.remove(&path);
        }
    }
    fn stats(&self) -> CacheStats {
        self.0.data.lock().unwrap().stats
    }
}
#[test]
fn repeated_writes_and_external_changes() {
    let tmp = tempfile::tempdir().unwrap();
    let disk = Disk::new(tmp.path(), 1024).unwrap();
    let external = disk.0.root.join("external.thumb");
    fs::write(&external, [0; 1025]).unwrap();
    for i in 0..500 {
        disk.put((i % 35).to_string(), vec![0; 10 + i % 50]);
        assert!(disk.stats().bytes_used <= 1024);
    }
    // No per-put directory enumeration, even with an oversized external file.
    assert!(external.exists());
    disk.0.reconcile().unwrap();
    assert!(!external.exists());
    let actual: usize = fs::read_dir(&disk.0.root)
        .unwrap()
        .map(|e| e.unwrap().metadata().unwrap().len() as usize)
        .sum();
    assert_eq!(disk.stats().bytes_used, actual);
    disk.clear_all();
    assert_eq!(disk.stats().entries, 0);
}
#[test]
fn budget() {
    let c = Ram::new(6);
    c.put("a/1".into(), vec![1; 3]);
    c.put("b/2".into(), vec![2; 3]);
    assert!(c.get("a/1").is_some());
    c.put("c/3".into(), vec![3; 3]);
    assert!(c.get("b/2").is_none());
    c.clear_prefix("a/");
    assert_eq!(c.stats().bytes_used, 3);
    c.put("c/3".into(), vec![5; 8]);
    assert_eq!(c.stats().entries, 0);
}
#[test]
fn disk() {
    let root = std::env::temp_dir().join(format!("loupers-disk-{}", std::process::id()));
    let c = Disk::new(&root, 8).unwrap();
    c.put("a/1".into(), vec![1; 6]);
    let c = Disk::new(&root, 8).unwrap();
    assert_eq!(c.get("a/1").unwrap(), vec![1; 6]);
    c.put("b/2".into(), vec![2; 6]);
    assert!(c.stats().bytes_used <= 8);
    c.clear_prefix("b/");
    assert!(c.get("b/2").is_none());
    fs::remove_dir_all(root).unwrap()
}
