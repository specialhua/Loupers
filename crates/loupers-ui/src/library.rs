use super::*;
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Settings {
    pub theme: ThemeSetting,
    pub copy: archive::Options,
    pub language: LangSetting,
    pub label_set: LabelSet,
    pub persist_reject: bool,
    pub roots: Vec<PathBuf>,
    pub last: PathBuf,
    #[serde(rename = "strip")]
    pub compact: bool,
    pub columns: usize,
    pub editor: Option<String>,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: ThemeSetting::Auto,
            copy: Default::default(),
            language: Default::default(),
            label_set: Default::default(),
            persist_reject: false,
            roots: vec![],
            last: Default::default(),
            compact: true,
            columns: 0,
            editor: None,
        }
    }
}
fn config() -> Option<PathBuf> {
    let root = if cfg!(windows) {
        PathBuf::from(std::env::var_os("APPDATA")?)
    } else {
        PathBuf::from(std::env::var_os("HOME")?).join(if cfg!(target_os = "macos") {
            "Library/Application Support"
        } else {
            ".config"
        })
    };
    Some(root.join("Loupers/settings.json"))
}
impl Settings {
    pub fn read() -> Self {
        config()
            .and_then(|p| {
                fs::read(if p.exists() {
                    p
                } else {
                    p.parent()?.parent()?.join("RSImagin-Raw/settings.json")
                })
                .ok()
            })
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }
    pub fn save(&self) {
        if let Some(p) = config() {
            let _ = fs::create_dir_all(p.parent().unwrap());
            let tmp = p.with_extension("tmp");
            if fs::write(&tmp, serde_json::to_vec(self).unwrap()).is_ok() {
                let _ = fs::rename(tmp, p);
            }
        }
    }
}
pub enum Message {
    Index(u64, Vec<(String, PathBuf)>),
    Details(u64, usize, Info, Marks),
}
fn exif_rules() -> Arc<exif_rules::Rules> {
    let defaults = exif_rules::Rules::builtin();
    let local = config().and_then(|p| fs::read_to_string(p.with_file_name("exif_rules.json")).ok());
    Arc::new(
        local
            .and_then(|s| defaults.with_overrides(&s).ok())
            .unwrap_or_else(|| defaults.clone()),
    )
}
pub struct Library {
    rules: Arc<exif_rules::Rules>,
    pub enabled: bool,
    pub meta_busy: Arc<AtomicU64>,
    pub index_busy: Arc<AtomicU64>,
    pub watcher: Option<loupers_platform::Monitor>,
    pub tx: mpsc::Sender<Message>,
    pub rx: mpsc::Receiver<Message>,
    index_gen: Arc<AtomicU64>,
    meta_gen: Arc<AtomicU64>,
    pub index: Vec<(String, PathBuf)>,
    pub children: HashMap<PathBuf, Vec<PathBuf>>,
    pub search: String,
    pub input: String,
}
impl Library {
    pub fn new(ctx: &Context, roots: &[PathBuf], auto: bool) -> Self {
        let (tx, rx) = mpsc::channel();
        let c = ctx.clone();
        let mut watcher = if auto {
            None
        } else {
            loupers_platform::Monitor::new(move || ready(&c)).ok()
        };
        if let Some(w) = &mut watcher {
            for p in roots {
                let _ = w.add(p);
            }
        }
        let l = Self {
            rules: exif_rules(),
            watcher,
            enabled: !auto,
            meta_busy: Arc::default(),
            index_busy: Arc::default(),
            tx,
            rx,
            index_gen: Arc::default(),
            meta_gen: Arc::default(),
            index: vec![],
            children: HashMap::new(),
            search: String::new(),
            input: String::new(),
        };
        if !auto {
            l.refresh(ctx, roots)
        }
        l
    }
    pub fn refresh(&self, ctx: &Context, roots: &[PathBuf]) {
        let gen = self.index_gen.clone();
        let n = gen.fetch_add(1, Ordering::Relaxed) + 1;
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        let mut dirs = roots.to_vec();
        let busy = self.index_busy.clone();
        busy.store(n, Ordering::Release);
        std::thread::spawn(move || {
            let mut seen = HashSet::new();
            let mut batch = vec![];
            while let Some(p) = dirs.pop() {
                if !seen.insert(p.clone()) {
                    continue;
                }
                for f in fs::read_dir(p).into_iter().flatten().flatten() {
                    if n != gen.load(Ordering::Relaxed) {
                        return;
                    }
                    let path = f.path();
                    if !visible(&path) {
                        continue;
                    }
                    let Ok(ty) = f.file_type() else { continue };
                    if ty.is_dir() {
                        dirs.push(path.clone())
                    } else if !ty.is_file() || !supported(&path) {
                        continue;
                    }
                    batch.push((f.file_name().to_string_lossy().to_lowercase(), path))
                }
            }
            batch.sort();
            let _ = tx.send(Message::Index(n, batch));
            let _ = busy.compare_exchange(n, 0, Ordering::AcqRel, Ordering::Relaxed);
            ready(&ctx);
        });
    }
    pub fn metadata(&self, ctx: &Context, photos: &[Photo], only: Option<&HashSet<usize>>) {
        let rules = self.rules.clone();
        let gen = self.meta_gen.clone();
        let n = if only.is_none() {
            gen.fetch_add(1, Ordering::Relaxed) + 1
        } else {
            gen.load(Ordering::Relaxed)
        };
        let list: Vec<_> = photos
            .iter()
            .enumerate()
            .filter(|(i, _)| only.is_none_or(|s| s.contains(i)))
            .map(|(i, p)| (i, p.path.clone(), p.companions.first().cloned()))
            .collect();
        let tx = self.tx.clone();
        if list.is_empty() {
            self.meta_busy.store(0, Ordering::Release);
            return;
        }
        let c = ctx.clone();
        let busy = self.meta_busy.clone();
        busy.store(n, Ordering::Release);
        std::thread::spawn(move || {
            for (i, p, jpg) in list {
                if n != gen.load(Ordering::Relaxed) {
                    return;
                }
                let marks = xmp::read(&p, &Host).unwrap_or_default();
                let mut info = loupers_media::inspect_with_rules(&p, &rules);
                if info.camera.trim().is_empty() {
                    if let Some(path) = jpg {
                        info = loupers_media::inspect_with_rules(&path, &rules)
                    }
                }
                if tx.send(Message::Details(n, i, info, marks)).is_err() {
                    return;
                }
                if i % 24 == 0 {
                    ready(&c)
                }
            }
            let _ = busy.compare_exchange(n, 0, Ordering::AcqRel, Ordering::Relaxed);
            ready(&c);
        });
    }
    pub fn apply(&mut self, photos: &mut [Photo]) -> bool {
        let mut dirty = false;
        for msg in self.rx.try_iter() {
            match msg {
                Message::Index(n, items) if n == self.index_gen.load(Ordering::Relaxed) => {
                    self.index = items
                }
                Message::Details(n, i, info, marks)
                    if n == self.meta_gen.load(Ordering::Relaxed) && i < photos.len() =>
                {
                    photos[i].info = info;
                    if marks.rating == -1 || photos[i].marks.rating == -1 {
                        photos[i].rejected = marks.rating == -1
                    }
                    photos[i].marks = marks;
                    dirty = true
                }
                _ => (),
            }
        }
        dirty
    }
    pub fn matches(&self) -> Vec<PathBuf> {
        let term = self.search.trim().to_lowercase();
        if term.is_empty() {
            return vec![];
        }
        let mut hits: Vec<_> = self
            .index
            .iter()
            .filter_map(|(s, p)| s.find(&term).map(|i| (i, s.len(), p)))
            .collect();
        hits.sort_unstable();
        hits.into_iter().take(60).map(|t| t.2.clone()).collect()
    }
}
impl Drop for Library {
    fn drop(&mut self) {
        self.meta_gen.fetch_add(1, Ordering::Relaxed);
        self.index_gen.fetch_add(1, Ordering::Relaxed);
    }
}
pub fn tree(
    ui: &mut Ui,
    p: &Path,
    current: &Path,
    folders: &mut HashMap<PathBuf, Vec<PathBuf>>,
    goto: &mut Option<PathBuf>,
) {
    let label = p.file_name().unwrap_or(p.as_os_str()).to_string_lossy();
    let id = ui.make_persistent_id(p);
    collapsing_header::CollapsingState::load_with_default_open(
        ui.ctx(),
        id,
        current.starts_with(p) && p != current,
    )
    .show_header(ui, |ui| {
        if ui
            .selectable_label(p == current, label)
            .on_hover_text(p.display().to_string())
            .clicked()
        {
            *goto = Some(p.to_owned())
        }
    })
    .body(|ui| {
        let children = folders
            .entry(p.into())
            .or_insert_with(|| {
                let mut v: Vec<_> = fs::read_dir(p)
                    .into_iter()
                    .flatten()
                    .flatten()
                    .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()) && visible(&e.path()))
                    .map(|e| e.path())
                    .collect();
                v.sort();
                v
            })
            .clone();
        for child in children {
            tree(ui, &child, current, folders, goto)
        }
    });
}
