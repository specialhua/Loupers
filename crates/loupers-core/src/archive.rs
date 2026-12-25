use crate::catalog::{ext, Photo, COMPANION};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs,
    io::{self, Read, Write},
    path::{Component, Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Pattern {
    pub prefix: String,
    pub original: bool,
    pub date: bool,
    pub number: bool,
    pub start: u32,
    pub width: usize,
}
impl Default for Pattern {
    fn default() -> Self {
        Self {
            prefix: String::new(),
            original: true,
            date: false,
            number: false,
            start: 1,
            width: 4,
        }
    }
}
#[derive(Default, Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Options {
    pub primary: String,
    pub backup: String,
    pub year: bool,
    pub month: bool,
    pub day: bool,
    pub join: bool,
    pub event: String,
    pub camera: bool,
    pub jpg: bool,
    pub dedupe: bool,
    pub verify: bool,
    pub pattern: Pattern,
}
pub type Move = (PathBuf, PathBuf);
pub type Exclusive = fn(&Path, &Path) -> io::Result<()>;
fn bad(s: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, s.into())
}
fn component(s: &str) -> io::Result<&str> {
    if s.is_empty()
        || s.starts_with('.')
        || s.ends_with([' ', '.'])
        || s.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|'])
        || s.chars().any(char::is_control)
    {
        Err(bad(format!("Invalid name [{s}]")))
    } else {
        Ok(s)
    }
}
fn date(p: &Photo, n: usize) -> io::Result<String> {
    let s: String = p
        .info
        .date
        .chars()
        .filter(char::is_ascii_digit)
        .take(n)
        .collect();
    if s.len() != n {
        return Err(bad(format!("EXIF date • {}", p.name())));
    }
    Ok(s)
}
impl Pattern {
    fn base(&self, p: &Photo, i: usize) -> io::Result<String> {
        let mut name = self.prefix.trim().to_owned();
        if self.date {
            let s = date(p, 14)?;
            name.push_str(&format!("{}_{}", &s[..8], &s[8..]))
        } else if self.original {
            name.push_str(
                p.path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .ok_or_else(|| bad("UTF-8"))?,
            )
        }
        if self.number {
            let n = self.start as u64 + i as u64;
            name.push_str(&format!("{:0width$}", n, width = self.width.clamp(1, 12)))
        }
        component(&name)?;
        Ok(name)
    }
}
fn suffix<'a>(photo: &Photo, p: &'a Path) -> io::Result<&'a str> {
    let name = p
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| bad("UTF-8"))?;
    // Distinguish Adobe sidecars from filename sidecars even for a stem like A.jpg.
    let dark = ext(p) == "xmp"
        && std::iter::once(&photo.path)
            .chain(&photo.companions)
            .any(|src| src == &p.with_extension(""));
    let tail = if dark {
        p.with_extension("")
    } else {
        p.to_owned()
    };
    Ok(&name[tail.file_stem().unwrap().as_encoded_bytes().len()..])
}
fn checked_bundle(p: &Photo) -> io::Result<Vec<PathBuf>> {
    let bundle = p.bundle();
    for src in &bundle {
        if !fs::symlink_metadata(src)?.is_file() {
            return Err(bad(src.display().to_string()));
        }
    }
    Ok(bundle)
}
fn targets(
    p: &Photo,
    bundle: &[PathBuf],
    base: &str,
    dir: &Path,
    jpg: bool,
) -> io::Result<Vec<Move>> {
    let mut pairs = vec![];
    for src in bundle {
        let tail = suffix(p, src)?;
        let dest = if jpg
            && p.raw
            && COMPANION.contains(
                &tail
                    .split('.')
                    .nth(1)
                    .unwrap_or("")
                    .to_ascii_lowercase()
                    .as_str(),
            ) {
            dir.join("JPG")
        } else {
            dir.to_owned()
        };
        let to = dest.join(format!("{base}{tail}"));
        pairs.push((src.clone(), to))
    }
    Ok(pairs)
}
fn key(p: &Path) -> String {
    p.to_string_lossy().to_lowercase()
}
fn taken(p: &Path) -> bool {
    fs::symlink_metadata(p).is_ok() || !matches!(p.try_exists(), Ok(false))
}
#[derive(Clone, Debug)]
pub struct Row {
    pub moves: Vec<Move>,
    pub conflict: bool,
}
#[derive(Default, Clone, Debug)]
pub struct PreviewProgress {
    pub checked: usize,
    pub total: usize,
    pub cancelled: bool,
}
pub fn preview_cancellable(
    files: &[Photo],
    pat: &Pattern,
    stop: &AtomicBool,
    mut report: impl FnMut(&PreviewProgress),
) -> io::Result<Option<Vec<Row>>> {
    let mut seen = std::collections::HashMap::new();
    let mut rows: Vec<Row> = Vec::with_capacity(files.len());
    let mut state = PreviewProgress {
        checked: 0,
        total: files.len(),
        cancelled: false,
    };
    for (i, p) in files.iter().enumerate() {
        if stop.load(Ordering::Acquire) {
            state.cancelled = true;
            report(&state);
            return Ok(None);
        }
        let moves = targets(
            p,
            &checked_bundle(p)?,
            &pat.base(p, i)?,
            p.path.parent().unwrap(),
            false,
        )?;
        let mut conflict = false;
        for (from, to) in &moves {
            if from != to && taken(to) {
                conflict = true
            }
            for k in [("src", key(from)), ("dst", key(to))] {
                if let Some(prev) = seen.insert(k, i) {
                    conflict = true;
                    if prev < i {
                        rows[prev].conflict = true
                    }
                }
            }
        }
        rows.push(Row { moves, conflict });
        state.checked = i + 1;
        report(&state);
    }
    Ok(Some(rows))
}
pub fn preview(files: &[Photo], pat: &Pattern) -> io::Result<Vec<Row>> {
    Ok(preview_cancellable(files, pat, &AtomicBool::new(false), |_| {})?.unwrap_or_default())
}
#[derive(Default, Clone, Debug)]
pub struct RenameProgress {
    pub done: usize,
    pub total: usize,
    pub current: String,
    pub rolling_back: bool,
}
#[derive(Default, Clone, Debug, PartialEq, Eq)]
pub struct RenameOutcome {
    pub renamed: usize,
    pub cancelled: bool,
    pub error: Option<String>,
    pub rollback_errors: Vec<String>,
}
fn rollback(completed: &[Move], mv: Exclusive) -> Vec<String> {
    let mut errors = Vec::new();
    for (src, dst) in completed.iter().rev() {
        if let Err(e) = mv(dst, src) {
            errors.push(format!("{} → {} • {e}", dst.display(), src.display()));
        }
    }
    errors
}
// Commit only after full preflight. Restore in reverse order with the same
// no-replace primitive, including when an external writer races the preflight.
fn commit(moves: &[Move], mv: Exclusive) -> io::Result<()> {
    for (i, (src, dst)) in moves.iter().enumerate() {
        if let Err(e) = mv(src, dst) {
            let mut errors = vec![format!("{} → {} • {e}", src.display(), dst.display())];
            for r in rollback(&moves[..i], mv) {
                errors.push(format!("Rollback {r}"));
            }
            return Err(io::Error::new(e.kind(), errors.join("\n")));
        }
    }
    Ok(())
}
pub fn rename_cancellable(
    files: &[Photo],
    pat: &Pattern,
    stop: &AtomicBool,
    mv: Exclusive,
    mut report: impl FnMut(&RenameProgress),
) -> RenameOutcome {
    let mut state = RenameProgress {
        done: 0,
        total: files.len(),
        current: String::new(),
        rolling_back: false,
    };
    let rows = match preview_cancellable(files, pat, stop, |_| {}) {
        Ok(Some(rows)) => rows,
        Ok(None) => {
            return RenameOutcome {
                cancelled: true,
                ..Default::default()
            }
        }
        Err(e) => {
            return RenameOutcome {
                error: Some(e.to_string()),
                ..Default::default()
            }
        }
    };
    if rows.iter().any(|row| row.conflict) {
        return RenameOutcome {
            error: Some(io::Error::from(io::ErrorKind::AlreadyExists).to_string()),
            ..Default::default()
        };
    }
    let mut completed: Vec<Move> = Vec::new();
    let mut renamed = 0usize;
    for (i, row) in rows.into_iter().enumerate() {
        if stop.load(Ordering::Acquire) {
            state.rolling_back = true;
            report(&state);
            let rollback_errors = rollback(&completed, mv);
            return RenameOutcome {
                renamed: 0,
                cancelled: true,
                error: None,
                rollback_errors,
            };
        }
        state.current = files[i].name();
        report(&state);
        let mut moved_any = false;
        for (src, dst) in row.moves {
            if src == dst {
                continue;
            }
            if stop.load(Ordering::Acquire) {
                state.rolling_back = true;
                report(&state);
                let rollback_errors = rollback(&completed, mv);
                return RenameOutcome {
                    renamed: 0,
                    cancelled: true,
                    error: None,
                    rollback_errors,
                };
            }
            if let Err(e) = mv(&src, &dst) {
                state.rolling_back = true;
                report(&state);
                let rollback_errors = rollback(&completed, mv);
                return RenameOutcome {
                    renamed: 0,
                    cancelled: false,
                    error: Some(format!("{} → {} • {e}", src.display(), dst.display())),
                    rollback_errors,
                };
            }
            completed.push((src, dst));
            moved_any = true;
        }
        if moved_any {
            renamed += 1;
        }
        state.done = i + 1;
        report(&state);
    }
    RenameOutcome {
        renamed,
        cancelled: false,
        error: None,
        rollback_errors: Vec::new(),
    }
}
pub fn rename(files: &[Photo], pat: &Pattern, mv: Exclusive) -> io::Result<()> {
    let rows = preview(files, pat)?;
    if rows.iter().any(|row| row.conflict) {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    let moves: Vec<_> = rows
        .into_iter()
        .flat_map(|row| row.moves)
        .filter(|(a, b)| a != b)
        .collect();
    commit(&moves, mv)
}
impl Options {
    fn dir(&self, p: &Photo) -> io::Result<PathBuf> {
        let mut rel = PathBuf::new();
        if self.year || self.month || self.day || self.join {
            let d = date(p, 8)?;
            let (y, m, day) = (&d[..4], &d[4..6], &d[6..8]);
            if self.join {
                rel.push(format!("{y}-{m}-{day}"))
            } else {
                if self.year {
                    rel.push(y)
                }
                if self.month {
                    rel.push(m)
                }
                if self.day {
                    rel.push(day)
                }
            }
        }
        if !self.event.trim().is_empty() {
            let event = component(self.event.trim())?;
            if let Some(n) = rel.file_name() {
                rel.set_file_name(format!("{}_{event}", n.to_string_lossy()))
            } else {
                rel.push(event)
            }
        }
        if self.camera {
            rel.push(component(p.info.camera.trim())?)
        }
        Ok(rel)
    }
    fn roots(&self) -> io::Result<Vec<PathBuf>> {
        let mut roots = vec![PathBuf::from(self.primary.trim())];
        if !self.backup.trim().is_empty() {
            roots.push(self.backup.trim().into())
        }
        for r in &roots {
            if !r.is_absolute() || r.components().any(|c| c == Component::ParentDir) || !r.is_dir()
            {
                return Err(bad(format!("Destination [{}]", r.display())));
            }
        }
        let roots = roots
            .into_iter()
            .map(fs::canonicalize)
            .collect::<io::Result<Vec<_>>>()?;
        if roots.len() == 2 && roots[0] == roots[1] {
            return Err(bad("Identical destinations"));
        }
        Ok(roots)
    }
    pub fn plan(&self, p: &Photo, i: usize) -> io::Result<Vec<Move>> {
        let roots = self.roots()?;
        let source = p.path.parent().unwrap().canonicalize()?;
        self.plan_with(p, i, &checked_bundle(p)?, &source, &roots, |root, dst| {
            let mut d = dst.parent().unwrap();
            while d != root {
                if d.is_symlink() {
                    return Err(bad(d.display().to_string()));
                }
                d = d.parent().unwrap()
            }
            Ok(taken(dst))
        })
    }
    // The planner only needs a bundle snapshot, normalized paths and a collision probe.
    fn plan_with(
        &self,
        p: &Photo,
        i: usize,
        bundle: &[PathBuf],
        source: &Path,
        roots: &[PathBuf],
        mut occupied: impl FnMut(&Path, &Path) -> io::Result<bool>,
    ) -> io::Result<Vec<Move>> {
        let dir = self.dir(p)?;
        let name = self.pattern.base(p, i)?;
        for root in roots {
            let dest = root.join(&dir);
            if dest.starts_with(source) {
                return Err(bad("Destination inside source"));
            }
        }
        for n in 0..=10000 {
            let base = if n == 0 {
                name.clone()
            } else {
                format!("{name}_{n}")
            };
            let mut all = vec![];
            let mut conflict = false;
            let mut names = HashSet::new();
            for root in roots {
                for pair in targets(p, bundle, &base, &root.join(&dir), self.jpg)? {
                    if !names.insert(key(&pair.1)) {
                        return Err(bad("Duplicate target"));
                    }
                    conflict |= occupied(root, &pair.1)?;
                    all.push(pair)
                }
            }
            if !conflict {
                return Ok(all);
            }
            if !self.dedupe {
                return Ok(vec![]);
            }
        }
        Err(io::ErrorKind::AlreadyExists.into())
    }
}
#[derive(Default, Clone, Debug)]
pub struct Progress {
    pub copied: usize,
    pub skipped: usize,
    pub bytes: u64,
    pub current: String,
    pub verifying: bool,
    pub verified_bytes: u64,
}
#[derive(Debug)]
pub enum CopyError {
    Cancelled(Progress),
    Unsupported(io::Error),
    Io(io::Error),
    Mismatch(PathBuf),
}
impl From<io::Error> for CopyError {
    fn from(e: io::Error) -> Self {
        match e.kind() {
            io::ErrorKind::Unsupported => Self::Unsupported(e),
            _ => Self::Io(e),
        }
    }
}
impl std::fmt::Display for CopyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Cancelled(_) => f.write_str("Copy cancelled"),
            Self::Unsupported(e) | Self::Io(e) => e.fmt(f),
            Self::Mismatch(path) => write!(f, "CRC32 verification failed: {}", path.display()),
        }
    }
}
impl std::error::Error for CopyError {}
fn check_stop(stop: &AtomicBool, state: &Progress) -> Result<(), CopyError> {
    if stop.load(Ordering::Acquire) {
        Err(CopyError::Cancelled(state.clone()))
    } else {
        Ok(())
    }
}
fn checksum(
    mut file: impl Read,
    buf: &mut [u8],
    stop: &AtomicBool,
    state: &mut Progress,
    mut report: impl FnMut(&Progress),
) -> Result<(u64, u32), CopyError> {
    let mut hash = crc32fast::Hasher::new();
    let mut read = 0;
    loop {
        check_stop(stop, state)?;
        let n = file.read(buf)?;
        if n == 0 {
            return Ok((read, hash.finalize()));
        }
        hash.update(&buf[..n]);
        read += n as u64;
        state.verified_bytes += n as u64;
        report(state);
    }
}

pub fn copy(
    files: &[Photo],
    opt: &Options,
    stop: &AtomicBool,
    mv: Exclusive,
    mut report: impl FnMut(&Progress),
) -> Result<Progress, CopyError> {
    let mut state = Progress::default();
    let mut buf = vec![0; 1024 * 1024];
    for (i, p) in files.iter().enumerate() {
        check_stop(stop, &state)?;
        let plan = opt.plan(p, i)?;
        if plan.is_empty() {
            state.skipped += 1;
            state.current = p.name();
            report(&state);
            continue;
        }
        let mut staged = vec![];
        let mut moves = vec![];
        let mut checks = vec![];
        // Read each card file once and fan out each chunk to both temporary files.
        for src in p.bundle() {
            check_stop(stop, &state)?;
            let mut hash = opt.verify.then(crc32fast::Hasher::new);
            state.current = src.file_name().unwrap().to_string_lossy().into_owned();
            report(&state);
            let mut input = fs::File::open(&src)?;
            let before = input.metadata()?;
            let start = staged.len();
            for (_, dst) in plan.iter().filter(|(s, _)| s == &src) {
                let parent = dst.parent().unwrap();
                fs::create_dir_all(parent)?;
                if parent.canonicalize()? != parent {
                    return Err(bad(parent.display().to_string()).into());
                }
                let tmp = tempfile::Builder::new()
                    .prefix(".")
                    .suffix(".loupers-copy.tmp")
                    .tempfile_in(parent)?;
                moves.push((tmp.path().to_owned(), dst.clone()));
                staged.push(tmp);
            }
            if start == staged.len() {
                return Err(bad("Bundle changed").into());
            }
            loop {
                check_stop(stop, &state)?;
                let n = input.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                if let Some(h) = &mut hash {
                    h.update(&buf[..n]);
                }
                for out in &mut staged[start..] {
                    out.write_all(&buf[..n])?
                }
                state.bytes += n as u64;
                report(&state);
            }
            if let Some(h) = hash {
                checks.resize(staged.len(), (before.len(), h.finalize()));
            }
            for out in &staged[start..] {
                check_stop(stop, &state)?;
                out.as_file().sync_all()?;
                if out.as_file().metadata()?.len() != before.len()
                    || input.metadata()?.modified().ok() != before.modified().ok()
                {
                    return Err(bad("Source changed").into());
                }
            }
        }
        if moves.len() != plan.len() {
            return Err(bad("Bundle changed").into());
        }
        check_stop(stop, &state)?;
        // Verify the entire bundle before publishing even the first file.
        for ((tmp, dst), (len, expected)) in moves.iter().zip(checks) {
            state.verifying = true;
            state.current = dst.display().to_string();
            report(&state);
            check_stop(stop, &state)?;
            let actual = checksum(
                fs::File::open(tmp)?,
                &mut buf,
                stop,
                &mut state,
                &mut report,
            )?;
            if actual != (len, expected) {
                return Err(CopyError::Mismatch(dst.clone()));
            }
        }
        state.verifying = false;
        let bundle = p.bundle();
        if bundle.len() * opt.roots()?.len() != moves.len()
            || plan.iter().any(|(src, _)| !bundle.contains(src))
        {
            return Err(bad("Bundle changed").into());
        }
        check_stop(stop, &state)?;
        commit(&moves, mv)?;
        state.copied += 1;
        report(&state)
    }
    Ok(state)
}

#[test]
fn one_backup_conflict_renames_the_whole_bundle_without_disk() {
    let p = Photo {
        path: "card/A.raf".into(),
        companions: vec!["card/A.jpg".into()],
        raw: true,
        video: false,
        size: 0,
        companion_size: 0,
        modified: None,
        info: Default::default(),
        marks: Default::default(),
        rejected: false,
    };
    let bundle = [
        p.path.clone(),
        p.companions[0].clone(),
        "card/A.jpg.xmp".into(),
    ];
    let roots = ["first".into(), "second".into()];
    let mut opt = Options {
        jpg: true,
        ..Default::default()
    };
    let plan = |opt: &Options| {
        opt.plan_with(&p, 0, &bundle, Path::new("card"), &roots, |_, dst| {
            Ok(dst == Path::new("second/JPG/A.jpg.xmp"))
        })
    };
    assert!(plan(&opt).unwrap().is_empty());
    opt.dedupe = true;
    let moves = plan(&opt).unwrap();
    assert_eq!(moves.len(), 6);
    assert_eq!(moves[0].1, Path::new("first/A_1.raf"));
    assert_eq!(moves[5].1, Path::new("second/JPG/A_1.jpg.xmp"));
}

#[test]
fn readback_checksums_and_errors_without_disk() {
    let run = |file: &mut dyn Read| {
        checksum(
            file,
            &mut [0; 3],
            &AtomicBool::new(false),
            &mut Progress::default(),
            |_| {},
        )
    };
    assert_eq!(run(&mut &b"123456789"[..]).unwrap(), (9, 0xcbf43926));
    assert_eq!(run(&mut io::empty()).unwrap(), (0, 0));
    struct Broken(io::ErrorKind);
    impl Read for Broken {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            Err(self.0.into())
        }
    }
    assert!(matches!(
        run(&mut Broken(io::ErrorKind::Unsupported)),
        Err(CopyError::Unsupported(_))
    ));
    assert!(
        matches!(run(&mut Broken(io::ErrorKind::PermissionDenied)), Err(CopyError::Io(e)) if e.kind()==io::ErrorKind::PermissionDenied)
    );
}
