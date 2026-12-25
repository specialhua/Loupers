use super::*;
use loupers_core::{
    catalog::{ext, visible},
    xmp::editable,
};
use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use std::{
    collections::{HashMap, HashSet},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
    time::{Duration, Instant},
};
pub struct Monitor {
    watch: RecommendedWatcher,
    rx: mpsc::Receiver<Vec<PathBuf>>,
    overflow: Arc<AtomicBool>,
    queued: HashMap<PathBuf, Instant>,
    roots: HashSet<PathBuf>,
}
impl Monitor {
    pub fn new(wake: impl Fn() + Send + 'static) -> notify::Result<Self> {
        let (tx, rx) = mpsc::sync_channel(128);
        let overflow = Arc::new(AtomicBool::new(false));
        let flag = overflow.clone();
        let watch = notify::recommended_watcher(move |e: notify::Result<notify::Event>| {
            match e {
                Ok(e) if matches!(e.kind, EventKind::Access(_)) => return,
                Ok(e) if !e.need_rescan() && e.paths.len() <= 128 => {
                    if tx.try_send(e.paths).is_err() {
                        flag.store(true, Ordering::Release);
                    }
                }
                _ => flag.store(true, Ordering::Release),
            }
            wake()
        })?;
        Ok(Self {
            watch,
            overflow,
            rx,
            queued: HashMap::new(),
            roots: HashSet::new(),
        })
    }
    pub fn set_roots(&mut self, desired: &HashSet<PathBuf>) -> Vec<(PathBuf, String)> {
        let removed: Vec<_> = self.roots.difference(desired).cloned().collect();
        for p in removed {
            self.remove(&p)
        }
        let added: Vec<_> = desired.difference(&self.roots).cloned().collect();
        added
            .into_iter()
            .filter_map(|p| self.add(&p).err().map(|e| (p, e.to_string())))
            .collect()
    }
    pub fn add(&mut self, p: &Path) -> notify::Result<()> {
        self.watch.watch(p, RecursiveMode::Recursive)?;
        self.roots.insert(p.into());
        Ok(())
    }
    pub fn remove(&mut self, p: &Path) {
        self.roots.remove(p);
        self.queued.retain(|k, _| !k.starts_with(p));
        let _ = self.watch.unwatch(p);
    }
    /// An event flood needs a full refresh, including a nested current folder.
    pub fn take_overflow(&self) -> bool {
        self.overflow.swap(false, Ordering::AcqRel)
    }
    pub fn poll(&mut self) -> (Vec<PathBuf>, Option<Duration>) {
        let now = Instant::now();
        for paths in self.rx.try_iter().take(128) {
            for p in paths {
                if !visible(&p) || !self.roots.iter().any(|r| p.starts_with(r)) {
                    continue;
                }
                let delay = if matches!(ext(&p).as_str(), "xmp" | "acr") {
                    800
                } else {
                    300
                };
                if self.queued.len() >= 4096 {
                    self.queued.clear();
                    self.overflow.store(true, Ordering::Release);
                }
                self.queued.insert(p, now + Duration::from_millis(delay));
            }
        }
        let mut out = vec![];
        self.queued.retain(|p, t| {
            if *t <= now {
                out.push(p.clone());
                false
            } else {
                true
            }
        });
        (out, self.queued.values().min().map(|t| *t - now))
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum VolumeKind {
    Internal,
    External,
    SdCard,
    Removable,
    Network,
    #[default]
    Folder,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VolumeFlags {
    pub local: Option<bool>,
    pub internal: Option<bool>,
    pub removable: Option<bool>,
    pub secure_digital: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VolumeInfo {
    pub kind: VolumeKind,
    pub name: String,
    pub online: bool,
}

impl VolumeInfo {
    pub fn offline() -> Self {
        Self {
            kind: VolumeKind::Folder,
            name: String::new(),
            online: false,
        }
    }
}

/// Pure volume classification from native OS resource flags and DiskArbitration
/// device protocol. Never guesses from path strings or generic USB readers;
/// falls back to `VolumeKind::Folder` when uncertain.
pub fn classify_volume(flags: VolumeFlags) -> VolumeKind {
    match flags.local {
        Some(false) => VolumeKind::Network,
        Some(true) => {
            if flags.secure_digital {
                VolumeKind::SdCard
            } else {
                match (flags.removable, flags.internal) {
                    (Some(true), _) => VolumeKind::Removable,
                    (Some(false) | None, Some(true)) => VolumeKind::Internal,
                    (Some(false) | None, Some(false)) => VolumeKind::External,
                    _ => VolumeKind::Folder,
                }
            }
        }
        None => {
            if flags.secure_digital {
                VolumeKind::SdCard
            } else {
                VolumeKind::Folder
            }
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod fallback {
    use super::*;
    pub fn pick() -> Option<PathBuf> {
        None
    }
    pub fn volume(p: &Path) -> VolumeInfo {
        VolumeInfo {
            kind: VolumeKind::Folder,
            name: String::new(),
            online: p.is_dir(),
        }
    }
    pub fn trash(_: &Path) -> Result<PathBuf, String> {
        Err("Reversible trash requires macOS".into())
    }
    pub fn restore(_: &Path, _: &Path) -> Result<(), String> {
        Err("Restore requires macOS".into())
    }
    impl Thumbnail for Host {
        fn scaled(&self, _: &Path, _: u32) -> Result<DecodedImage, String> {
            Err("Use portable decoder".into())
        }
    }
    impl Embedded for Host {
        fn preserve_attributes(&self, source: &Path, _: &Path) -> Result<(), String> {
            #[cfg(unix)]
            {
                use std::os::unix::fs::MetadataExt;
                if source
                    .symlink_metadata()
                    .map_err(|e| e.to_string())?
                    .nlink()
                    == 1
                {
                    return Ok(());
                }
            }
            #[cfg(windows)]
            {
                use std::os::windows::io::AsRawHandle;
                // BY_HANDLE_FILE_INFORMATION contains 13 DWORDs, including nNumberOfLinks.
                extern "system" {
                    fn GetFileInformationByHandle(
                        file: *mut std::ffi::c_void,
                        info: *mut u32,
                    ) -> i32;
                }
                let file = std::fs::File::open(source).map_err(|e| e.to_string())?;
                let mut info = [0u32; 13];
                if unsafe { GetFileInformationByHandle(file.as_raw_handle(), info.as_mut_ptr()) }
                    != 0
                    && info[10] == 1
                {
                    return Ok(());
                }
            }
            Err(format!(
                "Cannot verify single link for {}",
                source.display()
            ))
        }
        fn read_native(&self, _: &Path) -> Result<Marks, String> {
            Err("ImageIO unavailable".into())
        }
        fn copy_native(&self, _: &Path, _: &Path, _: &Marks, _: &str) -> Result<(), String> {
            Err("Lossless metadata copy unavailable on this platform".into())
        }
    }
}
#[cfg(target_os = "macos")]
use super::mac as native;
#[cfg(not(target_os = "macos"))]
use fallback as native;
pub use native::{pick, volume};
#[derive(Default)]
pub struct Batch(Vec<(PathBuf, PathBuf)>);
impl Batch {
    pub fn restore(&mut self) -> Result<(), String> {
        for (_, dst) in &self.0 {
            editable(dst)?;
            if dst.try_exists().map_err(|e| e.to_string())? {
                return Err(format!("Name already taken: {}", dst.display()));
            }
        }
        while let Some((src, dst)) = self.0.last() {
            native::restore(src, dst)?;
            self.0.pop();
        }
        Ok(())
    }
}
pub fn trash(paths: Vec<PathBuf>) -> Result<Batch, String> {
    let mut batch = Batch::default();
    batch.move_files(paths)?;
    Ok(batch)
}
impl Batch {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    /// Keep unrestored paths available to Undo even when rollback fails.
    pub fn move_files(&mut self, paths: Vec<PathBuf>) -> Result<(), String> {
        assert!(self.is_empty());
        let mut unique = HashSet::new();
        for p in &paths {
            editable(p)?;
            if !p.is_file() {
                return Err(format!("Missing {}", p.display()));
            }
        }
        let batch = self;
        for p in paths {
            if unique.insert(p.clone()) {
                match native::trash(&p) {
                    Ok(t) => batch.0.push((t, p)),
                    Err(e) => {
                        batch
                            .restore()
                            .map_err(|s| format!("{e}. Rollback failed: {s}"))?;
                        return Err(e);
                    }
                }
            }
        }
        Ok(())
    }
}
pub fn editors() -> Vec<String> {
    #[cfg(not(target_os = "macos"))]
    let apps = vec![];
    #[cfg(target_os = "macos")]
    let mut apps = vec![];
    #[cfg(target_os = "macos")]
    {
        let mut dirs = vec![
            PathBuf::from("/Applications"),
            PathBuf::from("/System/Applications"),
        ];
        if let Some(home) = std::env::var_os("HOME") {
            dirs.push(PathBuf::from(home).join("Applications"))
        }
        for root in dirs {
            for item in std::fs::read_dir(root).into_iter().flatten().flatten() {
                let p = item.path();
                let name = item.file_name().to_string_lossy().to_lowercase();
                if [
                    "lightroom",
                    "photoshop",
                    "capture one",
                    "darktable",
                    "affinity",
                    "pixelmator",
                    "preview",
                    "rawtherapee",
                    "gimp",
                    "luminar",
                    "dxo",
                ]
                .iter()
                .any(|s| name.contains(s))
                {
                    if ext(&p) == "app" {
                        apps.push(p.display().to_string())
                    } else {
                        for c in std::fs::read_dir(p).into_iter().flatten().flatten() {
                            if ext(&c.path()) == "app" {
                                apps.push(c.path().display().to_string())
                            }
                        }
                    }
                }
            }
        }
        apps.sort();
        apps.dedup();
    }
    apps
}
pub fn open(paths: &[PathBuf], editor: Option<&str>) -> Result<(), String> {
    if paths.is_empty() {
        return Ok(());
    }
    #[cfg(target_os = "macos")]
    {
        let mut cmd = std::process::Command::new("open");
        if let Some(id) = editor {
            cmd.arg("-a").arg(id);
        }
        let status = cmd
            .arg("--")
            .args(paths)
            .status()
            .map_err(|e| e.to_string())?;
        if !status.success() {
            return Err("Cannot open editor".into());
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = editor;
        for path in paths {
            std::process::Command::new(if cfg!(windows) {
                "explorer.exe"
            } else {
                "xdg-open"
            })
            .arg(path)
            .spawn()
            .map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}
#[test]
fn changes() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().canonicalize().unwrap();
    let mut watch = Monitor::new(|| {}).unwrap();
    watch.add(&p).unwrap();
    let f = p.join("new.jpg");
    std::fs::write(&f, b"x").unwrap();
    let wait = |watch: &mut Monitor, file: &Path| {
        for _ in 0..60 {
            std::thread::sleep(Duration::from_millis(60));
            if watch.poll().0.iter().any(|p| p == file) {
                return;
            }
        }
        panic!("watch failed: {file:?}")
    };
    wait(&mut watch, &f);
    let x = p.join("a.xmp");
    std::fs::write(&x, b"x").unwrap();
    wait(&mut watch, &x);
    std::fs::write(&x, b"y").unwrap();
    wait(&mut watch, &x);
    std::fs::remove_file(&f).unwrap();
    wait(&mut watch, &f);
    watch.remove(&p);
    std::fs::write(&f, b"x").unwrap();
    std::thread::sleep(Duration::from_millis(500));
    assert!(watch.poll().0.is_empty())
}

#[test]
fn volume_classification_matrix() {
    let cases = [
        (
            VolumeFlags {
                local: Some(false),
                internal: None,
                removable: None,
                secure_digital: false,
            },
            VolumeKind::Network,
        ),
        (
            VolumeFlags {
                local: Some(false),
                internal: Some(false),
                removable: Some(true),
                secure_digital: true,
            },
            VolumeKind::Network,
        ),
        // Built-in or native Secure Digital bus -> SdCard.
        (
            VolumeFlags {
                local: Some(true),
                internal: Some(true),
                removable: Some(true),
                secure_digital: true,
            },
            VolumeKind::SdCard,
        ),
        (
            VolumeFlags {
                local: Some(true),
                internal: Some(false),
                removable: Some(false),
                secure_digital: true,
            },
            VolumeKind::SdCard,
        ),
        // USB card reader without Secure Digital protocol stays generic Removable/External.
        (
            VolumeFlags {
                local: Some(true),
                internal: Some(false),
                removable: Some(true),
                secure_digital: false,
            },
            VolumeKind::Removable,
        ),
        (
            VolumeFlags {
                local: Some(true),
                internal: None,
                removable: Some(true),
                secure_digital: false,
            },
            VolumeKind::Removable,
        ),
        (
            VolumeFlags {
                local: Some(true),
                internal: Some(true),
                removable: Some(false),
                secure_digital: false,
            },
            VolumeKind::Internal,
        ),
        (
            VolumeFlags {
                local: Some(true),
                internal: Some(false),
                removable: Some(false),
                secure_digital: false,
            },
            VolumeKind::External,
        ),
        (
            VolumeFlags {
                local: Some(true),
                internal: None,
                removable: Some(false),
                secure_digital: false,
            },
            VolumeKind::Folder,
        ),
        (
            VolumeFlags {
                local: Some(true),
                internal: None,
                removable: None,
                secure_digital: false,
            },
            VolumeKind::Folder,
        ),
        (VolumeFlags::default(), VolumeKind::Folder),
    ];
    for (flags, expected) in cases {
        assert_eq!(classify_volume(flags), expected, "{flags:?}");
    }
}

#[test]
fn volume_probe_online_tempdir_and_missing_path() {
    let dir = tempfile::tempdir().unwrap();
    let online = volume(dir.path());
    assert!(online.online);
    #[cfg(target_os = "macos")]
    {
        assert_ne!(online.kind, VolumeKind::Network);
        assert!(!online.name.is_empty());
    }
    let missing = dir.path().join("unplugged-card/DCIM");
    let offline = volume(&missing);
    assert!(!offline.online);
    assert_eq!(offline.kind, VolumeKind::Folder);
    assert!(offline.name.is_empty());
}
