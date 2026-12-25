use super::*;
use actions::Action;
use burst::Graph;
mod overview;
use overview::{Board, Screen};

#[derive(Clone, Copy)]
pub struct Camera {
    scale: f32,
    offset: Vec2,
}
impl Default for Camera {
    fn default() -> Self {
        Self {
            scale: 1.,
            offset: Vec2::ZERO,
        }
    }
}
use loupers_media::similar::{Index, Input, Options};
#[derive(Default)]
pub struct Similarity {
    worker: library::Latest,
    index: Arc<std::sync::Mutex<Index>>,
}
impl Similarity {
    pub fn clear(&mut self) {
        self.index = Default::default()
    }
    pub fn run(
        &self,
        app: &App,
        workers: usize,
        stop: Arc<AtomicBool>,
        done: Arc<AtomicU64>,
        finish: impl FnOnce(Option<Graph>, usize) + Send + 'static,
    ) {
        let list: Vec<_> = app
            .browse
            .files
            .iter()
            .zip(&app.browse.ids)
            .map(|(p, &id)| Input::new(id, p))
            .collect();
        let ctx = app.ctx.clone();
        let q = app.decode.pool.queue.clone();
        let cache = app.decode.ram.clone();
        let index = self.index.clone();
        self.worker.submit(move || {
            let mut index = index.lock().unwrap_or_else(|e| e.into_inner());
            let graph = index.scan(
                &list,
                Options {
                    workers,
                    host: &Host,
                    stop: &stop,
                    foreground: Some(&q),
                    thumbnails: Some(cache.as_ref()),
                },
                |i| {
                    done.store(i as u64, Ordering::Relaxed);
                    if i % 32 == 0 {
                        ready(&ctx)
                    }
                },
            );
            let extracted = index.extracted;
            drop(index);
            finish(graph, extracted);
            ready(&ctx);
        })
    }
}
struct Scan {
    stop: Arc<AtomicBool>,
    done: Arc<AtomicU64>,
    rx: mpsc::Receiver<Graph>,
}
impl Drop for Scan {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed)
    }
}
#[derive(Default)]
pub struct Review {
    pub open: bool,
    pub hover: Option<usize>,
    independent: bool,
    cameras: HashMap<usize, Camera>,
    scan: Option<Scan>,
    graph: Option<Graph>,
    groups: Vec<Vec<usize>>,
    index: usize,
    page: usize,
    pct: u8,
    manual: bool,
    board: Board,
}
impl Review {
    pub fn invalidate_similarity(&mut self) {
        self.scan = None;
        self.graph = None;
    }

    fn camera(&self, i: usize) -> Camera {
        self.cameras
            .get(&if self.independent { i } else { usize::MAX })
            .copied()
            .unwrap_or_default()
    }
    fn set(&mut self, i: usize, c: Camera) {
        self.cameras
            .insert(if self.independent { i } else { usize::MAX }, c);
    }
    pub fn zoom(&mut self, i: usize) {
        let z = if self.camera(i).scale == 1. { 0. } else { 1. };
        self.set(
            i,
            Camera {
                scale: z,
                ..Default::default()
            },
        )
    }
    pub fn inspect_sensor(&mut self, i: usize) {
        let mut c = self.camera(i);
        if !zoom::wants_detail(c.scale) {
            c.scale = 0.;
            self.set(i, c)
        }
    }
    pub fn scale(&self, i: usize) -> f32 {
        self.camera(i).scale
    }
    pub fn detail(&self, i: usize) -> bool {
        zoom::wants_detail(self.scale(i))
    }
    pub fn group(&self) -> &[usize] {
        self.groups
            .get(self.index)
            .map(Vec::as_slice)
            .unwrap_or_default()
    }
}
impl App {
    pub fn tiles(&self) -> Vec<usize> {
        if self.review.overview() {
            return vec![];
        }
        if self.review.previewing() {
            return self.browse.selection.focus.into_iter().collect();
        }
        if self.mode() == ViewMode::Review {
            return self
                .review
                .group()
                .iter()
                .skip(4 * self.review.page)
                .take(4)
                .copied()
                .collect();
        }
        if self.mode() != ViewMode::PreviewCompare {
            return vec![];
        }
        let mut ids: Vec<_> = self.browse.selection.ids.iter().copied().collect();
        ids.sort_unstable();
        ids
    }
    fn set_page(&mut self, p: usize) {
        self.review.page = p;
        self.review.hover = None;
        self.review.cameras.clear();
        let ids = self.tiles();
        self.browse.selection.focus = ids.first().copied();
        self.browse.selection.ids = ids.into_iter().collect();
        self.browse.selection.anchor = self.browse.selection.focus;
        self.ctx.request_repaint()
    }
    pub fn group_step(&mut self, delta: isize) {
        if self.review.burst() {
            self.step_burst(delta);
            return;
        }
        let n = self.review.groups.len();
        if n == 0 {
            return;
        }
        self.review.index = (self.review.index as isize + delta).rem_euclid(n as isize) as usize;
        self.set_page(0)
    }
    pub fn toggle_review(&mut self) {
        self.close_quick_look();
        if self.review.open {
            self.review.open = false;
            self.review.hover = None;
            self.review.cameras.clear();
            self.ctx
                .send_viewport_cmd(ViewportCommand::Fullscreen(false));
            self.reorder();
            self.browse.scroll_to = Some(ScrollTo::Center);
        } else {
            let ids: Vec<_> = self
                .browse
                .order
                .iter()
                .copied()
                .filter(|i| self.browse.selection.ids.contains(i))
                .collect();
            if ids.is_empty() {
                return;
            }
            self.review = Review {
                open: true,
                manual: true,
                board: std::mem::take(&mut self.review.board),
                graph: self.review.graph.take(),
                groups: vec![ids],
                ..Default::default()
            };
            self.set_page(0);
            self.ctx
                .send_viewport_cmd(ViewportCommand::Fullscreen(true))
        }
    }
    fn regroup(&mut self, pct: u8) {
        self.close_quick_look();
        self.review.pct = pct;
        let was_open = self.review.burst();
        let focus = self.browse.selection.focus;
        self.review.groups = self.review.graph.as_ref().unwrap().groups(pct);
        if !was_open {
            self.review.board.screen = Screen::Overview;
            self.review.board.filter = Default::default();
        }
        self.review.open = true;
        self.review.manual = false;
        self.status.clear();
        self.restore_group(focus);
        if !was_open {
            self.ctx
                .send_viewport_cmd(ViewportCommand::Fullscreen(true));
        }
    }
    pub fn poll_scan(&mut self) {
        let Some(scan) = &self.review.scan else {
            return;
        };
        match scan.rx.try_recv() {
            Ok(g) => {
                self.review.scan = None;
                self.review.graph = Some(g);
                self.ctx.memory_mut(|m| m.close_popup());
                self.regroup(75);
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                self.review.scan = None;
                self.status = self.lang().failed().into();
            }
            Err(mpsc::TryRecvError::Empty) => {}
        }
    }
    pub fn scan_status(&mut self, ui: &mut Ui) {
        if let Some(scan) = &self.review.scan {
            ui.label(format!(
                "{}/{}",
                scan.done.load(Ordering::Relaxed),
                self.browse.files.len()
            ));
            if ui.button(self.lang().cancel()).clicked() {
                self.review.scan = None;
            }
        }
    }
    pub fn burst_tools(&mut self, ui: &mut Ui) {
        let l = self.lang();
        if self.review.scan.is_some() {
            self.scan_status(ui);
            return;
        }
        if ui
            .add_enabled(!self.browse.files.is_empty(), Button::new(l.find()))
            .clicked()
        {
            let (tx, rx) = mpsc::sync_channel(1);
            let stop = Arc::new(AtomicBool::new(false));
            let done = Arc::new(AtomicU64::new(0));
            self.review = Review {
                board: std::mem::take(&mut self.review.board),
                scan: Some(Scan {
                    rx,
                    done: done.clone(),
                    stop: stop.clone(),
                }),
                ..Default::default()
            };
            self.tasks
                .similarity
                .run(self, 2, stop, done, move |graph, _| {
                    if let Some(g) = graph {
                        let _ = tx.send(g);
                    }
                });
            ui.memory_mut(|m| m.close_popup());
        }
        if self.review.graph.is_some() {
            ui.label(l.groups());
            ui.horizontal(|ui| self.thresholds(ui));
        }
        if ui
            .add_enabled(
                !self.browse.selection.ids.is_empty(),
                Button::new(l.review()),
            )
            .clicked()
        {
            ui.memory_mut(|m| m.close_popup());
            self.toggle_review()
        }
    }
    fn thresholds(&mut self, ui: &mut Ui) {
        for p in [50, 65, 75, 90] {
            if ui
                .selectable_label(p == self.review.pct, format!("{p}%"))
                .clicked()
            {
                ui.memory_mut(|m| m.close_popup());
                self.regroup(p);
                break;
            }
        }
    }
    pub fn overlay(&mut self, ctx: &Context) {
        let l = self.lang();
        TopBottomPanel::top("review").show(ctx, |ui| {
            if self.tasks.sheet.active() {
                ui.disable();
            }
            ui.horizontal_wrapped(|ui| {
                if icon(ui, Icon::Close, false, l.close()).clicked() {
                    self.toggle_review();
                    return;
                }
                if self.review.manual {
                    ui.strong(format!(
                        "{} 1 / 1  ·  {} {}",
                        l.group(),
                        self.review.group().len(),
                        l.photos()
                    ));
                } else {
                    self.group_controls(ui);
                    ui.label(l.similarity());
                    self.thresholds(ui);
                    if !self.review.open {
                        return;
                    }
                    if icon(ui, Icon::Prev, false, l.previous()).clicked() {
                        self.group_step(-1)
                    }
                    if icon(ui, Icon::Next, false, l.next()).clicked() {
                        self.group_step(1)
                    }
                    if let Some(g) = &self.review.graph {
                        if g.errors > 0 {
                            ui.label(format!("{} {}", l.errors(), g.errors));
                        }
                    }
                }
            });
            if !self.status.is_empty() {
                ui.colored_label(Palette::get(ctx).status_warn, &self.status);
            }
        });
        if self.review.overview() {
            self.draw_overview(ctx);
        } else if self.review.open {
            TopBottomPanel::bottom("review-controls").show(ctx, |ui| {
                if self.tasks.sheet.active() {
                    ui.disable();
                }
                ui.horizontal(|ui| {
                    if !self.review.manual {
                        self.frame_jump(ui);
                    }
                    self.sync_control(ui);
                    if icon(ui, Icon::Zoom, false, l.zoom()).clicked() {
                        self.act(Action::Zoom)
                    }
                    let p = self.review.page;
                    let n = self.review.group().len().div_ceil(4);
                    if n > 1 && !self.review.previewing() {
                        if icon(ui, Icon::Prev, false, l.previous()).clicked() {
                            self.set_page((p + n - 1) % n)
                        }
                        ui.label(format!("{}/{}", p + 1, n));
                        if icon(ui, Icon::Next, false, l.next()).clicked() {
                            self.set_page((p + 1) % n)
                        }
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if self.review.previewing() {
                            if ui.button(l.compare_group()).clicked() {
                                self.show_screen(Screen::Compare);
                            }
                            return;
                        }
                        if ui.button(l.keep()).clicked() {
                            self.act(Action::Keep)
                        }
                        if !self.review.manual {
                            ui.checkbox(&mut self.review.board.advance, l.advance());
                        }
                    });
                })
            });
            CentralPanel::default().show(ctx, |ui| {
                if self.tasks.sheet.active() {
                    ui.disable();
                }
                self.compare(ui)
            });
            self.plan(ctx, vec![], vec![])
        }
    }
    pub fn scanning(&self) -> bool {
        self.review.scan.is_some()
    }
    fn sync_control(&mut self, ui: &mut Ui) {
        if icon(ui, Icon::Sync, !self.review.independent, self.lang().sync()).clicked() {
            let c = self.review.camera(self.browse.selection.focus.unwrap_or(0));
            self.review.independent ^= true;
            for i in self.tiles() {
                self.review.set(i, c)
            }
        }
    }
    pub fn compare(&mut self, ui: &mut Ui) {
        let ids = self.tiles();
        if !self.review.open {
            ui.horizontal(|ui| {
                self.sync_control(ui);
                if icon(ui, Icon::Compare, false, self.lang().review()).clicked() {
                    self.toggle_review()
                }
            });
        }
        self.review.hover = None;
        let bounds = ui.available_rect_before_wrap();
        let cols = if ids.len() == 4 { 2 } else { ids.len().max(1) };
        let size = bounds.size() / vec2(cols as f32, if ids.len() == 4 { 2. } else { 1. });
        for (k, i) in ids.into_iter().enumerate() {
            let rect = Rect::from_min_size(
                bounds.min + size * vec2((k % cols) as f32, (k / cols) as f32),
                size,
            )
            .shrink(3.);
            self.tile(ui, rect, i);
        }
    }
    fn tile(&mut self, ui: &mut Ui, r: Rect, i: usize) {
        let id = self.browse.ids[i];
        let p = &self.browse.files[i];
        let resp = ui.interact(r, ui.id().with(("tile", id)), Sense::click_and_drag());
        if resp.hovered() {
            self.review.hover = Some(i)
        }
        if resp.clicked() || resp.dragged() {
            self.browse.selection.focus = Some(i)
        }
        if resp.double_clicked() {
            self.review.zoom(i)
        }
        let paint = ui.painter_at(r);
        let pal = Palette::get(ui.ctx());
        paint.rect_filled(r, 3., pal.canvas_bg);
        let frame = r.shrink2(vec2(3., 38.));
        let thumb = self
            .decode
            .textures
            .get((id, PREVIEW))
            .or_else(|| self.decode.textures.get((id, THUMB)));
        let full = self.decode.textures.full(id);
        if let Some(sz) = full
            .map(|x| x.0)
            .or_else(|| thumb.as_ref().map(TextureHandle::size_vec2))
        {
            let base = views::fit(frame, sz);
            let mut c = self.review.camera(i);
            let mut z = if c.scale == 0. {
                sz.x / base.width() / ui.ctx().pixels_per_point()
            } else {
                c.scale
            };
            if resp.hovered() || resp.dragged() {
                let factor = ui.input(|i| (i.smooth_scroll_delta.y * 0.005).exp() * i.zoom_delta());
                if factor != 1. {
                    z = (z * factor).clamp(1., 64.);
                    c.scale = z
                }
                c.offset += resp.drag_delta() / (base.size() * z);
                let max =
                    ((Vec2::splat(1.) - frame.size() / (base.size() * z)) * 0.5).max(Vec2::ZERO);
                c.offset = c.offset.clamp(-max, max);
                self.review.set(i, c);
            }
            let dest = Rect::from_center_size(
                frame.center() + c.offset * base.size() * z,
                base.size() * z,
            );
            let clip = ui.painter_at(frame);
            if let Some((_, tiles)) = full {
                for (part, t) in tiles {
                    let rect = Rect::from_min_size(
                        dest.min + dest.size() * part.min.to_vec2(),
                        dest.size() * part.size(),
                    );
                    if rect.intersects(frame) {
                        clip.image(t.id(), rect, views::uv(), Color32::WHITE);
                    }
                }
            } else if let Some(t) = thumb {
                clip.image(t.id(), dest, views::uv(), Color32::WHITE);
            }
        }
        self.source_badge(ui, frame, i);
        let text = |pt, align, s: String, col| {
            paint.text(pt, align, s, FontId::proportional(12.), col);
        };
        text(
            r.center_top() + vec2(0., 6.),
            Align2::CENTER_TOP,
            p.name(),
            pal.text_primary,
        );
        text(
            r.center_bottom() - vec2(0., 20.),
            Align2::CENTER_BOTTOM,
            p.info.exposure.clone(),
            pal.text_secondary,
        );
        let count = p.marks.rating.max(0) as i32;
        for i in 0..count {
            icons::star(
                &paint,
                r.center_bottom() + vec2((i as f32 - (count - 1) as f32 / 2.) * 12., -11.),
                5.5,
                pal.rating,
            );
        }
        if let Some(k) = color(&p.marks.label) {
            paint.rect_filled(
                Rect::from_min_size(r.min + vec2(3., 26.), vec2(r.width() - 6., 4.)),
                1.,
                views::COLORS[k],
            );
        }
        if p.rejected {
            paint.rect_filled(frame, 0., pal.reject_scrim);
            text(
                r.center(),
                Align2::CENTER_CENTER,
                self.lang().rejected().into(),
                views::COLORS[0],
            );
        }
        if self.browse.selection.focus == Some(i) {
            paint.rect_stroke(r, 3., Stroke::new(2_f32, pal.accent), StrokeKind::Inside);
        }
    }
}

#[test]
fn sync_and_cull_pages() {
    let tmp = tempfile::tempdir().unwrap();
    for i in 0..6 {
        fs::write(
            tmp.path().join(format!("{i}.jpg")),
            loupers_media::fixtures::jpeg(7, 1),
        )
        .unwrap()
    }
    let ctx = Context::default();
    let mut app = App::create(
        ctx.clone(),
        Settings {
            last: tmp.path().into(),
            ..Default::default()
        },
        Pool::new(1, || {}),
        Arc::default(),
        true,
        None,
        false,
        FontDefinitions::default(),
    );
    app.act(Action::SelectAll);
    app.toggle_review();
    assert_eq!(app.tiles(), [0, 1, 2, 3]);
    let _ = ctx.run(Default::default(), |ctx| app.overlay(ctx));
    app.review.set(
        2,
        Camera {
            scale: 2.,
            offset: vec2(0.1, 0.2),
        },
    );
    assert_eq!(app.review.camera(3).offset, vec2(0.1, 0.2));
    app.act(Action::Zoom);
    assert!(!app.review.detail(2));
    app.review.independent = true;
    app.review.zoom(2);
    assert!(app.review.detail(2) && !app.review.detail(1));
    app.set_page(1);
    assert_eq!(app.tiles(), [4, 5]);
    app.review.hover = Some(5);
    app.act(Action::Rate(4));
    assert_eq!(app.browse.files[5].marks.rating, 4);
    assert_eq!(app.browse.files[4].marks.rating, 0);
    app.act(Action::Keep);
    app.act(Action::Keep);
    for (i, p) in app.browse.files.iter().enumerate() {
        assert_eq!(p.rejected, i != 4)
    }
    app.act(Action::EscapeReview);
    assert!(!app.review.open);
}

#[test]
fn streamed_identical_burst_and_cancel() {
    let tmp = tempfile::tempdir().unwrap();
    let jpg = loupers_media::fixtures::jpeg(7, 1);
    for i in 0..96 {
        fs::write(tmp.path().join(format!("{i}.jpg")), &jpg).unwrap()
    }
    let files = scan(tmp.path()).unwrap();
    let stop = AtomicBool::default();
    let detect = loupers_media::similar::detect;
    let cancelled = loupers_media::similar::detect(&files, &Host, &stop, |n| {
        if n == 3 {
            stop.store(true, Ordering::Relaxed)
        }
    });
    assert!(cancelled.is_none());
    stop.store(false, Ordering::Relaxed);
    let graph = detect(&files, &Host, &stop, |_| {}).unwrap();
    assert_eq!(graph.errors, 0);
    assert!(graph.edges() <= files.len() * 42);
    let groups = graph.groups(90);
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].len(), files.len());
}
