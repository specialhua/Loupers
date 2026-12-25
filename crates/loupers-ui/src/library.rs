use super::*;
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
    Internal,
    External,
    SdCard,
    Removable,
    Network,
    #[default]
    Folder,
}
impl From<loupers_platform::VolumeKind> for SourceKind {
    fn from(k: loupers_platform::VolumeKind) -> Self {
        match k {
            loupers_platform::VolumeKind::Internal => Self::Internal,
            loupers_platform::VolumeKind::External => Self::External,
            loupers_platform::VolumeKind::SdCard => Self::SdCard,
            loupers_platform::VolumeKind::Removable => Self::Removable,
            loupers_platform::VolumeKind::Network => Self::Network,
            loupers_platform::VolumeKind::Folder => Self::Folder,
        }
    }
}
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct SavedSource {
    pub path: PathBuf,
    pub kind: SourceKind,
    pub volume: String,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RootState {
    pub kind: SourceKind,
    pub volume: String,
    pub online: Option<bool>,
}
impl RootState {
    pub fn is_offline(&self) -> bool {
        self.online == Some(false)
    }
    pub fn is_online(&self) -> bool {
        self.online == Some(true)
    }
}
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Settings {
    pub theme: ThemeSetting,
    pub raw_preview: RawPreview,
    pub copy: archive::Options,
    pub language: LangSetting,
    pub label_set: LabelSet,
    pub persist_reject: bool,
    pub roots: Vec<PathBuf>,
    pub sources: Vec<SavedSource>,
    pub last: PathBuf,
    #[serde(rename = "strip")]
    pub compact: bool,
    pub columns: usize,
    pub burst_columns: usize,
    pub editor: Option<String>,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: ThemeSetting::Auto,
            raw_preview: RawPreview::Auto,
            copy: Default::default(),
            language: Default::default(),
            label_set: Default::default(),
            persist_reject: false,
            roots: vec![],
            sources: vec![],
            last: Default::default(),
            compact: true,
            columns: 0,
            burst_columns: 0,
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
// One running task and one replaceable request per kind of I/O.
// A blocked filesystem call never causes another worker to be spawned.
type Task = Box<dyn FnOnce() + Send>;
#[derive(Default)]
pub struct Latest(Arc<std::sync::Mutex<Slot>>);
#[derive(Default)]
struct Slot {
    running: bool,
    next: Option<Task>,
}
impl Latest {
    pub fn submit(&self, task: impl FnOnce() + Send + 'static) {
        let slot = self.0.clone();
        let mut state = slot.lock().unwrap();
        if state.running {
            state.next = Some(Box::new(task));
            return;
        }
        state.running = true;
        drop(state);
        std::thread::spawn(move || {
            let mut run: Task = Box::new(task);
            loop {
                run();
                let mut state = slot.lock().unwrap();
                if let Some(next) = state.next.take() {
                    run = next
                } else {
                    state.running = false;
                    break;
                }
            }
        });
    }
}

/// Registration may enumerate an entire mounted volume. Only the background
/// worker waits for the native watcher. The UI polls opportunistically.
pub struct Watching {
    worker: Latest,
    native: Arc<std::sync::Mutex<loupers_platform::Monitor>>,
    desired: HashSet<PathBuf>,
    ctx: Context,
    errors: mpsc::SyncSender<Message>,
}
impl Watching {
    fn new(ctx: &Context, roots: &[PathBuf], errors: mpsc::SyncSender<Message>) -> Option<Self> {
        let c = ctx.clone();
        let native = loupers_platform::Monitor::new(move || ready(&c)).ok()?;
        let w = Self {
            worker: Default::default(),
            native: Arc::new(std::sync::Mutex::new(native)),
            desired: roots.iter().cloned().collect(),
            ctx: ctx.clone(),
            errors,
        };
        w.sync();
        Some(w)
    }
    fn sync(&self) {
        let desired = self.desired.clone();
        let native = self.native.clone();
        let ctx = self.ctx.clone();
        let errors = self.errors.clone();
        self.worker.submit(move || {
            let failures = native.lock().unwrap().set_roots(&desired);
            for (path, msg) in failures {
                if errors.send(Message::WatchError(path, msg)).is_err() {
                    break;
                }
                ready(&ctx)
            }
            ready(&ctx);
        });
    }
    pub fn add(&mut self, p: &Path) {
        self.desired.insert(p.into());
        self.sync()
    }
    pub fn remove(&mut self, p: &Path) {
        if self.desired.remove(p) {
            self.sync()
        }
    }
    pub fn poll(&self) -> (Vec<PathBuf>, Option<std::time::Duration>, bool) {
        let Ok(mut watcher) = self.native.try_lock() else {
            return (vec![], None, false);
        };
        let (changes, delay) = watcher.poll();
        (changes, delay, watcher.take_overflow())
    }
}

pub enum Message {
    Editors(Vec<String>),
    WatchError(PathBuf, String),
    Index(u64, Vec<(String, PathBuf)>, HashMap<PathBuf, Vec<PathBuf>>),
    Details(u64, usize, PathBuf, Box<Info>, Marks, u64),
    Marks(u64, usize, PathBuf, Marks, u64),
    Sources(u64, Vec<(PathBuf, loupers_platform::VolumeInfo)>),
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
    pub watcher: Option<Watching>,
    pub watch_error: Option<String>,
    pub editors: Vec<String>,
    probes: Latest,
    indexing: Latest,
    reads: Latest,
    updates: Latest,
    marks: Latest,
    pending_details: Arc<std::sync::Mutex<HashSet<usize>>>,
    pending_marks: Arc<std::sync::Mutex<HashSet<usize>>>,
    tx: mpsc::SyncSender<Message>,
    pub rx: mpsc::Receiver<Message>,
    index_gen: Arc<AtomicU64>,
    meta_gen: Arc<AtomicU64>,
    source_gen: Arc<AtomicU64>,
    xmp_seq: Arc<AtomicU64>,
    pub index: Vec<(String, PathBuf)>,
    pub children: HashMap<PathBuf, Vec<PathBuf>>,
    pub root_states: HashMap<PathBuf, RootState>,
    pub search: String,
    pub input: String,
}
impl Library {
    pub fn new(ctx: &Context, roots: &[PathBuf], saved: &[SavedSource], auto: bool) -> Self {
        let (tx, rx) = mpsc::sync_channel(128);
        let discover = tx.clone();
        let repaint = ctx.clone();
        std::thread::spawn(move || {
            let _ = discover.send(Message::Editors(loupers_platform::editors()));
            ready(&repaint);
        });
        let watcher = if auto {
            None
        } else {
            Watching::new(ctx, roots, tx.clone())
        };
        let mut root_states = HashMap::new();
        for p in roots {
            let state = saved
                .iter()
                .find(|s| &s.path == p)
                .map(|s| RootState {
                    kind: s.kind,
                    volume: s.volume.clone(),
                    online: None,
                })
                .unwrap_or_default();
            root_states.insert(p.clone(), state);
        }
        let l = Self {
            editors: vec![],
            probes: Latest::default(),
            indexing: Latest::default(),
            reads: Latest::default(),
            updates: Latest::default(),
            marks: Latest::default(),
            pending_details: Default::default(),
            pending_marks: Default::default(),
            rules: exif_rules(),
            watcher,
            watch_error: None,
            enabled: !auto,
            meta_busy: Arc::default(),
            index_busy: Arc::default(),
            tx,
            rx,
            index_gen: Arc::default(),
            meta_gen: Arc::default(),
            source_gen: Arc::default(),
            xmp_seq: Arc::new(AtomicU64::new(1)),
            index: vec![],
            children: HashMap::new(),
            root_states,
            search: String::new(),
            input: String::new(),
        };
        if !auto {
            l.refresh(ctx, roots);
            l.probe_roots(ctx, roots);
        }
        l
    }
    pub fn probe_roots(&self, ctx: &Context, roots: &[PathBuf]) {
        let gen = self.source_gen.clone();
        let n = gen.fetch_add(1, Ordering::Relaxed) + 1;
        if roots.is_empty() {
            return;
        }
        let list = roots.to_vec();
        let tx = self.tx.clone();
        let c = ctx.clone();
        self.probes.submit(move || {
            let mut results = Vec::with_capacity(list.len());
            for p in list {
                if n != gen.load(Ordering::Relaxed) {
                    return;
                }
                let info = loupers_platform::volume(&p);
                results.push((p, info));
            }
            if n == gen.load(Ordering::Relaxed) && tx.send(Message::Sources(n, results)).is_ok() {
                ready(&c);
            }
        });
    }
    pub fn refresh(&self, ctx: &Context, roots: &[PathBuf]) {
        let gen = self.index_gen.clone();
        let n = gen.fetch_add(1, Ordering::Relaxed) + 1;
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        let mut dirs = roots.to_vec();
        let busy = self.index_busy.clone();
        busy.store(n, Ordering::Release);
        self.indexing.submit(move || {
            let mut seen = HashSet::new();
            let mut batch = vec![];
            let mut children: HashMap<PathBuf, Vec<PathBuf>> = HashMap::new();
            while let Some(p) = dirs.pop() {
                if n != gen.load(Ordering::Relaxed) {
                    return;
                }
                if !seen.insert(p.clone()) {
                    continue;
                }
                for f in fs::read_dir(&p).into_iter().flatten().flatten() {
                    if n != gen.load(Ordering::Relaxed) {
                        return;
                    }
                    let path = f.path();
                    if !visible(&path) {
                        continue;
                    }
                    let Ok(ty) = f.file_type() else { continue };
                    if ty.is_dir() {
                        children.entry(p.clone()).or_default().push(path.clone());
                        dirs.push(path.clone())
                    } else if !ty.is_file() || !supported(&path) {
                        continue;
                    }
                    batch.push((f.file_name().to_string_lossy().to_lowercase(), path))
                }
            }
            batch.sort();
            for v in children.values_mut() {
                v.sort()
            }
            if n == gen.load(Ordering::Relaxed) {
                let _ = tx.send(Message::Index(n, batch, children));
            }
            let _ = busy.compare_exchange(n, 0, Ordering::AcqRel, Ordering::Relaxed);
            ready(&ctx);
        });
    }
    pub fn xmp_seq(&self) -> Arc<AtomicU64> {
        self.xmp_seq.clone()
    }
    pub fn next_xmp_seq(&self) -> u64 {
        self.xmp_seq.fetch_add(1, Ordering::AcqRel) + 1
    }
    pub fn cancel_metadata(&self) {
        self.meta_gen.fetch_add(1, Ordering::AcqRel);
        self.meta_busy.store(0, Ordering::Release);
    }
    pub fn metadata(&self, ctx: &Context, photos: &[Photo], only: Option<&HashSet<usize>>) {
        let rules = self.rules.clone();
        let gen = self.meta_gen.clone();
        let n = if only.is_none() {
            gen.fetch_add(1, Ordering::Relaxed) + 1
        } else {
            gen.load(Ordering::Relaxed)
        };
        let pending = self.pending_details.clone();
        let mut ids = pending.lock().unwrap();
        if let Some(set) = only {
            ids.extend(set);
        } else {
            ids.clear();
            self.pending_marks.lock().unwrap().clear()
        }
        let list: Vec<_> = photos
            .iter()
            .enumerate()
            .filter(|(i, _)| only.is_none() || ids.contains(i))
            .map(|(i, p)| (i, p.path.clone(), p.companions.first().cloned()))
            .collect();
        drop(ids);
        let tx = self.tx.clone();
        if list.is_empty() {
            if only.is_none() {
                self.meta_busy.store(0, Ordering::Release);
            }
            return;
        }
        let c = ctx.clone();
        let busy = self.meta_busy.clone();
        let seq = self.xmp_seq.clone();
        let full = only.is_none();
        if full {
            busy.store(n, Ordering::Release);
        }
        (if only.is_some() {
            &self.updates
        } else {
            &self.reads
        })
        .submit(move || {
            for (idx, (i, p, jpg)) in list.into_iter().enumerate() {
                if n != gen.load(Ordering::Relaxed) {
                    return;
                }
                if !full {
                    pending.lock().unwrap().remove(&i);
                }
                let read_seq = seq.load(Ordering::Acquire);
                let marks = xmp::read(&p, &Host).unwrap_or_default();
                let mut info = loupers_media::inspect_with_rules(&p, &rules);
                if info.camera.trim().is_empty() {
                    if let Some(path) = jpg {
                        info = loupers_media::inspect_with_rules(&path, &rules)
                    }
                }
                if tx
                    .send(Message::Details(n, i, p, Box::new(info), marks, read_seq))
                    .is_err()
                {
                    return;
                }
                if idx % 24 == 0 {
                    ready(&c)
                }
            }
            if full {
                let _ = busy.compare_exchange(n, 0, Ordering::AcqRel, Ordering::Relaxed);
            }
            ready(&c);
        });
    }
    pub fn refresh_marks(&self, ctx: &Context, photos: &[Photo], only: &HashSet<usize>) {
        if only.is_empty() {
            return;
        }
        let gen = self.meta_gen.clone();
        let n = gen.load(Ordering::Relaxed);
        let seq = self.xmp_seq.clone();
        let pending = self.pending_marks.clone();
        let mut ids = pending.lock().unwrap();
        ids.extend(only);
        let list: Vec<_> = ids
            .iter()
            .copied()
            .filter(|&i| i < photos.len())
            .map(|i| (i, photos[i].path.clone()))
            .collect();
        drop(ids);
        if list.is_empty() {
            return;
        }
        let tx = self.tx.clone();
        let c = ctx.clone();
        self.marks.submit(move || {
            for (idx, (i, p)) in list.into_iter().enumerate() {
                if n != gen.load(Ordering::Relaxed) {
                    return;
                }
                pending.lock().unwrap().remove(&i);
                let read_seq = seq.load(Ordering::Acquire);
                let marks = xmp::read(&p, &Host).unwrap_or_default();
                if tx.send(Message::Marks(n, i, p, marks, read_seq)).is_err() {
                    return;
                }
                if idx % 24 == 0 {
                    ready(&c)
                }
            }
            ready(&c);
        });
    }
    pub fn apply(
        &mut self,
        photos: &mut [Photo],
        accept_marks: impl Fn(&Path, u64) -> bool,
    ) -> (bool, Option<Vec<(PathBuf, loupers_platform::VolumeInfo)>>) {
        let mut dirty = false;
        let mut probed = None;
        for msg in self.rx.try_iter() {
            match msg {
                Message::WatchError(path, msg)
                    if self
                        .watcher
                        .as_ref()
                        .is_some_and(|w| w.desired.contains(&path)) =>
                {
                    self.watch_error = Some(msg)
                }
                Message::Editors(names) => self.editors = names,
                Message::Index(n, items, children)
                    if n == self.index_gen.load(Ordering::Relaxed) =>
                {
                    self.children = children;
                    self.index = items
                }
                Message::Sources(n, list) if n == self.source_gen.load(Ordering::Relaxed) => {
                    probed = Some(list);
                }
                Message::Details(n, i, path, info, marks, read_seq)
                    if n == self.meta_gen.load(Ordering::Relaxed)
                        && photos.get(i).is_some_and(|p| p.path == path) =>
                {
                    photos[i].info = *info;
                    if accept_marks(&path, read_seq) {
                        if marks.rating == -1 || photos[i].marks.rating == -1 {
                            photos[i].rejected = marks.rating == -1
                        }
                        photos[i].marks = marks;
                    }
                    dirty = true
                }
                Message::Marks(n, i, path, marks, read_seq)
                    if n == self.meta_gen.load(Ordering::Relaxed)
                        && photos.get(i).is_some_and(|p| p.path == path) =>
                {
                    if accept_marks(&path, read_seq) {
                        let rejected = if marks.rating == -1 || photos[i].marks.rating == -1 {
                            marks.rating == -1
                        } else {
                            photos[i].rejected
                        };
                        if photos[i].marks != marks || photos[i].rejected != rejected {
                            photos[i].marks = marks;
                            photos[i].rejected = rejected;
                            dirty = true;
                        }
                    }
                }
                _ => (),
            }
        }
        (dirty, probed)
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
        self.source_gen.fetch_add(1, Ordering::Relaxed);
    }
}
pub fn path_volume_hint(p: &Path) -> Option<String> {
    let mut comps = p.components();
    if !matches!(comps.next(), Some(std::path::Component::RootDir)) {
        return None;
    }
    match comps.next() {
        Some(std::path::Component::Normal(v)) if v == "Volumes" => {}
        _ => return None,
    }
    match comps.next() {
        Some(std::path::Component::Normal(name)) if !name.is_empty() => {
            Some(name.to_string_lossy().into_owned())
        }
        _ => None,
    }
}
pub fn display_volume<'a>(p: &'a Path, state: &'a RootState) -> Option<std::borrow::Cow<'a, str>> {
    if !state.volume.is_empty() {
        Some(std::borrow::Cow::Borrowed(state.volume.as_str()))
    } else {
        path_volume_hint(p).map(std::borrow::Cow::Owned)
    }
}
pub fn root_subtitle(p: &Path, state: &RootState, l: Lang) -> String {
    let vol = display_volume(p, state);
    let mut parts = Vec::with_capacity(3);
    if state.is_offline() {
        parts.push(l.offline());
    }
    parts.push(l.source_kind(state.kind));
    if let Some(name) = vol.as_deref() {
        parts.push(name);
    }
    parts.join(" · ")
}
pub fn root_tooltip(p: &Path, state: &RootState, l: Lang) -> String {
    let mut lines = vec![
        p.display().to_string(),
        format!("{}: {}", l.source_label(), l.source_kind_full(state.kind)),
    ];
    if let Some(name) = display_volume(p, state) {
        lines.push(format!("{}: {}", l.volume_label(), name));
    }
    if let Some(online) = state.online {
        lines.push(format!(
            "{}: {}",
            l.status_label(),
            if online { l.online() } else { l.offline() }
        ));
    }
    lines.join("\n")
}
#[allow(clippy::too_many_arguments)]
pub fn root_tree(
    ui: &mut Ui,
    idx: usize,
    p: &Path,
    state: &RootState,
    current: &Path,
    l: Lang,
    folders: &mut HashMap<PathBuf, Vec<PathBuf>>,
    goto: &mut Option<views::NavTarget>,
) {
    let pal = Palette::get(ui.ctx());
    let label = p.file_name().unwrap_or(p.as_os_str()).to_string_lossy();
    let sub = root_subtitle(p, state, l);
    let tip = root_tooltip(p, state, l);
    let selected = p == current;
    let offline = state.is_offline();
    let header_ui = |ui: &mut Ui, goto: &mut Option<views::NavTarget>| {
        let title_col = if selected {
            pal.text_on_selected
        } else if !offline {
            pal.text_primary
        } else {
            pal.text_secondary
        };
        let sub_col = if offline {
            pal.status_warn
        } else {
            pal.text_secondary
        };
        let resp = ui
            .selectable_label(selected, RichText::new(label.as_ref()).color(title_col))
            .on_hover_text(&tip);
        if resp.clicked() {
            *goto = Some(views::NavTarget::Root(idx));
        }
        let sub_resp = ui
            .add(
                Label::new(RichText::new(&sub).size(10.5).color(sub_col))
                    .truncate()
                    .sense(Sense::click()),
            )
            .on_hover_text(&tip);
        if sub_resp.clicked() {
            *goto = Some(views::NavTarget::Root(idx));
        }
    };
    if !state.is_online() {
        ui.indent(ui.make_persistent_id(("offline-root", p)), |ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 1.;
                header_ui(ui, goto);
            });
        });
        return;
    }
    let id = ui.make_persistent_id(p);
    collapsing_header::CollapsingState::load_with_default_open(
        ui.ctx(),
        id,
        current.starts_with(p) && p != current,
    )
    .show_header(ui, |ui| {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 1.;
            header_ui(ui, goto);
        });
    })
    .body(|ui| {
        let children = folders.get(p).cloned().unwrap_or_default();
        for child in children {
            tree(ui, &child, current, folders, goto)
        }
    });
}
pub fn tree(
    ui: &mut Ui,
    p: &Path,
    current: &Path,
    folders: &mut HashMap<PathBuf, Vec<PathBuf>>,
    goto: &mut Option<views::NavTarget>,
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
            *goto = Some(views::NavTarget::Folder(p.to_owned()))
        }
    })
    .body(|ui| {
        let children = folders.get(p).cloned().unwrap_or_default();
        for child in children {
            tree(ui, &child, current, folders, goto)
        }
    });
}
