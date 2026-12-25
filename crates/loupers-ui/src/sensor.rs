use super::*;
use loupers_media::Estimate;
use std::sync::mpsc;

struct Prompt {
    id: PhotoId,
    rx: mpsc::Receiver<Result<Estimate, String>>,
    result: Option<Result<Estimate, String>>,
}
#[derive(Default)]
pub(super) struct Inspection {
    prompt: Option<Prompt>,
    focus: Option<usize>,
    awaiting_upload: bool,
    pub confirmed: Option<(PhotoId, u64)>,
    pub error: Option<(PhotoId, String)>,
}
impl Inspection {
    pub fn pinned(&self, focus: Option<usize>) -> Option<PhotoId> {
        if focus != self.focus {
            return None;
        }
        self.prompt
            .as_ref()
            .map(|p| p.id)
            .or_else(|| self.confirmed.map(|c| c.0))
    }
    pub fn waiting_for(&self, id: PhotoId) -> bool {
        self.awaiting_upload && self.limit((id, FULL)).is_some()
    }
    pub fn limit(&self, k: Key) -> Option<u64> {
        self.confirmed
            .filter(|&(id, _)| k == (id, FULL))
            .map(|(_, bytes)| bytes)
    }
}

impl App {
    pub(super) fn sensor_loaded(&self, id: PhotoId) -> bool {
        matches!(
            self.decode.textures.displayed(id),
            Some((Source::Sensor, _))
        )
    }
    pub(super) fn reconcile_sensor(&mut self, active: Option<PhotoId>) {
        if let Some((id, _)) = self.decode.sensor.confirmed {
            if Some(id) != active {
                self.decode.sensor.confirmed = None;
                self.decode.invalidate();
                self.decode.textures.discard_sensor(id);
            }
        }
    }
    fn confirm_sensor(&mut self, i: usize, estimate: Estimate) {
        let id = self.browse.ids[i];
        self.decode.invalidate();
        self.decode.failed.remove(&(id, FULL));
        self.decode.full_deferred.remove(&id);
        self.decode.sensor.error = None;
        self.decode.sensor.confirmed = Some((id, estimate.bytes));
        self.decode.sensor.focus = self.browse.selection.focus;
        self.decode.sensor.awaiting_upload = true;
        ready(&self.ctx);
    }
    // Leave the camera untouched on cancellation, failure or a stale result.
    pub(super) fn finish_sensor(&mut self) {
        let Some((id, _)) = self.decode.sensor.confirmed else {
            return;
        };
        if !self.decode.sensor.awaiting_upload || !self.sensor_loaded(id) {
            return;
        }
        self.decode.sensor.awaiting_upload = false;
        let Some(i) = self
            .active_tile(&self.tiles())
            .filter(|&i| self.browse.ids[i] == id)
        else {
            return;
        };
        if !self.tiles().is_empty() {
            self.review.inspect_sensor(i);
        } else {
            let z = if self.quick.is_open() {
                &mut self.quick.zoom
            } else {
                &mut self.zoom
            };
            if !zoom::wants_detail(*z) {
                *z = 0.;
            }
        }
        ready(&self.ctx);
    }
    pub(super) fn sensor_input(&mut self, ctx: &Context) -> bool {
        let active = self.active_tile(&self.tiles()).filter(|&i| {
            (self.mode() != ViewMode::Grid || self.quick.is_open()) && self.browse.files[i].raw
        });
        let Some(i) = active else {
            self.decode.sensor.prompt = None;
            return false;
        };
        let id = self.browse.ids[i];
        let esc = ctx.input(|i| i.key_pressed(eframe::egui::Key::Escape));
        if self.decode.sensor.prompt.is_none() {
            if self.decode.sensor.confirmed.is_some() && !self.sensor_loaded(id) && esc {
                self.reconcile_sensor(None);
                return true;
            }
            if !ctx.input_mut(|i| i.consume_key(Modifiers::NONE, eframe::egui::Key::F))
                || self.decode.sensor.confirmed.is_some()
            {
                return false;
            }
            let path = self.browse.files[i].path.clone();
            let (tx, rx) = mpsc::channel();
            let wake = ctx.clone();
            std::thread::spawn(move || {
                let _ = tx.send(loupers_media::full_estimate(&path));
                wake.request_repaint();
            });
            self.decode.sensor.focus = self.browse.selection.focus;
            self.decode.sensor.prompt = Some(Prompt {
                id,
                rx,
                result: None,
            });
        }
        let l = self.lang();
        let prompt = self.decode.sensor.prompt.as_mut().unwrap();
        if prompt.id != id || esc {
            self.decode.sensor.prompt = None;
            return true;
        }
        if prompt.result.is_none() {
            prompt.result = match prompt.rx.try_recv() {
                Ok(r) => Some(r),
                Err(mpsc::TryRecvError::Empty) => None,
                Err(_) => Some(Err("RAW probe failed".into())),
            };
        }
        let mut confirm = None;
        let mut cancel = false;
        Modal::new(Id::new("raw-confirm")).show(ctx, |ui| {
            ui.set_max_width(375.);
            ui.heading(l.raw_title());
            ui.label(self.browse.files[i].name());
            match &prompt.result {
                None => {
                    ui.spinner();
                }
                Some(Err(e)) => {
                    ui.label(e);
                }
                Some(Ok(cost)) => {
                    ui.strong(format!(
                        "{} × {}  ·  ≈ {:.1} MB",
                        cost.width,
                        cost.height,
                        cost.bytes as f64 / 1e6
                    ));
                    ui.label(l.raw_cost());
                }
            }
            ui.horizontal(|ui| {
                cancel = ui.button(l.cancel()).clicked();
                if let Some(Ok(cost)) = prompt.result {
                    if ui.button(l.raw_decode()).clicked() {
                        confirm = Some(cost)
                    }
                }
            });
        });
        if cancel || confirm.is_some() {
            self.decode.sensor.prompt = None;
        }
        if let Some(cost) = confirm {
            self.confirm_sensor(i, cost)
        }
        true
    }
    pub(super) fn source_badge(&self, ui: &Ui, r: Rect, i: usize) {
        if !self.browse.files[i].raw {
            return;
        }
        let id = self.browse.ids[i];
        let l = self.lang();
        let mut label = String::new();
        if let Some((source, size)) = self.decode.textures.displayed(id) {
            let name = match source {
                Source::Rendered => l.raw_thumb(),
                Source::Embedded => l.raw_embedded(),
                Source::Companion => l.raw_pair(),
                Source::Half => l.raw_half(),
                Source::Sensor => l.raw_title(),
            };
            label = format!("{name}  {:.0} × {:.0}", size.x, size.y);
        }
        if self.decode.sensor.limit((id, FULL)).is_some() && !self.sensor_loaded(id) {
            label.push_str(&format!("\n{}", l.raw_loading()));
        } else if !self.sensor_loaded(id) {
            label.push_str(&format!("   F · {}", l.raw_title()));
        }
        if let Some((_, e)) = self
            .decode
            .sensor
            .error
            .as_ref()
            .filter(|(photo, _)| *photo == id)
        {
            label.push_str(&format!("\n{e}"));
        }
        let pal = Palette::get(ui.ctx());
        let painter = ui.painter_at(r);
        let text = painter.layout(
            label,
            FontId::proportional(12.),
            pal.text_primary,
            (r.width() - 24.).max(1.),
        );
        let bounds =
            Rect::from_min_size(r.right_top() + vec2(-text.size().x - 12., 10.), text.size());
        painter.rect_filled(bounds.expand(4.), 4., pal.bar_bg);
        painter.galley(bounds.min, text, pal.text_primary);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::Key as K;
    #[test]
    fn confirmation_is_per_photo_and_keeps_raw_selection_in_each_view() {
        let dir = tempfile::tempdir().unwrap();
        for i in 0..2 {
            fs::write(
                dir.path().join(format!("{i}.dng")),
                loupers_media::fixtures::dng(),
            )
            .unwrap();
            fs::write(
                dir.path().join(format!("{i}.jpg")),
                loupers_media::fixtures::jpeg(1, 1),
            )
            .unwrap();
        }
        let ctx = Context::default();
        let mut app = App::create(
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
            true,
            FontDefinitions::default(),
        );
        let press = |a: &mut App, key| {
            let input = RawInput {
                events: vec![Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                }],
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                a.sensor_input(ctx);
            });
        };
        let path = app.browse.files[0].path.clone();
        let bundle = app.browse.files[0].bundle();
        let cost = loupers_media::full_estimate(&path).unwrap();
        for mode in [
            ViewMode::Preview,
            ViewMode::Grid,
            ViewMode::PreviewCompare,
            ViewMode::Review,
        ] {
            app.select(0, Modifiers::NONE);
            app.settings.compact = mode != ViewMode::Grid;
            if mode == ViewMode::Grid {
                app.open_quick_look();
            }
            if matches!(mode, ViewMode::PreviewCompare | ViewMode::Review) {
                app.browse.selection.ids.insert(1);
            }
            if mode == ViewMode::Review {
                app.toggle_review();
            }
            assert_eq!(app.mode(), mode);
            let focus = app.browse.selection.focus;
            let id = app.browse.ids[0];
            let before = app
                .decode
                .pool
                .detail_stats
                .libraw_full_demosaic
                .load(Ordering::Relaxed);
            press(&mut app, K::F);
            assert!(app.decode.sensor.prompt.is_some());
            press(&mut app, K::Escape);
            assert!(app.decode.sensor.prompt.is_none());
            assert!(app.decode.sensor.confirmed.is_none());
            assert_eq!(
                app.decode
                    .pool
                    .detail_stats
                    .libraw_full_demosaic
                    .load(Ordering::Relaxed),
                before
            );
            if !app.tiles().is_empty() {
                app.review.hover = Some(1);
                press(&mut app, K::F);
                app.review.hover = None;
                assert_eq!(app.active_tile(&app.tiles()), Some(1));
                press(&mut app, K::Escape);
            }
            app.confirm_sensor(0, cost);
            app.plan(&ctx, vec![], vec![]);
            let generation = app.decode.pool.queue.generation();
            press(&mut app, K::Escape);
            assert!(app.decode.pool.queue.generation() > generation);
            assert!(app.decode.sensor.confirmed.is_none());
            assert!(!app.sensor_loaded(id));
            assert_eq!(app.zoom, 1.);
            app.confirm_sensor(0, cost);
            let deadline = Instant::now() + std::time::Duration::from_secs(5);
            while !app.sensor_loaded(id) {
                assert!(Instant::now() < deadline, "{}", app.status);
                app.drain(&ctx);
                app.decode.textures.pump(&ctx);
                app.finish_sensor();
                app.plan(&ctx, vec![], vec![]);
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            assert_eq!(app.browse.selection.focus, focus);
            assert_eq!(app.browse.files[0].path, path);
            assert_eq!(app.browse.files[0].bundle(), bundle);
            assert!(
                app.decode
                    .pool
                    .detail_stats
                    .libraw_full_demosaic
                    .load(Ordering::Relaxed)
                    > before
            );
            if app.quick.is_open() {
                app.step_quick_look(1)
            } else {
                app.browse.selection.focus = Some(1)
            }
            app.drain(&ctx);
            assert!(app.decode.sensor.confirmed.is_none());
            assert!(!app.sensor_loaded(id));
            app.close_quick_look();
        }
    }
}
