use super::*;
use archive::{Options, Pattern, Progress};
use loupers_platform::exclusive;
use std::sync::Mutex;
#[derive(Default)]
pub struct Sheet {
    mode: Option<bool>,
    scope: u8,
    pattern: Pattern,
    job: Option<JobState>,
}
struct JobState {
    stop: Arc<AtomicBool>,
    progress: Arc<Mutex<Progress>>,
    total: usize,
    start: Instant,
    worker: std::thread::JoinHandle<std::io::Result<Progress>>,
}
impl Sheet {
    pub fn active(&self) -> bool {
        self.mode.is_some() || self.job.is_some()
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
            let enabled = if rename {
                !self.read_only && !self.selection.ids.is_empty()
            } else {
                !self.files.is_empty()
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
                self.sheet.mode = Some(rename);
                self.sheet.scope = if self.selection.ids.is_empty() { 2 } else { 0 };
                if context {
                    ui.close_menu()
                }
            }
        }
    }
    fn start_copy(&mut self, files: Vec<Photo>) {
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
            ctx.request_repaint();
            result
        });
        self.sheet.job = Some(JobState {
            worker,
            total,
            progress,
            stop,
            start: Instant::now(),
        })
    }
    pub fn archive_sheet(&mut self, ctx: &Context) {
        let pal = Palette::get(ctx);
        let l = self.lang();
        if let Some(job) = &self.sheet.job {
            if job.worker.is_finished() {
                let job = self.sheet.job.take().unwrap();
                self.status = match job.worker.join() {
                    Ok(Ok(p)) => format!(
                        "{} {}   {} {}   {}",
                        l.copied(),
                        p.copied,
                        l.skipped(),
                        p.skipped,
                        if p.cancelled { l.cancelled() } else { "" }
                    ),
                    Ok(Err(e)) => format!("{} • {e}", l.failed()),
                    Err(_) => l.failed().into(),
                };
                ctx.request_repaint();
                return;
            }
            if ctx.input(|i| i.viewport().close_requested()) {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                job.stop.store(true, Ordering::Release)
            }
            Modal::new(Id::new("progress")).show(ctx, |ui| {
                let p = job.progress.lock().unwrap().clone();
                ui.heading(l.copy());
                ui.label(&p.current);
                ui.add(
                    ProgressBar::new((p.copied + p.skipped) as f32 / job.total as f32)
                        .desired_width(360.),
                );
                ui.label(format!(
                    "{} {} / {}  ·  {} {}  ·  {:.1} MB/s",
                    l.copied(),
                    p.copied,
                    job.total,
                    l.skipped(),
                    p.skipped,
                    p.bytes as f64 / 1e6 / job.start.elapsed().as_secs_f64().max(0.01)
                ));
                if ui.button(l.cancel()).clicked() {
                    job.stop.store(true, Ordering::Release)
                }
            });
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
            return;
        }
        let Some(rename) = self.sheet.mode else {
            return;
        };
        let mut close = ctx.input(|i| i.key_pressed(eframe::egui::Key::Escape));
        Modal::new(Id::new("archive")).show(ctx, |ui| {
            ui.set_width(560.);
            ui.heading(if rename { l.rename() } else { l.copy() });
            ScrollArea::vertical()
                .max_height(ctx.screen_rect().height() * 0.75)
                .show(ui, |ui| {
                    if rename {
                        pattern(ui, &mut self.sheet.pattern, l)
                    } else {
                        ui.horizontal(|ui| {
                            ui.radio_value(&mut self.sheet.scope, 0, l.selected());
                            ui.radio_value(&mut self.sheet.scope, 1, l.approved());
                            ui.radio_value(&mut self.sheet.scope, 2, l.accepted());
                        });
                        options(ui, &mut self.settings.copy, l);
                    }
                    let files: Vec<_> = if self.sheet.scope == 0 {
                        self.order
                            .iter()
                            .filter(|i| self.selection.ids.contains(i))
                            .map(|&i| self.files[i].clone())
                            .collect()
                    } else {
                        self.files
                            .iter()
                            .filter(|p| {
                                if self.sheet.scope == 1 {
                                    color(&p.marks.label) == Some(2)
                                } else {
                                    !p.rejected
                                }
                            })
                            .cloned()
                            .collect()
                    };
                    ui.separator();
                    ui.strong(format!(
                        "{}  ·  {} {}",
                        l.preview(),
                        files.len(),
                        l.photos()
                    ));
                    let mut ok = !files.is_empty();
                    if self.lib.meta_busy.load(Ordering::Acquire) != 0 {
                        ui.label(l.busy());
                        ok = false
                    } else if rename {
                        ok &= !self.read_only;
                        match archive::preview(&files, &self.sheet.pattern) {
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
                                            let text =
                                                format!("{}   →   {}", filename(a), filename(b));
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
                                                        format!("{} → {}", filename(a), filename(b))
                                                    })
                                                    .collect::<Vec<_>>()
                                                    .join("\n"),
                                            );
                                        }
                                    });
                            }
                            Err(e) => {
                                ok = false;
                                ui.colored_label(pal.status_error, format!("{} • {e}", l.failed()));
                            }
                        }
                    } else if let Some(p) = files.first() {
                        match self.settings.copy.plan(p, 0) {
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
                            if rename {
                                let result =
                                    archive::rename(&files, &self.sheet.pattern, exclusive);
                                self.reload(&[]);
                                self.status = match result {
                                    Ok(()) => format!("{} {}", l.renamed(), files.len()),
                                    Err(e) => format!("{} • {e}", l.failed()),
                                }
                            } else {
                                self.start_copy(files)
                            }
                        }
                        if ui.button(l.cancel()).clicked() {
                            close = true
                        }
                    });
                });
        });
        if close {
            self.sheet.mode = None;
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
    app.settings.label_set = LabelSet::Bridge;
    app.settings.persist_reject = true;
    app.select(0, Modifiers::NONE);
    for rename in [false, true] {
        app.sheet.mode = Some(rename);
        let _ = ctx.run(Default::default(), |ctx| app.archive_sheet(ctx));
    }
    let s: Settings = serde_json::from_slice(&serde_json::to_vec(&app.settings).unwrap()).unwrap();
    assert!(
        s.copy.dedupe
            && s.persist_reject
            && s.label_set == LabelSet::Bridge
            && s.language == LangSetting::ZhHans
    );
}
