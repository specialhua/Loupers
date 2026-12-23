#[cfg(any(
    all(feature = "backend-glow", feature = "backend-wgpu"),
    not(any(feature = "backend-glow", feature = "backend-wgpu"))
))]
compile_error!("select exactly one renderer");
mod bench;
/// A nonzero delay requests a single pass in egui 0.31. Immediate requests
/// always schedule a second pass, unnecessary for data that's already ready.
fn ready(ctx: &Context) {
    ctx.request_repaint_after(std::time::Duration::from_millis(1))
}

mod textures;
mod zoom;
use eframe::egui::*;
use loupers_core::*;
use loupers_media::{cache::Ram, Pool};
use loupers_platform::Host;
use std::{
    collections::{HashSet, VecDeque},
    path::PathBuf,
    time::{Instant, SystemTime, UNIX_EPOCH},
};
use textures::Textures;
type Key = (PhotoId, DecodeTier);
const THUMB: DecodeTier = DecodeTier::Thumb256;
const PREVIEW: DecodeTier = DecodeTier::PreviewScreen;
fn main() -> eframe::Result {
    let entered = epoch();
    let launch = std::env::var("M0_LAUNCH")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or_else(epoch);
    let mut args = std::env::args_os().skip(1);
    let mut dirs = vec![];
    let mut out = None;
    let mut auto = false;
    let mut workers = 4;
    let mut demosaic = false;
    let mut zoom_test = false;
    let mut read_only = false;
    while let Some(flag) = args.next() {
        match flag.to_str().unwrap_or_default() {
            "--folder" | "--folder-b" => dirs.push(PathBuf::from(args.next().expect("folder"))),
            "--half-size" => demosaic = false,
            "--full-demosaic" => demosaic = true,
            "--bench-zoom" => {
                auto = true;
                zoom_test = true
            }
            "--read-only" => read_only = true,
            "--bench-scroll" => auto = true,
            "--bench-out" => out = Some(PathBuf::from(args.next().expect("json path"))),
            "--workers" => workers = args.next().unwrap().to_str().unwrap().parse().unwrap(),
            _ => panic!(
                "--folder DIR [--folder-b DIR] [--workers 4] [--bench-scroll | --bench-zoom] [--bench-out FILE] [--read-only] [--full-demosaic]"
            ),
        }
    }
    let mut settings = if auto {
        Settings::default()
    } else {
        Settings::read()
    };
    if !dirs.is_empty() {
        settings.last = dirs[0].clone();
        settings.roots = dirs.clone()
    }
    if settings.last.as_os_str().is_empty() {
        settings.last = settings.roots.first().cloned().unwrap_or_default();
    }
    if auto {
        settings.compact = zoom_test;
        settings.language = LangSetting::En;
        let p = out.as_ref().expect("--bench-out");
        loupers_core::xmp::editable(p).expect("output path must be writable");
        let parent = std::path::absolute(p)
            .unwrap()
            .parent()
            .unwrap()
            .canonicalize()
            .unwrap();
        assert!(!dirs
            .iter()
            .any(|d| parent.starts_with(d.canonicalize().unwrap())));
        assert!(!p.exists() || p.extension().is_some_and(|e| e == "json"));
    }
    if auto {
        assert!(
            dirs.len() >= if zoom_test { 1 } else { 2 }
                && out.is_some()
                && dirs.iter().all(|d| d.is_dir()),
            "benchmark requires input directories and output"
        )
    }
    let opts = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_inner_size(if auto && !zoom_test {
                [1100., 720.]
            } else {
                [1320., 820.]
            })
            .with_resizable(!auto)
            .with_min_inner_size([680., 420.]),
        ..Default::default()
    };
    eframe::run_native(
        "Loupers",
        opts,
        Box::new(move |cc| {
            let ctx = cc.egui_ctx.clone();
            ctx.set_visuals(Visuals::dark());
            // In a benchmark each update must correspond to one submitted frame.
            if auto {
                ctx.options_mut(|opt| opt.max_passes = std::num::NonZeroUsize::MIN);
            }
            let wake = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            let signal = wake.clone();
            let pool = Pool::with_platform(
                workers,
                move || {
                    if !signal.swap(true, std::sync::atomic::Ordering::AcqRel) {
                        ready(&ctx)
                    }
                },
                Some(Arc::new(Host)),
                demosaic,
            );
            let ctx = cc.egui_ctx.clone();
            let mut fonts = FontDefinitions::default();
            for (name, file) in [("Studio", "/System/Library/Fonts/SFNS.ttf")] {
                if let Ok(bytes) = std::fs::read(file) {
                    fonts
                        .font_data
                        .insert(name.into(), Arc::new(FontData::from_owned(bytes)));
                    let family = fonts.families.get_mut(&FontFamily::Proportional).unwrap();
                    if name == "Studio" {
                        family.insert(0, name.into())
                    } else {
                        family.push(name.into())
                    }
                }
            }
            ctx.set_fonts(fonts.clone());
            ctx.style_mut(|s| {
                s.visuals.panel_fill = Color32::from_gray(26);
                s.visuals.selection.bg_fill = Color32::from_rgb(46, 91, 110);
                s.spacing.item_spacing = vec2(6., 5.);
            });
            let mut app = App::create(
                ctx,
                settings,
                pool,
                wake,
                auto,
                (auto && !zoom_test)
                    .then(|| bench::Bench::new(launch, entered, out.take().unwrap())),
                auto || read_only,
                fonts,
            );
            if zoom_test {
                app.zoom_run = Some(zoom::ZoomRun::new(&mut app, out.unwrap()))
            }
            Ok(Box::new(app))
        }),
    )
}
fn epoch() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs_f64()
}
use library::{Library, Settings};
use loupers_core::catalog::*;
use std::{
    collections::HashMap,
    fs,
    path::Path,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc, Arc,
    },
};
mod actions;
mod i18n;
mod library;
mod review;
mod sheet;
mod views;
use i18n::*;
const FULL: DecodeTier = DecodeTier::FullRes;
struct App {
    zoom_run: Option<zoom::ZoomRun>,
    debounce: zoom::Debounce,
    sheet: sheet::Sheet,
    review: review::Review,
    #[cfg(test)]
    grid_offset: f32,
    fonts: Option<FontDefinitions>,
    ctx: Context,
    settings: Settings,
    lib: Library,
    files: Vec<Photo>,
    ids: Vec<u64>,
    pool: Pool,
    wake: Arc<AtomicBool>,
    ram: Ram,
    textures: Textures,
    pending: HashSet<Key>,
    failed: HashSet<Key>,
    selection: Selection,
    filter: Filter,
    order: Vec<usize>,
    zoom: f32,
    pan: Vec2,
    hud: bool,
    times: VecDeque<f64>,
    last: Instant,
    bench: Option<bench::Bench>,
    auto: bool,
    sidebar: bool,
    scroll_to: bool,
    cols: usize,
    undo: Vec<loupers_platform::Batch>,
    editors: Vec<String>,
    status: String,
    context_action: Option<actions::Action>,
    inspect: bool,
    read_only: bool,
}
impl App {
    fn create(
        ctx: Context,
        settings: Settings,
        pool: Pool,
        wake: Arc<AtomicBool>,
        auto: bool,
        bench: Option<bench::Bench>,
        read_only: bool,
        fonts: FontDefinitions,
    ) -> Self {
        let lib = Library::new(
            &ctx,
            &settings.roots,
            auto && bench.is_none() && settings.roots.is_empty(),
        );
        let start = settings.last.clone();
        let mut app = App {
            zoom_run: None,
            debounce: Default::default(),
            sheet: Default::default(),
            review: Default::default(),
            #[cfg(test)]
            grid_offset: 0.,
            fonts: Some(fonts),
            settings,
            ctx,
            lib,
            pool,
            wake,
            auto,
            files: vec![],
            ids: vec![],
            ram: Ram::new(10 << 20),
            textures: Textures::default(),
            pending: HashSet::new(),
            failed: HashSet::new(),
            selection: Selection::default(),
            filter: Filter::default(),
            order: vec![],
            zoom: 1.,
            pan: Vec2::ZERO,
            hud: false,
            times: VecDeque::new(),
            last: Instant::now(),
            bench,
            sidebar: true,
            scroll_to: false,
            cols: 1,
            undo: vec![],
            editors: loupers_platform::editors(),
            status: String::new(),
            context_action: None,
            inspect: false,
            read_only,
        };
        if app.bench.is_none() || app.lang() == Lang::ZhHans {
            app.ensure_fonts()
        }
        app.folder(start);
        app
    }

    fn invalidate(&mut self) {
        self.pool.queue.advance();
        self.pending.clear()
    }
    fn switch(&mut self, i: usize) {
        self.folder(self.settings.roots[i].clone())
    }
    fn folder(&mut self, p: PathBuf) {
        self.invalidate();
        self.textures.clear();
        self.ram.clear_all();
        self.failed.clear();
        self.selection = Selection::default();
        self.zoom = 1.;
        self.pan = Vec2::ZERO;
        self.filter = Filter::default();
        self.status.clear();
        self.settings.last = p;
        self.files.clear();
        self.ids.clear();
        self.reload(&[]);
        if self.bench.is_none() {
            if let Some(&first) = self.order.first() {
                self.select(first, Modifiers::NONE);
                self.scroll_to = true;
            }
        }
        self.save();
    }
    fn save(&self) {
        if !self.auto {
            self.settings.save()
        }
    }
    fn reload(&mut self, changes: &[PathBuf]) {
        let root = &self.settings.last;
        let mut next = if root.as_os_str().is_empty() {
            vec![]
        } else {
            scan(root).unwrap_or_else(|e| {
                self.status = e.to_string();
                vec![]
            })
        };
        let prev: HashMap<_, _> = self
            .files
            .iter()
            .enumerate()
            .map(|(i, p)| (p.path.clone(), i))
            .collect();
        let mut selection = Selection::default();
        let mut ids = Vec::with_capacity(next.len());
        let mut changed = HashSet::new();
        let mut structure = next.len() != self.files.len() || changes.is_empty();
        for (i, p) in next.iter_mut().enumerate() {
            let mut reuse = None;
            if let Some(&j) = prev.get(&p.path) {
                let old = &self.files[j];
                p.rejected = old.rejected;
                p.info = old.info.clone();
                p.marks = old.marks.clone();
                if j != i {
                    structure = true
                }
                if self.selection.ids.contains(&j) {
                    selection.ids.insert(i);
                }
                if self.selection.focus == Some(j) {
                    selection.focus = Some(i)
                }
                if self.selection.anchor == Some(j) {
                    selection.anchor = Some(i)
                }
                if p.size == old.size
                    && p.modified == old.modified
                    && p.companions == old.companions
                    && !changes.contains(&p.path)
                {
                    reuse = Some(self.ids[j])
                }
            } else {
                structure = true
            }
            if reuse.is_none()
                || changes
                    .iter()
                    .any(|x| sidecars(&p.path).contains(x) || p.companions.contains(x))
            {
                changed.insert(i);
            }
            static NEXT: AtomicU64 = AtomicU64::new(1);
            ids.push(reuse.unwrap_or_else(|| NEXT.fetch_add(1, Ordering::Relaxed)))
        }
        if structure {
            if self.review.open {
                self.ctx
                    .send_viewport_cmd(ViewportCommand::Fullscreen(false))
            }
            self.review = Default::default();
        }
        self.ids = ids;
        self.files = next;
        if self.fonts.is_some()
            && (self
                .settings
                .roots
                .iter()
                .any(|p| !p.as_os_str().as_encoded_bytes().is_ascii())
                || self
                    .files
                    .iter()
                    .any(|f| !f.path.as_os_str().as_encoded_bytes().is_ascii()))
        {
            self.ensure_fonts()
        }
        self.selection = selection;
        self.reorder();
        if self.lib.enabled {
            self.lib.metadata(
                &self.ctx,
                &self.files,
                if structure { None } else { Some(&changed) },
            )
        }
    }
    fn ensure_fonts(&mut self) {
        if let Some(mut fonts) = self.fonts.take() {
            for file in [
                "/System/Library/Fonts/PingFang.ttc",
                "/System/Library/Fonts/Hiragino Sans GB.ttc",
                "/System/Library/Fonts/STHeiti Light.ttc",
                "/Library/Fonts/Arial Unicode.ttf",
                "C:/Windows/Fonts/msyh.ttc",
                "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
            ] {
                if let Ok(b) = fs::read(file) {
                    fonts
                        .font_data
                        .insert("CJK".into(), Arc::new(FontData::from_owned(b)));
                    fonts
                        .families
                        .get_mut(&FontFamily::Proportional)
                        .unwrap()
                        .push("CJK".into());
                    fonts
                        .families
                        .get_mut(&FontFamily::Monospace)
                        .unwrap()
                        .push("CJK".into());
                    self.ctx.set_fonts(fonts);
                    break;
                }
            }
        }
    }
    fn reorder(&mut self) {
        self.order = self.filter.order(&self.files);
        if self.review.open {
            return;
        }
        let allowed: HashSet<_> = self.order.iter().copied().collect();
        self.selection.ids.retain(|i| allowed.contains(i));
        if self.selection.focus.is_some_and(|i| !allowed.contains(&i)) {
            self.selection.focus = self.selection.ids.iter().next().copied()
        }
    }
    fn background(&mut self, ctx: &Context) {
        if self.lib.apply(&mut self.files) {
            self.reorder()
        }
        if let Some(w) = &mut self.lib.watcher {
            let (changes, delay) = w.poll();
            if let Some(d) = delay {
                ctx.request_repaint_after(d)
            }
            if !changes.is_empty() {
                for r in &self.settings.roots {
                    if !r.is_dir() {
                        w.remove(r)
                    }
                }
                self.lib.children.clear();
                if changes
                    .iter()
                    .any(|p| !matches!(ext(p).as_str(), "xmp" | "acr"))
                {
                    self.lib.refresh(ctx, &self.settings.roots)
                }
                if changes
                    .iter()
                    .any(|p| p == &self.settings.last || p.parent() == Some(&self.settings.last))
                {
                    self.reload(&changes)
                }
            }
        }
    }
    fn request(&mut self, ctx: &Context, i: usize, tier: DecodeTier, priority: Priority) {
        let k = (self.ids[i], tier);
        if self.files[i].video
            || self.textures.has(k)
            || self.failed.contains(&k)
            || !self.pending.insert(k)
        {
            return;
        }
        if tier == THUMB {
            if let Some(data) = self.ram.get(&k.0.to_string()) {
                let w = u32::from_le_bytes(data[..4].try_into().unwrap()) as usize;
                let h = (data.len() - 4) / 4 / w;
                self.textures.put(ctx, k, [w, h], &data[4..]);
                self.pending.remove(&k);
                return;
            }
        }
        self.pool.queue.submit(Job {
            priority,
            generation: self.pool.queue.generation(),
            id: k.0,
            path: self.files[i].path.clone(),
            tier,
        })
    }
    fn plan(&mut self, ctx: &Context, visible: Vec<usize>, prefetch: Vec<usize>) {
        let mut jobs = vec![];
        let tiles = self.tiles();
        if !tiles.is_empty() {
            let mut busy = self.textures.uploading() || self.pending.iter().any(|k| k.1 == FULL);
            for i in tiles {
                jobs.push((i, PREVIEW, Priority::Preview));
                jobs.push((i, THUMB, Priority::Preview));
                let k = (self.ids[i], FULL);
                if self
                    .debounce
                    .check(ctx, self.ids[i], self.review.scale(i), Instant::now())
                    && (!busy || self.pending.contains(&k))
                    && !self.textures.has(k)
                    && !self.failed.contains(&k)
                {
                    jobs.push((i, FULL, Priority::Preview));
                    busy = true
                }
            }
        } else if let Some(i) = self.selection.focus {
            if !self.textures.uploading()
                && self
                    .debounce
                    .check(ctx, self.ids[i], self.zoom, Instant::now())
            {
                jobs.push((i, FULL, Priority::Preview))
            }
            jobs.push((i, PREVIEW, Priority::Preview));
            jobs.push((i, THUMB, Priority::Preview));
            // Prefetch one successor only after the current preview is resident.
            if self.zoom == 1. && self.textures.has((self.ids[i], PREVIEW)) {
                if let Some(&id) = self.order.iter().skip_while(|&&x| x != i).nth(1) {
                    jobs.push((id, PREVIEW, Priority::Prefetch))
                }
            }
        }
        jobs.extend(visible.into_iter().map(|i| (i, THUMB, Priority::Visible)));
        jobs.extend(prefetch.into_iter().map(|i| (i, THUMB, Priority::Prefetch)));
        let wanted: HashMap<_, _> = jobs
            .iter()
            .map(|&(i, t, p)| ((self.ids[i], t), p))
            .collect();
        for k in self.pool.queue.prune(|id, t| wanted.get(&(id, t)).copied()) {
            self.pending.remove(&k);
        }
        for (i, t, p) in jobs {
            self.request(ctx, i, t, p)
        }
    }
    fn drain(&mut self, ctx: &Context) {
        let tiles = self.tiles();
        let full: Vec<_> = if tiles.is_empty() {
            self.selection
                .focus
                .filter(|_| zoom::wants_detail(self.zoom))
                .map(|i| self.ids[i])
                .into_iter()
                .collect()
        } else {
            tiles
                .into_iter()
                .filter(|&i| self.review.detail(i))
                .map(|i| self.ids[i])
                .collect()
        };
        self.debounce.retain(&full);
        self.textures.release_full(&full);
        while let Ok((j, r)) = self.pool.rx.try_recv() {
            if !self.pool.queue.accept(&j) {
                continue;
            }
            let k = (j.id, j.tier);
            self.pending.remove(&k);
            if j.tier == FULL && !full.contains(&j.id) {
                continue;
            }
            match r {
                Ok(img) => {
                    if j.tier == FULL {
                        self.textures.start_full(j.id, img);
                        continue;
                    }
                    if j.tier == THUMB {
                        let mut b = Vec::with_capacity(img.rgba8.len() + 4);
                        b.extend(img.width.to_le_bytes());
                        b.extend(&img.rgba8);
                        self.ram.put(j.id.to_string(), b)
                    }
                    self.textures.put(
                        ctx,
                        k,
                        [img.width as usize, img.height as usize],
                        &img.rgba8,
                    )
                }
                Err(e) => {
                    self.status = format!("{}: {e}", j.path.display());
                    eprintln!("{}", self.status);
                    self.failed.insert(k);
                }
            }
        }
    }
}
impl eframe::App for App {
    fn update(&mut self, ctx: &Context, frame: &mut eframe::Frame) {
        let start = Instant::now();
        if let Some(b) = &self.bench {
            b.pace(self.last)
        }
        let now = Instant::now();
        if let Some(b) = &mut self.bench {
            b.render_time(frame.info().cpu_usage, (now - start).as_secs_f64())
        }
        let dt = (now - self.last).as_secs_f64() * 1000.;
        self.last = now;
        self.times.push_back(dt);
        if self.times.len() > 120 {
            self.times.pop_front();
        }
        self.wake.store(false, Ordering::Release);
        self.background(ctx);
        if self.fonts.is_some()
            && (!self.lib.search.is_ascii()
                || !self.lib.input.is_ascii()
                || self
                    .lib
                    .children
                    .values()
                    .flatten()
                    .any(|p| !p.as_os_str().as_encoded_bytes().is_ascii()))
        {
            self.ensure_fonts()
        }
        self.drain(ctx);
        self.textures.pump(ctx);
        if !self.auto && !self.sheet.active() && !ctx.wants_keyboard_input() {
            self.shortcuts(ctx)
        }
        if self.review.open {
            self.overlay(ctx);
            return;
        }
        if !self.settings.compact || self.bench.is_some() {
            self.toolbar(ctx)
        } else if self.hud || !self.status.is_empty() {
            TopBottomPanel::top("feedback").show(ctx, |ui| self.feedback(ui));
        }
        if self.review.open {
            ctx.request_repaint();
            return;
        }
        if self.sidebar {
            self.side(ctx)
        }
        if self.settings.compact && self.bench.is_none() {
            self.viewer(ctx)
        } else if let Some(i) = self.selection.focus {
            if self.tiles().is_empty() {
                self.review.hover = None;
                self.preview(ctx, i)
            } else {
                SidePanel::right("compare")
                    .exact_width(ctx.available_rect().width() * 0.66)
                    .show(ctx, |ui| self.compare(ui));
            }
        }
        let end = self.grid(ctx, self.bench.as_ref().map(|b| b.offset));
        if let Some(action) = self.context_action.take() {
            self.act(action)
        }
        if !self.auto {
            self.archive_sheet(ctx)
        }
        if let Some(mut z) = self.zoom_run.take() {
            z.advance(ctx, self);
            if !z.fitting() {
                z.tick(ctx, self)
            }
            self.zoom_run = Some(z);
        }
        if let Some(mut b) = self.bench.take() {
            b.tick(ctx, self, now, dt, end);
            self.bench = Some(b)
        }
    }
}
#[cfg(all(test, target_os = "macos"))]
#[test]
fn culling_session() {
    use eframe::egui::Key as K;
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    fs::write(root.join("A.RAF"), loupers_media::fixtures::dng()).unwrap();
    fs::write(root.join("A.JPG"), loupers_media::fixtures::jpeg(11, 1)).unwrap();
    fs::write(root.join("B.JPG"), loupers_media::fixtures::jpeg(13, 6)).unwrap();
    let ctx = Context::default();
    let settings = Settings {
        roots: vec![root.clone()],
        last: root.clone(),
        ..Default::default()
    };
    let mut app = App::create(
        ctx.clone(),
        settings,
        Pool::new(2, || {}),
        Arc::new(AtomicBool::new(false)),
        true,
        None,
        false,
        FontDefinitions::default(),
    );
    let key = |app: &mut App, key: K, modifiers: Modifiers| {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1100., 720.))),
            events: vec![
                Event::Key {
                    key,
                    physical_key: None,
                    modifiers,
                    pressed: true,
                    repeat: false,
                },
                Event::Key {
                    key,
                    physical_key: None,
                    modifiers,
                    pressed: false,
                    repeat: false,
                },
            ],
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| {
            app.shortcuts(ctx);
            app.toolbar(ctx);
            app.side(ctx);
            if let Some(i) = app.selection.focus {
                app.preview(ctx, i)
            }
            app.grid(ctx, None);
        });
    };
    let none = Modifiers::NONE;
    let cmd = Modifiers::COMMAND;
    assert_eq!(app.selection.focus, Some(0));
    key(&mut app, K::ArrowRight, none);
    assert_eq!(app.selection.focus, Some(1));
    key(&mut app, K::ArrowLeft, none);
    key(&mut app, K::Num5, none);
    key(&mut app, K::A, none);
    assert_eq!(
        xmp::read(&root.join("A.RAF"), &Host).unwrap(),
        Marks {
            rating: 5,
            label: "Green".into()
        }
    );
    key(&mut app, K::Num0, none);
    key(&mut app, K::Num0, cmd);
    assert_eq!(
        app.files[0].marks,
        Marks {
            rating: 0,
            label: "Purple".into()
        }
    );
    key(&mut app, K::Num0, none);
    assert!(app.files[0].marks.label.is_empty());
    key(&mut app, K::Num2, none);
    key(&mut app, K::Num2, none);
    assert_eq!(app.files[0].marks.rating, 0);
    app.settings.persist_reject = true;
    key(&mut app, K::X, none);
    assert_eq!(xmp::read(&root.join("A.RAF"), &Host).unwrap().rating, -1);
    key(&mut app, K::X, none);
    app.settings.persist_reject = false;
    key(&mut app, K::G, none);
    assert!(!app.settings.compact);
    key(&mut app, K::X, none);
    key(&mut app, K::X, Modifiers::ALT);
    assert_eq!(app.order, [0]);
    key(&mut app, K::X, Modifiers::ALT);
    key(&mut app, K::A, cmd);
    assert_eq!(app.selection.ids.len(), 2);
    key(&mut app, K::Num3, none);
    assert_eq!(xmp::read(&root.join("B.JPG"), &Host).unwrap().rating, 3);
    key(&mut app, K::Backspace, cmd);
    assert!(app.files.is_empty());
    assert!(!root.join("A.JPG").exists());
    key(&mut app, K::Z, cmd);
    assert_eq!(app.files.len(), 2);
    assert!(root.join("A.JPG").exists() && root.join("A.xmp").exists());
    assert!(!app.files[0].rejected);
}

#[cfg(all(test, target_os = "macos"))]
#[test]
fn grid_input_and_cjk() {
    let tmp = tempfile::tempdir().unwrap();
    let jpg = loupers_media::fixtures::jpeg(7, 1);
    for i in 0..100 {
        fs::write(tmp.path().join(format!("{i}.jpg")), &jpg).unwrap()
    }
    let ctx = Context::default();
    let mut a = App::create(
        ctx.clone(),
        Settings {
            last: tmp.path().into(),
            ..Default::default()
        },
        Pool::new(1, || {}),
        Arc::default(),
        true,
        None,
        true,
        FontDefinitions::default(),
    );
    a.settings.compact = false;
    a.settings.language = LangSetting::ZhHans;
    a.ensure_fonts();
    let run = |a: &mut App, events: Vec<Event>| {
        let _ = ctx.run(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(810., 600.))),
                events,
                ..Default::default()
            },
            |ctx| {
                ctx.fonts(|f| {
                    for ch in include_str!("i18n.rs")
                        .chars()
                        .filter(|c| *c >= '一' && *c <= '鿿')
                    {
                        assert!(f.has_glyph(&FontId::proportional(14.), ch), "{ch}")
                    }
                });
                a.grid(ctx, None);
            },
        );
    };
    for (x, unit) in [(30., MouseWheelUnit::Line), (670., MouseWheelUnit::Point)] {
        run(&mut a, vec![Event::PointerMoved(pos2(x, 260.))]);
        let before = a.grid_offset;
        run(
            &mut a,
            vec![Event::MouseWheel {
                unit,
                delta: vec2(0., -6.),
                modifiers: Modifiers::NONE,
            }],
        );
        assert!(a.grid_offset > before);
    }
    for _ in 0..60 {
        run(&mut a, vec![])
    }
    a.select(a.cols * 8, Modifiers::NONE);
    a.act(actions::Action::Move(a.cols as isize));
    run(&mut a, vec![]);
    assert!(
        (a.grid_offset - (9. * 144. + 72. - 294.)).abs() < 1.,
        "{}",
        a.grid_offset
    );

    let drag = |app: &mut App, x, y, z| {
        let pt = pos2(x, y);
        let end = pos2(x, z);
        let button = |pos, pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        run(app, vec![Event::PointerMoved(pt)]);
        run(app, vec![button(pt, true)]);
        run(app, vec![Event::PointerMoved(end)]);
        run(app, vec![button(end, false)]);
        run(app, vec![]);
    };
    let old = a.grid_offset;
    drag(&mut a, 801., 250., 420.);
    assert!(a.grid_offset > old + 200., "scrollbar {}", a.grid_offset);
    a.filter.sort = Sort::Capture;
    for (i, f) in a.files.iter_mut().enumerate() {
        f.info.date = format!("2025-08-{:02}", 1 + i / 10)
    }
    a.reorder();
    run(&mut a, vec![]);
    drag(&mut a, 798., 410., 75.);
    assert!(a.grid_offset < 900., "date map {}", a.grid_offset);
}
