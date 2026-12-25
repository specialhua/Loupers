#[cfg(any(
    all(feature = "backend-glow", feature = "backend-wgpu"),
    not(any(feature = "backend-glow", feature = "backend-wgpu"))
))]
compile_error!("select exactly one renderer");
mod bench;
mod browsing;
mod chrome;
mod icons;
mod theme;
use icons::{button as icon, Icon};
use theme::{Palette, ThemeSetting};

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
enum ScrollTo {
    Reveal,
    Center,
}
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
enum ViewMode {
    Grid,
    Preview,
    PreviewCompare,
    Review,
}
struct QuickLook {
    photo: Option<usize>,
    zoom: f32,
    pan: Vec2,
    ignore_scroll: bool,
}
impl Default for QuickLook {
    fn default() -> Self {
        Self {
            photo: None,
            zoom: 1.,
            pan: Vec2::ZERO,
            ignore_scroll: false,
        }
    }
}
impl QuickLook {
    fn is_open(&self) -> bool {
        self.photo.is_some()
    }
}
impl App {
    fn chrome(&mut self, ctx: &Context) {
        self.header(ctx);
        // Reserve the full sidebar before placing the adjacent browse footer.
        if self.sidebar {
            self.side(ctx);
        }
        self.footer(ctx);
    }

    fn mode(&self) -> ViewMode {
        if self.review.open {
            ViewMode::Review
        } else if !self.settings.compact {
            ViewMode::Grid
        } else if (2..=4).contains(&self.browse.selection.ids.len()) {
            ViewMode::PreviewCompare
        } else {
            ViewMode::Preview
        }
    }
}
/// A nonzero delay requests a single pass in egui 0.31. Immediate requests
/// always schedule a second pass, unnecessary for data that's already ready.
fn ready(ctx: &Context) {
    ctx.request_repaint_after(std::time::Duration::from_millis(1))
}

mod sensor;
mod textures;
mod zoom;
use eframe::egui::*;
use loupers_core::*;
use loupers_media::{cache::Ram, Pool, Source};
use loupers_platform::{pingfang, Host};
use std::{
    collections::{HashSet, VecDeque},
    path::PathBuf,
    time::{Instant, SystemTime, UNIX_EPOCH},
};
use textures::Textures;
type Key = (PhotoId, DecodeTier);
const THUMB: DecodeTier = DecodeTier::Thumb256;
const PREVIEW: DecodeTier = DecodeTier::PreviewScreen;
#[cfg(all(test, target_os = "macos"))]
const SFNS: &str = "/System/Library/Fonts/SFNS.ttf";
fn studio_fonts() -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    if let Some(bytes) = loupers_platform::sfns() {
        fonts
            .font_data
            .insert("Studio".into(), Arc::new(FontData::from_static(bytes)));
        fonts
            .families
            .get_mut(&FontFamily::Proportional)
            .unwrap()
            .insert(0, "Studio".into());
    }
    fonts
}

fn add_cjk(fonts: &mut FontDefinitions) -> bool {
    if let Some(bytes) = pingfang() {
        // Positive shifts down. Calibrated against the rendered SFNS and Hack glyph bounds.
        for (family, name, offset) in [
            (
                FontFamily::Proportional,
                "CJK",
                if fonts.font_data.contains_key("Studio") {
                    0.024
                } else {
                    0.
                },
            ),
            (FontFamily::Monospace, "CJK-Mono", -0.022),
        ] {
            let mut data = FontData::from_static(bytes);
            data.tweak.y_offset_factor = offset;
            fonts.font_data.insert(name.into(), Arc::new(data));
            fonts.families.get_mut(&family).unwrap().push(name.into());
        }
        return true;
    }
    for file in [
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
            for family in [FontFamily::Proportional, FontFamily::Monospace] {
                fonts.families.get_mut(&family).unwrap().push("CJK".into());
            }
            return true;
        }
    }
    false
}

#[cfg(all(test, target_os = "macos"))]
#[test]
fn mixed_script_alignment() {
    if pingfang().is_none() || !Path::new(SFNS).exists() {
        return;
    }
    let mut fonts = studio_fonts();
    assert!(add_cjk(&mut fonts));
    assert_eq!(
        fonts.font_data["CJK"].font.as_ptr(),
        fonts.font_data["CJK-Mono"].font.as_ptr()
    );
    let mut worst = 0f32;
    for scale in [1., 2.] {
        let ctx = Context::default();
        ctx.set_fonts(fonts.clone());
        let mut input = RawInput::default();
        input
            .viewports
            .get_mut(&ViewportId::ROOT)
            .unwrap()
            .native_pixels_per_point = Some(scale);
        let _ = ctx.run(input, |ctx| {
            ctx.fonts(|f| {
                for size in [12., 13., 14., 16.] {
                    for (id, latin, cjk) in [
                        (FontId::proportional(size), "897", "张照片"),
                        (FontId::proportional(size), "2", "个来源"),
                        (FontId::monospace(size), "16.7", "网格"),
                    ] {
                        let text = format!("{latin} {cjk}");
                        assert!(text.chars().all(|ch| f.has_glyph(&id, ch)));
                        let galley = f.layout_no_wrap(text, id, Color32::WHITE);
                        let row = &galley.rows[0];
                        let vertices = &row.visuals.mesh.vertices;
                        let center = |v: &[epaint::Vertex]| {
                            v.iter()
                                .fold(Rect::NOTHING, |mut bounds, v| {
                                    bounds.extend_with(v.pos);
                                    bounds
                                })
                                .center()
                                .y
                        };
                        let (digits, han) = vertices.split_at(latin.len() * 4);
                        let delta = center(digits) - center(han);
                        println!("{scale}x {size} {latin} {cjk} {delta}");
                        worst = worst.max(delta.abs());
                    }
                }
            })
        });
    }
    assert!(worst <= 1., "maximum visual center error: {worst} pt");
}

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
    let mut similarity = false;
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
            "--bench-scroll" => auto = true,"--bench-similarity"=>{auto=true;similarity=true},
            "--bench-out" => out = Some(PathBuf::from(args.next().expect("json path"))),
            "--workers" => workers = args.next().unwrap().to_str().unwrap().parse().unwrap(),
            _ => panic!(
                "--folder DIR [--folder-b DIR] [--workers 4] [--bench-scroll | --bench-similarity | --bench-zoom] [--bench-out FILE] [--read-only] [--full-demosaic]"
            ),
        }
    }
    if demosaic && !zoom_test {
        eprintln!("--full-demosaic requires --bench-zoom");
        std::process::exit(2);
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
            dirs.len() >= if zoom_test || similarity { 1 } else { 2 }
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
            theme::install(&ctx, settings.theme, auto);
            // In a benchmark each update must correspond to one submitted frame.
            if auto {
                ctx.options_mut(|opt| opt.max_passes = std::num::NonZeroUsize::MIN);
            }
            let wake = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            let signal = wake.clone();
            let pool = Pool::with_platform(
                if similarity { 4 } else { workers },
                move || {
                    if !signal.swap(true, std::sync::atomic::Ordering::AcqRel) {
                        ready(&ctx)
                    }
                },
                Some(Arc::new(Host)),
                demosaic,
            );
            let ctx = cc.egui_ctx.clone();
            let fonts = studio_fonts();
            ctx.set_fonts(fonts.clone());

            let mut app = App::create(
                ctx,
                settings,
                pool,
                wake,
                auto,
                (auto && !zoom_test).then(|| {
                    bench::Bench::new(
                        launch,
                        entered,
                        out.take().unwrap(),
                        similarity.then_some(workers),
                    )
                }),
                auto || read_only,
                fonts,
            );
            app.demosaic = demosaic;
            if zoom_test {
                app.browse.loader.zoom = out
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
struct BrowseState {
    lib: Library,
    files: Vec<Photo>,
    ids: Vec<u64>,
    selection: Selection,
    filter: Filter,
    order: Vec<usize>,
    folder_gen: u64,
    canonical_last: PathBuf,
    pending_watch: HashSet<PathBuf>,
    pending_sources: Option<Vec<(PathBuf, loupers_platform::VolumeInfo)>>,
    loader: browsing::Browsing,
    scroll_to: Option<ScrollTo>,
}
struct DecodeState {
    pool: Pool,
    wake: Arc<AtomicBool>,
    ram: Arc<Ram>,
    textures: Textures,
    pending: HashSet<Key>,
    failed: HashSet<Key>,
    full_deferred: HashSet<PhotoId>,
    last_active_tile: Option<PhotoId>,
    sensor: sensor::Inspection,
    raw_cost_acknowledged: bool,
    debounce: zoom::Debounce,
}
impl DecodeState {
    fn invalidate(&mut self) {
        self.pool.queue.advance();
        self.pending.clear()
    }
}
#[derive(Default)]
struct TaskState {
    sheet: sheet::Sheet,
    similarity: review::Similarity,
    undo: Vec<loupers_platform::Batch>,
    photo_write_seq: HashMap<PathBuf, u64>,
}
struct App {
    tasks: TaskState,
    decode: DecodeState,
    browse: BrowseState,
    zoom_run: Option<zoom::ZoomRun>,
    review: review::Review,
    quick: QuickLook,
    grid_ignore_scroll: bool,
    #[cfg(test)]
    grid_offset: f32,
    fonts: Option<FontDefinitions>,
    ctx: Context,
    settings: Settings,
    zoom: f32,
    pan: Vec2,
    hud: bool,
    times: VecDeque<f64>,
    last: Instant,
    bench: Option<bench::Bench>,
    auto: bool,
    sidebar: bool,
    cols: usize,
    status: String,
    context_action: Option<actions::Action>,
    inspect: bool,
    read_only: bool,
    demosaic: bool,
    #[cfg(test)]
    reload_count: usize,
    #[cfg(test)]
    xmp_refresh_count: usize,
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
            &settings.sources,
            auto && bench.is_none() && settings.roots.is_empty(),
        );
        let start = settings.last.clone();
        let mut app = App {
            tasks: Default::default(),
            decode: DecodeState {
                pool,
                wake,
                ram: Arc::new(Ram::new(10 << 20)),
                textures: Textures::default(),
                pending: HashSet::new(),
                failed: HashSet::new(),
                full_deferred: HashSet::new(),
                last_active_tile: None,
                sensor: Default::default(),
                raw_cost_acknowledged: false,
                debounce: Default::default(),
            },
            browse: BrowseState {
                lib,
                files: vec![],
                ids: vec![],
                selection: Selection::default(),
                filter: Filter::default(),
                order: vec![],
                folder_gen: 0,
                canonical_last: PathBuf::new(),
                pending_watch: HashSet::new(),
                pending_sources: None,
                loader: Default::default(),
                scroll_to: None,
            },
            zoom_run: None,
            review: Default::default(),
            quick: Default::default(),
            grid_ignore_scroll: false,
            #[cfg(test)]
            grid_offset: 0.,
            fonts: Some(fonts),
            settings,
            ctx,
            auto,
            zoom: 1.,
            pan: Vec2::ZERO,
            hud: false,
            times: VecDeque::new(),
            last: Instant::now(),
            bench,
            sidebar: true,
            cols: 1,
            status: String::new(),
            context_action: None,
            inspect: false,
            read_only,
            demosaic: false,
            #[cfg(test)]
            reload_count: 0,
            #[cfg(test)]
            xmp_refresh_count: 0,
        };
        if app.bench.is_none() || app.lang() == Lang::ZhHans {
            app.ensure_fonts()
        }
        app.folder(start);
        #[cfg(test)]
        app.wait_folder();
        app
    }

    fn switch(&mut self, i: usize) {
        self.folder(self.settings.roots[i].clone())
    }
    pub(crate) fn open_quick_look(&mut self) {
        if self.mode() != ViewMode::Grid {
            return;
        }
        let target = self
            .browse
            .selection
            .focus
            .filter(|i| self.browse.order.contains(i))
            .or_else(|| self.browse.order.first().copied());
        if let Some(i) = target {
            self.quick.photo = Some(i);
            self.quick.zoom = 1.;
            self.quick.pan = Vec2::ZERO;
            self.quick.ignore_scroll = true;
            self.ctx.request_repaint();
        }
    }
    pub(crate) fn close_quick_look(&mut self) {
        if !self.quick.is_open() {
            return;
        }
        self.quick = QuickLook::default();
        self.grid_ignore_scroll = true;
        self.decode.textures.release_full(&[]);
        self.decode.debounce.retain(&[]);
        for k in self
            .decode
            .pool
            .queue
            .prune(|_, t| (t == THUMB).then_some(Priority::Visible))
        {
            self.decode.pending.remove(&k);
        }
        self.ctx.request_repaint();
    }
    pub(crate) fn step_quick_look(&mut self, delta: isize) {
        let Some(cur) = self.quick.photo else {
            return;
        };
        let Some(pos) = self.browse.order.iter().position(|&x| x == cur) else {
            self.close_quick_look();
            return;
        };
        let next_pos = pos
            .saturating_add_signed(delta)
            .min(self.browse.order.len() - 1);
        let next = self.browse.order[next_pos];
        if next != cur {
            self.quick.photo = Some(next);
            self.quick.zoom = 1.;
            self.quick.pan = Vec2::ZERO;
            self.quick.ignore_scroll = true;
            self.decode.textures.release_full(&[]);
            self.decode.debounce.retain(&[]);
            self.ctx.request_repaint();
        }
    }
    fn folder(&mut self, p: PathBuf) {
        if self.tasks.sheet.has_job() {
            return;
        }
        self.close_quick_look();
        self.tasks.sheet.close_mode();
        self.browse.folder_gen = self.browse.folder_gen.wrapping_add(1);
        self.tasks.photo_write_seq.clear();
        self.browse.pending_watch.clear();
        self.decode.invalidate();
        self.decode.textures.clear();
        self.decode.ram = Arc::new(Ram::new(10 << 20));
        self.decode.sensor = Default::default();
        self.decode.debounce.retain(&[]);
        self.decode.failed.clear();
        self.decode.full_deferred.clear();
        self.decode.last_active_tile = None;
        self.browse.selection = Selection::default();
        self.zoom = 1.;
        self.pan = Vec2::ZERO;
        self.browse.filter = Filter::default();
        self.status.clear();
        self.browse.canonical_last.clear();
        self.browse.loader.cancel();
        self.browse.loader.initial = true;
        self.settings.last = p;
        self.browse.lib.cancel_metadata();
        self.browse.files.clear();
        self.browse.ids.clear();
        self.browse.order.clear();
        if self.review.open {
            self.ctx
                .send_viewport_cmd(ViewportCommand::Fullscreen(false));
        }
        self.review = Default::default();
        self.tasks.similarity.clear();
        self.reload(&[]);
        self.save();
    }
    fn save(&self) {
        if !self.auto {
            self.settings.save()
        }
    }
    fn is_current_dir(&self, p: &Path) -> bool {
        !self.settings.last.as_os_str().is_empty()
            && (p == self.settings.last || p == self.browse.canonical_last)
    }
    fn in_current_folder(&self, p: &Path) -> bool {
        self.is_current_dir(p) || p.parent().is_some_and(|d| self.is_current_dir(d))
    }
    pub(crate) fn apply_scan(&mut self, mut next: Vec<Photo>, changes: &[PathBuf]) {
        #[cfg(test)]
        {
            self.reload_count += 1;
        }
        let dir_changed = changes.iter().any(|p| self.is_current_dir(p));
        let changed_names: HashSet<&std::ffi::OsStr> = changes
            .iter()
            .filter(|p| !self.is_current_dir(p))
            .filter_map(|p| p.file_name())
            .collect();
        let prev: HashMap<&Path, usize> = self
            .browse
            .files
            .iter()
            .enumerate()
            .map(|(i, p)| (p.path.as_path(), i))
            .collect();
        let mut selection = Selection::default();
        let mut quick_photo = None;
        let mut ids = Vec::with_capacity(next.len());
        let mut changed = HashSet::new();
        let mut structure = next.len() != self.browse.files.len() || changes.is_empty();
        for (i, p) in next.iter_mut().enumerate() {
            let mut reuse = None;
            let path_changed = p
                .path
                .file_name()
                .is_some_and(|n| changed_names.contains(n));
            if let Some(&j) = prev.get(p.path.as_path()) {
                let old = &self.browse.files[j];
                p.rejected = old.rejected;
                p.info = old.info.clone();
                p.marks = old.marks.clone();
                if j != i {
                    structure = true
                }
                if self.browse.selection.ids.contains(&j) {
                    selection.ids.insert(i);
                }
                if self.browse.selection.focus == Some(j) {
                    selection.focus = Some(i)
                }
                if self.browse.selection.anchor == Some(j) {
                    selection.anchor = Some(i)
                }
                if self.quick.photo == Some(j) {
                    quick_photo = Some(i)
                }
                if !dir_changed
                    && p.size == old.size
                    && p.modified == old.modified
                    && p.companions == old.companions
                    && p.companion_size == old.companion_size
                    && !p
                        .companions
                        .iter()
                        .any(|c| c.file_name().is_some_and(|n| changed_names.contains(n)))
                    // Our lossless rendered-image writes already updated size and mtime.
                    && (!path_changed || (!p.raw && self.review.take_write(j)))
                {
                    reuse = Some(self.browse.ids[j])
                }
            } else {
                structure = true
            }
            let related_changed = dir_changed
                || path_changed
                || sidecars(&p.path)
                    .iter()
                    .any(|s| s.file_name().is_some_and(|n| changed_names.contains(n)))
                || p.companions.iter().any(|c| {
                    c.file_name().is_some_and(|n| changed_names.contains(n))
                        || sidecars(c)
                            .iter()
                            .any(|s| s.file_name().is_some_and(|n| changed_names.contains(n)))
                });
            if reuse.is_none() || related_changed {
                changed.insert(i);
            }
            static NEXT: AtomicU64 = AtomicU64::new(1);
            ids.push(reuse.unwrap_or_else(|| NEXT.fetch_add(1, Ordering::Relaxed)))
        }
        if self.browse.ids != ids {
            self.decode.invalidate();
            self.decode.failed.clear();
        }
        if self.browse.ids != ids && !structure {
            if self.review.open {
                self.toggle_review()
            }
            self.review.invalidate_similarity();
        }
        if structure {
            self.browse.folder_gen = self.browse.folder_gen.wrapping_add(1);
            self.tasks.sheet.invalidate_preflight();
            if self.review.open {
                self.ctx
                    .send_viewport_cmd(ViewportCommand::Fullscreen(false))
            }
            self.review = Default::default();
        }
        self.browse.ids = ids;
        self.browse.files = next;
        if self.fonts.is_some()
            && (self
                .settings
                .roots
                .iter()
                .any(|p| !p.as_os_str().as_encoded_bytes().is_ascii())
                || self
                    .browse
                    .files
                    .iter()
                    .any(|f| !f.path.as_os_str().as_encoded_bytes().is_ascii()))
        {
            self.ensure_fonts()
        }
        self.browse.selection = selection;
        if self.quick.is_open() {
            if let Some(i) = quick_photo {
                self.quick.photo = Some(i);
            } else {
                self.close_quick_look();
            }
        }
        self.reorder();
        if self.browse.lib.enabled {
            self.browse.lib.metadata(
                &self.ctx,
                &self.browse.files,
                if structure { None } else { Some(&changed) },
            )
        }
    }
    fn ensure_fonts(&mut self) {
        if let Some(mut fonts) = self.fonts.take() {
            if add_cjk(&mut fonts) {
                self.ctx.set_fonts(fonts);
            }
        }
    }
    fn reorder(&mut self) {
        self.browse.order = self.browse.filter.order(&self.browse.files);
        if self.review.open {
            return;
        }
        let allowed: HashSet<_> = self.browse.order.iter().copied().collect();
        self.browse.selection.ids.retain(|i| allowed.contains(i));
        if self
            .browse
            .selection
            .focus
            .is_some_and(|i| !allowed.contains(&i))
        {
            self.browse.selection.focus = self.browse.selection.ids.iter().next().copied()
        }
        if self.quick.photo.is_some_and(|i| !allowed.contains(&i)) {
            self.close_quick_look();
        }
    }
    pub(crate) fn handle_watch_changes(&mut self, ctx: &Context, changes: Vec<PathBuf>) {
        if self.tasks.sheet.has_job() {
            self.browse.pending_watch.extend(changes);
            if self.browse.pending_watch.len() > 4096 {
                self.browse.pending_watch.clear();
                self.browse.pending_watch.insert(self.settings.last.clone());
            }
            return;
        }
        let mut merged = std::mem::take(&mut self.browse.pending_watch);
        merged.extend(changes);
        if merged.is_empty() {
            return;
        }
        if merged.iter().any(|p| self.settings.roots.contains(p)) {
            self.browse.lib.probe_roots(ctx, &self.settings.roots);
        }
        if merged
            .iter()
            .any(|p| !matches!(ext(p).as_str(), "xmp" | "acr"))
        {
            self.browse.lib.refresh(ctx, &self.settings.roots)
        }
        let current_changes: Vec<PathBuf> = merged
            .into_iter()
            .filter(|p| self.in_current_folder(p))
            .collect();
        if current_changes.is_empty() {
            return;
        }
        let xmp_only = current_changes
            .iter()
            .all(|p| !self.is_current_dir(p) && matches!(ext(p).as_str(), "xmp" | "acr"));
        if xmp_only {
            let names: HashSet<&std::ffi::OsStr> = current_changes
                .iter()
                .filter_map(|p| p.file_name())
                .collect();
            let mut affected = HashSet::new();
            for (i, photo) in self.browse.files.iter().enumerate() {
                let hit = sidecars(&photo.path)
                    .iter()
                    .any(|s| s.file_name().is_some_and(|n| names.contains(n)))
                    || photo.companions.iter().any(|c| {
                        sidecars(c)
                            .iter()
                            .any(|s| s.file_name().is_some_and(|n| names.contains(n)))
                    });
                if hit {
                    affected.insert(i);
                }
            }
            if !affected.is_empty() {
                #[cfg(test)]
                {
                    self.xmp_refresh_count += 1;
                }
                self.browse
                    .lib
                    .refresh_marks(ctx, &self.browse.files, &affected);
            }
        } else {
            self.reload(&current_changes)
        }
    }
    pub(crate) fn apply_probed_sources(
        &mut self,
        ctx: &Context,
        probed: Vec<(PathBuf, loupers_platform::VolumeInfo)>,
    ) {
        let mut settings_dirty = false;
        let mut need_refresh = false;
        let mut need_reload = false;
        for (path, info) in probed {
            if !self.settings.roots.contains(&path) {
                continue;
            }
            let prev = self
                .browse
                .lib
                .root_states
                .get(&path)
                .cloned()
                .unwrap_or_default();
            let was_online = prev.online;
            if info.online {
                let kind: library::SourceKind = info.kind.into();
                let next = library::RootState {
                    kind,
                    volume: info.name.clone(),
                    online: Some(true),
                };
                self.browse.lib.root_states.insert(path.clone(), next);
                if let Some(saved) = self.settings.sources.iter_mut().find(|s| s.path == path) {
                    if saved.kind != kind || saved.volume != info.name {
                        saved.kind = kind;
                        saved.volume = info.name;
                        settings_dirty = true;
                    }
                } else {
                    self.settings.sources.push(library::SavedSource {
                        path: path.clone(),
                        kind,
                        volume: info.name,
                    });
                    settings_dirty = true;
                }
                if was_online == Some(false) {
                    if let Some(w) = &mut self.browse.lib.watcher {
                        w.add(&path);
                    }
                    self.browse.lib.children.clear();
                    need_refresh = true;
                    if self.settings.last == path || self.settings.last.starts_with(&path) {
                        need_reload = true;
                    }
                }
            } else {
                let mut next = prev;
                next.online = Some(false);
                self.browse.lib.root_states.insert(path.clone(), next);
                if was_online == Some(true) {
                    if let Some(w) = &mut self.browse.lib.watcher {
                        w.remove(&path);
                    }
                    self.browse.lib.children.clear();
                    need_refresh = true;
                    if self.settings.last == path || self.settings.last.starts_with(&path) {
                        need_reload = true;
                    }
                }
            }
        }
        if settings_dirty {
            self.save();
        }
        if need_refresh {
            self.browse.lib.refresh(ctx, &self.settings.roots);
        }
        if need_reload {
            self.status.clear();
            self.reload(&[]);
        }
    }
    fn background(&mut self, ctx: &Context) {
        self.poll_root(ctx);
        self.poll_folder();
        let write_seq = &self.tasks.photo_write_seq;
        let (dirty, probed) = self
            .browse
            .lib
            .apply(&mut self.browse.files, |p, read_seq| {
                write_seq.get(p).is_none_or(|&ws| read_seq >= ws)
            });
        if let Some(e) = self.browse.lib.watch_error.take() {
            self.status = e;
        }
        if dirty {
            self.reorder()
        }
        if let Some(list) = probed {
            self.browse.pending_sources = Some(list);
        }
        if !self.tasks.sheet.has_job() {
            if let Some(list) = self.browse.pending_sources.take() {
                self.apply_probed_sources(ctx, list);
            }
        }
        let mut incoming = Vec::new();
        if let Some(w) = &mut self.browse.lib.watcher {
            let (changes, delay, overflow) = w.poll();
            if let Some(d) = delay {
                ctx.request_repaint_after(d)
            }
            incoming = changes;
            if overflow {
                incoming.push(self.settings.last.clone());
                self.browse.lib.probe_roots(ctx, &self.settings.roots);
            }
        }
        if !incoming.is_empty() {
            self.handle_watch_changes(ctx, incoming);
        } else if !self.tasks.sheet.has_job() && !self.browse.pending_watch.is_empty() {
            self.handle_watch_changes(ctx, Vec::new());
        }
    }
    fn request(&mut self, ctx: &Context, i: usize, tier: DecodeTier, priority: Priority) {
        let k = (self.browse.ids[i], tier);
        let confirmed_bytes = self.decode.sensor.limit(k);
        if self.browse.files[i].video
            || (self.decode.textures.has(k)
                && (confirmed_bytes.is_none() || self.sensor_loaded(k.0)))
            || self.decode.failed.contains(&k)
            || !self.decode.pending.insert(k)
        {
            return;
        }
        if tier == THUMB {
            if let Some(frame) = loupers_media::cache::thumb(self.decode.ram.as_ref(), k.0, false) {
                let img = frame.image;
                self.decode.textures.put_source(
                    ctx,
                    k,
                    [img.width as usize, img.height as usize],
                    &img.rgba8,
                    frame.source,
                );
                self.decode.pending.remove(&k);
                if self.review.overview() {
                    ctx.request_repaint();
                }
                return;
            }
        }
        self.decode.pool.queue.submit(Job {
            raw_preview: if self.browse.files[i].raw && matches!(tier, PREVIEW | FULL) {
                self.settings.raw_preview
            } else {
                RawPreview::Auto
            },
            confirmed_bytes,
            companion: self.browse.files[i]
                .companions
                .iter()
                .find(|p| matches!(catalog::ext(p).as_str(), "jpg" | "jpeg"))
                .cloned(),
            priority,
            generation: self.decode.pool.queue.generation(),
            id: k.0,
            path: self.browse.files[i].path.clone(),
            tier,
        })
    }
    fn active_tile(&self, tiles: &[usize]) -> Option<usize> {
        if self.review.overview() {
            return None;
        }
        if tiles.is_empty() {
            return self.quick.photo.or(self.browse.selection.focus);
        }
        // Moving to the confirmation dialog must not retarget a hovered RAW.
        if let Some(id) = self.decode.sensor.pinned(self.browse.selection.focus) {
            if let Some(&i) = tiles.iter().find(|&&i| self.browse.ids[i] == id) {
                return Some(i);
            }
        }
        self.review
            .hover
            .filter(|i| tiles.contains(i))
            .or_else(|| self.browse.selection.focus.filter(|i| tiles.contains(i)))
            .or_else(|| tiles.first().copied())
    }
    fn plan(&mut self, ctx: &Context, visible: Vec<usize>, prefetch: Vec<usize>) {
        let pressure = self.decode.textures.full_bytes() > 0
            || self.decode.textures.uploading()
            || Host
                .process_rss_bytes()
                .is_some_and(|rss| rss > 220_000_000);
        self.plan_with_pressure(ctx, visible, prefetch, pressure)
    }
    fn plan_with_pressure(
        &mut self,
        ctx: &Context,
        visible: Vec<usize>,
        prefetch: Vec<usize>,
        pressure: bool,
    ) {
        let mut jobs = vec![];
        let tiles = self.tiles();
        let mut skip_thumb = HashSet::new();
        if let Some(i) = self.quick.photo {
            self.decode.last_active_tile = None;
            self.decode.full_deferred.clear();
            if !self.decode.textures.uploading()
                && self.decode.debounce.check(
                    ctx,
                    self.browse.ids[i],
                    self.quick.zoom,
                    Instant::now(),
                )
            {
                jobs.push((i, FULL, Priority::Preview));
            }
            jobs.push((i, PREVIEW, Priority::Preview));
            if !self.decode.textures.has((self.browse.ids[i], THUMB))
                && !self.decode.textures.has((self.browse.ids[i], PREVIEW))
            {
                skip_thumb.insert(i);
            }
            if self.quick.zoom == 1.
                && self.decode.textures.has((self.browse.ids[i], PREVIEW))
                && !self.decode.textures.uploading()
                && self.decode.textures.full_bytes() == 0
            {
                if let Some(&id) = self.browse.order.iter().skip_while(|&&x| x != i).nth(1) {
                    jobs.push((id, PREVIEW, Priority::Prefetch));
                }
            }
        } else if self.mode() == ViewMode::Grid || self.review.overview() {
            self.decode.last_active_tile = None;
            self.decode.full_deferred.clear();
            self.decode.textures.release_full(&[]);
            self.decode.debounce.retain(&[]);
            if let Some(i) = self.review.scrub_detail() {
                if self.decode.textures.has((self.browse.ids[i], THUMB))
                    && !self.decode.textures.has((self.browse.ids[i], PREVIEW))
                {
                    jobs.push((i, DecodeTier::Preview1024, Priority::Preview));
                }
            }
        } else if !tiles.is_empty() {
            let active = self.active_tile(&tiles);
            let active_id = active.map(|i| self.browse.ids[i]);
            if active_id != self.decode.last_active_tile {
                self.decode.last_active_tile = active_id;
                if let Some(aid) = active_id {
                    self.decode.full_deferred.remove(&aid);
                }
            }
            let mut ordered = tiles;
            if let Some(a) = active {
                if let Some(pos) = ordered.iter().position(|&x| x == a) {
                    ordered.swap(0, pos);
                }
            }
            let mut busy =
                self.decode.textures.uploading() || self.decode.pending.iter().any(|k| k.1 == FULL);
            for i in ordered {
                jobs.push((i, PREVIEW, Priority::Preview));
                if !self.decode.textures.has((self.browse.ids[i], THUMB))
                    && !self.decode.textures.has((self.browse.ids[i], PREVIEW))
                {
                    skip_thumb.insert(i);
                }
                let k = (self.browse.ids[i], FULL);
                if self.decode.debounce.check(
                    ctx,
                    self.browse.ids[i],
                    self.review.scale(i),
                    Instant::now(),
                ) && (!busy || self.decode.pending.contains(&k))
                    && !self.decode.textures.has(k)
                    && !self.decode.failed.contains(&k)
                    && !self.decode.full_deferred.contains(&k.0)
                {
                    jobs.push((i, FULL, Priority::Preview));
                    busy = true
                }
            }
        } else if let Some(i) = self.browse.selection.focus {
            self.decode.last_active_tile = None;
            self.decode.full_deferred.clear();
            if !self.decode.textures.uploading()
                && self
                    .decode
                    .debounce
                    .check(ctx, self.browse.ids[i], self.zoom, Instant::now())
            {
                jobs.push((i, FULL, Priority::Preview))
            }
            jobs.push((i, PREVIEW, Priority::Preview));
            if !self.decode.textures.has((self.browse.ids[i], THUMB))
                && !self.decode.textures.has((self.browse.ids[i], PREVIEW))
            {
                skip_thumb.insert(i);
            }
            // Prefetch one successor only after the current preview is resident
            // and no FullRes upload/texture is holding memory.
            if self.zoom == 1.
                && self.decode.textures.has((self.browse.ids[i], PREVIEW))
                && !self.decode.textures.uploading()
                && self.decode.textures.full_bytes() == 0
            {
                if let Some(&id) = self.browse.order.iter().skip_while(|&&x| x != i).nth(1) {
                    jobs.push((id, PREVIEW, Priority::Prefetch))
                }
            }
        }
        jobs.extend(
            visible
                .into_iter()
                .filter(|i| !skip_thumb.contains(i))
                .map(|i| (i, THUMB, Priority::Visible)),
        );
        jobs.extend(
            prefetch
                .into_iter()
                .filter(|i| !skip_thumb.contains(i))
                .map(|i| (i, THUMB, Priority::Prefetch)),
        );
        if let Some((id, _)) = self.decode.sensor.confirmed {
            if let Some(i) = self
                .active_tile(&self.tiles())
                .filter(|&i| self.browse.ids[i] == id)
            {
                if !self.decode.textures.uploading() && !self.sensor_loaded(id) {
                    jobs.retain(|&(_, t, _)| t != FULL);
                    jobs.push((i, FULL, Priority::Preview));
                }
            }
        }
        if pressure {
            let neighbor = self
                .quick
                .photo
                .and_then(|i| self.browse.order.iter().position(|&x| x == i))
                .and_then(|pos| pos.checked_sub(1))
                .map(|pos| self.browse.ids[self.browse.order[pos]]);
            self.decode.textures.retain_previews(|id| {
                if neighbor == Some(id)
                    || self
                        .review
                        .scrub_detail()
                        .is_some_and(|i| self.browse.ids[i] == id)
                {
                    return true;
                }
                jobs.iter().any(|&(i, t, p)| {
                    t == PREVIEW && p != Priority::Prefetch && self.browse.ids[i] == id
                })
            });
        }
        jobs.retain(|&(i, t, p)| {
            !(p == Priority::Prefetch
                && (pressure
                    || self.browse.files[i].size >= 64 << 20
                    || (t == PREVIEW
                        && self.browse.files[i].raw
                        && (self.browse.files[i].companions.is_empty()
                            || self.settings.raw_preview == RawPreview::Half))))
        });
        let wanted: HashMap<_, _> = jobs
            .iter()
            .map(|&(i, t, p)| ((self.browse.ids[i], t), p))
            .collect();
        for k in self
            .decode
            .pool
            .queue
            .prune(|id, t| wanted.get(&(id, t)).copied())
        {
            self.decode.pending.remove(&k);
        }
        for (i, t, p) in jobs {
            if t == THUMB
                && self.browse.files[i].raw
                && self.decode.pending.contains(&(self.browse.ids[i], PREVIEW))
            {
                continue;
            }
            self.request(ctx, i, t, p)
        }
    }
    fn store_thumb(
        &mut self,
        ctx: &Context,
        id: PhotoId,
        img: &DecodedImage,
        source: Source,
        derived: bool,
    ) {
        loupers_media::cache::save_thumb(self.decode.ram.as_ref(), id, img, source, derived);
        self.decode.textures.put_source(
            ctx,
            (id, THUMB),
            [img.width as usize, img.height as usize],
            &img.rgba8,
            source,
        );
    }
    fn drain(&mut self, ctx: &Context) {
        let tiles = self.tiles();
        let grid_only =
            self.review.overview() || (self.mode() == ViewMode::Grid && !self.quick.is_open());
        let mut full: Vec<_> = if grid_only {
            vec![]
        } else if let Some(i) = self.quick.photo {
            zoom::wants_detail(self.quick.zoom)
                .then_some(self.browse.ids[i])
                .into_iter()
                .collect()
        } else if tiles.is_empty() {
            self.browse
                .selection
                .focus
                .filter(|_| zoom::wants_detail(self.zoom))
                .map(|i| self.browse.ids[i])
                .into_iter()
                .collect()
        } else {
            tiles
                .iter()
                .copied()
                .filter(|&i| self.review.detail(i))
                .map(|i| self.browse.ids[i])
                .collect()
        };
        let protected = self.active_tile(&tiles).map(|i| self.browse.ids[i]);
        // Explicit RAW is a source choice for this photo, independent of zoom.
        self.reconcile_sensor(protected.filter(|_| !grid_only));
        if let Some((id, _)) = self.decode.sensor.confirmed {
            if !full.contains(&id) {
                full.push(id);
            }
        }
        self.decode.debounce.retain(&full);
        self.decode.textures.release_full(&full);
        self.decode.full_deferred.retain(|id| full.contains(id));
        if self.decode.textures.full_bytes() == 0 && !self.decode.textures.uploading() {
            self.decode.full_deferred.clear();
        }
        while let Ok((j, r)) = self.decode.pool.rx.try_recv() {
            if !self.decode.pool.queue.accept(&j) {
                continue;
            }
            let k = (j.id, j.tier);
            self.decode.pending.remove(&k);
            if j.tier == DecodeTier::Preview1024
                && !self
                    .review
                    .scrub_detail()
                    .is_some_and(|i| self.browse.ids[i] == j.id)
            {
                continue;
            }
            if grid_only && j.tier == PREVIEW {
                if let Ok(frame) = r {
                    if j.raw_preview == RawPreview::Auto && !self.decode.textures.has((j.id, THUMB))
                    {
                        self.store_thumb(
                            ctx,
                            j.id,
                            &downsample_rgba(&frame.image, 256),
                            frame.source,
                            true,
                        );
                    }
                }
                continue;
            }
            if j.tier == FULL && !full.contains(&j.id) {
                continue;
            }
            match r {
                Ok(frame) => {
                    let img = frame.image;
                    if let Some(warning) = frame.warning {
                        if j.tier == PREVIEW {
                            self.decode.sensor.error = Some((j.id, warning.clone()));
                        }
                        self.status = warning;
                    }
                    if j.tier == FULL {
                        match self
                            .decode
                            .textures
                            .start_detail(j.id, img, protected, frame.source)
                        {
                            textures::StartFull::Accepted { evicted } => {
                                self.decode.full_deferred.extend(evicted);
                            }
                            textures::StartFull::Deferred => {
                                self.decode.full_deferred.insert(j.id);
                            }
                            textures::StartFull::ExceedsSingleLimit(bytes) => {
                                self.status = format!(
                                    "{}: {:.1} MB > {:.0} MB",
                                    j.path.display(),
                                    bytes as f64 / 1e6,
                                    textures::FULL_SINGLE_MAX as f64 / 1e6
                                );
                                self.decode.failed.insert(k);
                            }
                        }
                        continue;
                    }
                    if j.tier == THUMB {
                        self.store_thumb(ctx, j.id, &img, frame.source, false);
                        continue;
                    }
                    if j.tier == PREVIEW
                        && j.raw_preview == RawPreview::Auto
                        && !self.decode.textures.has((j.id, THUMB))
                    {
                        let thumb = downsample_rgba(&img, 256);
                        self.store_thumb(ctx, j.id, &thumb, frame.source, true);
                        self.decode.pending.remove(&(j.id, THUMB));
                    }
                    self.decode.textures.put_source(
                        ctx,
                        k,
                        [img.width as usize, img.height as usize],
                        &img.rgba8,
                        frame.source,
                    )
                }
                Err(e) => {
                    self.status = format!("{}: {e}", j.path.display());
                    eprintln!("{}", self.status);
                    if j.confirmed_bytes.is_some() {
                        self.decode.sensor.confirmed = None;
                        self.decode.sensor.error = Some((j.id, e));
                    } else {
                        self.decode.failed.insert(k);
                        if j.tier == FULL || j.tier == PREVIEW {
                            self.decode.sensor.error = Some((j.id, e));
                        }
                    }
                }
            }
        }
    }
}
fn downsample_rgba(img: &DecodedImage, max_dim: u32) -> DecodedImage {
    let (w, h) = (img.width as usize, img.height as usize);
    if w.max(h) <= max_dim as usize || w == 0 || h == 0 {
        return img.clone();
    }
    let scale = max_dim as f64 / w.max(h) as f64;
    let tw = ((w as f64 * scale).round() as usize)
        .max(1)
        .min(max_dim as usize);
    let th = ((h as f64 * scale).round() as usize)
        .max(1)
        .min(max_dim as usize);
    let mut out = vec![0u8; tw * th * 4];
    for ty in 0..th {
        let y0 = ty * h / th;
        let y1 = (((ty + 1) * h).div_ceil(th)).min(h).max(y0 + 1);
        for tx in 0..tw {
            let x0 = tx * w / tw;
            let x1 = (((tx + 1) * w).div_ceil(tw)).min(w).max(x0 + 1);
            let (mut r, mut g, mut b, mut a, mut n) = (0u64, 0u64, 0u64, 0u64, 0u64);
            for y in y0..y1 {
                let row = y * w * 4;
                for x in x0..x1 {
                    let p = row + x * 4;
                    r += img.rgba8[p] as u64;
                    g += img.rgba8[p + 1] as u64;
                    b += img.rgba8[p + 2] as u64;
                    a += img.rgba8[p + 3] as u64;
                    n += 1;
                }
            }
            let dst = (ty * tw + tx) * 4;
            out[dst] = (r / n) as u8;
            out[dst + 1] = (g / n) as u8;
            out[dst + 2] = (b / n) as u8;
            out[dst + 3] = (a / n) as u8;
        }
    }
    DecodedImage {
        width: tw as u32,
        height: th as u32,
        rgba8: out,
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
        self.decode.wake.store(false, Ordering::Release);
        self.background(ctx);
        if self.fonts.is_some()
            && (!self.browse.lib.search.is_ascii()
                || !self.browse.lib.input.is_ascii()
                || self
                    .browse
                    .lib
                    .children
                    .values()
                    .flatten()
                    .any(|p| !p.as_os_str().as_encoded_bytes().is_ascii()))
        {
            self.ensure_fonts()
        }
        if !self.tasks.sheet.active() {
            self.poll_scan();
        }
        if !self.auto
            && !self.tasks.sheet.active()
            && !ctx.wants_keyboard_input()
            && !ctx.memory(|m| m.any_popup_open())
            && !self.sensor_input(ctx)
        {
            self.shortcuts(ctx)
        }
        self.drain(ctx);
        self.decode.textures.pump(ctx);
        if self.mode() == ViewMode::Review {
            self.overlay(ctx);
            self.poll_active_job(ctx);
            return;
        }
        let old_theme = self.settings.theme;
        self.chrome(ctx);
        if self.review.open {
            ctx.request_repaint();
            return;
        }
        if matches!(self.mode(), ViewMode::Preview | ViewMode::PreviewCompare) {
            self.viewer(ctx)
        }
        let viewport = ctx.available_rect();
        let end = self.grid(ctx, self.bench.as_ref().map(|b| b.offset));
        if self.quick.is_open() {
            self.quick_look(ctx, viewport);
        }
        if let Some(action) = self.context_action.take() {
            self.act(action)
        }
        self.archive_sheet(ctx);
        if self.settings.theme != old_theme {
            self.settings.theme.apply(ctx);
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
            app.chrome(ctx);
            if app.mode() != ViewMode::Grid {
                app.viewer(ctx)
            }
            app.grid(ctx, None);
        });
    };
    let none = Modifiers::NONE;
    let cmd = Modifiers::COMMAND;
    assert_eq!(app.browse.selection.focus, Some(0));
    key(&mut app, K::ArrowRight, none);
    assert_eq!(app.browse.selection.focus, Some(1));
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
        app.browse.files[0].marks,
        Marks {
            rating: 0,
            label: "Purple".into()
        }
    );
    key(&mut app, K::Num0, none);
    assert!(app.browse.files[0].marks.label.is_empty());
    key(&mut app, K::Num2, none);
    key(&mut app, K::Num2, none);
    assert_eq!(app.browse.files[0].marks.rating, 0);
    app.settings.persist_reject = true;
    key(&mut app, K::X, none);
    assert_eq!(xmp::read(&root.join("A.RAF"), &Host).unwrap().rating, -1);
    key(&mut app, K::X, none);
    app.settings.persist_reject = false;
    key(&mut app, K::G, none);
    assert!(!app.settings.compact);
    key(&mut app, K::X, none);
    key(&mut app, K::X, Modifiers::ALT);
    assert_eq!(app.browse.order, [0]);
    key(&mut app, K::X, Modifiers::ALT);
    key(&mut app, K::A, cmd);
    assert_eq!(app.browse.selection.ids.len(), 2);
    key(&mut app, K::Num3, none);
    assert!(app.tasks.sheet.has_job());
    let deadline = Instant::now() + std::time::Duration::from_secs(5);
    while app.tasks.sheet.has_job() {
        assert!(Instant::now() < deadline, "batch XMP timed out");
        let _ = ctx.run(Default::default(), |ctx| {
            app.poll_active_job(ctx);
        });
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(xmp::read(&root.join("B.JPG"), &Host).unwrap().rating, 3);
    let drain = |app: &mut App| {
        let deadline = Instant::now() + std::time::Duration::from_secs(5);
        while app.tasks.sheet.has_job() {
            assert!(Instant::now() < deadline);
            let _ = ctx.run(Default::default(), |ctx| {
                app.poll_active_job(ctx);
            });
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        app.wait_folder();
    };
    key(&mut app, K::Backspace, cmd);
    drain(&mut app);
    assert!(app.browse.files.is_empty());
    assert!(!root.join("A.JPG").exists());
    key(&mut app, K::Z, cmd);
    drain(&mut app);
    assert_eq!(app.browse.files.len(), 2);
    assert!(root.join("A.JPG").exists() && root.join("A.xmp").exists());
    assert!(!app.browse.files[0].rejected);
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
    // A fully visible horizontal neighbor must not move a scrolled viewport.
    let before = a.grid_offset;
    let row = (before / 144.).ceil() as usize;
    a.select(row * a.cols, Modifiers::NONE);
    a.act(actions::Action::Move(1));
    run(&mut a, vec![]);
    assert_eq!(a.grid_offset, before);
    a.select(a.cols * 8, Modifiers::NONE);
    a.act(actions::Action::Move(a.cols as isize));
    run(&mut a, vec![]);
    assert!(
        (a.grid_offset - (10. * 144. - 588.)).abs() < 1.,
        "{}",
        a.grid_offset
    );

    a.select(a.cols * 6, Modifiers::NONE);
    a.act(actions::Action::Move(-(a.cols as isize)));
    run(&mut a, vec![]);
    assert_eq!(a.grid_offset, 5. * 144.);
    let focused = a.browse.selection.focus.unwrap();
    a.settings.columns = 2;
    a.act(actions::Action::Grid);
    run(&mut a, vec![]);
    assert_eq!(a.grid_offset, (focused / 2) as f32 * 144. + 72. - 294.);
    a.set_columns(1);
    run(&mut a, vec![]);
    assert_eq!(a.grid_offset, focused as f32 * 194. + 97. - 294.);
    a.act(actions::Action::Grid);
    run(&mut a, vec![]);
    assert_eq!(a.grid_offset, 5. * 144. + 72. - 294.);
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
    a.browse.filter.sort = Sort::Capture;
    for (i, f) in a.browse.files.iter_mut().enumerate() {
        f.info.date = format!("2025-08-{:02}", 1 + i / 10)
    }
    a.reorder();
    run(&mut a, vec![]);
    drag(&mut a, 798., 410., 75.);
    assert!(a.grid_offset < 900., "date map {}", a.grid_offset);
}

#[cfg(test)]
mod browsing_tests {
    use super::*;
    fn fixture() -> (tempfile::TempDir, Context, App) {
        let dir = tempfile::tempdir().unwrap();
        for i in 0..8 {
            fs::write(
                dir.path().join(format!("{i}.jpg")),
                loupers_media::fixtures::jpeg(7, 1),
            )
            .unwrap();
        }
        let ctx = Context::default();
        let a = App::create(
            ctx.clone(),
            Settings {
                last: dir.path().into(),
                compact: false,
                ..Default::default()
            },
            Pool::new(1, || {}),
            Arc::default(),
            true,
            None,
            true,
            FontDefinitions::default(),
        );
        (dir, ctx, a)
    }
    #[test]
    fn exif_readout_keeps_controls_and_skips_missing_fields() {
        let (_dir, ctx, mut a) = fixture();
        a.settings.compact = true;
        a.inspect = true;
        let full = Info {
            camera: "Camera".into(),
            lens: "Lens".repeat(40),
            aperture: "f/2".into(),
            iso: "ISO 100".into(),
            shutter: "1/50 s".into(),
            ev: "0 EV".into(),
            focal: "23mm".into(),
            ..Default::default()
        };
        for width in [276., 820.] {
            for mut info in [
                Info::default(),
                Info {
                    iso: "ISO 100".into(),
                    ..Default::default()
                },
                full.clone(),
            ] {
                info.exposure = "Review summary".into();
                a.browse.files[0].info = info.clone();
                let out = ctx.run(
                    RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 420.))),
                        ..Default::default()
                    },
                    |ctx| {
                        CentralPanel::default()
                            .frame(Frame::NONE)
                            .show(ctx, |ui| a.single(ui, 0));
                    },
                );
                let mut text = Vec::new();
                let mut dots = 0;
                for shape in &out.shapes {
                    match &shape.shape {
                        Shape::Text(t) => {
                            let s = t.galley.text();
                            if s == "X" || s == "23mm" {
                                assert!(
                                    t.pos.x >= 0. && t.pos.x + t.galley.size().x <= width,
                                    "{s} at {:?} of {width}",
                                    t.pos
                                );
                            }
                            text.push(s);
                        }
                        Shape::Circle(c) if views::COLORS.contains(&c.fill) => {
                            dots += 1;
                            assert!(c.center.x + c.radius <= width);
                        }
                        _ => {}
                    }
                }
                assert_eq!(dots, 5);
                assert!(text.contains(&"X"));
                assert!(!text.contains(&"Review summary"));
                assert_eq!(text.contains(&"23mm"), !info.focal.is_empty());
                assert_eq!(
                    text.iter().any(|t| t.contains("ISO 100")),
                    !info.iso.is_empty()
                );
            }
        }
    }

    #[test]
    fn grid_only_schedules_thumbnails() {
        let (_dir, ctx, mut a) = fixture();
        a.zoom = 0.;
        let id = a.browse.ids[0];
        a.decode
            .textures
            .put(&ctx, (id, PREVIEW), [1, 1], &[255; 4]);
        // Other tests share this process and may already have crossed the RSS threshold.
        a.plan_with_pressure(&ctx, vec![0, 1], vec![2], true);
        assert_eq!(
            a.decode.pending,
            HashSet::from([(a.browse.ids[0], THUMB), (a.browse.ids[1], THUMB)])
        );
        for count in [1, 2, 4] {
            a.browse.selection.ids = (0..count).collect();
            assert_eq!(a.mode(), ViewMode::Grid);
            assert!(a.tiles().is_empty());
            a.plan_with_pressure(&ctx, vec![0, 1], vec![2], false);
            assert_eq!(a.decode.pending.len(), 3);
            assert!(a.decode.pending.iter().all(|&(_, tier)| tier == THUMB));
        }
        a.act(actions::Action::Grid);
        assert_eq!(a.mode(), ViewMode::PreviewCompare);
        a.select(0, Modifiers::NONE);
        assert_eq!(a.mode(), ViewMode::Preview);
        a.zoom = 0.;
        a.plan(&ctx, vec![], vec![]);
        assert!(a.decode.pending.contains(&(id, FULL)));
        a.act(actions::Action::Grid);
        a.plan(&ctx, vec![], vec![]);
        a.drain(&ctx);
        assert!(!a.decode.textures.uploading() && a.decode.textures.full(id).is_none());
    }
    #[test]
    fn grid_double_click_opens_clicked_photo() {
        let (_dir, ctx, mut a) = fixture();
        let pos = pos2(235., 70.);
        let mut frame = |events| {
            let _ = ctx.run(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900., 600.))),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    a.grid(ctx, None);
                },
            );
        };
        frame(vec![Event::PointerMoved(pos)]);
        for pressed in [true, false, true, false] {
            frame(vec![Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            }]);
        }
        assert_eq!(a.mode(), ViewMode::Preview);
        assert_eq!(a.browse.selection.focus, Some(1));
        assert_eq!(a.browse.scroll_to, Some(ScrollTo::Center));
    }
    fn assert_footer_alignment(ctx: &Context, sidebar: bool) {
        let panel = |id| {
            containers::panel::PanelState::load(ctx, Id::new(id))
                .unwrap()
                .rect
        };
        let screen = ctx.screen_rect();
        let browse = panel("browse");
        assert_eq!(browse.bottom(), screen.bottom());
        assert_eq!(browse.height(), 40.);
        assert_eq!(browse.right(), screen.right());
        if sidebar {
            let sources = panel("sources");
            assert_eq!(sources.y_range(), browse.y_range());
            assert_eq!(sources.left(), screen.left());
            assert_eq!(sources.right(), browse.left());
            assert_eq!(
                sources.width(),
                if screen.width() < 940. { 170. } else { 184. }
            );
        } else {
            assert_eq!(browse.left(), screen.left());
        }
    }
    #[test]
    fn chrome_keeps_viewport_stable() {
        let (_dir, ctx, mut a) = fixture();
        for width in [680., 1320., 2400.] {
            for sidebar in [true, false] {
                a.sidebar = sidebar;
                let mut bounds = None;
                for grid in [true, false, true] {
                    a.settings.compact = !grid;
                    let _ = ctx.run(
                        RawInput {
                            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 600.))),
                            ..Default::default()
                        },
                        |ctx| {
                            a.chrome(ctx);
                            assert_footer_alignment(ctx, sidebar);
                            let rect = ctx.available_rect();
                            assert_eq!(rect.height(), 520.);
                            assert_eq!(*bounds.get_or_insert(rect), rect);
                            if !grid {
                                a.viewer(ctx);
                            }
                            a.grid(ctx, None);
                        },
                    );
                    if grid && width > 2000. {
                        assert_eq!(a.cols, if sidebar { 13 } else { 14 });
                    }
                }
            }
        }
    }

    #[test]
    fn both_modes_keep_hud_and_settings_clickable() {
        let (_dir, ctx, mut a) = fixture();
        // Enable input without triggering any persistent preference changes.
        a.auto = false;
        for grid in [true, false] {
            a.settings.compact = !grid;
            a.hud = false;
            for pos in [pos2(656., 400.), pos2(656., 20.)] {
                let mut events = vec![Event::PointerMoved(pos)];
                for pressed in [true, false] {
                    events.push(Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed,
                        modifiers: Modifiers::NONE,
                    });
                }
                for event in events {
                    let _ = ctx.run(
                        RawInput {
                            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(680., 420.))),
                            events: vec![event],
                            ..Default::default()
                        },
                        |ctx| {
                            a.chrome(ctx);
                            assert_footer_alignment(ctx, true);
                        },
                    );
                }
                assert!(a.hud);
            }
            assert!(ctx.memory(|m| m.any_popup_open()));
            ctx.memory_mut(|m| m.close_popup());
        }
    }

    #[test]
    fn quick_look_open_step_zoom_cull_and_preserve_grid_state() {
        use eframe::egui::Key;
        let dir = tempfile::tempdir().unwrap();
        let raw = loupers_media::fixtures::dng();
        for i in 0..40 {
            fs::write(dir.path().join(format!("{i:02}.RAF")), &raw).unwrap();
        }
        let ctx = Context::default();
        let mut a = App::create(
            ctx.clone(),
            Settings {
                last: dir.path().into(),
                compact: true,
                ..Default::default()
            },
            Pool::new(1, || {}),
            Arc::default(),
            true,
            None,
            false,
            FontDefinitions::default(),
        );
        let run = |a: &mut App, events: Vec<Event>| {
            let _ = ctx.run(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1100., 600.))),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    a.shortcuts(ctx);
                    a.drain(ctx);
                    a.chrome(ctx);
                    assert_footer_alignment(ctx, a.sidebar);
                    let vp = ctx.available_rect();
                    if a.mode() != ViewMode::Grid {
                        a.viewer(ctx);
                    }
                    a.grid(ctx, None);
                    if a.quick.is_open() {
                        a.quick_look(ctx, vp);
                    }
                    if let Some(act) = a.context_action.take() {
                        a.act(act);
                    }
                },
            );
        };
        let key_evt = |key, modifiers| {
            vec![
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
            ]
        };

        // Space does nothing in Preview mode.
        run(&mut a, key_evt(Key::Space, Modifiers::NONE));
        assert!(!a.quick.is_open());

        // Switch to Grid, scroll down, multi-select {1, 2, 3} with focus 2.
        // Intentionally do NOT drain smooth scroll before opening quick-look!
        a.act(actions::Action::Grid);
        assert_eq!(a.mode(), ViewMode::Grid);
        run(&mut a, vec![Event::PointerMoved(pos2(500., 300.))]);
        run(
            &mut a,
            vec![Event::MouseWheel {
                unit: MouseWheelUnit::Point,
                delta: vec2(0., -180.),
                modifiers: Modifiers::NONE,
            }],
        );
        run(&mut a, vec![]);
        let saved_offset = a.grid_offset;
        assert!(saved_offset > 0.);
        a.browse.selection.ids = HashSet::from([1, 2, 3]);
        a.browse.selection.focus = Some(2);
        let saved_sel = a.browse.selection.ids.clone();

        // Seed preview texture so zoom/pan canvas has known dimensions.
        for i in 0..5 {
            let id = a.browse.ids[i];
            a.decode.textures.put(
                &ctx,
                (id, PREVIEW),
                [1600, 1000],
                &vec![200; 1600 * 1000 * 4],
            );
        }

        // Open quick-look with Space.
        run(&mut a, key_evt(Key::Space, Modifiers::NONE));
        assert_eq!(a.quick.photo, Some(2));
        assert_eq!(a.grid_offset, saved_offset);

        // Blocked keys (G, ArrowDown, Cmd+A, R) must not pass through to Grid.
        for (k, m) in [
            (Key::G, Modifiers::NONE),
            (Key::ArrowDown, Modifiers::NONE),
            (Key::A, Modifiers::COMMAND),
            (Key::R, Modifiers::NONE),
        ] {
            run(&mut a, key_evt(k, m));
            assert_eq!(a.mode(), ViewMode::Grid);
            assert_eq!(a.quick.photo, Some(2));
            assert_eq!(a.browse.selection.ids, saved_sel);
        }

        // ArrowRight / ArrowLeft step quick-look photo without mutating Grid selection.
        run(&mut a, key_evt(Key::ArrowRight, Modifiers::NONE));
        assert_eq!(a.quick.photo, Some(3));
        assert_eq!(a.browse.selection.ids, saved_sel);
        assert_eq!(a.browse.selection.focus, Some(2));
        run(&mut a, key_evt(Key::ArrowLeft, Modifiers::NONE));
        assert_eq!(a.quick.photo, Some(2));

        // Z toggles 1:1 and schedules FullRes; wheel zoom & drag pan affect only quick-look (not Grid scroll).
        run(&mut a, key_evt(Key::Z, Modifiers::NONE));
        assert_eq!(a.quick.zoom, 0.);
        assert!(a.decode.pending.contains(&(a.browse.ids[2], FULL)));
        let center = pos2(640., 300.);
        run(&mut a, vec![Event::PointerMoved(center)]);
        run(
            &mut a,
            vec![Event::MouseWheel {
                unit: MouseWheelUnit::Point,
                delta: vec2(0., 40.),
                modifiers: Modifiers::NONE,
            }],
        );
        assert!(a.quick.zoom > 1.);
        assert_eq!(a.grid_offset, saved_offset);
        let drag_end = pos2(580., 260.);
        run(
            &mut a,
            vec![Event::PointerButton {
                pos: center,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            }],
        );
        run(&mut a, vec![Event::PointerMoved(drag_end)]);
        run(
            &mut a,
            vec![Event::PointerButton {
                pos: drag_end,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: Modifiers::NONE,
            }],
        );
        assert_ne!(a.quick.pan, Vec2::ZERO);
        assert_eq!(a.grid_offset, saved_offset);

        // Double-click toggles zoom back to Fit (1.0) and resets pan immediately even with smooth-scroll residue.
        for pressed in [true, false, true, false] {
            run(
                &mut a,
                vec![Event::PointerButton {
                    pos: center,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                }],
            );
        }
        run(&mut a, vec![]);
        assert_eq!(a.quick.zoom, 1.);
        assert_eq!(a.quick.pan, Vec2::ZERO);

        // Number key, color label, and X modify ONLY quick-look photo (2), never other selected photos (1, 3).
        run(&mut a, key_evt(Key::Num5, Modifiers::NONE));
        run(&mut a, key_evt(Key::A, Modifiers::NONE));
        run(&mut a, key_evt(Key::X, Modifiers::NONE));
        assert_eq!(a.browse.files[2].marks.rating, 5);
        assert_eq!(a.browse.files[2].marks.label, "Green");
        assert!(a.browse.files[2].rejected);
        for other in [1, 3] {
            assert_eq!(a.browse.files[other].marks.rating, 0);
            assert!(a.browse.files[other].marks.label.is_empty());
            assert!(!a.browse.files[other].rejected);
        }
        assert_eq!(a.browse.selection.ids, saved_sel);

        // Close with Space releases FullRes, prunes queued detail work, and discards any in-flight FullRes result.
        run(&mut a, key_evt(Key::Z, Modifiers::NONE));
        assert!(
            a.decode.pending.contains(&(a.browse.ids[2], FULL))
                || a.decode.textures.full(a.browse.ids[2]).is_some()
        );
        run(&mut a, key_evt(Key::Space, Modifiers::NONE));
        assert!(!a.quick.is_open());
        assert!(
            !a.decode.textures.uploading() && a.decode.textures.full(a.browse.ids[2]).is_none()
        );
        let deadline = Instant::now() + std::time::Duration::from_secs(5);
        while a.decode.pending.iter().any(|&(_, t)| t == FULL) && Instant::now() < deadline {
            run(&mut a, vec![]);
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert!(!a.decode.pending.iter().any(|&(_, t)| t == FULL));
        assert!(
            !a.decode.textures.uploading() && a.decode.textures.full(a.browse.ids[2]).is_none()
        );
        assert_eq!(a.browse.selection.ids, saved_sel);
        assert_eq!(a.grid_offset, saved_offset);

        // Closing immediately after wheel zoom in quick-look must NOT leak smooth scroll back to Grid.
        run(&mut a, key_evt(Key::Space, Modifiers::NONE));
        assert!(a.quick.is_open());
        run(&mut a, vec![Event::PointerMoved(center)]);
        run(
            &mut a,
            vec![Event::MouseWheel {
                unit: MouseWheelUnit::Point,
                delta: vec2(0., 120.),
                modifiers: Modifiers::NONE,
            }],
        );
        assert!(a.quick.zoom > 1.);
        run(&mut a, key_evt(Key::Escape, Modifiers::NONE));
        assert!(!a.quick.is_open());
        for _ in 0..20 {
            run(&mut a, vec![]);
        }
        assert_eq!(a.grid_offset, saved_offset);
        // Subsequent genuine wheel scroll on Grid still works immediately.
        run(
            &mut a,
            vec![Event::MouseWheel {
                unit: MouseWheelUnit::Point,
                delta: vec2(0., -80.),
                modifiers: Modifiers::NONE,
            }],
        );
        run(&mut a, vec![]);
        assert!(a.grid_offset > saved_offset);
    }

    #[test]
    fn quick_look_ignored_in_text_input_and_popup_and_exits_safely() {
        use eframe::egui::Key;
        let dir_a = tempfile::tempdir().unwrap();
        let dir_b = tempfile::tempdir().unwrap();
        for i in 0..4 {
            fs::write(
                dir_a.path().join(format!("{i}.jpg")),
                loupers_media::fixtures::jpeg(7, 1),
            )
            .unwrap();
        }
        fs::write(
            dir_b.path().join("b.jpg"),
            loupers_media::fixtures::jpeg(7, 1),
        )
        .unwrap();
        let ctx = Context::default();
        let mut a = App::create(
            ctx.clone(),
            Settings {
                last: dir_a.path().into(),
                compact: false,
                ..Default::default()
            },
            Pool::new(1, || {}),
            Arc::default(),
            true,
            None,
            true,
            FontDefinitions::default(),
        );
        let space = vec![
            Event::Key {
                key: Key::Space,
                physical_key: None,
                modifiers: Modifiers::NONE,
                pressed: true,
                repeat: false,
            },
            Event::Key {
                key: Key::Space,
                physical_key: None,
                modifiers: Modifiers::NONE,
                pressed: false,
                repeat: false,
            },
        ];

        // 1. Open popup blocks Space from opening quick-look.
        let pop = Id::new("test-popup");
        ctx.memory_mut(|m| m.open_popup(pop));
        let _ = ctx.run(
            RawInput {
                events: space.clone(),
                ..Default::default()
            },
            |ctx| a.shortcuts(ctx),
        );
        assert!(!a.quick.is_open());
        ctx.memory_mut(|m| m.close_popup());

        // 2. Focused TextEdit blocks Space from opening quick-look.
        let mut text = String::new();
        let mut edit_id = Id::NULL;
        let _ = ctx.run(Default::default(), |ctx| {
            CentralPanel::default().show(ctx, |ui| {
                let r = ui.text_edit_singleline(&mut text);
                edit_id = r.id;
                r.request_focus();
            });
        });
        let _ = ctx.run(
            RawInput {
                events: space.clone(),
                ..Default::default()
            },
            |ctx| {
                CentralPanel::default().show(ctx, |ui| {
                    ui.text_edit_singleline(&mut text);
                });
                assert!(ctx.wants_keyboard_input());
                a.shortcuts(ctx);
            },
        );
        assert!(!a.quick.is_open());
        ctx.memory_mut(|m| m.surrender_focus(edit_id));

        // 3. Filtering out quick-look photo safely exits quick-look.
        a.select(0, Modifiers::NONE);
        a.open_quick_look();
        assert_eq!(a.quick.photo, Some(0));
        a.browse.filter.rejected = true;
        a.reorder();
        assert!(!a.quick.is_open());
        a.browse.filter.rejected = false;
        a.reorder();

        // 4. Deleting quick-look photo on disk and reloading safely exits quick-look.
        a.select(0, Modifiers::NONE);
        a.open_quick_look();
        assert_eq!(a.quick.photo, Some(0));
        fs::remove_file(dir_a.path().join("0.jpg")).unwrap();
        a.reload(&[]);
        a.wait_folder();
        assert!(!a.quick.is_open());

        // 5. Switching folder safely exits quick-look and clears FullRes state.
        a.select(0, Modifiers::NONE);
        a.open_quick_look();
        a.quick.zoom = 0.;
        assert!(a.quick.is_open());
        a.folder(dir_b.path().into());
        a.wait_folder();
        assert!(!a.quick.is_open());
    }

    #[test]
    fn compare_two_40mp_zoom_does_not_thrash_or_loop() {
        let (_dir, ctx, mut a) = fixture();
        a.settings.compact = true;
        a.browse.selection.ids = HashSet::from([0, 1]);
        a.browse.selection.focus = Some(0);
        assert_eq!(a.mode(), ViewMode::PreviewCompare);
        // Synced 1:1 zoom on both compare tiles (0 and 1).
        a.act(actions::Action::Zoom);
        let id0 = a.browse.ids[0];
        let id1 = a.browse.ids[1];
        a.decode
            .textures
            .put(&ctx, (id0, PREVIEW), [16, 16], &[255; 16 * 16 * 4]);
        a.decode
            .textures
            .put(&ctx, (id1, PREVIEW), [16, 16], &[255; 16 * 16 * 4]);
        let big = || DecodedImage {
            width: 8000,
            height: 5100,
            rgba8: vec![200; 8000 * 5100 * 4],
        };

        // Tile 0 (focused) gets FullRes first; tile 1 (unfocused) is deferred rather than evicting tile 0.
        a.plan(&ctx, vec![], vec![]);
        assert!(a.decode.pending.contains(&(id0, FULL)));
        assert!(!a.decode.pending.contains(&(id1, FULL)));
        a.decode.pending.remove(&(id0, FULL));
        assert_eq!(
            a.decode.textures.start_full(id0, big(), Some(id0)),
            textures::StartFull::Accepted { evicted: vec![] }
        );
        while a.decode.textures.uploading() {
            a.decode.textures.pump(&ctx);
        }
        assert!(a.decode.textures.has((id0, FULL)));

        // Next plan schedules unfocused tile 1 once; when its 40 MP surface arrives it is deferred
        // (preserving focused tile 0) and subsequent plan() frames must NOT re-schedule tile 1!
        a.plan(&ctx, vec![], vec![]);
        assert!(a.decode.pending.contains(&(id1, FULL)));
        a.decode.pending.remove(&(id1, FULL));
        assert_eq!(
            a.decode.textures.start_full(id1, big(), Some(id0)),
            textures::StartFull::Deferred
        );
        a.decode.full_deferred.insert(id1);
        for _ in 0..5 {
            a.plan(&ctx, vec![], vec![]);
            assert!(
                !a.decode.pending.contains(&(id1, FULL))
                    && !a.decode.pending.contains(&(id0, FULL)),
                "compare mode must not thrash or re-decode deferred tile"
            );
        }
        assert!(a.decode.textures.has((id0, FULL)));
        assert!(a.decode.textures.has((id1, PREVIEW)));

        // Explicitly moving focus to tile 1 clears its deferred flag, upgrades tile 1, evicts tile 0,
        // and marks tile 0 deferred so it also does NOT thrash back!
        a.browse.selection.focus = Some(1);
        a.plan(&ctx, vec![], vec![]);
        assert!(a.decode.pending.contains(&(id1, FULL)));
        a.decode.pending.remove(&(id1, FULL));
        let res = a.decode.textures.start_full(id1, big(), Some(id1));
        assert_eq!(res, textures::StartFull::Accepted { evicted: vec![id0] });
        if let textures::StartFull::Accepted { evicted } = res {
            a.decode.full_deferred.extend(evicted);
        }
        while a.decode.textures.uploading() {
            a.decode.textures.pump(&ctx);
        }
        assert!(a.decode.textures.has((id1, FULL)) && !a.decode.textures.has((id0, FULL)));
        for _ in 0..5 {
            a.plan(&ctx, vec![], vec![]);
            assert!(
                !a.decode.pending.contains(&(id0, FULL))
                    && !a.decode.pending.contains(&(id1, FULL)),
                "evicted tile 0 must not loop back after focus switched to tile 1"
            );
        }
    }

    #[test]
    fn offline_root_selection_removal_fallback_and_nav_separation() {
        let tmp = tempfile::tempdir().unwrap();
        let parent = tmp.path().join("parent");
        let other_online = tmp.path().join("other");
        let offline_only = tmp.path().join("card_unplugged/DCIM");
        fs::create_dir(&parent).unwrap();
        fs::create_dir(&other_online).unwrap();
        let jpg = loupers_media::fixtures::jpeg(7, 1);
        fs::write(parent.join("p.jpg"), &jpg).unwrap();
        fs::write(other_online.join("o.jpg"), &jpg).unwrap();
        let parent = parent.canonicalize().unwrap();
        let other_online = other_online.canonicalize().unwrap();
        let child_gone = parent.join("DCIM"); // nested inside `parent`, does NOT exist on disk!

        let ctx = Context::default();
        let settings = Settings {
            roots: vec![
                offline_only.clone(),
                parent.clone(),
                child_gone.clone(),
                other_online.clone(),
            ],
            sources: vec![
                library::SavedSource {
                    path: offline_only.clone(),
                    kind: library::SourceKind::Removable,
                    volume: "EOS_DIGITAL".into(),
                },
                library::SavedSource {
                    path: child_gone.clone(),
                    kind: library::SourceKind::Removable,
                    volume: "tfcard2".into(),
                },
            ],
            last: parent.clone(),
            ..Default::default()
        };
        let mut app = App::create(
            ctx.clone(),
            settings,
            Pool::new(1, || {}),
            Arc::default(),
            true,
            None,
            false,
            FontDefinitions::default(),
        );
        // Wait for startup background probe to finish.
        let deadline = Instant::now() + std::time::Duration::from_secs(5);
        while app
            .browse
            .lib
            .root_states
            .values()
            .any(|s| s.online.is_none())
            && Instant::now() < deadline
        {
            app.background(&ctx);
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert_eq!(app.browse.lib.root_states[&parent].online, Some(true));
        assert_eq!(app.browse.lib.root_states[&child_gone].online, Some(false));
        assert_eq!(
            app.browse.lib.root_states[&offline_only].online,
            Some(false)
        );
        assert_eq!(app.browse.lib.root_states[&child_gone].volume, "tfcard2");

        // 1. Clicking nested offline root `child_gone` selects it directly and NEVER enters `parent`.
        app.navigate(&ctx, views::NavTarget::Root(2));
        assert_eq!(app.settings.last, child_gone);
        assert_eq!(app.active_root_index(), Some(2));
        assert!(app.browse.files.is_empty());

        // 2. Removing `child_gone` removes ONLY index 2, preserves `parent`, and falls back to an online root
        // (preferring online `parent` over offline `offline_only` at index 0!).
        app.remove_root(&ctx, 2);
        assert_eq!(
            app.settings.roots,
            vec![offline_only.clone(), parent.clone(), other_online.clone()]
        );
        assert_eq!(app.settings.last, parent);
        assert!(parent.join("p.jpg").is_file());
        assert!(!app.settings.sources.iter().any(|s| s.path == child_gone));

        // 3. Distinguish tree folder navigation vs search file hit.
        let missing_sub = parent.join("missing_sub");
        app.navigate(&ctx, views::NavTarget::Folder(missing_sub.clone()));
        assert_eq!(app.settings.last, missing_sub);
        app.navigate(
            &ctx,
            views::NavTarget::SearchHit(other_online.join("o.jpg")),
        );
        app.wait_folder();
        assert_eq!(app.settings.last, other_online);
        assert_eq!(app.browse.selection.focus, Some(0));
        let gone_hit = other_online.join("gone.jpg");
        app.navigate(&ctx, views::NavTarget::SearchHit(gone_hit));
        app.wait_folder();
        assert_eq!(app.settings.last, other_online);
        assert_eq!(app.status, app.lang().missing());

        // 4. Removing all roots down to empty list is safe and renders cleanly.
        while !app.settings.roots.is_empty() {
            app.navigate(&ctx, views::NavTarget::Root(0));
            let idx = app.active_root_index().unwrap();
            app.remove_root(&ctx, idx);
        }
        assert!(app.settings.roots.is_empty());
        assert!(app.settings.last.as_os_str().is_empty());
        assert_eq!(app.active_root_index(), None);
        let _ = ctx.run(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(960., 600.))),
                ..Default::default()
            },
            |ctx| {
                app.chrome(ctx);
                assert_footer_alignment(ctx, true);
                app.grid(ctx, None);
            },
        );
    }

    #[test]
    fn root_sources_bilingual_compat_persistence_and_reconnect() {
        // 1. Old settings.json without `sources` deserializes cleanly.
        let legacy: Settings =
            serde_json::from_str(r#"{"roots":["/tmp/a"],"last":"/tmp/a"}"#).unwrap();
        assert_eq!(legacy.roots.len(), 1);
        assert!(legacy.sources.is_empty());

        // 2. Bilingual compact labels & tooltips disambiguate identical DCIM roots.
        let dcim_a = Path::new("/Volumes/EOS_DIGITAL/DCIM");
        let dcim_b = Path::new("/Volumes/tfcard2/DCIM");
        let local_dir = Path::new("/tmp/photos");
        let card_a = library::RootState {
            kind: library::SourceKind::SdCard,
            volume: "EOS_DIGITAL".into(),
            online: Some(true),
        };
        let card_b = library::RootState {
            kind: library::SourceKind::Removable,
            volume: "tfcard2".into(),
            online: Some(false),
        };
        let legacy_offline = library::RootState {
            kind: library::SourceKind::Folder,
            volume: String::new(),
            online: Some(false),
        };
        let generic = library::RootState {
            kind: library::SourceKind::Folder,
            volume: String::new(),
            online: Some(true),
        };
        assert_eq!(
            library::root_subtitle(dcim_a, &card_a, Lang::En),
            "SD Card · EOS_DIGITAL"
        );
        assert_eq!(
            library::root_subtitle(dcim_a, &card_a, Lang::ZhHans),
            "SD 卡 · EOS_DIGITAL"
        );
        assert_eq!(
            library::root_subtitle(dcim_b, &card_b, Lang::En),
            "Offline · Removable · tfcard2"
        );
        assert_eq!(
            library::root_subtitle(dcim_b, &card_b, Lang::ZhHans),
            "离线 · 可移除 · tfcard2"
        );
        // Legacy offline `/Volumes/<vol>/DCIM` with no saved volume shows volume hint without guessing type.
        assert_eq!(
            library::root_subtitle(dcim_a, &legacy_offline, Lang::En),
            "Offline · Folder · EOS_DIGITAL"
        );
        assert_eq!(
            library::root_subtitle(dcim_a, &legacy_offline, Lang::ZhHans),
            "离线 · 目录 · EOS_DIGITAL"
        );
        assert_eq!(
            library::root_subtitle(dcim_b, &legacy_offline, Lang::En),
            "Offline · Folder · tfcard2"
        );
        assert_eq!(
            library::root_subtitle(local_dir, &generic, Lang::En),
            "Folder"
        );
        assert_eq!(
            library::root_subtitle(local_dir, &generic, Lang::ZhHans),
            "目录"
        );
        let tip_sd = library::root_tooltip(dcim_a, &card_a, Lang::ZhHans);
        assert!(tip_sd.contains("SD 卡") && tip_sd.contains("EOS_DIGITAL"));
        let tip_zh = library::root_tooltip(dcim_b, &card_b, Lang::ZhHans);
        assert!(tip_zh.contains("/Volumes/tfcard2/DCIM"));
        assert!(tip_zh.contains("可移除 / 存储卡"));
        assert!(tip_zh.contains("tfcard2"));
        assert!(tip_zh.contains("离线"));
        let tip_legacy = library::root_tooltip(dcim_a, &legacy_offline, Lang::En);
        assert!(tip_legacy.contains("Source: Folder"));
        assert!(tip_legacy.contains("Volume: EOS_DIGITAL"));
        assert!(tip_legacy.contains("Status: Offline"));

        // 3. Persist source metadata while online, click-after-unplug flips cached online -> offline,
        // preserve metadata when offline, and reload on reconnect.
        let tmp = tempfile::tempdir().unwrap();
        let mount = tmp.path().join("card/DCIM");
        let other = tmp.path().join("other");
        fs::create_dir_all(&mount).unwrap();
        fs::create_dir_all(&other).unwrap();
        let jpg = loupers_media::fixtures::jpeg(7, 1);
        fs::write(mount.join("a.jpg"), &jpg).unwrap();
        fs::write(other.join("b.jpg"), &jpg).unwrap();
        let mount = mount.canonicalize().unwrap();
        let other = other.canonicalize().unwrap();
        let ctx = Context::default();
        let mut app = App::create(
            ctx.clone(),
            Settings {
                roots: vec![other.clone(), mount.clone()],
                last: other.clone(),
                ..Default::default()
            },
            Pool::new(1, || {}),
            Arc::default(),
            true,
            None,
            true,
            FontDefinitions::default(),
        );
        let wait_probe = |app: &mut App, expected: Option<bool>| {
            let deadline = Instant::now() + std::time::Duration::from_secs(5);
            while app
                .browse
                .lib
                .root_states
                .get(&mount)
                .and_then(|s| s.online)
                != expected
            {
                assert!(Instant::now() < deadline, "probe timed out");
                app.background(&ctx);
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
        };
        wait_probe(&mut app, Some(true));
        app.wait_folder();
        let initial_reloads = app.reload_count;
        let saved_kind = app.browse.lib.root_states[&mount].kind;
        let saved_vol = app.browse.lib.root_states[&mount].volume.clone();
        assert!(app.settings.sources.iter().any(|s| s.path == mount));

        // Unplug `mount` while cached state is still `online == Some(true)`, then click `mount`:
        // offline state must update immediately without entering parent.
        fs::remove_dir_all(&mount).unwrap();
        assert_eq!(app.browse.lib.root_states[&mount].online, Some(true));
        app.navigate(&ctx, views::NavTarget::Root(1));
        app.wait_folder();
        assert_eq!(app.settings.last, mount);
        assert_eq!(app.active_root_index(), Some(1));
        assert_eq!(app.browse.lib.root_states[&mount].online, Some(false));
        assert_eq!(app.browse.lib.root_states[&mount].kind, saved_kind);
        assert_eq!(app.browse.lib.root_states[&mount].volume, saved_vol);
        assert!(app.browse.files.is_empty());

        // Simulate reconnect: recreate directory with new files, refresh probe -> online + reloaded.
        fs::create_dir_all(&mount).unwrap();
        fs::write(mount.join("reconnected_a.dng"), b"dng-a").unwrap();
        fs::write(mount.join("reconnected_b.dng"), b"dng-b").unwrap();
        app.browse.lib.probe_roots(&ctx, &app.settings.roots);
        wait_probe(&mut app, Some(true));
        app.wait_folder();
        assert_eq!(app.browse.files.len(), 2);
        assert_eq!(app.browse.files[0].name(), "reconnected_a.dng");
        assert!(app.reload_count > initial_reloads);

        // 4. Probe results arriving during an active batch job must be deferred until the job ends.
        app.read_only = false;
        app.act(actions::Action::SelectAll);
        app.act(actions::Action::Rate(5));
        assert!(app.tasks.sheet.has_job());
        let reloads_before_job = app.reload_count;
        app.browse.pending_sources = Some(vec![(
            mount.clone(),
            loupers_platform::VolumeInfo {
                kind: loupers_platform::VolumeKind::Folder,
                name: String::new(),
                online: false,
            },
        )]);
        app.background(&ctx);
        assert_eq!(
            app.browse.lib.root_states[&mount].online,
            Some(true),
            "source update must stay deferred while a batch job is running"
        );
        assert_eq!(app.reload_count, reloads_before_job);
        let deadline = Instant::now() + std::time::Duration::from_secs(5);
        while app.tasks.sheet.has_job() {
            assert!(Instant::now() < deadline, "batch XMP job timed out");
            let _ = ctx.run(Default::default(), |ctx| {
                app.poll_active_job(ctx);
            });
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert_eq!(app.browse.files[0].marks.rating, 5);
        assert_eq!(app.browse.files[1].marks.rating, 5);
        app.background(&ctx);
        assert_eq!(
            app.browse.lib.root_states[&mount].online,
            Some(false),
            "deferred source update must apply once the batch job ends"
        );
    }
}
