use loupers_core::{ByteCache, CacheStats};
use lru::LruCache;
use std::{fs, io, path::Path, sync::Mutex};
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
pub struct Disk {
    root: std::path::PathBuf,
    stats: Mutex<CacheStats>,
}
fn hex(s: &str) -> String {
    s.bytes().map(|b| format!("{b:02x}")).collect()
}
impl Disk {
    pub fn new(path: &Path, budget_bytes: usize) -> io::Result<Self> {
        let root = path.join("loupers-thumbs-v1");
        fs::create_dir_all(&root)?;
        let d = Self {
            root,
            stats: Mutex::new(CacheStats {
                budget_bytes,
                ..Default::default()
            }),
        };
        d.sweep(&mut d.stats.lock().unwrap(), None)?;
        Ok(d)
    }
    fn sweep(&self, s: &mut CacheStats, clear: Option<&str>) -> io::Result<()> {
        let mut files = vec![];
        s.bytes_used = 0;
        s.entries = 0;
        for e in fs::read_dir(&self.root)? {
            let e = e?;
            let p = e.path();
            if !e.file_type()?.is_file() || p.extension().and_then(|x| x.to_str()) != Some("thumb")
            {
                continue;
            }
            if clear.is_some_and(|k| e.file_name().to_string_lossy().starts_with(k)) {
                fs::remove_file(p)?;
                continue;
            }
            let m = e.metadata()?;
            let n = m.len() as usize;
            s.bytes_used += n;
            s.entries += 1;
            files.push((m.modified()?, p, n))
        }
        files.sort();
        for (_, p, n) in files {
            if s.bytes_used <= s.budget_bytes {
                break;
            }
            fs::remove_file(p)?;
            s.bytes_used -= n;
            s.entries -= 1
        }
        Ok(())
    }
}
impl ByteCache for Disk {
    fn get(&self, k: &str) -> Option<Vec<u8>> {
        let mut s = self.stats.lock().unwrap();
        let p = self.root.join(format!("{}.thumb", hex(k)));
        let v = fs::symlink_metadata(&p)
            .ok()
            .filter(|m| m.is_file() && m.len() <= s.budget_bytes as u64)
            .and_then(|_| fs::read(p).ok());
        if v.is_some() {
            s.hits += 1
        } else {
            s.misses += 1
        }
        v
    }
    fn put(&self, k: String, b: Vec<u8>) {
        let mut s = self.stats.lock().unwrap();
        if b.len() > s.budget_bytes {
            return;
        }
        let p = self.root.join(format!("{}.thumb", hex(&k)));
        let tmp = p.with_extension("tmp");
        if let Ok(mut f) = fs::File::create_new(&tmp) {
            use io::Write;
            if f.write_all(&b).is_ok() {
                drop(f);
                let _ = fs::rename(&tmp, p);
            }
            let _ = fs::remove_file(tmp);
            let _ = self.sweep(&mut s, None);
        }
    }
    fn clear_prefix(&self, k: &str) {
        let _ = self.sweep(&mut self.stats.lock().unwrap(), Some(&hex(k)));
    }
    fn stats(&self) -> CacheStats {
        *self.stats.lock().unwrap()
    }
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
