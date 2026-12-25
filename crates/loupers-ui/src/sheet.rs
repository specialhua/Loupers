use super::*;
use archive::{
    CopyError, Options, Pattern, PreviewProgress, Progress, RenameOutcome, RenameProgress, Row,
};
use loupers_platform::exclusive;
use std::sync::Mutex;

#[derive(Clone, Debug)]
pub enum XmpOp {
    Rate(i8),
    Label(String),
    Reject,
}

#[derive(Clone, Debug)]
pub struct XmpItem {
    pub index: usize,
    pub path: PathBuf,
    pub rejected: bool,
    pub prev_rating: i8,
}

#[derive(Default, Clone, Debug)]
pub struct XmpProgress {
    pub done: usize,
    pub succeeded: usize,
    pub failed: usize,
    pub total: usize,
    pub current: String,
}

#[derive(Clone, Debug)]
pub struct XmpApplied {
    pub index: usize,
    pub path: PathBuf,
    pub marks: Marks,
    pub rejected: bool,
    pub size: Option<u64>,
    pub modified: Option<SystemTime>,
    pub write_seq: u64,
}

#[derive(Debug)]
pub struct XmpOutcome {
    pub folder: PathBuf,
    pub folder_gen: u64,
    pub total: usize,
    pub succeeded: usize,
    pub failed: usize,
    pub cancelled: bool,
    pub first_error: Option<String>,
    pub applied: Vec<XmpApplied>,
}

pub fn write_photo_xmp(
    item: &XmpItem,
    op: &XmpOp,
    label_set: LabelSet,
) -> Result<XmpApplied, String> {
    let mut marks = xmp::read(&item.path, &Host)?;
    match op {
        XmpOp::Rate(r) => marks.rating = *r,
        XmpOp::Reject => marks.rating = if item.rejected { 0 } else { -1 },
        XmpOp::Label(label) => marks.label = label.clone(),
    }
    let mut out = marks.clone();
    if label_set == LabelSet::Bridge {
        if let Some(n) = color(&marks.label) {
            out.label = BRIDGE[n].into()
        }
    }
    xmp::write(&item.path, &out, &Host)?;
    let rejected = if matches!(op, XmpOp::Reject) || marks.rating == -1 || item.prev_rating == -1 {
        marks.rating == -1
    } else {
        item.rejected
    };
    let meta = fs::metadata(&item.path).ok();
    Ok(XmpApplied {
        index: item.index,
        path: item.path.clone(),
        marks,
        rejected,
        size: meta.as_ref().map(|m| m.len()),
        modified: meta.and_then(|m| m.modified().ok()),
        write_seq: 0,
    })
}

#[derive(Clone, PartialEq, Eq)]
struct PreflightKey {
    folder: PathBuf,
    folder_gen: u64,
    pattern: Pattern,
    indices: Vec<usize>,
}

struct PreflightWorker {
    gen: u64,
    stop: Arc<AtomicBool>,
    progress: Arc<Mutex<PreviewProgress>>,
    worker: std::thread::JoinHandle<std::io::Result<Option<Vec<Row>>>>,
}

#[derive(Default)]
struct PreflightState {
    gen: u64,
    key: Option<PreflightKey>,
    running: Option<PreflightWorker>,
    retired: Vec<(
        Arc<AtomicBool>,
        std::thread::JoinHandle<std::io::Result<Option<Vec<Row>>>>,
    )>,
    result: Option<Result<Vec<Row>, String>>,
}

impl PreflightState {
    fn reap(&mut self) {
        let mut keep = Vec::new();
        for (stop, handle) in self.retired.drain(..) {
            if handle.is_finished() {
                let _ = handle.join();
            } else {
                keep.push((stop, handle));
            }
        }
        self.retired = keep;
    }

    fn cancel(&mut self) {
        self.gen = self.gen.wrapping_add(1);
        self.key = None;
        self.result = None;
        if let Some(w) = self.running.take() {
            w.stop.store(true, Ordering::Release);
            self.retired.push((w.stop, w.worker));
        }
        self.reap();
    }
}

type TrashResult = (Option<loupers_platform::Batch>, Result<(), String>);
enum ActiveJob {
    Trash {
        undo: bool,
        stop: Arc<AtomicBool>,
        worker: std::thread::JoinHandle<TrashResult>,
    },
    Copy {
        stop: Arc<AtomicBool>,
        progress: Arc<Mutex<Progress>>,
        total: usize,
        start: Instant,
        worker: std::thread::JoinHandle<Result<Progress, CopyError>>,
    },
    Xmp {
        stop: Arc<AtomicBool>,
        progress: Arc<Mutex<XmpProgress>>,
        worker: std::thread::JoinHandle<XmpOutcome>,
    },
    Rename {
        folder: PathBuf,
        stop: Arc<AtomicBool>,
        progress: Arc<Mutex<RenameProgress>>,
        worker: std::thread::JoinHandle<(RenameOutcome, Option<Vec<Photo>>)>,
    },
}

impl ActiveJob {
    fn stop(&self) -> &Arc<AtomicBool> {
        match self {
            Self::Trash { stop, .. }
            | Self::Copy { stop, .. }
            | Self::Xmp { stop, .. }
            | Self::Rename { stop, .. } => stop,
        }
    }

    fn is_finished(&self) -> bool {
        match self {
            Self::Trash { worker, .. } => worker.is_finished(),
            Self::Copy { worker, .. } => worker.is_finished(),
            Self::Xmp { worker, .. } => worker.is_finished(),
            Self::Rename { worker, .. } => worker.is_finished(),
        }
    }

    fn join_on_drop(self) {
        self.stop().store(true, Ordering::Release);
        match self {
            Self::Trash { worker, .. } => {
                let _ = worker.join();
            }
            Self::Copy { worker, .. } => {
                let _ = worker.join();
            }
            Self::Xmp { worker, .. } => {
                let _ = worker.join();
            }
            Self::Rename { worker, .. } => {
                let _ = worker.join();
            }
        }
    }
}

#[derive(Default)]
pub struct Sheet {
    mode: Option<bool>,
    scope: u8,
    pattern: Pattern,
    preflight: PreflightState,
    job: Option<ActiveJob>,
}

impl Drop for Sheet {
    fn drop(&mut self) {
        if let Some(w) = self.preflight.running.take() {
            w.stop.store(true, Ordering::Release);
            let _ = w.worker.join();
        }
        for (stop, handle) in self.preflight.retired.drain(..) {
            stop.store(true, Ordering::Release);
            let _ = handle.join();
        }
        if let Some(job) = self.job.take() {
            job.join_on_drop();
        }
    }
}

impl Sheet {
    pub fn active(&self) -> bool {
        self.mode.is_some() || self.job.is_some()
    }
    pub fn has_job(&self) -> bool {
        self.job.is_some()
    }
    #[cfg(test)]
    pub fn is_xmp_running(&self) -> bool {
        matches!(self.job, Some(ActiveJob::Xmp { .. }))
    }
    pub fn close_mode(&mut self) {
        self.mode = None;
        self.preflight.cancel();
    }
    pub fn invalidate_preflight(&mut self) {
        self.preflight.cancel();
    }
    #[cfg(test)]
    pub fn request_cancel(&mut self) {
        if let Some(job) = &self.job {
            job.stop().store(true, Ordering::Release);
        }
    }
    #[cfg(test)]
    pub fn preflight_running(&self) -> bool {
        self.preflight.running.is_some()
    }
    #[cfg(test)]
    pub fn preflight_ready(&self) -> bool {
        self.preflight.result.is_some()
    }
}

fn pattern(ui: &mut Ui, p: &mut Pattern, l: Lang) {
    ui.horizontal_wrapped(|ui| {
        ui.label(l.prefix());
        ui.add(TextEdit::singleline(&mut p.prefix).desired_width(125.));
        for (a, b, s) in [
            (true, false, l.original()),
            (false, true, l.exif()),
            (false, false, l.custom()),
        ] {
            if ui
                .selectable_label((a, b) == (p.original, p.date), s)
                .clicked()
            {
                p.original = a;
                p.date = b
            }
        }
    });
    ui.horizontal(|ui| {
        ui.checkbox(&mut p.number, l.counter());
        ui.add_enabled_ui(p.number, |ui| {
            ui.label(l.start());
            ui.add(DragValue::new(&mut p.start));
            ui.label(l.width());
            ui.add(DragValue::new(&mut p.width).range(1..=12));
        });
    });
}
fn options(ui: &mut Ui, opt: &mut Options, l: Lang) {
    for (s, v) in [
        (l.primary(), &mut opt.primary),
        (l.backup(), &mut opt.backup),
    ] {
        ui.horizontal(|ui| {
            ui.label(s);
            ui.add(TextEdit::singleline(v).desired_width(345.));
            if ui.button("…").clicked() {
                if let Some(d) = loupers_platform::pick() {
                    *v = d.display().to_string()
                }
            }
        });
    }
    ui.horizontal_wrapped(|ui| {
        ui.checkbox(&mut opt.join, l.joined());
        ui.add_enabled_ui(!opt.join, |ui| {
            ui.checkbox(&mut opt.year, l.year());
            ui.checkbox(&mut opt.month, l.month());
            ui.checkbox(&mut opt.day, l.day());
        });
        ui.checkbox(&mut opt.camera, l.camera());
        ui.checkbox(&mut opt.jpg, "JPG/");
    });
    ui.horizontal_wrapped(|ui| {
        ui.label(l.event());
        ui.add(TextEdit::singleline(&mut opt.event).desired_width(150.));
        ui.radio_value(&mut opt.dedupe, false, l.skip());
        ui.radio_value(&mut opt.dedupe, true, l.dedupe());
    });
    ui.checkbox(&mut opt.verify, l.verify_copy())
        .on_hover_text(l.verify_hint());
    if opt.verify {
        ui.small(l.verify_hint());
    }
    pattern(ui, &mut opt.pattern, l)
}
impl App {
    pub fn archive_buttons(&mut self, ui: &mut Ui, context: bool) {
        let l = self.lang();
        for (rename, name) in if context {
            [(false, l.copy()), (true, l.rename())]
        } else {
            [(true, l.rename()), (false, l.copy())]
        } {
            let enabled = !self.tasks.sheet.has_job()
                && if rename {
                    !self.read_only && !self.browse.selection.ids.is_empty()
                } else {
                    !self.browse.files.is_empty()
                };
            let response = if context {
                ui.add_enabled(enabled, Button::new(name))
            } else {
                ui.add_enabled_ui(enabled, |ui| {
                    icon(
                        ui,
                        if rename { Icon::Rename } else { Icon::Copy },
                        false,
                        name,
                    )
                })
                .inner
            };
            if response.clicked() {
                self.tasks.sheet.close_mode();
                self.tasks.sheet.mode = Some(rename);
                self.tasks.sheet.scope = if self.browse.selection.ids.is_empty() {
                    2
                } else {
                    0
                };
                if context {
                    ui.close_menu()
                }
            }
        }
    }

    pub(crate) fn start_batch_xmp(&mut self, items: Vec<XmpItem>, op: XmpOp) {
        if self.read_only || self.tasks.sheet.has_job() || items.is_empty() {
            return;
        }
        let folder = self.settings.last.clone();
        let folder_gen = self.browse.folder_gen;
        let label_set = self.settings.label_set;
        let total = items.len();
        let stop = Arc::new(AtomicBool::new(false));
        let cancel = stop.clone();
        let progress = Arc::new(Mutex::new(XmpProgress {
            total,
            ..Default::default()
        }));
        let update = progress.clone();
        let ctx = self.ctx.clone();
        let xmp_seq = self.browse.lib.xmp_seq();
        let worker = std::thread::spawn(move || {
            let mut applied = Vec::with_capacity(total);
            let mut succeeded = 0usize;
            let mut failed = 0usize;
            let mut cancelled = false;
            let mut first_error = None;
            for (idx, item) in items.iter().enumerate() {
                if cancel.load(Ordering::Acquire) {
                    cancelled = true;
                    break;
                }
                let name = item
                    .path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned();
                {
                    let mut p = update.lock().unwrap();
                    p.current = name.clone();
                }
                match write_photo_xmp(item, &op, label_set) {
                    Ok(mut entry) => {
                        entry.write_seq = xmp_seq.fetch_add(1, Ordering::AcqRel) + 1;
                        applied.push(entry);
                        succeeded += 1;
                    }
                    Err(e) => {
                        failed += 1;
                        if first_error.is_none() {
                            first_error = Some(format!("{name} • {e}"));
                        }
                    }
                }
                {
                    let mut p = update.lock().unwrap();
                    p.done = idx + 1;
                    p.succeeded = succeeded;
                    p.failed = failed;
                }
            }
            ready(&ctx);
            XmpOutcome {
                folder,
                folder_gen,
                total,
                succeeded,
                failed,
                cancelled,
                first_error,
                applied,
            }
        });
        self.tasks.sheet.job = Some(ActiveJob::Xmp {
            stop,
            progress,
            worker,
        });
        self.ctx.request_repaint();
    }

    fn start_copy(&mut self, files: Vec<Photo>) {
        if self.tasks.sheet.has_job() || files.is_empty() {
            return;
        }
        let opt = self.settings.copy.clone();
        self.save();
        let stop = Arc::new(AtomicBool::new(false));
        let cancel = stop.clone();
        let progress = Arc::new(Mutex::new(Progress::default()));
        let update = progress.clone();
        let ctx = self.ctx.clone();
        let total = files.len();
        let worker = std::thread::spawn(move || {
            let result = archive::copy(&files, &opt, &cancel, exclusive, |s| {
                *update.lock().unwrap() = s.clone();
            });
            ready(&ctx);
            result
        });
        self.tasks.sheet.job = Some(ActiveJob::Copy {
            worker,
            total,
            progress,
            stop,
            start: Instant::now(),
        })
    }

    pub(crate) fn start_rename_with(
        &mut self,
        files: Vec<Photo>,
        pat: Pattern,
        mv: archive::Exclusive,
    ) {
        if self.read_only || self.tasks.sheet.has_job() || files.is_empty() {
            return;
        }
        self.tasks.sheet.close_mode();
        let folder = self.settings.last.clone();
        let total = files.len();
        let stop = Arc::new(AtomicBool::new(false));
        let cancel = stop.clone();
        let progress = Arc::new(Mutex::new(RenameProgress {
            total,
            ..Default::default()
        }));
        let update = progress.clone();
        let ctx = self.ctx.clone();
        let worker_folder = folder.clone();
        let worker = std::thread::spawn(move || {
            let outcome = archive::rename_cancellable(&files, &pat, &cancel, mv, |s| {
                *update.lock().unwrap() = s.clone();
            });
            let scanned = scan(&worker_folder).ok();
            ready(&ctx);
            (outcome, scanned)
        });
        self.tasks.sheet.job = Some(ActiveJob::Rename {
            folder,
            stop,
            progress,
            worker,
        });
        self.ctx.request_repaint();
    }

    fn start_rename(&mut self, files: Vec<Photo>, pat: Pattern) {
        self.start_rename_with(files, pat, exclusive);
    }

    fn finish_xmp(&mut self, out: XmpOutcome) {
        let l = self.lang();
        let current = out.folder == self.settings.last && out.folder_gen == self.browse.folder_gen;
        let complete = current && !out.cancelled && out.succeeded == out.total;
        if current {
            let mut fallback: Option<HashMap<PathBuf, usize>> = None;
            for entry in out.applied {
                let idx = if self
                    .browse
                    .files
                    .get(entry.index)
                    .is_some_and(|p| p.path == entry.path)
                {
                    Some(entry.index)
                } else {
                    fallback
                        .get_or_insert_with(|| {
                            self.browse
                                .files
                                .iter()
                                .enumerate()
                                .map(|(i, p)| (p.path.clone(), i))
                                .collect()
                        })
                        .get(&entry.path)
                        .copied()
                };
                self.tasks
                    .photo_write_seq
                    .insert(entry.path, entry.write_seq);
                if let Some(i) = idx {
                    let p = &mut self.browse.files[i];
                    if !p.raw {
                        self.review.record_write(i);
                    }
                    p.marks = entry.marks;
                    p.rejected = entry.rejected;
                    if let Some(size) = entry.size {
                        p.size = size;
                    }
                    if let Some(modified) = entry.modified {
                        p.modified = Some(modified);
                    }
                }
            }
            self.reorder();
        }
        self.status = if out.cancelled {
            if out.failed > 0 {
                format!(
                    "{} · {} {} / {} · {} {} · {}",
                    l.cancelled(),
                    l.saved(),
                    out.succeeded,
                    out.total,
                    l.failed_count(),
                    out.failed,
                    out.first_error.as_deref().unwrap_or("")
                )
            } else {
                format!(
                    "{} · {} {} / {}",
                    l.cancelled(),
                    l.saved(),
                    out.succeeded,
                    out.total
                )
            }
        } else if out.failed > 0 {
            format!(
                "{} {} / {} · {} {} · {}",
                l.saved(),
                out.succeeded,
                out.total,
                l.failed_count(),
                out.failed,
                out.first_error.as_deref().unwrap_or("")
            )
        } else {
            format!("{} {}", l.saved(), out.succeeded)
        };
        self.finish_keep(complete);
    }

    fn finish_rename(
        &mut self,
        ctx: &Context,
        folder: PathBuf,
        out: RenameOutcome,
        scanned: Option<Vec<Photo>>,
    ) {
        let l = self.lang();
        if folder == self.settings.last {
            if let Some(next) = scanned {
                self.browse.loader.cancel();
                self.apply_scan(next, &[]);
            } else {
                self.reload(&[]);
            }
            if out.renamed > 0 || !out.rollback_errors.is_empty() {
                self.browse.lib.refresh(ctx, &self.settings.roots);
            }
        }
        self.status = if out.cancelled {
            if out.rollback_errors.is_empty() {
                format!("{} · {}", l.cancelled(), l.rolled_back())
            } else {
                format!(
                    "{} · {} ({}) • {}",
                    l.cancelled(),
                    l.rollback_failed(),
                    out.rollback_errors.len(),
                    out.rollback_errors[0]
                )
            }
        } else if let Some(err) = out.error {
            if out.rollback_errors.is_empty() {
                format!("{} · {} • {err}", l.failed(), l.rolled_back())
            } else {
                format!(
                    "{} • {err} · {} ({}) • {}",
                    l.failed(),
                    l.rollback_failed(),
                    out.rollback_errors.len(),
                    out.rollback_errors[0]
                )
            }
        } else {
            format!("{} {}", l.renamed(), out.renamed)
        };
    }

    pub(super) fn start_trash(
        &mut self,
        files: Vec<Photo>,
        batch: Option<loupers_platform::Batch>,
    ) {
        let undo = batch.is_some();
        let worker = std::thread::spawn(move || {
            if let Some(mut batch) = batch {
                return match batch.restore() {
                    Ok(()) => (None, Ok(())),
                    Err(e) => (Some(batch), Err(e)),
                };
            }
            let paths = files.iter().flat_map(Photo::bundle).collect();
            let mut batch = loupers_platform::Batch::default();
            let result = batch.move_files(paths);
            ((!batch.is_empty()).then_some(batch), result)
        });
        self.tasks.sheet.job = Some(ActiveJob::Trash {
            undo,
            worker,
            stop: Arc::default(),
        });
        self.ctx.request_repaint();
    }
    pub fn poll_active_job(&mut self, ctx: &Context) -> bool {
        let l = self.lang();
        let Some(job) = &self.tasks.sheet.job else {
            return false;
        };
        if ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            job.stop().store(true, Ordering::Release);
        }
        if job.is_finished() {
            match self.tasks.sheet.job.take().unwrap() {
                ActiveJob::Trash { worker, undo, .. } => {
                    self.status = match worker.join() {
                        Ok((batch, result)) => {
                            if let Some(b) = batch {
                                self.tasks.undo.push(b)
                            }
                            match result {
                                Ok(()) => if undo { l.restored() } else { l.trashed() }.into(),
                                Err(e) => e,
                            }
                        }
                        Err(_) => l.failed().into(),
                    };
                    self.reload(&[]);
                }
                ActiveJob::Copy {
                    worker, progress, ..
                } => {
                    let summary = |p: &Progress| {
                        format!(
                            "{} {}   {} {}",
                            l.copied(),
                            p.copied,
                            l.skipped(),
                            p.skipped
                        )
                    };
                    self.status = match worker.join() {
                        Ok(Ok(p)) => summary(&p),
                        Ok(Err(CopyError::Cancelled(p))) => {
                            format!("{} • {}", l.cancelled(), summary(&p))
                        }
                        Ok(Err(e)) => {
                            let reason = match e {
                                CopyError::Mismatch(path) => {
                                    format!("{} • {}", l.mismatch(), path.display())
                                }
                                CopyError::Unsupported(e) => {
                                    format!("{} • {e}", l.copy_unsupported())
                                }
                                _ => format!("{} • {e}", l.failed()),
                            };
                            format!("{} • {reason}", summary(&progress.lock().unwrap()))
                        }
                        Err(_) => l.failed().into(),
                    };
                }
                ActiveJob::Xmp { worker, .. } => match worker.join() {
                    Ok(out) => self.finish_xmp(out),
                    Err(_) => {
                        self.finish_keep(false);
                        self.status = l.failed().into();
                    }
                },
                ActiveJob::Rename { folder, worker, .. } => match worker.join() {
                    Ok((out, scanned)) => self.finish_rename(ctx, folder, out, scanned),
                    Err(_) => self.status = l.failed().into(),
                },
            }
            ctx.request_repaint();
            return true;
        }
        let cancelling = job.stop().load(Ordering::Acquire);
        Modal::new(Id::new("progress")).show(ctx, |ui| match job {
            ActiveJob::Trash { undo, .. } => {
                ui.heading(if *undo { l.undo() } else { l.trash() });
                ui.spinner();
            }
            ActiveJob::Copy {
                progress,
                total,
                start,
                stop,
                ..
            } => {
                let p = progress.lock().unwrap().clone();
                ui.heading(if p.verifying { l.verifying() } else { l.copy() });
                ui.label(if cancelling {
                    l.cancelling()
                } else {
                    p.current.as_str()
                });
                ui.add(
                    ProgressBar::new((p.copied + p.skipped) as f32 / (*total).max(1) as f32)
                        .desired_width(360.),
                );
                ui.label(format!(
                    "{} {} / {}  ·  {} {}  ·  {:.1} MB/s",
                    l.copied(),
                    p.copied,
                    total,
                    l.skipped(),
                    p.skipped,
                    p.bytes as f64 / 1e6 / start.elapsed().as_secs_f64().max(0.01)
                ));
                if ui
                    .add_enabled(!cancelling, Button::new(l.cancel()))
                    .clicked()
                {
                    stop.store(true, Ordering::Release)
                }
            }
            ActiveJob::Xmp { progress, stop, .. } => {
                let p = progress.lock().unwrap().clone();
                ui.heading(l.updating_xmp());
                ui.label(if cancelling {
                    l.cancelling()
                } else {
                    p.current.as_str()
                });
                ui.add(ProgressBar::new(p.done as f32 / p.total.max(1) as f32).desired_width(360.));
                let mut detail = format!("{} {} / {}", l.saved(), p.succeeded, p.total);
                if p.failed > 0 {
                    detail.push_str(&format!("  ·  {} {}", l.failed_count(), p.failed));
                }
                ui.label(detail);
                if ui
                    .add_enabled(!cancelling, Button::new(l.cancel()))
                    .clicked()
                {
                    stop.store(true, Ordering::Release)
                }
            }
            ActiveJob::Rename { progress, stop, .. } => {
                let p = progress.lock().unwrap().clone();
                ui.heading(l.renaming());
                ui.label(if p.rolling_back {
                    l.rolling_back()
                } else if cancelling {
                    l.cancelling()
                } else {
                    p.current.as_str()
                });
                ui.add(ProgressBar::new(p.done as f32 / p.total.max(1) as f32).desired_width(360.));
                ui.label(format!("{} {} / {}", l.renamed(), p.done, p.total));
                if ui
                    .add_enabled(!cancelling && !p.rolling_back, Button::new(l.cancel()))
                    .clicked()
                {
                    stop.store(true, Ordering::Release)
                }
            }
        });
        ctx.request_repaint_after(std::time::Duration::from_millis(60));
        true
    }

    fn poll_preflight(&mut self, ctx: &Context, selected: &[usize]) {
        self.tasks.sheet.preflight.reap();
        if self
            .tasks
            .sheet
            .preflight
            .running
            .as_ref()
            .is_some_and(|w| w.worker.is_finished())
        {
            let w = self.tasks.sheet.preflight.running.take().unwrap();
            if w.gen == self.tasks.sheet.preflight.gen {
                match w.worker.join() {
                    Ok(Ok(Some(rows))) => self.tasks.sheet.preflight.result = Some(Ok(rows)),
                    Ok(Ok(None)) => {}
                    Ok(Err(e)) => self.tasks.sheet.preflight.result = Some(Err(e.to_string())),
                    Err(_) => {
                        self.tasks.sheet.preflight.result = Some(Err(self.lang().failed().into()))
                    }
                }
                ctx.request_repaint();
            } else {
                let _ = w.worker.join();
            }
        }
        let key = PreflightKey {
            folder: self.settings.last.clone(),
            folder_gen: self.browse.folder_gen,
            pattern: self.tasks.sheet.pattern.clone(),
            indices: selected.to_vec(),
        };
        if self.tasks.sheet.preflight.key.as_ref() != Some(&key) {
            self.tasks.sheet.preflight.cancel();
            self.tasks.sheet.preflight.key = Some(key);
            let files: Vec<Photo> = selected
                .iter()
                .map(|&i| self.browse.files[i].clone())
                .collect();
            let pat = self.tasks.sheet.pattern.clone();
            let gen = self.tasks.sheet.preflight.gen;
            let stop = Arc::new(AtomicBool::new(false));
            let cancel = stop.clone();
            let progress = Arc::new(Mutex::new(PreviewProgress {
                total: files.len(),
                ..Default::default()
            }));
            let update = progress.clone();
            let c = ctx.clone();
            let worker = std::thread::spawn(move || {
                let res = archive::preview_cancellable(&files, &pat, &cancel, |s| {
                    *update.lock().unwrap() = s.clone();
                });
                ready(&c);
                res
            });
            self.tasks.sheet.preflight.running = Some(PreflightWorker {
                gen,
                stop,
                progress,
                worker,
            });
        }
    }

    pub fn archive_sheet(&mut self, ctx: &Context) {
        let pal = Palette::get(ctx);
        let l = self.lang();
        if self.poll_active_job(ctx) {
            return;
        }
        let Some(rename) = self.tasks.sheet.mode else {
            return;
        };
        let mut close = ctx.input(|i| i.key_pressed(eframe::egui::Key::Escape));
        let mut run_action = None;
        Modal::new(Id::new("archive")).show(ctx, |ui| {
            ui.set_width(560.);
            ui.heading(if rename { l.rename() } else { l.copy() });
            ScrollArea::vertical()
                .max_height(ctx.screen_rect().height() * 0.75)
                .show(ui, |ui| {
                    if rename {
                        pattern(ui, &mut self.tasks.sheet.pattern, l)
                    } else {
                        ui.horizontal(|ui| {
                            ui.radio_value(&mut self.tasks.sheet.scope, 0, l.selected());
                            ui.radio_value(&mut self.tasks.sheet.scope, 1, l.approved());
                            ui.radio_value(&mut self.tasks.sheet.scope, 2, l.accepted());
                        });
                        options(ui, &mut self.settings.copy, l);
                    }
                    let indices: Vec<usize> = if rename || self.tasks.sheet.scope == 0 {
                        self.browse
                            .order
                            .iter()
                            .copied()
                            .filter(|i| self.browse.selection.ids.contains(i))
                            .collect()
                    } else {
                        self.browse
                            .files
                            .iter()
                            .enumerate()
                            .filter(|(_, p)| {
                                if self.tasks.sheet.scope == 1 {
                                    color(&p.marks.label) == Some(2)
                                } else {
                                    !p.rejected
                                }
                            })
                            .map(|(i, _)| i)
                            .collect()
                    };
                    ui.separator();
                    ui.strong(format!(
                        "{}  ·  {} {}",
                        l.preview(),
                        indices.len(),
                        l.photos()
                    ));
                    let mut ok = !indices.is_empty();
                    if self.browse.lib.meta_busy.load(Ordering::Acquire) != 0 {
                        self.tasks.sheet.preflight.cancel();
                        ui.label(l.busy());
                        ok = false
                    } else if rename {
                        ok &= !self.read_only;
                        if !indices.is_empty() {
                            self.poll_preflight(ctx, &indices);
                        } else {
                            self.tasks.sheet.preflight.cancel();
                        }
                        if let Some(w) = &self.tasks.sheet.preflight.running {
                            ok = false;
                            let p = w.progress.lock().unwrap().clone();
                            ui.label(format!(
                                "{}  {} / {}",
                                l.checking_names(),
                                p.checked,
                                p.total
                            ));
                            ui.add(
                                ProgressBar::new(p.checked as f32 / p.total.max(1) as f32)
                                    .desired_width(360.),
                            );
                            ctx.request_repaint_after(std::time::Duration::from_millis(60));
                        } else if let Some(res) = &self.tasks.sheet.preflight.result {
                            match res {
                                Ok(rows) => {
                                    let conflict = rows.iter().any(|r| r.conflict);
                                    if conflict {
                                        ui.colored_label(pal.status_error, l.conflicts());
                                        ok = false
                                    }
                                    ScrollArea::vertical()
                                        .id_salt("names")
                                        .max_height(200.)
                                        .show_rows(ui, 19., rows.len(), |ui, range| {
                                            for i in range {
                                                let row = &rows[i];
                                                let (a, b) = &row.moves[0];
                                                let filename = |p: &Path| {
                                                    p.file_name()
                                                        .unwrap()
                                                        .to_string_lossy()
                                                        .into_owned()
                                                };
                                                let text = format!(
                                                    "{}   →   {}",
                                                    filename(a),
                                                    filename(b)
                                                );
                                                ui.add(
                                                    Label::new(RichText::new(text).color(
                                                        if row.conflict {
                                                            pal.status_error
                                                        } else {
                                                            pal.text_secondary
                                                        },
                                                    ))
                                                    .truncate(),
                                                )
                                                .on_hover_text(
                                                    row.moves
                                                        .iter()
                                                        .map(|(a, b)| {
                                                            format!(
                                                                "{} → {}",
                                                                filename(a),
                                                                filename(b)
                                                            )
                                                        })
                                                        .collect::<Vec<_>>()
                                                        .join("\n"),
                                                );
                                            }
                                        });
                                }
                                Err(e) => {
                                    ok = false;
                                    ui.colored_label(
                                        pal.status_error,
                                        format!("{} • {e}", l.failed()),
                                    );
                                }
                            }
                        } else {
                            ok = false;
                        }
                    } else if let Some(&first) = indices.first() {
                        match self.settings.copy.plan(&self.browse.files[first], 0) {
                            Ok(plan) => {
                                if plan.is_empty() {
                                    ui.label(l.skip());
                                }
                                for (_, dst) in plan {
                                    ui.label(dst.display().to_string());
                                }
                            }
                            Err(e) => {
                                ok = false;
                                ui.colored_label(pal.status_error, format!("{} • {e}", l.failed()));
                            }
                        }
                    }
                    ui.separator();
                    ui.horizontal(|ui| {
                        if ui
                            .add_enabled(ok, Button::new(if rename { l.apply() } else { l.run() }))
                            .clicked()
                        {
                            close = true;
                            run_action = Some((rename, indices));
                        }
                        if ui.button(l.cancel()).clicked() {
                            close = true
                        }
                    });
                });
        });
        if let Some((is_rename, indices)) = run_action {
            let files: Vec<Photo> = indices
                .into_iter()
                .map(|i| self.browse.files[i].clone())
                .collect();
            if is_rename {
                let pat = self.tasks.sheet.pattern.clone();
                self.start_rename(files, pat);
            } else {
                self.tasks.sheet.close_mode();
                self.start_copy(files);
            }
            ctx.request_repaint();
            return;
        }
        if close {
            self.tasks.sheet.close_mode();
            ctx.request_repaint()
        }
    }
}

#[test]
fn preferences_and_dialogs() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    fs::write(d.join("A.JPG"), loupers_media::fixtures::jpeg(7, 1)).unwrap();
    let ctx = Context::default();
    let mut app = App::create(
        ctx.clone(),
        Settings {
            last: d.into(),
            ..Default::default()
        },
        Pool::new(1, || {}),
        Arc::default(),
        true,
        None,
        false,
        FontDefinitions::default(),
    );
    app.settings.language = LangSetting::ZhHans;
    app.ensure_fonts();
    app.settings.copy.primary = d.parent().unwrap().to_string_lossy().into_owned();
    app.settings.copy.dedupe = true;
    app.settings.copy.verify = true;
    app.settings.label_set = LabelSet::Bridge;
    app.settings.persist_reject = true;
    app.select(0, Modifiers::NONE);
    for rename in [false, true] {
        app.tasks.sheet.mode = Some(rename);
        let _ = ctx.run(Default::default(), |ctx| app.archive_sheet(ctx));
    }
    let s: Settings = serde_json::from_slice(&serde_json::to_vec(&app.settings).unwrap()).unwrap();
    assert!(
        s.copy.dedupe
            && s.copy.verify
            && s.persist_reject
            && s.label_set == LabelSet::Bridge
            && s.language == LangSetting::ZhHans
    );
}

#[cfg(test)]
mod m31_tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;
    use std::time::Duration;

    fn make_app(dir: &Path, read_only: bool) -> (Context, App) {
        let ctx = Context::default();
        let root = dir.canonicalize().unwrap();
        let app = App::create(
            ctx.clone(),
            Settings {
                roots: vec![root.clone()],
                last: root,
                ..Default::default()
            },
            Pool::new(1, || {}),
            Arc::default(),
            true,
            None,
            read_only,
            FontDefinitions::default(),
        );
        (ctx, app)
    }

    fn run_frame(ctx: &Context, app: &mut App, input: RawInput) -> FullOutput {
        ctx.run(input, |ctx| {
            app.background(ctx);
            app.chrome(ctx);
            if app.mode() != ViewMode::Grid {
                app.viewer(ctx);
            }
            app.grid(ctx, None);
            app.archive_sheet(ctx);
        })
    }

    fn drain_job(ctx: &Context, app: &mut App) {
        let deadline = Instant::now() + Duration::from_secs(30);
        while app.tasks.sheet.has_job() {
            assert!(Instant::now() < deadline, "background job timed out");
            let _ = run_frame(ctx, app, Default::default());
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn rating_companion_preview_still_writes_raw_sidecar() {
        let tmp = tempfile::tempdir().unwrap();
        let raw = tmp.path().join("A.dng");
        let jpg = tmp.path().join("A.JPG");
        let sensor = loupers_media::fixtures::dng();
        let rendered = loupers_media::fixtures::jpeg(5, 1);
        fs::write(&raw, &sensor).unwrap();
        fs::write(&jpg, &rendered).unwrap();
        let (ctx, mut app) = make_app(tmp.path(), false);
        assert_eq!(app.browse.files.len(), 1);
        app.select(0, Modifiers::NONE);
        app.settings.raw_preview = RawPreview::Companion;
        let id = app.browse.ids[0];
        let deadline = Instant::now() + Duration::from_secs(5);
        while !app.decode.textures.has((id, PREVIEW)) {
            assert!(Instant::now() < deadline);
            app.plan(&ctx, vec![], vec![]);
            app.drain(&ctx);
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(
            app.decode.textures.displayed(id).unwrap().0,
            Source::Companion
        );
        app.act(actions::Action::Rate(4));
        drain_job(&ctx, &mut app);
        assert!(raw.with_extension("xmp").is_file());
        assert_eq!(xmp::read(&raw, &Host).unwrap().rating, 4);
        assert_eq!(fs::read(&raw).unwrap(), sensor);
        assert_eq!(fs::read(&jpg).unwrap(), rendered);
    }

    #[test]
    fn external_xmp_edit_immediately_after_batch_is_picked_up() {
        let tmp = tempfile::tempdir().unwrap();
        let dng = loupers_media::fixtures::dng();
        for i in 0..10 {
            fs::write(tmp.path().join(format!("{i:02}.dng")), &dng).unwrap();
        }
        let (ctx, mut app) = make_app(tmp.path(), false);
        assert!(app.browse.lib.watcher.is_some());
        // Wait for initial metadata scan to finish.
        let wait = Instant::now() + Duration::from_secs(5);
        while app.browse.lib.meta_busy.load(Ordering::Acquire) != 0 && Instant::now() < wait {
            let _ = run_frame(&ctx, &mut app, Default::default());
            std::thread::sleep(Duration::from_millis(5));
        }
        let _ = run_frame(&ctx, &mut app, Default::default());

        // Batch-rate all 10 DNGs to 5 stars.
        app.act(actions::Action::SelectAll);
        app.act(actions::Action::Rate(5));
        assert!(app.tasks.sheet.has_job());
        drain_job(&ctx, &mut app);
        assert!(app.browse.files.iter().all(|p| p.marks.rating == 5));

        // Immediately edit the first DNG's XMP externally to 2 stars.
        let first = app.browse.files[0].path.clone();
        xmp::write(
            &first,
            &Marks {
                rating: 2,
                label: String::new(),
            },
            &Host,
        )
        .unwrap();

        // Real watcher must reliably re-read and update UI to 2 stars within 4 seconds.
        let deadline = Instant::now() + Duration::from_secs(4);
        while app.browse.files[0].marks.rating != 2 && Instant::now() < deadline {
            let _ = run_frame(&ctx, &mut app, Default::default());
            std::thread::sleep(Duration::from_millis(25));
        }
        assert_eq!(
            app.browse.files[0].marks.rating, 2,
            "external XMP update to 2 stars was not reflected in UI"
        );
        assert!(app.browse.files[1..].iter().all(|p| p.marks.rating == 5));
    }

    #[test]
    fn during_batch_external_add_edit_and_unselected_metadata_are_preserved() {
        let tmp = tempfile::tempdir().unwrap();
        let dng = loupers_media::fixtures::dng();
        for i in 0..20 {
            fs::write(tmp.path().join(format!("{i:02}.dng")), &dng).unwrap();
        }
        // Unselected photo #15 already has rating 4 on disk before opening folder.
        xmp::write(
            &tmp.path().join("15.dng"),
            &Marks {
                rating: 4,
                label: String::new(),
            },
            &Host,
        )
        .unwrap();

        let (ctx, mut app) = make_app(tmp.path(), false);
        // Select ONLY 00..09 and immediately start batch rating to 5 stars while initial metadata is running.
        app.browse.selection.ids = (0..10).collect();
        app.browse.selection.focus = Some(0);
        app.act(actions::Action::Rate(5));
        assert!(app.tasks.sheet.has_job());

        // While batch is active:
        // 1. External tool updates unselected photo #12 XMP to 3 stars.
        let p12 = app.browse.files[12].path.clone();
        xmp::write(
            &p12,
            &Marks {
                rating: 3,
                label: String::new(),
            },
            &Host,
        )
        .unwrap();
        app.handle_watch_changes(&ctx, vec![p12.with_extension("xmp")]);

        // 2. External tool adds a brand-new photo inside the active folder.
        let ext_new = app.settings.last.join("99_new.dng");
        fs::write(&ext_new, &dng).unwrap();
        app.handle_watch_changes(&ctx, vec![ext_new.clone()]);

        // Finish batch job and flush coalesced watcher + metadata messages.
        drain_job(&ctx, &mut app);
        let deadline = Instant::now() + Duration::from_secs(5);
        while (app.browse.files.len() != 21
            || app
                .browse
                .files
                .iter()
                .find(|p| p.path == p12)
                .map(|p| p.marks.rating)
                != Some(3)
            || app
                .browse
                .files
                .iter()
                .find(|p| p.name() == "15.dng")
                .map(|p| p.marks.rating)
                != Some(4))
            && Instant::now() < deadline
        {
            let _ = run_frame(&ctx, &mut app, Default::default());
            std::thread::sleep(Duration::from_millis(5));
        }

        assert_eq!(app.browse.files.len(), 21, "external new file was dropped");
        assert!(app.browse.files.iter().any(|p| p.path == ext_new));
        assert_eq!(
            app.browse
                .files
                .iter()
                .find(|p| p.path == p12)
                .unwrap()
                .marks
                .rating,
            3,
            "external edit to unselected photo during batch was dropped"
        );
        assert_eq!(
            app.browse
                .files
                .iter()
                .find(|p| p.name() == "15.dng")
                .unwrap()
                .marks
                .rating,
            4,
            "unselected photo initial metadata was dropped"
        );
        for i in 0..10 {
            let name = format!("{i:02}.dng");
            assert_eq!(
                app.browse
                    .files
                    .iter()
                    .find(|p| p.name() == name)
                    .unwrap()
                    .marks
                    .rating,
                5
            );
        }
    }

    #[test]
    fn batch_xmp_cancel_keeps_succeeded_and_reports_bilingual() {
        let tmp = tempfile::tempdir().unwrap();
        let raw_bytes = loupers_media::fixtures::dng();
        for i in 0..80 {
            fs::write(tmp.path().join(format!("{i:03}.RAF")), &raw_bytes).unwrap();
        }
        let (ctx, mut app) = make_app(tmp.path(), false);

        // Single-photo shortcut remains synchronous and lossless.
        app.select(0, Modifiers::NONE);
        app.act(actions::Action::Rate(5));
        assert!(!app.tasks.sheet.has_job());
        assert_eq!(app.browse.files[0].marks.rating, 5);
        assert_eq!(fs::read(&app.browse.files[0].path).unwrap(), raw_bytes);

        // Batch label + persisted reject on multiple photos runs in background.
        app.settings.language = LangSetting::En;
        app.settings.persist_reject = true;
        app.act(actions::Action::SelectAll);
        app.act(actions::Action::Label(Some(2)));
        assert!(app.tasks.sheet.has_job());
        drain_job(&ctx, &mut app);
        assert!(app.status.contains("Saved 80"), "status: {}", app.status);
        assert_eq!(app.browse.files[79].marks.label, "Green");
        assert_eq!(
            xmp::read(&app.browse.files[79].path, &Host).unwrap().label,
            "Green"
        );

        // Persisted batch reject with cancellation preserves already-written files.
        app.settings.language = LangSetting::ZhHans;
        app.act(actions::Action::SelectAll);
        app.act(actions::Action::Reject);
        assert!(app.tasks.sheet.has_job());
        // Wait briefly for at least one photo to complete, then cancel.
        let wait = Instant::now() + Duration::from_secs(5);
        loop {
            let done = match &app.tasks.sheet.job {
                Some(ActiveJob::Xmp { progress, .. }) => progress.lock().unwrap().done,
                _ => 0,
            };
            if done >= 1 || !app.tasks.sheet.has_job() || Instant::now() >= wait {
                app.tasks.sheet.request_cancel();
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        drain_job(&ctx, &mut app);
        let rejected_on_disk = app
            .browse
            .files
            .iter()
            .filter(|p| xmp::read(&p.path, &Host).unwrap().rating == -1)
            .count();
        let rejected_in_mem = app.browse.files.iter().filter(|p| p.rejected).count();
        assert_eq!(rejected_on_disk, rejected_in_mem);
        assert!(rejected_on_disk >= 1);
        assert!(
            app.status.contains(&format!("已保存 {rejected_on_disk}")),
            "status: {}",
            app.status
        );
        // RAW source bytes remain untouched.
        for p in &app.browse.files {
            assert_eq!(fs::read(&p.path).unwrap(), raw_bytes);
        }
    }

    #[test]
    fn batch_xmp_failure_feedback_and_readonly_guard() {
        let tmp = tempfile::tempdir().unwrap();
        let raw_bytes = loupers_media::fixtures::dng();
        fs::write(tmp.path().join("A.RAF"), &raw_bytes).unwrap();
        fs::write(tmp.path().join("B.RAF"), &raw_bytes).unwrap();
        // Read-only session blocks batch XMP and rename, but allows in-memory reject.
        let (_ctx_ro, mut ro) = make_app(tmp.path(), true);
        ro.settings.persist_reject = true;
        ro.act(actions::Action::SelectAll);
        ro.act(actions::Action::Rate(3));
        assert!(!ro.tasks.sheet.has_job());
        assert_eq!(ro.status, ro.lang().readonly());
        ro.act(actions::Action::Reject);
        assert!(ro.browse.files.iter().all(|p| p.rejected));
        assert_eq!(
            xmp::read(&ro.browse.files[0].path, &Host).unwrap().rating,
            0
        );

        // Partial failure (symlink sidecar on B.RAF) still saves A.RAF and reports failure.
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(tmp.path().join("A.RAF"), tmp.path().join("B.RAF.xmp"))
                .unwrap();
            let (ctx, mut app) = make_app(tmp.path(), false);
            app.settings.language = LangSetting::En;
            app.act(actions::Action::SelectAll);
            app.act(actions::Action::Rate(4));
            assert!(app.tasks.sheet.has_job());
            drain_job(&ctx, &mut app);
            assert_eq!(app.browse.files[0].marks.rating, 4);
            assert_eq!(app.browse.files[1].marks.rating, 0);
            assert!(
                app.status.contains("Saved 1 / 2") && app.status.contains("Failed 1"),
                "status: {}",
                app.status
            );
        }
    }

    #[test]
    fn rename_preflight_cancel_rollback_and_rollback_failure() {
        let tmp = tempfile::tempdir().unwrap();
        for i in 0..6 {
            fs::write(tmp.path().join(format!("{i:02}.RAF")), format!("raw-{i}")).unwrap();
        }
        let (ctx, mut app) = make_app(tmp.path(), false);
        app.act(actions::Action::SelectAll);

        // Open Rename modal and verify background preflight finishes cleanly.
        app.tasks.sheet.mode = Some(true);
        app.tasks.sheet.pattern = Pattern {
            prefix: "SHOT_".into(),
            original: false,
            date: false,
            number: true,
            start: 1,
            width: 3,
        };
        let deadline = Instant::now() + Duration::from_secs(5);
        while !app.tasks.sheet.preflight_ready() {
            assert!(Instant::now() < deadline, "preflight timed out");
            let _ = run_frame(&ctx, &mut app, Default::default());
            std::thread::sleep(Duration::from_millis(2));
        }
        // Changing pattern cancels previous preflight and recomputes.
        app.tasks.sheet.pattern.prefix = "NEXT_".into();
        let _ = run_frame(&ctx, &mut app, Default::default());
        assert!(app.tasks.sheet.preflight_running() || app.tasks.sheet.preflight_ready());
        while !app.tasks.sheet.preflight_ready() {
            assert!(Instant::now() < deadline, "re-preflight timed out");
            let _ = run_frame(&ctx, &mut app, Default::default());
            std::thread::sleep(Duration::from_millis(2));
        }

        // Failure mid-rename with an obstructing file during rollback reports rollback failure without clobbering.
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        COUNT.store(0, Ordering::SeqCst);
        fn fail_and_block_rollback(a: &Path, b: &Path) -> std::io::Result<()> {
            let n = COUNT.fetch_add(1, Ordering::SeqCst);
            if n == 2 {
                // Create an obstructing file at 01.RAF before failing 02.RAF -> NEXT_003.RAF.
                let dir = a.parent().unwrap();
                fs::write(dir.join("01.RAF"), "external-do-not-overwrite")?;
                return Err(std::io::Error::other("injected failure"));
            }
            exclusive(a, b)
        }
        app.settings.language = LangSetting::ZhHans;
        let files = app.browse.files.clone();
        let pat = app.tasks.sheet.pattern.clone();
        app.start_rename_with(files, pat, fail_and_block_rollback);
        assert!(app.tasks.sheet.has_job());
        drain_job(&ctx, &mut app);
        assert!(
            app.status.contains("回滚失败"),
            "expected rollback failure in status: {}",
            app.status
        );
        // 00.RAF was cleanly rolled back; 01.RAF external content was NEVER overwritten!
        assert_eq!(
            fs::read_to_string(tmp.path().join("00.RAF")).unwrap(),
            "raw-0"
        );
        assert_eq!(
            fs::read_to_string(tmp.path().join("01.RAF")).unwrap(),
            "external-do-not-overwrite"
        );
        // NEXT_002.RAF remains intact since exclusive refused to overwrite 01.RAF.
        assert_eq!(
            fs::read_to_string(tmp.path().join("NEXT_002.RAF")).unwrap(),
            "raw-1"
        );
    }

    #[test]
    fn guards_watcher_coalescing_folder_switch_duplicate_and_close() {
        let tmp = tempfile::tempdir().unwrap();
        let dir_a = tmp.path().join("a");
        let dir_b = tmp.path().join("b");
        fs::create_dir(&dir_a).unwrap();
        fs::create_dir(&dir_b).unwrap();
        let raw_bytes = loupers_media::fixtures::dng();
        for i in 0..40 {
            fs::write(dir_a.join(format!("{i:03}.RAF")), &raw_bytes).unwrap();
        }
        fs::write(dir_b.join("other.RAF"), &raw_bytes).unwrap();

        let (ctx, mut app) = make_app(&dir_a, false);
        app.browse.lib.watcher = None;
        app.settings.roots.push(dir_b.canonicalize().unwrap());
        let initial_reloads = app.reload_count;

        app.act(actions::Action::SelectAll);
        app.act(actions::Action::Rate(3));
        assert!(app.tasks.sheet.has_job());

        // 1. Folder switch is blocked while job is active.
        app.folder(dir_b.canonicalize().unwrap());
        assert_eq!(app.settings.last, dir_a.canonicalize().unwrap());

        // 2. Duplicate job request is ignored while job is active.
        app.act(actions::Action::Label(Some(1)));
        assert!(app.tasks.sheet.is_xmp_running());

        // 3. Repeated XMP watcher events during job are coalesced into pending_watch (0 reloads mid-job).
        let xmp_events: Vec<PathBuf> = app
            .browse
            .files
            .iter()
            .map(|p| p.path.with_extension("xmp"))
            .collect();
        app.handle_watch_changes(&ctx, xmp_events.clone());
        app.handle_watch_changes(&ctx, xmp_events.clone());
        assert_eq!(app.reload_count, initial_reloads);
        assert_eq!(app.browse.pending_watch.len(), 40);

        // 4. Viewport close request while job is active sends CancelClose and signals stop.
        let mut input = RawInput::default();
        input
            .viewports
            .get_mut(&ViewportId::ROOT)
            .unwrap()
            .events
            .push(ViewportEvent::Close);
        let out = run_frame(&ctx, &mut app, input);
        let cmds = &out.viewport_output[&ViewportId::ROOT].commands;
        assert!(
            cmds.contains(&ViewportCommand::CancelClose),
            "expected CancelClose while job active, got {:?}",
            cmds
        );

        drain_job(&ctx, &mut app);
        // 5. After job ends, coalesced XMP-only flush uses fast background refresh_marks (0 full reloads).
        let _ = run_frame(&ctx, &mut app, Default::default());
        assert_eq!(app.reload_count, initial_reloads);
        assert!(app.browse.pending_watch.is_empty());
        assert_eq!(app.xmp_refresh_count, 1);

        // 6. Genuine external file event still triggers reload.
        let ext_file = app.settings.last.join("external_added.RAF");
        fs::write(&ext_file, &raw_bytes).unwrap();
        app.handle_watch_changes(&ctx, vec![ext_file]);
        app.wait_folder();
        assert_eq!(app.reload_count, initial_reloads + 1);
        assert_eq!(app.browse.files.len(), 41);
    }

    #[test]
    fn thousand_photo_batch_xmp_and_rename_ui_responsiveness() {
        let tmp = tempfile::tempdir().unwrap();
        let raw_bytes = loupers_media::fixtures::dng();
        for i in 0..1000 {
            fs::write(tmp.path().join(format!("{i:04}.RAF")), &raw_bytes).unwrap();
        }
        let (ctx, mut app) = make_app(tmp.path(), false);
        assert_eq!(app.browse.files.len(), 1000);
        // Warm up fonts/layout on one initial frame before measuring frame spikes.
        let _ = run_frame(
            &ctx,
            &mut app,
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1100., 720.))),
                ..Default::default()
            },
        );
        app.act(actions::Action::SelectAll);

        // A. 1,000-photo batch XMP runs off UI thread with no finish-frame spike.
        app.act(actions::Action::Rate(5));
        assert!(app.tasks.sheet.has_job());
        let mut total_frames = 0usize;
        let mut slow_frames = 0usize;
        let mut max_xmp_ms = 0f64;
        let deadline = Instant::now() + Duration::from_secs(60);
        while app.tasks.sheet.has_job() {
            assert!(Instant::now() < deadline, "1000-photo XMP timed out");
            let t0 = Instant::now();
            let _ = run_frame(
                &ctx,
                &mut app,
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1100., 720.))),
                    ..Default::default()
                },
            );
            let ms = t0.elapsed().as_secs_f64() * 1000.;
            max_xmp_ms = max_xmp_ms.max(ms);
            total_frames += 1;
            if ms > 33.3 {
                slow_frames += 1;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(total_frames > 0);
        assert!(
            slow_frames == 0 && max_xmp_ms < 33.3,
            "1000-photo XMP frame spike: slow={slow_frames}/{total_frames}, max={max_xmp_ms:.2} ms"
        );
        assert!(app.browse.files.iter().all(|p| p.marks.rating == 5));
        assert_eq!(
            xmp::read(&app.browse.files[999].path, &Host)
                .unwrap()
                .rating,
            5
        );

        // Drain any real pending watcher events queued during the batch before
        // measuring the synthetic pure-XMP coalesced flush.
        if !app.browse.pending_watch.is_empty() {
            app.handle_watch_changes(&ctx, Vec::new());
        }
        assert!(app.browse.pending_watch.is_empty());

        // Coalesced 1,000-file XMP watcher flush stays O(N+M) without full reload or spike.
        let reloads_before = app.reload_count;
        let all_xmps: Vec<PathBuf> = app
            .browse
            .files
            .iter()
            .map(|p| p.path.with_extension("xmp"))
            .collect();
        let t_watch = Instant::now();
        app.handle_watch_changes(&ctx, all_xmps);
        let watch_ms = t_watch.elapsed().as_secs_f64() * 1000.;
        assert_eq!(app.reload_count, reloads_before);
        assert!(
            watch_ms < 20.0,
            "1000-photo XMP watch dispatch too slow: {watch_ms:.2} ms"
        );

        // B. 1,000-photo rename preflight runs off UI thread without stalling frames.
        app.tasks.sheet.mode = Some(true);
        app.tasks.sheet.pattern = Pattern {
            prefix: "BATCH_".into(),
            original: false,
            date: false,
            number: true,
            start: 1,
            width: 4,
        };
        let mut pre_frames = 0usize;
        let mut pre_slow = 0usize;
        let deadline = Instant::now() + Duration::from_secs(30);
        while !app.tasks.sheet.preflight_ready() {
            assert!(Instant::now() < deadline, "1000-photo preflight timed out");
            let t0 = Instant::now();
            let _ = run_frame(
                &ctx,
                &mut app,
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1100., 720.))),
                    ..Default::default()
                },
            );
            pre_frames += 1;
            if t0.elapsed().as_secs_f64() * 1000. > 33.3 {
                pre_slow += 1;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(
            pre_slow == 0,
            "slow frames during 1000-photo preflight: {pre_slow}/{pre_frames}"
        );

        // C. 1,000-photo batch rename executes off UI thread with no finish-frame spike.
        let files = app.browse.files.clone();
        let pat = app.tasks.sheet.pattern.clone();
        app.start_rename(files, pat);
        assert!(app.tasks.sheet.has_job());
        let mut ren_frames = 0usize;
        let mut ren_slow = 0usize;
        let mut max_ren_ms = 0f64;
        let deadline = Instant::now() + Duration::from_secs(60);
        while app.tasks.sheet.has_job() {
            assert!(Instant::now() < deadline, "1000-photo rename timed out");
            let t0 = Instant::now();
            let _ = run_frame(
                &ctx,
                &mut app,
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1100., 720.))),
                    ..Default::default()
                },
            );
            let ms = t0.elapsed().as_secs_f64() * 1000.;
            max_ren_ms = max_ren_ms.max(ms);
            ren_frames += 1;
            if ms > 33.3 {
                ren_slow += 1;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(
            ren_slow == 0 && max_ren_ms < 33.3,
            "1000-photo rename frame spike: slow={ren_slow}/{ren_frames}, max={max_ren_ms:.2} ms"
        );
        assert_eq!(app.browse.files.len(), 1000);
        assert_eq!(app.browse.files[0].name(), "BATCH_0001.RAF");
        assert_eq!(app.browse.files[999].name(), "BATCH_1000.RAF");
        assert_eq!(
            xmp::read(&app.browse.files[999].path, &Host)
                .unwrap()
                .rating,
            5
        );
    }
}
