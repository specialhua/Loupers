use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    time::SystemTime,
};
pub const RAW: &[&str] = &[
    "dng", "cr2", "cr3", "crw", "nef", "nrw", "arw", "srf", "sr2", "orf", "rw2", "raf", "pef",
    "ptx", "srw", "iiq", "3fr", "erf", "kdc", "mef", "mos", "mrw", "x3f",
];
pub const COMPANION: &[&str] = &["jpg", "jpeg", "heic", "heif", "hif"];
pub const VIDEO: &[&str] = &["mov", "mp4", "m4v", "mkv", "avi", "mts"];
pub const LABELS: [&str; 5] = ["Red", "Yellow", "Green", "Blue", "Purple"];
pub const BRIDGE: [&str; 5] = ["Select", "Second", "Approved", "Review", "To Do"];
pub fn color(label: &str) -> Option<usize> {
    (0..5).find(|&i| {
        LABELS[i].eq_ignore_ascii_case(label.trim()) || BRIDGE[i].eq_ignore_ascii_case(label.trim())
    })
}
pub fn ext(p: &Path) -> String {
    p.extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase()
}
pub fn visible(p: &Path) -> bool {
    p.file_name()
        .is_some_and(|s| !s.as_encoded_bytes().starts_with(b"."))
}
pub fn supported(p: &Path) -> bool {
    let e = ext(p);
    [
        RAW,
        COMPANION,
        VIDEO,
        &["png", "tif", "tiff", "webp", "avif", "jxl", "psd"],
    ]
    .iter()
    .any(|group| group.contains(&e.as_str()))
}
pub fn sidecars(p: &Path) -> [PathBuf; 2] {
    let mut name = p.as_os_str().to_owned();
    name.push(".xmp");
    [p.with_extension("xmp"), name.into()]
}
pub fn sidecar(p: &Path) -> PathBuf {
    preferred_sidecar(sidecars(p), Path::exists)
}
pub(crate) fn preferred_sidecar([a, b]: [PathBuf; 2], exists: impl Fn(&Path) -> bool) -> PathBuf {
    if exists(&a) || !exists(&b) {
        a
    } else {
        b
    }
}
#[derive(Default, Debug, Clone, PartialEq, Eq)]
pub struct Marks {
    pub rating: i8,
    pub label: String,
}
#[derive(Default, Debug, Clone)]
pub struct Info {
    pub camera: String,
    pub lens: String,
    pub focal: String,
    pub aperture: String,
    pub shutter: String,
    pub iso: String,
    pub ev: String,
    pub exposure: String,
    pub date: String,
    pub resolution: String,
}
#[derive(Debug, Clone)]
pub struct Photo {
    pub path: PathBuf,
    pub companions: Vec<PathBuf>,
    pub raw: bool,
    pub video: bool,
    pub size: u64,
    pub companion_size: u64,
    pub modified: Option<SystemTime>,
    pub info: Info,
    pub marks: Marks,
    pub rejected: bool,
}
impl Photo {
    pub fn name(&self) -> String {
        self.path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    }
    pub fn bundle(&self) -> Vec<PathBuf> {
        let mut v = vec![];
        for p in std::iter::once(&self.path).chain(&self.companions) {
            v.push(p.clone());
            for s in sidecars(p) {
                if s.is_file() && !v.contains(&s) {
                    v.push(s)
                }
            }
        }
        v
    }
    pub fn day(&self) -> &str {
        self.info.date.get(..10).unwrap_or("Undated")
    }
}
fn stem(p: &Path) -> String {
    p.file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase()
}
pub fn scan(dir: &Path) -> std::io::Result<Vec<Photo>> {
    scan_until(dir, || false)
}
pub fn scan_until(dir: &Path, cancelled: impl Fn() -> bool) -> std::io::Result<Vec<Photo>> {
    let mut paths = Vec::new();
    for e in fs::read_dir(dir)? {
        if cancelled() {
            return Err(std::io::ErrorKind::Interrupted.into());
        }
        let e = e?;
        let p = e.path();
        if !visible(&p) || !supported(&p) || !e.file_type()?.is_file() {
            continue;
        }
        paths.push(p)
    }
    let mut out = vec![];
    for (path, companions) in pair_paths(paths, &cancelled)? {
        if cancelled() {
            return Err(std::io::ErrorKind::Interrupted.into());
        }
        let ty = ext(&path);
        let raw = RAW.contains(&ty.as_str());
        let Ok(m) = path.metadata() else { continue };
        let companion_size = companions
            .iter()
            .filter_map(|p| p.metadata().ok())
            .map(|m| m.len())
            .sum();
        out.push(Photo {
            companion_size,
            path,
            companions,
            raw,
            video: VIDEO.contains(&ty.as_str()),
            size: m.len(),
            modified: m.modified().ok(),
            info: Info::default(),
            marks: Marks::default(),
            rejected: false,
        })
    }
    Ok(out)
}

// Input is a snapshot of supported files from a single directory.
fn pair_paths(
    mut paths: Vec<PathBuf>,
    cancelled: impl Fn() -> bool,
) -> std::io::Result<Vec<(PathBuf, Vec<PathBuf>)>> {
    let mut paired: HashMap<String, Vec<PathBuf>> = HashMap::new();
    let mut raws = HashSet::new();
    for p in &paths {
        if cancelled() {
            return Err(std::io::ErrorKind::Interrupted.into());
        }
        let ty = ext(p);
        if RAW.contains(&ty.as_str()) {
            raws.insert(stem(p));
        }
        if COMPANION.contains(&ty.as_str()) {
            paired.entry(stem(p)).or_default().push(p.clone());
        }
    }
    paths.sort();
    let mut out = vec![];
    for path in paths {
        if cancelled() {
            return Err(std::io::ErrorKind::Interrupted.into());
        }
        let ty = ext(&path);
        let raw = RAW.contains(&ty.as_str());
        if COMPANION.contains(&ty.as_str()) && raws.contains(&stem(&path)) {
            continue;
        }
        let mut companions = if raw {
            paired.remove(&stem(&path)).unwrap_or_default()
        } else {
            vec![]
        };
        companions.sort();
        out.push((path, companions));
    }
    Ok(out)
}
#[derive(Default, Copy, Clone, Debug, PartialEq, Eq)]
pub enum Sort {
    #[default]
    Name,
    Capture,
    Modified,
    Rating,
    Size,
}
#[derive(Default)]
pub struct Filter {
    pub ratings: [bool; 5],
    pub labels: [bool; 5],
    pub rejected: bool,
    pub sort: Sort,
    pub reverse: bool,
    pub text: String,
}
impl Filter {
    pub fn order(&self, photos: &[Photo]) -> Vec<usize> {
        let term = self.text.to_lowercase();
        let all = !self.ratings.contains(&true) && !self.labels.contains(&true) && !self.rejected;
        let mut rows: Vec<_> = photos
            .iter()
            .enumerate()
            .filter(|(_, p)| {
                (all || (self.rejected && p.rejected)
                    || (1..=5).contains(&p.marks.rating)
                        && self.ratings[p.marks.rating as usize - 1]
                    || LABELS
                        .iter()
                        .enumerate()
                        .any(|(i, s)| self.labels[i] && *s == p.marks.label))
                    && (term.is_empty() || p.name().to_lowercase().contains(&term))
            })
            .map(|(i, _)| i)
            .collect();
        rows.sort_by(|&i, &j| {
            let (a, b) = (&photos[i], &photos[j]);
            match self.sort {
                Sort::Name => a.path.cmp(&b.path),
                Sort::Capture => a.info.date.cmp(&b.info.date),
                Sort::Modified => a.modified.cmp(&b.modified),
                Sort::Rating => b.marks.rating.cmp(&a.marks.rating),
                Sort::Size => a.size.cmp(&b.size),
            }
            .then(a.path.cmp(&b.path))
        });
        if self.reverse {
            rows.reverse()
        }
        rows
    }
}
#[derive(Default)]
pub struct Selection {
    pub ids: HashSet<usize>,
    pub focus: Option<usize>,
    pub anchor: Option<usize>,
}
impl Selection {
    pub fn click(&mut self, order: &[usize], i: usize, toggle: bool, shift: bool) {
        let pos = |id| order.iter().position(|&x| x == id);
        if let (true, Some(a), Some(b)) = (shift, self.anchor.and_then(pos), pos(i)) {
            if !toggle {
                self.ids.clear()
            }
            self.ids.extend(&order[a.min(b)..=a.max(b)]);
        } else {
            if toggle {
                if !self.ids.insert(i) {
                    self.ids.remove(&i);
                }
            } else {
                self.ids = HashSet::from([i]);
            }
            self.anchor = Some(i)
        }
        self.focus = if self.ids.contains(&i) {
            Some(i)
        } else {
            order.iter().find(|id| self.ids.contains(id)).copied()
        }
    }
    pub fn all(&mut self, order: &[usize]) {
        self.ids = order.iter().copied().collect();
        self.focus = order.first().copied();
        self.anchor = self.focus
    }
}
#[test]
fn pairs_and_filter() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    for f in [
        "Ab.RAF",
        "aB.JPG",
        "Ab.RAF.xmp",
        "aB.JPG.xmp",
        "._Ab.RAF",
        ".skip.jpg",
        "solo.png",
    ] {
        fs::write(d.join(f), []).unwrap()
    }
    let mut v = scan(d).unwrap();
    assert_eq!(v.len(), 2);
    assert_eq!(v[0].bundle().len(), 4);
    v[0].marks.rating = 4;
    v[1].rejected = true;
    let mut f = Filter::default();
    f.ratings[3] = true;
    assert_eq!(f.order(&v), [0]);
    f.rejected = true;
    assert_eq!(f.order(&v), [0, 1]);
    let mut s = Selection::default();
    s.click(&[2, 1, 0], 2, false, false);
    s.click(&[2, 1, 0], 0, false, true);
    assert_eq!(s.ids.len(), 3);
    s.click(&[2, 1, 0], 1, true, false);
    assert_eq!(s.ids.len(), 2);
}

/// Local EXIF wall time for comparing frames from the same camera clock.
pub fn capture_seconds(date: &str) -> Option<i64> {
    let mut fields = date
        .split(|c: char| !c.is_ascii_digit())
        .filter(|s| !s.is_empty());
    let y = fields.next()?.parse().ok()?;
    let mut next = || fields.next()?.parse::<u8>().ok();
    let date = time::Date::from_calendar_date(y, next()?.try_into().ok()?, next()?).ok()?;
    Some(
        date.with_hms(next()?, next()?, next()?)
            .ok()?
            .assume_utc()
            .unix_timestamp(),
    )
}
#[test]
fn burst_across_midnight() {
    assert_eq!(
        capture_seconds("2024-03-01 00:00:01").unwrap()
            - capture_seconds("2024:02:29 23:59:59").unwrap(),
        2
    );
}

#[test]
fn pairing_is_case_insensitive_and_stable_without_disk() {
    let paired = pair_paths(
        ["Z.jpg", "a.JPG", "A.RAF", "A.hif"]
            .map(PathBuf::from)
            .to_vec(),
        || false,
    )
    .unwrap();
    assert_eq!(
        paired,
        vec![
            ("A.RAF".into(), vec!["A.hif".into(), "a.JPG".into()]),
            ("Z.jpg".into(), vec![])
        ]
    );
}
